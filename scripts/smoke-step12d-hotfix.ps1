# 职责：复制经校验的正式 Release，隔离运行素材网热修复冒烟并回收。
# 输入：预期 SHA-256、Windows PowerShell、Node.js 22+、FFmpeg 与正式 Release。
# 输出：同哈希证据、限定进程的 CDP 端口归属和临时目录清理结果。
[CmdletBinding(DefaultParameterSetName = 'Smoke')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Smoke')]
    [Parameter(Mandatory, ParameterSetName = 'Job')]
    [ValidatePattern('^[a-fA-F0-9]{64}$')]
    [string]$ExpectedSha256,
    [Parameter(ParameterSetName = 'Smoke')]
    [switch]$Visual,
    [Parameter(ParameterSetName = 'Smoke')]
    [switch]$Proxy,
    [Parameter(Mandatory, ParameterSetName = 'Job')]
    [switch]$JobChild,
    [Parameter(Mandatory, ParameterSetName = 'Owner')]
    [ValidateRange(1024, 65535)]
    [int]$ProbePort,
    [Parameter(Mandatory, ParameterSetName = 'Owner')]
    [ValidateRange(1, 2147483647)]
    [int]$AppPid
)

$ErrorActionPreference = 'Stop'

if ($PSCmdlet.ParameterSetName -eq 'Owner') {
    # Only examine listeners on this run's port and the owning PID's ancestry, never connect here.
    $listeners = @(Get-NetTCPConnection -LocalPort $ProbePort -State Listen -ErrorAction SilentlyContinue)
    if ($listeners.Count -eq 0) {
        $app = Get-Process -Id $AppPid -ErrorAction SilentlyContinue
        if ($app) {
            $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $AppPid AND Name = 'msedgewebview2.exe'")
            foreach ($child in $children) {
                $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($child.ExecutablePath).FileVersion
                $flags = @([regex]::Matches($child.CommandLine, '--remote-debugging-(?:port|address|pipe)(?:=[^\s"]+)?') | ForEach-Object { $_.Value })
                $profile = [regex]::Match($child.CommandLine, '--user-data-dir=(?:"([^"]+)"|([^\s]+))')
                $profilePath = $profile.Groups[1].Value + $profile.Groups[2].Value
                $appRoot = [IO.Path]::GetDirectoryName($app.Path) + '\'
                $isolated = $profilePath.StartsWith($appRoot, [StringComparison]::OrdinalIgnoreCase)
                Write-Output "BROWSER pid=$($child.ProcessId) runtime=$version flags=$($flags -join ',') isolated_profile=$isolated"
            }
            Write-Output "ABSENT port=$ProbePort window=$($app.MainWindowTitle) webview_children=$($children.Count)"
        } else { Write-Output "ABSENT port=$ProbePort app_exited=true" }
        exit 0
    }
    if ($listeners.Count -ne 1 -or $listeners[0].LocalAddress -ne '127.0.0.1') {
        throw 'Refusing a non-exclusive or non-loopback CDP listener.'
    }
    $owner = [int]$listeners[0].OwningProcess
    $current = $owner
    for ($depth = 0; $depth -lt 8 -and $current -gt 0; $depth++) {
        if ($current -eq $AppPid) { Write-Output "OWNED=$owner"; exit 0 }
        $process = Get-CimInstance Win32_Process -Filter "ProcessId = $current"
        if (!$process) { break }
        $current = [int]$process.ParentProcessId
    }
    throw 'Refusing a CDP listener outside this smoke process tree.'
}

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
function Assert-SmokeRoot([string]$Path) {
    if ([IO.Path]::GetDirectoryName($Path) -ne $temp -or
        [IO.Path]::GetFileName($Path) -cnotmatch '\Aclipex-step11a-[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\z') {
        throw 'Refusing to use a path outside the smoke temporary root.'
    }
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if ($item -and (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint))) {
        throw 'Smoke root is not a plain directory.'
    }
}

if ($JobChild) {
    $root = [IO.Path]::GetFullPath($env:CLIPEX_MEDIA_SMOKE_ROOT)
    Assert-SmokeRoot $root
    $exe = Join-Path $root 'ClipEX.exe'
    $file = Get-Item -LiteralPath $exe -Force
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne $ExpectedSha256) {
        throw 'Staged EXE is not a plain file with the verified Release SHA-256.'
    }
    Add-Type -Path (Join-Path $PSScriptRoot 'smoke-step12d-job.cs')
    [Step12dJob]::Run($exe, $root, (Join-Path $root 'stop-job'))
    exit 0
}

