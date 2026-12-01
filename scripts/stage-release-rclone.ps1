# Purpose: stage the pinned Rclone executable for Windows x64 releases and tests.
# Inputs: the official versioned Rclone archive and its pinned SHA-256 digest.
# Outputs: a verified rclone.exe; throws before staging on download or integrity failure.
[CmdletBinding()]
param(
    [string]$DestinationDirectory = (Join-Path $PSScriptRoot '../src-tauri/release-sidecar')
)

$ErrorActionPreference = 'Stop'
$base = 'rclone-v1.76.0-windows-amd64'
$uri = "https://downloads.rclone.org/v1.76.0/$base.zip"
# From https://downloads.rclone.org/v1.76.0/SHA256SUMS; update the pin and license together.
$expectedSha256 = '8b4fd2737ade4e70c057ef4a49deb7cffe94b0fb9d7587c189d149823f21a1dc'

$archive = [System.IO.Path]::GetTempFileName()
try {
    Invoke-WebRequest -UseBasicParsing -Uri $uri -OutFile $archive -TimeoutSec 180
    $actualSha256 = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($actualSha256 -ne $expectedSha256) {
        throw "Rclone archive SHA-256 mismatch: expected $expectedSha256, got $actualSha256."
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $entry = $zip.GetEntry("$base/rclone.exe")
        if ($null -eq $entry -or $entry.Length -eq 0) {
            throw "Verified Rclone archive lacks the expected $base/rclone.exe entry."
        }
        $destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DestinationDirectory)
        [System.IO.Directory]::CreateDirectory($destination) | Out-Null
        $exe = Join-Path $destination 'rclone.exe'
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $exe, $true)
        $exe
    } finally {
        $zip.Dispose()
    }
} finally {
    # Delete only the exact file created by GetTempFileName in this invocation.
    [System.IO.File]::Delete($archive)
}
