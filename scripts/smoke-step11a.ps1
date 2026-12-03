# 职责：生成合成媒体，隔离运行指定的 STEP 11-A Windows Release 并验证进程回收。
# 输入：新构建的 Release SHA-256，或仅生成和探测夹具的 -FixturesOnly；PATH 上的 Node、FFmpeg、FFprobe。
# 输出：夹具编码、CDP 交互和本次应用进程树的验证结果；不改写用户配置和素材。
[CmdletBinding(DefaultParameterSetName='Release')]
param(
    [Parameter(Mandatory, ParameterSetName='Release')]
    [ValidatePattern('^[0-9A-Fa-f]{64}$')]
    [string]$ReleaseSha256,
    [Parameter(Mandatory, ParameterSetName='Fixtures')]
    [switch]$FixturesOnly
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$release = Join-Path $repo 'src-tauri\target\release\ClipEX.exe'
$ffmpeg = (Get-Command ffmpeg.exe -CommandType Application).Source
$ffprobe = (Get-Command ffprobe.exe -CommandType Application).Source
$temporary = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$name = 'clipex-step11a-' + [guid]::NewGuid().ToString('N')
$root = Join-Path $temporary $name
$library = Join-Path $root 'library'
$names = @('step11a-prores.mov', 'step11a-h264-pcm.mkv', 'step11a-hevc422.mp4')
$app = $null
$createdRoot = $false
$known = @{}
$previousFfReport = $env:FFREPORT

function New-Fixture([string]$filename, [string[]]$encoding, [switch]$Audio) {
    $inputArgs = @('-f', 'lavfi', '-i', 'testsrc2=size=480x270:rate=24')
    if ($Audio) { $inputArgs += @('-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000') }
    & $ffmpeg -nostdin -hide_banner -loglevel error @inputArgs -t 10 -threads 2 @encoding (Join-Path $library $filename)
    if ($LASTEXITCODE -ne 0) { throw "FFmpeg failed creating $filename (exit $LASTEXITCODE)" }
}

function Assert-Fixture([int]$index, [string]$videoCodec, [string]$pixelFormat, [string]$audioCodec) {
    $filename = $names[$index]
    $probe = & $ffprobe -v error -show_entries 'stream=codec_type,codec_name,pix_fmt,width,height:format=format_name,duration' `
        -of json (Join-Path $library $filename)
    if ($LASTEXITCODE -ne 0) { throw "FFprobe failed on $filename (exit $LASTEXITCODE)" }
    $probe = ($probe -join "`n") | ConvertFrom-Json
    $video = @($probe.streams | Where-Object { $_.codec_type -eq 'video' })
    $audio = @($probe.streams | Where-Object { $_.codec_type -eq 'audio' })
    $extension = [IO.Path]::GetExtension($filename).TrimStart('.')
    if ($extension -eq 'mkv') { $extension = 'matroska' }
    if ($extension -notin $probe.format.format_name.Split(',')) { throw "Unexpected container: $filename" }
    if ($video.Count -ne 1 -or $video[0].codec_name -ne $videoCodec -or $video[0].pix_fmt -ne $pixelFormat -or
        $video[0].width -ne 480 -or $video[0].height -ne 270 -or [double]$probe.format.duration -lt 9.9) {
        throw "Unexpected video fixture properties: $filename"
    }
    if (($audioCodec -and ($audio.Count -ne 1 -or $audio[0].codec_name -ne $audioCodec)) -or
        (!$audioCodec -and $audio.Count -ne 0)) { throw "Unexpected audio fixture properties: $filename" }
    Write-Host ("fixture {0}: {1} {2} 480x270 {3}s; audio={4}" -f `
        $filename, $videoCodec, $pixelFormat, $probe.format.duration, ($audio.codec_name -join ','))
}

function Get-ProcessTree {
    # Only read process identities/parent links; do not inspect command lines or user data.
    $all = @(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,CreationDate,Name)
    do {
        $before = $known.Count
        foreach ($proc in $all) {
            if ($known.ContainsKey([int]$proc.ParentProcessId) -and !$known.ContainsKey([int]$proc.ProcessId)) {
                $known[[int]$proc.ProcessId] = $proc.CreationDate
            }
        }
    } while ($known.Count -ne $before)
    $all | Where-Object {
        $known.ContainsKey([int]$_.ProcessId) -and (($null -eq $known[[int]$_.ProcessId]) -or
            $known[[int]$_.ProcessId] -eq $_.CreationDate)
    }
}

function Stop-IsolatedRun {
    $app.Refresh()
    $active = @()
    $forced = $false
    $mediaWorkers = @()
    if (!$app.HasExited) {
        try {
            $hostProc = Get-CimInstance Win32_Process -Filter "ProcessId = $($app.Id)" -Property ProcessId,CreationDate
            if ($hostProc) { $known[$app.Id] = $hostProc.CreationDate }
            Start-Sleep -Milliseconds 600
            $active = @(Get-ProcessTree)
            $mediaWorkers = @($active | Where-Object { $_.Name -match '^ff(?:mpeg|probe)(?:[-.].*)?$' })
            $namesAtClose = ($active | Group-Object Name | ForEach-Object { "$($_.Name):$($_.Count)" }) -join ','
            Write-Host "owned processes before close (after 600ms idle): $namesAtClose; FFmpeg/FFprobe: $($mediaWorkers.Count)"
        } finally {
            $null = $app.CloseMainWindow()
            if (!$app.WaitForExit(5000)) {
                $forced = $true
                & taskkill.exe /PID $app.Id /T /F | Out-Host
                $null = $app.WaitForExit(5000)
            }
        }
    }
    $deadline = (Get-Date).AddSeconds(5)
    do {
        $active = @(Get-ProcessTree)
        if ($active.Count -eq 0) { break }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $deadline)
    if ($active.Count -ne 0) {
        foreach ($proc in $active) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
        throw "The isolated process tree did not exit normally: $($active.Count) residual process(es)"
    }
    if ($forced -or !$app.HasExited -or $app.ExitCode -ne 0) { throw 'Isolated app did not exit cleanly' }
    Write-Host 'isolated process tree: 0 remaining'
    if ($mediaWorkers.Count -ne 0) { throw 'FFmpeg or FFprobe still running before app close' }
}

try {
    if (Test-Path -LiteralPath $root) { throw 'Fresh smoke directory already exists' }
    $null = New-Item -ItemType Directory -Path $root
    $createdRoot = $true
    $null = New-Item -ItemType Directory -Path $library
    Remove-Item Env:FFREPORT -ErrorAction SilentlyContinue
    & $ffmpeg -version | Select-Object -First 1 | Out-Host
    New-Fixture $names[0] @('-c:v', 'prores_ks', '-profile:v', '2', '-pix_fmt', 'yuv422p10le')
    New-Fixture $names[1] @('-c:v', 'libx264', '-preset', 'ultrafast', '-g', '24', '-pix_fmt', 'yuv420p', '-c:a', 'pcm_s16le') -Audio
    New-Fixture $names[2] @('-c:v', 'libx265', '-preset', 'ultrafast', '-g', '24', '-pix_fmt', 'yuv422p10le',
        '-profile:v', 'main422-10', '-tag:v', 'hvc1', '-x265-params', 'pools=none:frame-threads=1:log-level=error')
    Assert-Fixture 0 'prores' 'yuv422p10le' ''
    Assert-Fixture 1 'h264' 'yuv420p' 'pcm_s16le'
    Assert-Fixture 2 'hevc' 'yuv422p10le' ''
    if ($FixturesOnly) { return }

    if ((Get-FileHash -LiteralPath $release -Algorithm SHA256).Hash -ne $ReleaseSha256) {
        throw 'Refusing to launch: SHA-256 does not match the freshly built isolated-capable Release'
    }
    if (Get-Process -Name ClipEX -ErrorAction SilentlyContinue) {
        throw 'Refusing to launch while another ClipEX instance is present; did not touch it'
    }
    $node = (Get-Command node.exe -CommandType Application).Source
    & $node -e "if (typeof WebSocket !== 'function') process.exit(1)"
    if ($LASTEXITCODE -ne 0) { throw 'Node must provide the built-in WebSocket API (Node 22+)' }

    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try { $port = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
    $profile = Join-Path $root 'webview'
    $start = [Diagnostics.ProcessStartInfo]::new($release, '--isolated-media-smoke')
    $start.WorkingDirectory = $root
    $start.UseShellExecute = $false
    $start.EnvironmentVariables['CLIPEX_MEDIA_SMOKE_ROOT'] = $root
    $start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = $profile
    $start.EnvironmentVariables['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = "--remote-debugging-port=$port --remote-debugging-address=127.0.0.1"
    $app = [Diagnostics.Process]::Start($start)
    $known[$app.Id] = $null
    Write-Host "isolated Release SHA-256: $ReleaseSha256"
    & $node (Join-Path $PSScriptRoot 'smoke-step11a-cdp.mjs') $port $root
    if ($LASTEXITCODE -ne 0) { throw "STEP 11-A CDP smoke failed (exit $LASTEXITCODE)" }
} finally {
    if ($null -ne $previousFfReport) { $env:FFREPORT = $previousFfReport }
    try {
        if ($app) { Stop-IsolatedRun }
    } finally {
        if ($createdRoot -and (Test-Path -LiteralPath $root)) {
            $info = Get-Item -LiteralPath $root -Force
            if ($info.FullName -ne $root -or $info.Parent.FullName -ne $temporary -or
                $info.Name -ne $name -or ($info.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Refusing to remove a path other than the fresh smoke directory'
            }
            Remove-Item -LiteralPath $root -Recurse -Force
        }
    }
}
