# Purpose: assemble the exact LGPL media sidecar and corresponding sources for Windows release.
# Inputs: pinned runtime directory, optional local archive cache, repository recipe and notice.
# Outputs: the verified, flat install payload; never stages a partially verified payload.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RuntimeDirectory,
    [string]$Cache = (Join-Path $env:TEMP 'clipex-media-inputs'),
    [string]$SevenZip = "$env:ProgramFiles\7-Zip\7z.exe",
    [string]$DestinationDirectory = (Join-Path $PSScriptRoot '../src-tauri/release-sidecar/media-lgpl')
)
. (Join-Path $PSScriptRoot 'release-integrity.ps1')
Assert-ResourceMap
$recipe = Join-Path $PSScriptRoot 'media-build'
$cacheRoot = [IO.Directory]::CreateDirectory($Cache).FullName
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DestinationDirectory)
$tempRoot = [IO.Path]::GetTempPath()
$leaf = 'clipex-media-stage-' + [guid]::NewGuid().ToString('N')
$work = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $leaf)).FullName
$payload = [IO.Directory]::CreateDirectory((Join-Path $work 'payload')).FullName

function Get-VerifiedInput([string]$Name, [string]$Url, [string]$Hash) {
    if ($Name -cnotmatch '^[a-zA-Z0-9][a-zA-Z0-9_.+~-]*$' -or $Url -notmatch '^https://') {
        throw "Unsafe input lock entry: $Name"
    }
    $file = Join-Path $cacheRoot $Name
    if (!(Test-Path -LiteralPath $file)) {
        $file = Join-Path $work $Name
        & curl.exe --fail --silent --show-error --location --proto '=https' --proto-redir '=https' `
            --retry 2 --connect-timeout 20 --max-time 1200 --output $file $Url
        if ($LASTEXITCODE -ne 0) { throw "Download failed: $Url" }
    }
    Assert-ReleaseHash $file $Hash
    $file
}

function Copy-VerifiedPayload([string]$File, [string]$Name) {
    $pin = $mediaLock.files.PSObject.Properties[$Name]
    if (!$pin) { throw "Unexpected payload name: $Name" }
    Assert-ReleaseHash $File $pin.Value
    [IO.File]::Copy($File, (Join-Path $payload $Name))
}

function Expand-Members([string]$Archive, [string[]]$Members) {
    & tar.exe -xf $Archive -C $work @Members
    if ($LASTEXITCODE -ne 0) { throw "Cannot extract the expected license members from $Archive" }
}

try {
    foreach ($name in Get-MediaNames) {
        if ($name -match '\.(exe|dll)$') { Copy-VerifiedPayload (Join-Path $RuntimeDirectory $name) $name }
    }
    foreach ($source in $mediaLock.sources.PSObject.Properties) {
        $name = $source.Name
        $input = Get-VerifiedInput $name $source.Value $mediaLock.files.$name
        Copy-VerifiedPayload $input $name
    }
    $licenseArchives = @{}
    foreach ($entry in $mediaLock.licenses.PSObject.Properties) {
        # Nested archive extraction also supports the license members inside MSYS2 source bundles.
        $parts = @($entry.Value -split '::')
        $inputName = $parts[0]
        $current = Join-Path $payload $inputName
        if (!(Test-Path -LiteralPath $current -PathType Leaf)) {
            if (!$licenseArchives.ContainsKey($inputName)) {
                $item = $mediaLock.licenseInputs.PSObject.Properties[$inputName]
                if (!$item) { throw "No source for $($entry.Name)" }
                $licenseArchives[$inputName] = Get-VerifiedInput $inputName $item.Value.url $item.Value.sha256
            }
            $current = $licenseArchives[$inputName]
        }
        foreach ($member in ($parts | Select-Object -Skip 1)) {
            if ($current.EndsWith('.7z.exe')) {
                if (!(Test-Path -LiteralPath $SevenZip -PathType Leaf)) { throw '7-Zip is required to extract the MinGW runtime notice.' }
                & $SevenZip x -y "-o$work" $current $member | Out-Host
                if ($LASTEXITCODE -ne 0) { throw 'Cannot extract the MinGW runtime notice.' }
            } else {
                Expand-Members $current @($member)
            }
            $current = Join-Path $work $member
        }
        Copy-VerifiedPayload $current $entry.Name
    }
    Copy-VerifiedPayload (Join-Path $tauriRoot 'licenses/THIRD_PARTY_NOTICES.md') 'THIRD_PARTY_NOTICES.md'
    foreach ($name in @('build-runtime.sh','rebuild-runtime.ps1','media-inputs.lock','ffmpeg-ametadata-avformat.patch','BUILD-CONFIG.txt')) {
        Copy-VerifiedPayload (Join-Path $recipe $name) $name
    }
    Assert-MediaPayload $payload
    # An existing staging payload is accepted only if it is already exactly this release.
    # Do not overwrite or clear an arbitrary directory; use a new destination for a changed release.
    if (Test-Path -LiteralPath $destination) {
        Assert-MediaPayload $destination
    } else {
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($destination)) | Out-Null
        # Temp and destination can be on different drives; publish only verified files.
        # The build-time gate independently rejects an incomplete copy after interruption.
        [IO.Directory]::CreateDirectory($destination) | Out-Null
        foreach ($name in Get-MediaNames) {
            [IO.File]::Copy((Join-Path $payload $name), (Join-Path $destination $name))
        }
    }
    Write-Output $destination
} finally {
    if ($work -ceq [IO.Path]::GetFullPath((Join-Path $tempRoot $leaf))) { [IO.Directory]::Delete($work, $true) }
}
