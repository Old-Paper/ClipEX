# Purpose: prevent publication of an NSIS installer with a missing or misplaced Rclone sidecar.
# Inputs: the installer path and 7-Zip (on PATH or in its standard Windows location).
# Outputs: success only when the installer has the exact executable and MIT notice paths.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Installer
)

$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Installer
if ($file -isnot [System.IO.FileInfo]) { throw "Not an installer file: $Installer" }

$command = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
$sevenZip = if ($command) { $command.Source } else { Join-Path $env:ProgramFiles '7-Zip/7z.exe' }
if (-not (Test-Path -LiteralPath $sevenZip -PathType Leaf)) { throw '7-Zip is required to verify the NSIS payload.' }

$listing = @(& $sevenZip l -tNsis -slt -- $file.FullName)
if ($LASTEXITCODE -ne 0) { throw "Could not read NSIS archive: $($file.FullName)" }

$paths = @($listing | Where-Object { $_.StartsWith('Path = ') } | ForEach-Object {
    # 7-Zip normally omits $INSTDIR, but some versions show that literal root.
    ($_.Substring(7).Replace('\', '/')) -creplace '^\$INSTDIR/', ''
})
foreach ($expected in @('sidecar/rclone.exe', 'sidecar/rclone-MIT.txt')) {
    if (@($paths | Where-Object { $_ -ceq $expected }).Count -ne 1) {
        throw "Expected exactly one NSIS entry at '$expected' in $($file.FullName)."
    }
    Write-Host "Verified NSIS entry: $expected"
}
