# Purpose: verify installed bytes, not just the existence of names in an NSIS listing.
# Inputs: the local installer, pinned sidecar inventory and a Windows copy of 7-Zip.
# Outputs: exact-path and SHA-256 checks plus both packaged media tools' build configuration.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Installer)
. (Join-Path $PSScriptRoot 'release-integrity.ps1')
Assert-ResourceMap
$file = Get-Item -LiteralPath $Installer
if ($file -isnot [IO.FileInfo]) { throw "Not an installer file: $Installer" }
$command = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
$sevenZip = if ($command) { $command.Source } else { Join-Path $env:ProgramFiles '7-Zip/7z.exe' }
if (!(Test-Path -LiteralPath $sevenZip -PathType Leaf)) { throw '7-Zip is required to verify NSIS.' }
$listing = @(& $sevenZip l -tNsis -slt -- $file.FullName)
if ($LASTEXITCODE -ne 0) { throw 'Could not read NSIS archive.' }
$entries = @($listing | Where-Object { $_.StartsWith('Path = ') } | ForEach-Object { $_.Substring(7).Replace('\','/') })
$expected = @('sidecar/rclone.exe','sidecar/rclone-MIT.txt') + @(Get-MediaNames | ForEach-Object { "sidecar/media-lgpl/$_" })
$normalized = @($entries | ForEach-Object { $_ -creplace '^\$INSTDIR/', '' })
$sidecarFiles = @($normalized | Where-Object { $_ -like 'sidecar/*' -and $_ -cne 'sidecar/media-lgpl' })
if (@(Compare-Object $expected $sidecarFiles -CaseSensitive).Count) { throw 'Unexpected or missing NSIS sidecar path.' }
foreach ($entry in $normalized) {
    if ($entry -match '(^|/)(ffmpeg|ffprobe|ffplay|rclone)\.exe$' -and $entry -cnotin $expected) {
        throw "Unexpected media/sync executable in NSIS: $entry"
    }
}
$tempRoot = [IO.Path]::GetTempPath()
$leaf = 'clipex-nsis-' + [guid]::NewGuid().ToString('N')
$dest = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $leaf)).FullName
try {
    # Extract only the explicitly matched files, never run the installer.
    $raw = @($entries | Where-Object { ($_ -creplace '^\$INSTDIR/', '') -cin $expected })
    & $sevenZip x -tNsis -y "-o$dest" -- $file.FullName @raw | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Could not extract verified sidecar paths.' }
    $dir = Join-Path $dest 'sidecar'
    if (!(Test-Path -LiteralPath $dir)) { $dir = Join-Path $dest '$INSTDIR/sidecar' }
    Assert-ReleaseHash (Join-Path $dir 'rclone.exe') $rcloneHash
    Assert-ReleaseHash (Join-Path $dir 'rclone-MIT.txt') $rcloneNoticeHash
    Assert-MediaPayload (Join-Path $dir 'media-lgpl')
} finally {
    if ($dest -ceq [IO.Path]::GetFullPath((Join-Path $tempRoot $leaf))) { [IO.Directory]::Delete($dest,$true) }
}
