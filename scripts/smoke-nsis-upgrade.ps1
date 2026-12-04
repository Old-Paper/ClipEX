# Purpose: exercise Tauri's same-user NSIS upgrade without touching a real ClipEX installation.
# Inputs: matching old/new emitted installer.nsi and setup EXE pairs (Tauri x64 NSIS).
# Outputs: pass/fail and installer/payload hashes; optional private TEMP evidence via -KeepFixture.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OldTemplate,
    [Parameter(Mandatory)][string]$OldSetup,
    [Parameter(Mandatory)][string]$NewTemplate,
    [Parameter(Mandatory)][string]$NewSetup,
    [string]$MakeNsis = "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe",
    [string]$SevenZip = "$env:ProgramFiles\7-Zip\7z.exe",
    [switch]$AllowRcloneOnly,
    [switch]$KeepFixture
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('clipex-nsis-smoke-' + [guid]::NewGuid().ToString('N'))
$key = 'Software\ClipEX.NsisUpgradeSmoke.' + [guid]::NewGuid().ToString('N')
$reg = "HKCU:\$key"
$install = Join-Path $root 'existing install'
$uninstallKey = "$reg\Uninstall\ClipEX"
$fixtureChildren = @()
$null = New-Item -ItemType Directory -Path $root
Write-Host "Fixture directory: $root"

. (Join-Path $PSScriptRoot 'nsis-upgrade-fixtures.ps1')

function Invoke-IsolatedSetup([string]$Path, [string]$Arguments, [int]$ExpectedExit = 0) {
    $process = if ($Arguments) { Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru }
    else { Start-Process -FilePath $Path -PassThru }
    try {
        if (!$process.WaitForExit(60000)) {
            $process.Kill()
            throw "Timed out (possible interactive wizard): $Path $Arguments"
        }
        if ($process.ExitCode -ne $ExpectedExit) {
            throw "Wrong exit $($process.ExitCode), expected $ExpectedExit`: $Path $Arguments"
        }
    } finally { $process.Dispose() }
}

function Assert-Hash([string]$Path, [string]$Expected) {
    $actual = (Get-FileHash -LiteralPath $Path).Hash
    if ($actual -cne $Expected) { throw "Unexpected SHA256 of $Path`nExpected $Expected`nActual   $actual" }
}

function Assert-Registration([string]$Version) {
    $names = @(Get-ChildItem -LiteralPath "$reg\Uninstall" | ForEach-Object PSChildName)
    if ($names.Count -ne 1 -or $names[0] -cne 'ClipEX') { throw 'Expected a single private uninstall entry.' }
    $entry = Get-ItemProperty -LiteralPath $uninstallKey
    if ($entry.DisplayVersion -cne $Version -or $entry.DisplayName -cne 'ClipEX' -or $entry.Publisher -cne 'paperex' -or
        $entry.UninstallString -cne '"{0}\uninstall.exe"' -f $install -or $entry.InstallLocation -cne '"{0}"' -f $install -or
        $entry.MainBinaryName -cne 'ClipEX.exe' -or (Get-Item -LiteralPath "$reg\paperex\ClipEX").GetValue('') -cne $install) {
        throw 'Unexpected registration path, product, binary or version.'
    }
    $run = (Get-Item -LiteralPath "$reg\Run").GetValue('ClipEX')
    if ($run -cne ('"{0}\ClipEX.exe"' -f $install)) { throw 'Upgrade changed the simulated autostart registration.' }
}

function Start-FixtureRclone([string]$Image, [string]$Storage) {
    $null = New-Item -ItemType Directory -Path $Storage
    $p = Start-Process -FilePath $Image -ArgumentList ('serve http "{0}" --addr 127.0.0.1:0 --config NUL' -f $Storage) -WindowStyle Hidden -PassThru
    Start-Sleep -Milliseconds 300
    if ($p.HasExited) { throw "Fixture rclone process did not stay running: $Image" }
    $p
}

