# Purpose: protect installation targets and close only this registered copy's verified program images.
# Inputs: absolute install path, operation, and (official release only) the embedded media lock.
# Outputs: exit 0 on safe preflight or verified install; nonzero for collisions, unsafe paths or locks.
param(
    [string]$InstallDir = $env:CLIPEX_NSIS_INSTALL_DIR,
    [Parameter(Mandatory)][ValidateSet('Probe', 'Fresh', 'Install', 'Verify', 'Uninstall')][string]$Action,
    [switch]$ReleasePayload
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;

public static class ClipEXUpgrade {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool QueryFullProcessImageName(IntPtr process, uint flags, StringBuilder path, ref uint size);

    [DllImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);

    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool CloseHandle(IntPtr handle);

    [StructLayout(LayoutKind.Sequential)]
    private struct FileInfo {
        internal uint attributes, cLow, cHigh, aLow, aHigh, wLow, wHigh, volume, sizeHigh, sizeLow, links, indexHigh, indexLow;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetFileInformationByHandle(SafeFileHandle file, out FileInfo info);

    public static void RequireSingleLink(FileStream file) {
        FileInfo info;
        if (!GetFileInformationByHandle(file.SafeFileHandle, out info)) throw new Win32Exception();
        if (info.links != 1 || (info.attributes & 0x400) != 0)
            throw new IOException("Refusing hardlink or reparse point: " + file.Name);
    }

    public static string OwnedImagePath(Process process) {
        // Keep working on the same process handle, not a recycled PID.
        IntPtr handle = process.Handle;
        uint size = 32768;
        var path = new StringBuilder((int)size);
        if (!QueryFullProcessImageName(handle, 0, path, ref size)) return null;
        IntPtr token;
        if (!OpenProcessToken(handle, 8, out token)) return null;
        try {
            using (var owner = new WindowsIdentity(token))
            using (var current = WindowsIdentity.GetCurrent()) {
                return owner.User.Equals(current.User) ? path.ToString() : null;
            }
        } finally { CloseHandle(token); }
    }
}
'@

function Get-PathItem([string]$Path) {
    try { Get-Item -LiteralPath $Path -Force }
    catch [System.Management.Automation.ItemNotFoundException] { $null }
}

function Assert-LocalDirectoryPath([string]$Path) {
    if ($Path -notmatch '^[A-Za-z]:\\' -or $Path.Substring(2) -match '[<>:"|?*/\x00-\x1f]') {
        throw "Not an absolute local installation directory: $Path"
    }
    $full = [IO.Path]::GetFullPath($Path)
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($full))
    if ($drive.DriveType -ne [IO.DriveType]::Fixed -or $full -eq $drive.RootDirectory.FullName) {
        throw "Not a non-root fixed-drive installation path: $Path"
    }
    # Only the final literal '\.' is supplied by NSIS for Windows argument quoting.
    $inputPath = $Path -replace '\\\.$', ''
    if ($full -ne $inputPath -or $full.Substring(3) -match '(^|\\)(CON|PRN|AUX|NUL|COM[1-9\u00b9\u00b2\u00b3]|LPT[1-9\u00b9\u00b2\u00b3])(\.|\\|$)|[. ](\\|$)') {
        throw "Refusing a non-canonical path: $Path"
    }
    $chain = [Collections.Generic.Stack[string]]::new()
    for ($parent = $full; $parent; $parent = [IO.Path]::GetDirectoryName($parent)) { $chain.Push($parent) }
    foreach ($dir in $chain) {
        $item = Get-PathItem $dir
        if ($item -and ($item -isnot [IO.DirectoryInfo] -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
            throw "Refusing directory collision or reparse point: $dir"
        }
    }
    $full
}

function Stop-InstalledProcess([string]$Path) {
    $name = [IO.Path]::GetFileNameWithoutExtension($Path)
    foreach ($process in [Diagnostics.Process]::GetProcessesByName($name)) {
        try {
            try { $runningPath = [ClipEXUpgrade]::OwnedImagePath($process) }
            catch [System.ComponentModel.Win32Exception] { continue }
            catch [System.InvalidOperationException] { continue }
            if ($runningPath -ne $Path) { continue }
            if (!$process.HasExited -and $process.CloseMainWindow() -and $process.WaitForExit(2000)) {
                Write-Output "Closed ClipEX program PID $($process.Id): $Path"
                continue
            }
            # A tray-only app has no window to close. On exit, Windows reclaims
            # its managed tool Job handles; exact matching tools are checked too.
            if (!$process.HasExited) { $process.Kill() }
            if (!$process.WaitForExit(5000)) { throw "Could not close PID $($process.Id): $Path" }
            Write-Output "Stopped ClipEX program PID $($process.Id): $Path"
        } finally { $process.Dispose() }
    }
}

function Assert-SingleLink([string]$Path, [bool]$Exclusive) {
    $access = if ($Exclusive) { [IO.FileAccess]::ReadWrite } else { [IO.FileAccess]::Read }
    $share = if ($Exclusive) { [IO.FileShare]::None } else { [IO.FileShare]::ReadWrite }
    $stream = [IO.File]::Open($Path, [IO.FileMode]::Open, $access, $share)
    try { [ClipEXUpgrade]::RequireSingleLink($stream) }
    finally { $stream.Dispose() }
}

function Assert-ManagedFile([IO.FileInfo]$File, [string]$Name, [string]$Hash) {
    Assert-SingleLink $File.FullName $false
    if ($Hash) {
        if ((Get-FileHash -LiteralPath $File.FullName).Hash -ne $Hash) { throw "Preserving unrecognized file: $($File.FullName)" }
    } else {
        # Old and new unsigned NSIS app/uninstaller metadata: valid only at
        # the location confirmed by both HKCU records, not a signature check.
        $version = $File.VersionInfo
        if ($version.ProductName -cne 'ClipEX' -or ($Name -ceq 'ClipEX.exe' -and $version.CompanyName -cne 'paperex')) {
            throw "Preserving unrecognized ClipEX program: $($File.FullName)"
        }
    }
}

$root = Assert-LocalDirectoryPath $InstallDir
$managed = [ordered]@{ 'ClipEX.exe' = ''; 'uninstall.exe' = '' }
$required = @('ClipEX.exe', 'uninstall.exe')
if ($ReleasePayload -or $Action -in @('Probe', 'Install', 'Uninstall')) {
    $managed['sidecar\rclone.exe'] = 'ACD80683E23151E93BBE0D6FFA74D26E542EC510332F630BEECB9944F8D1A623'
    $managed['sidecar\rclone-MIT.txt'] = '9266EAE9C6A441DE0F6847F19AC8F09B280D55612B079ECA03B3D49B822C1A71'
    if ($ReleasePayload) { $required += @('sidecar\rclone.exe', 'sidecar\rclone-MIT.txt') }
}
if ($ReleasePayload -and $Action -ne 'Probe') {
    $media = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'media-sidecar.lock.json') -Raw | ConvertFrom-Json).files
    $names = @($media.PSObject.Properties.Name)
    foreach ($expected in @('ffmpeg.exe', 'ffprobe.exe')) {
        if ($expected -cnotin $names) { throw "Missing media pin: $expected" }
    }
    foreach ($name in $names) {
        $hash = $media.PSObject.Properties[$name].Value
        if ($name -cnotmatch '^[a-zA-Z0-9][a-zA-Z0-9_.+-]*$' -or
            $name -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\.|$)|\.$' -or
            $hash -isnot [string] -or $hash -notmatch '^[a-fA-F0-9]{64}$') { throw "Invalid media pin: $name" }
        $relative = "sidecar\media-lgpl\$name"
        $managed[$relative] = $hash
        $required += $relative
    }
}

