# 职责：用同 SHA-256 的正式 Release 副本执行隔离、全离线 STEP 12-E 冒烟。
# 输入：预期 SHA-256、Windows PowerShell、Node.js 22+、FFmpeg 和正式 Release。
# 输出：程序大小和哈希、原生 WebView2 验收证据及临时根清理结果。
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256
)

$ErrorActionPreference = 'Stop'
$release = Get-Item -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe')
if ($release.PSIsContainer -or ($release.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Formal Release must be a plain file.'
}
$hash = (Get-FileHash -LiteralPath $release.FullName -Algorithm SHA256).Hash
if ($hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from the expected value.' }
$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))

function Assert-SmokeRoot {
    if ([IO.Path]::GetDirectoryName($root) -ne $temp -or
        [IO.Path]::GetFileName($root) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Refusing to use a path outside the isolated smoke temporary root.'
    }
    $item = Get-Item -LiteralPath $root -Force -ErrorAction SilentlyContinue
    if ($item -and (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
        throw 'Smoke root is not a plain directory.'
    }
}

function Invoke-Isolated([string]$Program, [string[]]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($Program)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $root
    $info.EnvironmentVariables.Clear()
    # Inherit Windows primitives only, not proxy/loader/WebView/ClipEX overrides.
    foreach ($name in 'SystemRoot', 'SystemDrive', 'WINDIR', 'COMSPEC', 'PATHEXT', 'PROCESSOR_ARCHITECTURE',
        'NUMBER_OF_PROCESSORS', 'OS', 'ProgramFiles', 'ProgramFiles(x86)', 'CommonProgramFiles', 'CommonProgramFiles(x86)') {
        $value = [Environment]::GetEnvironmentVariable($name)
        if ($value) { $info.EnvironmentVariables[$name] = $value }
    }
    $info.EnvironmentVariables['Path'] = "$([IO.Path]::GetDirectoryName($node));$([IO.Path]::GetDirectoryName($ffmpeg));$PSHOME;$env:SystemRoot\System32"
    $info.EnvironmentVariables['CLIPEX_MEDIA_SMOKE_ROOT'] = $root
    $info.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $root 'local'
    $info.EnvironmentVariables['APPDATA'] = Join-Path $root 'roaming'
    # USERPROFILE must remain unset for the isolated WebView2 debugging listener.
    $info.EnvironmentVariables['HOME'] = $root
    $info.EnvironmentVariables['TEMP'] = $temp
    $info.EnvironmentVariables['TMP'] = $temp
    foreach ($argument in $Arguments) {
        if ($argument -match '["\r\n]|\\$') { throw 'Unsupported character in smoke process argument.' }
    }
    $info.Arguments = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $process = [Diagnostics.Process]::Start($info)
    try {
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw "Isolated $([IO.Path]::GetFileName($Program)) failed (exit $($process.ExitCode))." }
    } finally { $process.Dispose() }
}

Assert-SmokeRoot
if (Test-Path -LiteralPath $root) { throw 'Could not allocate a unique smoke root.' }
$null = New-Item -Path $root -ItemType Directory
try {
    $sfx = -join ([char]0x97F3, [char]0x6548)
    $music = -join ([char]0x97F3, [char]0x4E50)
    foreach ($dir in 'data', 'webview', 'PaperLib', "PaperLib/$sfx", "PaperLib/$music",
        'Downloads', 'local', 'roaming') {
        $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory
    }
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $release.FullName -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $hash) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_bytes=$($release.Length) release_sha256=$hash copy_sha256=$copyHash"
    $frequency = 440
    foreach ($name in 'first-sfx', 'repeat-sfx', 'first-music') {
        Invoke-Isolated $ffmpeg @('-nostdin', '-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i',
            "sine=frequency=${frequency}:sample_rate=44100", '-t', '1', '-map_metadata', '-1', '-c:a', 'libmp3lame', (Join-Path $root "$name.mp3"))
        $frequency += 110
    }
    Invoke-Isolated $node @((Join-Path $PSScriptRoot 'smoke-step12e.mjs'), $root, $launcher, $hash, [string]$release.Length)
    if ((Get-FileHash -LiteralPath $release.FullName -Algorithm SHA256).Hash -ne $hash) {
        throw 'The formal Release changed while testing its staged copy.'
    }
    Write-Output "release_after_sha256=$hash"
} finally {
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-SmokeRoot
        try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }
        catch {
            if ($attempt -eq 19) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
    if (Test-Path -LiteralPath $root) { throw 'Smoke temporary root remains.' }
    Write-Output 'temp_root_removed=true'
}