try {
    $old = New-IsolatedSetup $OldTemplate $OldSetup 'old' ''
    $new = New-IsolatedSetup $NewTemplate $NewSetup 'new' 'upgrade.nsh'
    $oldExeSha = (Get-FileHash -LiteralPath (Join-Path $old.Payload 'ClipEX.exe')).Hash
    $newExeSha = (Get-FileHash -LiteralPath (Join-Path $new.Payload 'ClipEX.exe')).Hash
    if ($newExeSha -ceq $oldExeSha -and !$AllowRcloneOnly) { throw 'New ClipEX.exe must differ from the baseline.' }
    $resources = @('sidecar\rclone.exe', 'sidecar\rclone-MIT.txt')
    $media = Join-Path $new.Payload 'sidecar\media-lgpl'
    if (Test-Path -LiteralPath $media -PathType Container) {
        foreach ($name in @('ffmpeg.exe', 'ffprobe.exe')) {
            if (!(Test-Path -LiteralPath (Join-Path $media $name) -PathType Leaf)) { throw "Missing media payload: $name" }
        }
        $resources += @(Get-ChildItem -LiteralPath $media -File | ForEach-Object { 'sidecar\media-lgpl\' + $_.Name })
    } elseif (!$AllowRcloneOnly) { throw 'New setup is missing the packaged FFmpeg directory.' }

    Invoke-IsolatedSetup $old.Setup "/S /NS /D=$install"
    Verify-PrivateInstallRoot $root $install
    Assert-Hash (Join-Path $install 'ClipEX.exe') $oldExeSha
    $null = New-Item -Path "$reg\Run" -Force
    $null = New-ItemProperty -LiteralPath "$reg\Run" -Name ClipEX -Value ('"{0}\ClipEX.exe"' -f $install)
    Assert-Registration $old.Version
    $oldUninstaller = (Get-FileHash -LiteralPath (Join-Path $install 'uninstall.exe')).Hash

    # No production database, media library, DPAPI data, or credentials are opened.
    # Simulated private app data sits outside the install tree; unknown files inside
    # it exercise that the upgrader has no recursive cleanup behavior.
    $dataRoot = Join-Path $root 'synthetic user data'
    $null = New-Item -ItemType Directory -Path $dataRoot
    $userFiles = @(
        (Join-Path $dataRoot 'app.db'), (Join-Path $dataRoot 'app.db-wal'),
        (Join-Path $dataRoot 'config.json'), (Join-Path $dataRoot 'rclone.conf.dpapi'),
        (Join-Path $dataRoot 'ai_provider_key.dpapi'),
        (Join-Path $install 'user-notes.txt'), (Join-Path $install 'sidecar\unknown.exe'),
        (Join-Path $install 'ffmpeg.exe')
    )
    $userHashes = @{}
    foreach ($path in $userFiles) {
        [IO.File]::WriteAllBytes($path, [Text.Encoding]::UTF8.GetBytes('synthetic-only:' + [IO.Path]::GetFileName($path)))
        $userHashes[$path] = (Get-FileHash -LiteralPath $path).Hash
    }

    $collision = Join-Path $install 'sidecar\rclone.exe'
    $oldRclone = Join-Path $old.Payload 'sidecar\rclone.exe'
    [IO.File]::WriteAllText($collision, 'unknown-must-be-preserved')
    $collisionHash = (Get-FileHash -LiteralPath $collision).Hash
    Invoke-IsolatedSetup $new.Setup '/NS' 20
    Assert-Hash $collision $collisionHash
    Assert-Hash (Join-Path $install 'ClipEX.exe') $oldExeSha
    Assert-Hash (Join-Path $install 'uninstall.exe') $oldUninstaller
    Assert-Registration $old.Version
    Copy-Item -LiteralPath $oldRclone -Destination $collision -Force

    # Even an authentic byte match cannot authorize writing a hardlinked copy.
    $hardlink = Join-Path $install 'sidecar\rclone-fixture-hardlink.exe'
    $null = New-Item -ItemType HardLink -Path $hardlink -Target $collision
    Invoke-IsolatedSetup $new.Setup '/S /NS' 20
    Assert-Hash $hardlink (Get-FileHash -LiteralPath $oldRclone).Hash
    Assert-Hash (Join-Path $install 'ClipEX.exe') $oldExeSha
    if ((Split-Path -Parent (Get-Item -LiteralPath $hardlink).FullName) -cne (Join-Path $install 'sidecar')) {
        throw 'Unexpected hardlink fixture path.'
    }
    Remove-Item -LiteralPath $hardlink
    Assert-Registration $old.Version

    if (Test-Path -LiteralPath $media -PathType Container) {
        $mediaTarget = Join-Path $install 'sidecar\media-lgpl'
        $null = New-Item -ItemType Directory -Path $mediaTarget
        $foreign = Join-Path $mediaTarget 'ffmpeg.exe'
        [IO.File]::WriteAllText($foreign, 'user-chosen-ffmpeg-not-from-the-package')
        $foreignHash = (Get-FileHash -LiteralPath $foreign).Hash
        Invoke-IsolatedSetup $new.Setup '/S /NS' 20
        Assert-Hash $foreign $foreignHash
        Assert-Hash (Join-Path $install 'ClipEX.exe') $oldExeSha
        if ((Split-Path -Parent (Get-Item -LiteralPath $foreign).FullName) -cne $mediaTarget) {
            throw 'Unexpected media collision fixture path.'
        }
        Remove-Item -LiteralPath $foreign
        Assert-Registration $old.Version
    }

    $different = Join-Path $root 'different path'
    Invoke-IsolatedSetup $new.Setup "/S /NS /D=$different" 20
    if (Test-Path -LiteralPath $different) { throw 'Mismatched /D created a second install path.' }
    Assert-Registration $old.Version

    # Tauri's default template treats this registry value as a deletion path.
    # An unexpected value must not be acted on or rewritten by a failed setup.
    Set-ItemProperty -LiteralPath $uninstallKey -Name MainBinaryName -Value 'user-notes.txt'
    Invoke-IsolatedSetup $new.Setup '/S /NS' 20
    if ((Get-ItemProperty -LiteralPath $uninstallKey).MainBinaryName -cne 'user-notes.txt') {
        throw 'Failed upgrade mutated the mismatched recorded binary name.'
    }
    Assert-Hash (Join-Path $install 'user-notes.txt') $userHashes[(Join-Path $install 'user-notes.txt')]
    Set-ItemProperty -LiteralPath $uninstallKey -Name MainBinaryName -Value 'ClipEX.exe'
    Assert-Registration $old.Version

    $otherImage = Join-Path $root 'unrelated\rclone.exe'
    $null = New-Item -ItemType Directory -Path (Split-Path -Parent $otherImage)
    Copy-Item -LiteralPath $oldRclone -Destination $otherImage
    $other = Start-FixtureRclone $otherImage (Join-Path $root 'unrelated storage')
    $fixtureChildren += $other
    $installed = Start-FixtureRclone $collision (Join-Path $root 'installed storage')
    $fixtureChildren += $installed
    $main = Start-SuspendedFixtureImage (Join-Path $install 'ClipEX.exe')
    $fixtureChildren += $main

    # No arguments: exercise the same .onInit path as opening setup from Explorer.
    Invoke-IsolatedSetup $new.Setup ''
    if (!$installed.HasExited -or !$main.HasExited -or $other.HasExited) {
        throw 'Wrong path-scoped process termination (ClipEX / selected Rclone / unrelated Rclone).'
    }
    Assert-Hash (Join-Path $install 'ClipEX.exe') $newExeSha
    foreach ($rel in $resources) {
        Assert-Hash (Join-Path $install $rel) (Get-FileHash -LiteralPath (Join-Path $new.Payload $rel)).Hash
    }
    foreach ($path in $userFiles) { Assert-Hash $path $userHashes[$path] }
    Assert-Registration $new.Version
    # The authentic installed FFmpeg image is mapped but never executes, as
    # for ClipEX.exe. Same-name user-supplied FFmpeg elsewhere must survive.
    if (Test-Path -LiteralPath $media -PathType Container) {
        $ffmpeg = Start-SuspendedFixtureImage (Join-Path $install 'sidecar\media-lgpl\ffmpeg.exe')
        $fixtureChildren += $ffmpeg
        $outsideFfmpegPath = Join-Path $root 'unrelated\ffmpeg.exe'
        Copy-Item -LiteralPath (Join-Path $media 'ffmpeg.exe') -Destination $outsideFfmpegPath
        $outsideFfmpeg = Start-SuspendedFixtureImage $outsideFfmpegPath
        $fixtureChildren += $outsideFfmpeg
    }
    # Same-version rerun catches upgrade hooks that only work on Alpha.4.
    Invoke-IsolatedSetup $new.Setup '/NS'
    if ((Test-Path -LiteralPath $media -PathType Container) -and (!$ffmpeg.HasExited -or $outsideFfmpeg.HasExited)) {
        throw 'Wrong path-scoped FFmpeg process termination.'
    }
    foreach ($rel in $resources) {
        Assert-Hash (Join-Path $install $rel) (Get-FileHash -LiteralPath (Join-Path $new.Payload $rel)).Hash
    }
    Assert-Registration $new.Version
    foreach ($path in $userFiles) { Assert-Hash $path $userHashes[$path] }

    [PSCustomObject]@{
        Root = $root; OldVersion = $old.Version; NewVersion = $new.Version
        BaselineSetup = $old.OriginalSha256; ReleaseSetup = $new.OriginalSha256
        BaselineNsi = $old.SourceSha256; ReleaseNsi = $new.SourceSha256
        BaselineExe = $oldExeSha; ReleaseExe = $newExeSha
        VerifiedResourceFiles = $resources; Passed = $true
    } | ConvertTo-Json
} finally {
    foreach ($child in $fixtureChildren) {
        try { if (!$child.HasExited) { $child.Kill(); $null = $child.WaitForExit(5000) } }
        finally { $child.Dispose() }
    }
    if ($reg -match '^HKCU:\\Software\\ClipEX\.NsisUpgradeSmoke\.[0-9a-f]{32}$' -and (Test-Path -LiteralPath $reg)) {
        Remove-Item -LiteralPath $reg -Recurse
    }
    if (!$KeepFixture) {
        $fixture = Get-Item -LiteralPath $root -Force
        if ($fixture.FullName -cne $root -or $fixture.Name -cnotmatch '^clipex-nsis-smoke-[0-9a-f]{32}$' -or
            $fixture.Parent.FullName -ne [IO.Path]::GetFullPath($env:TEMP) -or
            ($fixture.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unsafe fixture cleanup path.' }
        Remove-Item -LiteralPath $fixture.FullName -Recurse -Force
    }
}
