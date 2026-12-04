# Responsibility: reproduce the x64 LGPL media bundle without a machine-wide install.
# Input: media-inputs.lock, build-runtime.sh, Windows tar/curl, 7-Zip and an optional verified download cache.
# Output: a fresh build directory (under TEMP) containing the assembled runtime in result/.
[CmdletBinding()]
param(
    [string]$Cache = (Join-Path $env:TEMP 'clipex-media-inputs'),
    [string]$SevenZip = "$env:ProgramFiles\7-Zip\7z.exe",
    [ValidateRange(1,32)] [int]$Jobs = 8
)
$ErrorActionPreference = 'Stop'
$cacheDir = [IO.Directory]::CreateDirectory($Cache).FullName
$work = [IO.Directory]::CreateDirectory((Join-Path $env:TEMP ('clipex-media-' + [Guid]::NewGuid().ToString('N')))).FullName
foreach ($line in [IO.File]::ReadAllLines((Join-Path $PSScriptRoot 'media-inputs.lock'))) {
    if ($line.StartsWith('#')) { continue }
    if ($line -notmatch '^([0-9a-f]{64})  (https://\S+)$') { throw "Invalid pinned input: $line" }
    $sha, $url = $Matches[1], $Matches[2]
    $name = ([uri] $url).Segments[-1]
    $file = Join-Path $cacheDir $name
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) {
        & curl.exe --fail --location --proto '=https' --proto-redir '=https' --retry 2 --connect-timeout 30 --max-time 1200 --output $file $url
        if ($LASTEXITCODE) { throw "Download failed: $url" }
    }
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $sha) { throw "Checksum mismatch: $file" }
    if ($name.EndsWith('.7z.exe')) { & $SevenZip x -y "-o$work" $file }
    else { & tar.exe -xf $file -C $work }
    if ($LASTEXITCODE) { throw "Extraction failed: $file" }
}
$env:DEPS_DIR = "$work/ucrt64".Replace('\','/')
$env:RESULT_DIR = "$work/result".Replace('\','/')
$env:BUILD_JOBS = $Jobs
$env:PATH = "$work\ucrt64\bin;$work\w64devkit\bin;$env:SystemRoot\System32;$env:SystemRoot"
$script = (Join-Path $PSScriptRoot 'build-runtime.sh').Replace('\','/')
Push-Location "$work/ffmpeg-8.1.4"
try {
    & "$work/w64devkit/bin/sh.exe" $script
    if ($LASTEXITCODE) { throw "FFmpeg build failed: $work" }
} finally { Pop-Location }
Write-Output "Result: $work/result"
