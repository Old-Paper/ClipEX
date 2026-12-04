# Purpose: fail the Windows release build on unsafe, missing or altered sidecars.
# Inputs: the staged release payload, source-controlled SHA pins and the release mapping.
# Outputs: validation only, with no download, mutation or PATH fallback.
[CmdletBinding()]
param()
. (Join-Path $PSScriptRoot 'release-integrity.ps1')
Assert-ResourceMap
Assert-ReleaseHash (Join-Path $tauriRoot 'release-sidecar/rclone.exe') $rcloneHash
Assert-ReleaseHash (Join-Path $tauriRoot 'licenses/rclone-MIT.txt') $rcloneNoticeHash
Assert-MediaPayload (Join-Path $tauriRoot 'release-sidecar/media-lgpl')
