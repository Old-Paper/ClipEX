# Purpose: rebuild actual Tauri NSIS scripts with isolated registry keys and exact installer payloads.
# Inputs: emitted Tauri installer.nsi for each build, matching setup payload, and a new TEMP root.
# Outputs: private test installers; the real product name and identifier never change.
function Verify-PrivateInstallRoot([string]$Root, [string]$Install) {
    if ((Split-Path -Parent ([IO.Path]::GetFullPath($Install))) -cne $Root -or
        !(Test-Path -LiteralPath $Install -PathType Container)) { throw 'Fixture installation escaped its TEMP root.' }
    foreach ($path in @($Root, $Install)) {
        if ((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'Unexpected fixture reparse point.'
        }
    }
}

# Map the authentic app image so its Windows path and executable lock are real,
# but do not run its entrypoint or allow it to open any genuine app data.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
public static class ClipEXFixtureProcess {
    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo {
        internal int size;
        internal IntPtr reserved, desktop, title;
        internal int x, y, xSize, ySize, xChars, yChars, fill, flags;
        internal short show, reservedSize;
        internal IntPtr reservedBytes, input, output, error;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo {
        internal IntPtr handle, thread;
        internal int pid, tid;
    }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateProcess(string image, IntPtr cmd, IntPtr pa, IntPtr ta,
        bool inherit, uint flags, IntPtr environment, string directory,
        ref StartupInfo si, out ProcessInfo pi);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr handle, uint exitCode);
    public static Process Start(string image) {
        var si = new StartupInfo { size = Marshal.SizeOf(typeof(StartupInfo)) };
        ProcessInfo pi;
        if (!CreateProcess(image, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, false, 4,
            IntPtr.Zero, null, ref si, out pi)) throw new Win32Exception();
        try {
            var p = Process.GetProcessById(pi.pid);
            IntPtr owned = p.Handle;
            return p;
        } catch {
            TerminateProcess(pi.handle, 1);
            throw;
        } finally {
            CloseHandle(pi.thread);
            CloseHandle(pi.handle);
        }
    }
}
'@

function Start-SuspendedFixtureImage([string]$Image) {
    [ClipEXFixtureProcess]::Start($Image)
}

function New-IsolatedSetup {
    param([string]$Template, [string]$Installer, [string]$Label, [string]$ExpectedHook)

    $source = (Get-Item -LiteralPath $Template).FullName
    $content = [IO.File]::ReadAllText($source)
    foreach ($expected in @(
        '!define PRODUCTNAME "ClipEX"', '!define BUNDLEID "com.paperex.clipex"',
        '!define INSTALLMODE "currentUser"', '!define ARCH "x64"',
        '!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"',
        '!define MANUKEY "Software\${MANUFACTURER}"'
    )) {
        if (!$content.Contains($expected)) { throw "Unrecognized Tauri template, missing: $expected" }
    }
    $hookPattern = '(?im)^\s*!include "[^"\r\n]*[\\/]upgrade(?:-release)?\.nsh"'
    if ($ExpectedHook -and $content -notmatch $hookPattern) { throw 'New template lacks ClipEX upgrade hook.' }
    if (!$ExpectedHook -and $content -match $hookPattern) { throw 'Baseline template must not have the new hook.' }

    $version = [regex]::Match($content, '(?m)^!define VERSION "([^"]+)"\r?$').Groups[1].Value
    if (!$version) { throw 'Generated Tauri template is missing VERSION.' }
    $fixture = Join-Path $root $Label
    $payload = Join-Path $fixture 'payload'
    $null = New-Item -ItemType Directory -Path $fixture
    $null = & $sevenZip x -tNsis -y "-o$payload" (Get-Item -LiteralPath $Installer).FullName
    if ($LASTEXITCODE) { throw "Could not unpack $Installer" }
    if ($ExpectedHook) {
        # A source/payload pair must use the same runtime scripts and media lock.
        # Fixtures otherwise recompile live hooks against historical executable bytes.
        $hook = [regex]::Match($content, $hookPattern).Value.Trim().Split('"')[1]
        if (![IO.Path]::IsPathRooted($hook)) { $hook = Join-Path (Split-Path -Parent $source) $hook }
        $hookDir = Split-Path -Parent $hook
        $embedded = Join-Path $payload '$PLUGINSDIR'
        $pairs = ,@((Join-Path $hookDir 'upgrade.ps1'), (Join-Path $embedded 'clipex-upgrade.ps1'))
        if ([IO.Path]::GetFileName($hook) -ieq 'upgrade-release.nsh') {
            $pairs += ,@((Join-Path $hookDir '..\media-sidecar.lock.json'), (Join-Path $embedded 'media-sidecar.lock.json'))
        }
        foreach ($pair in $pairs) {
            if ((Get-FileHash -LiteralPath $pair[0]).Hash -cne (Get-FileHash -LiteralPath $pair[1]).Hash -and !$AllowRcloneOnly) {
                throw "Emitted template and setup differ in $($pair[1]); capture a matching build pair."
            }
        }
    }

    # Compile the original source, with only external payload sources, output,
    # shortcuts' test locations (handled by /NS), and product registry locations
    # changed. Do not run an unmodified installer under the real user account.
    $content = $content.Replace('Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}', "$key\Uninstall\" + '${PRODUCTNAME}')
    $content = $content.Replace('Software\${MANUFACTURER}', "$key\" + '${MANUFACTURER}')
    $content = [regex]::Replace($content, '(?m)^!define OUTFILE .+$', '!define OUTFILE "isolated-setup.exe"')
    $content = [regex]::Replace($content, '(?m)^!define MAINBINARYSRCPATH .+$', ('!define MAINBINARYSRCPATH "' + (Join-Path $payload 'ClipEX.exe') + '"'))
    $content = [regex]::Replace($content, '(?m)^(\s*File /a "/oname=([^"\r\n]+)") "[^"\r\n]+"\r?$', {
        param($match)
        $file = Join-Path $payload $match.Groups[2].Value
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing exact payload $file" }
        $match.Groups[1].Value + ' "' + $file + '"'
    })
    $content = $content.Replace('$LOCALAPPDATA\${PRODUCTNAME}', (Join-Path $root 'unregistered default'))
    # Archive compression is irrelevant to the upgrade flow and identical bytes
    # are checked after install. Use fast compression to keep both rebuilds short.
    $content = [regex]::Replace($content, '(?im)^(\s*)SetCompressor [^\r\n]+', '${1}SetCompressor /SOLID zlib')
    # The machine's WebView2 runtime is out of scope and must not be installed/updated.
    $content = [regex]::Replace($content, '(?ms)^Section WebView2\r?\n.*?^SectionEnd', 'Section WebView2' + "`r`n" + 'SectionEnd')
    # Prevent the Tauri template's optional MSI detection from considering real
    # installations, even if part of the test fails and exposes a wizard.
    $content = $content.Replace('SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall', "$key\NoMsi")
    # No real shortcuts or app-data uninstallation are invoked. Redirect the
    # optional shell locations too to harden the script against a failed test.
    $content = $content.Replace('$SMPROGRAMS', (Join-Path $fixture 'start-menu')).Replace('$DESKTOP', (Join-Path $fixture 'desktop'))
    $content = $content.Replace('$APPDATA\${BUNDLEID}', (Join-Path $fixture 'roaming-data')).Replace('$LOCALAPPDATA\${BUNDLEID}', (Join-Path $fixture 'local-data'))
    $content = $content.Replace('Software\Microsoft\Windows\CurrentVersion\Run', "$key\Run")
    $content = $content.Replace('!insertmacro DeleteAppUserModelId', '; smoke: do not alter real jump lists')
    if ($content.Contains('!insertmacro DeleteAppUserModelId')) { throw 'Unisolated jump list cleanup.' }

    $from = Split-Path -Parent $source
    foreach ($name in @('utils.nsh', 'FileAssociation.nsh', 'English.nsh')) {
        Copy-Item -LiteralPath (Join-Path $from $name) -Destination $fixture
        if ($name -eq 'English.nsh') {
            $content = [regex]::Replace($content, '(?m)^(\s*!include )"[^"\r\n]+\\English\.nsh"', '$1"English.nsh"')
        }
    }
    $output = Join-Path $fixture 'installer.nsi'
    [IO.File]::WriteAllText($output, $content, [Text.UTF8Encoding]::new($true))
    Push-Location $fixture
    try {
        & $makeNsis /V2 $output | Write-Host
        if ($LASTEXITCODE) { throw "Could not compile $Label isolated Tauri NSIS, exit $LASTEXITCODE" }
    } finally { Pop-Location }
    [PSCustomObject]@{
        Version = $version
        Setup = Join-Path $fixture 'isolated-setup.exe'
        Payload = $payload
        SourceSha256 = (Get-FileHash -LiteralPath $source).Hash
        OriginalSha256 = (Get-FileHash -LiteralPath $Installer).Hash
    }
}