if ($Visual -and $Proxy) { throw 'Choose either -Visual or -Proxy, not both.' }

$release = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../src-tauri/target/release/ClipEX.exe')).Path
$hash = (Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash
if ($hash -ne $ExpectedSha256) { throw 'Official Release SHA-256 differs from the expected value.' }
$node = (Get-Command node -CommandType Application).Source
$ffmpeg = (Get-Command ffmpeg -CommandType Application).Source
$launcher = (Get-Process -Id $PID).Path

function Invoke-Isolated([string]$Program, [string[]]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($Program)
    $info.UseShellExecute = $false
    $info.WorkingDirectory = $root
    $info.EnvironmentVariables.Clear()
    # Keep Windows runtime primitives, never proxy credentials, loader or WebView/ClipEX overrides.
    foreach ($name in 'SystemRoot', 'SystemDrive', 'WINDIR', 'COMSPEC', 'PATHEXT', 'PROCESSOR_ARCHITECTURE',
        'NUMBER_OF_PROCESSORS', 'OS', 'ProgramFiles', 'ProgramFiles(x86)', 'CommonProgramFiles', 'CommonProgramFiles(x86)') {
        $value = [Environment]::GetEnvironmentVariable($name)
        if ($value) { $info.EnvironmentVariables[$name] = $value }
    }
    $info.EnvironmentVariables['Path'] = "$([IO.Path]::GetDirectoryName($node));$([IO.Path]::GetDirectoryName($ffmpeg));$PSHOME;$env:SystemRoot\System32"
    $info.EnvironmentVariables['CLIPEX_MEDIA_SMOKE_ROOT'] = $root
    $info.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $root 'local'
    $info.EnvironmentVariables['APPDATA'] = Join-Path $root 'roaming'
    # Leave USERPROFILE unset after Clear(): redirecting it disables the WebView2 debug listener.
    $info.EnvironmentVariables['HOME'] = $root
    # Isolated-launch validation requires TEMP to be the parent of the staged app root.
    $info.EnvironmentVariables['TEMP'] = $temp
    $info.EnvironmentVariables['TMP'] = $temp
    # The fixed values and Windows file paths cannot contain double quotes or end in a backslash.
    foreach ($argument in $Arguments) {
        if ($argument -match '["\r\n]|\\$') { throw 'Unsupported character in smoke process argument.' }
    }
    $info.Arguments = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $process = [Diagnostics.Process]::Start($info)
    try {
        $process.WaitForExit()
        return $process.ExitCode
    } finally { $process.Dispose() }
}

$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([Guid]::NewGuid().ToString())"))
Assert-SmokeRoot $root
if (Test-Path -LiteralPath $root) { throw 'Could not allocate a unique smoke root.' }
$null = New-Item -Path $root -ItemType Directory
try {
    foreach ($dir in 'data', 'webview', 'PaperLib', 'Downloads', 'local', 'roaming') {
        $null = New-Item -Path (Join-Path $root $dir) -ItemType Directory
    }
    $staged = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $release -Destination $staged
    $copyHash = (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    if ($copyHash -ne $hash) { throw 'Copied Release SHA-256 mismatch.' }
    Write-Output "release_sha256=$hash copy_sha256=$copyHash"
    $code = Invoke-Isolated $ffmpeg @('-nostdin', '-hide_banner', '-loglevel', 'error', '-f', 'lavfi', '-i',
        'sine=frequency=440:sample_rate=44100', '-t', '1', '-map_metadata', '-1', '-c:a', 'libmp3lame', (Join-Path $root 'fixture.mp3'))
    if ($code -ne 0) { throw "Local MP3 synthesis failed (exit $code)." }
    $scenario = if ($Visual) { 'visual' } elseif ($Proxy) { 'proxy' } else { 'functional' }
    $code = Invoke-Isolated $node @((Join-Path $PSScriptRoot 'smoke-step12d-hotfix.mjs'), $root, $launcher, $hash, $scenario)
    if ($code -ne 0) { throw "STEP 12-D-HOTFIX smoke assertions failed (exit $code)." }
    if ((Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash -ne $hash) {
        throw 'The formal Release changed while testing its staged copy.'
    }
} finally {
    for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
        Assert-SmokeRoot $root
        try { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction Stop }
        catch {
            if ($attempt -eq 19) { throw }
            Start-Sleep -Milliseconds 150
        }
    }
    if (Test-Path -LiteralPath $root) { throw 'Smoke temporary root remains.' }
    Write-Output 'temp_root_removed=true'
}