$present = [Collections.Generic.List[string]]::new()
foreach ($name in $managed.Keys) {
    $path = Join-Path $root $name
    $null = Assert-LocalDirectoryPath ([IO.Path]::GetDirectoryName($path))
    $item = Get-PathItem $path
    if (!$item) {
        if (($Action -eq 'Verify' -and $name -in $required) -or
            ($Action -in @('Probe', 'Install') -and $name -in @('ClipEX.exe', 'uninstall.exe'))) {
            throw "Missing installed file: $path"
        }
        continue
    }
    if ($Action -eq 'Fresh' -or $item -isnot [IO.FileInfo] -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing existing file collision: $path"
    }
    # Probe is the no-mutation guard before NSIS SetOutPath. Full sidecar
    # identification is in the preinstall hook, before stopping any process.
    if ($Action -ne 'Probe' -or $name -in @('ClipEX.exe', 'uninstall.exe')) {
        Assert-ManagedFile $item $name $managed[$name]
    }
    $present.Add($path)
}

if ($Action -in @('Install', 'Uninstall')) {
    foreach ($path in $present) {
        if ([IO.Path]::GetExtension($path) -ieq '.exe' -and [IO.Path]::GetFileName($path) -ine 'uninstall.exe') {
            Stop-InstalledProcess $path
        }
    }
    foreach ($path in $present) {
        if ($Action -eq 'Uninstall' -and [IO.Path]::GetFileName($path) -ieq 'uninstall.exe') { continue }
        Assert-SingleLink $path $true
    }
}
