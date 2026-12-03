# 职责：启动两次同 SHA 的隔离 Windows Release，验证 STEP 12A 并回收进程树。
# 输入：正式 ClipEX.exe、FFmpeg / FFprobe、Node.js 22+ 和 Windows WebView2 Runtime。
# 输出：同 SHA 凭证、合成媒体 WebView2 实测结果、Job 及临时目录清理结果。
[CmdletBinding()]
param(
    [string]$ReleaseExe,
    [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows is required.' }
$repo = Split-Path -Parent $PSScriptRoot
if (-not $ReleaseExe) { $ReleaseExe = Join-Path $repo 'src-tauri/target/release/ClipEX.exe' }
$exe = (Resolve-Path -LiteralPath $ReleaseExe).ProviderPath
if ((Split-Path -Leaf $exe) -ine 'ClipEX.exe') { throw 'Expected the formal ClipEX.exe.' }
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($ExpectedSha256 -and $hash -ine $ExpectedSha256) { throw 'Release differs from the expected SHA256.' }
Write-Host "formal_sha256=$hash"
& node -e "if(typeof WebSocket!=='function')process.exit(1)"
if ($LASTEXITCODE -ne 0) { throw 'Node.js 22+ with native WebSocket is required.' }
$ffmpeg = (Get-Command ffmpeg.exe -CommandType Application | Select-Object -First 1).Source
$null = Get-Command ffprobe.exe -CommandType Application

if (-not ('ClipEx12SmokeJob' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public sealed class ClipEx12SmokeJob : IDisposable {
    [StructLayout(LayoutKind.Sequential)]
    private struct Limits {
        public long ProcessTime, JobTime;
        public uint Flags;
        public UIntPtr MinWorkingSet, MaxWorkingSet;
        public uint ActiveProcessLimit;
        public UIntPtr Affinity;
        public uint PriorityClass, SchedulingClass;
        public ulong ReadOperations, WriteOperations, OtherOperations;
        public ulong ReadBytes, WriteBytes, OtherBytes;
        public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo {
        public uint Size;
        public IntPtr Reserved, Desktop, Title;
        public uint X, Y, Width, Height, Columns, Rows, Fill, Flags;
        public ushort ShowWindow, ReservedLength;
        public IntPtr ReservedBytes, StandardInput, StandardOutput, StandardError;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo {
        public IntPtr Process, Thread;
        public uint Pid, ThreadId;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Accounting {
        public long UserTime, KernelTime, PeriodUserTime, PeriodKernelTime;
        public uint PageFaults, Total, Active, Terminated;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr CreateJobObject(IntPtr attributes, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetInformationJobObject(IntPtr job, int kind, ref Limits limits, int size);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool QueryInformationJobObject(IntPtr job, int kind, out Accounting info, int size, IntPtr length);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool CreateProcess(string exe, StringBuilder args, IntPtr processAttrs, IntPtr threadAttrs,
        bool inheritHandles, uint flags, IntPtr environment, string cwd, ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool result);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr OpenProcess(uint access, bool inheritHandle, int pid);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr process, uint exitCode);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateJobObject(IntPtr job, uint exitCode);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr handle, out uint exitCode);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);

    private IntPtr handle;

    public ClipEx12SmokeJob() {
        handle = CreateJobObject(IntPtr.Zero, null);
        if (handle == IntPtr.Zero) throw new Win32Exception();
        var limits = new Limits { Flags = 0x2000 }; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if (!SetInformationJobObject(handle, 9, ref limits, Marshal.SizeOf(limits))) {
            var error = new Win32Exception();
            Dispose();
            throw error;
        }
    }

    public uint Launch(string exe, string cwd) {
        return Run(exe, cwd, "--isolated-media-smoke", 0);
    }

    public uint Run(string exe, string cwd, string arguments, uint timeoutMs) {
        var startup = new StartupInfo { Size = (uint)Marshal.SizeOf(typeof(StartupInfo)) };
        var args = new StringBuilder("\"" + exe + "\" " + arguments);
        const uint suspended = 4, noWindow = 0x08000000;
        ProcessInfo child;
        if (!CreateProcess(exe, args, IntPtr.Zero, IntPtr.Zero, false, suspended | noWindow,
            IntPtr.Zero, cwd, ref startup, out child)) throw new Win32Exception();
        try {
            if (!AssignProcessToJobObject(handle, child.Process) || ResumeThread(child.Thread) == uint.MaxValue)
                throw new Win32Exception();
            if (timeoutMs == 0) return child.Pid;
            var wait = WaitForSingleObject(child.Process, timeoutMs);
            if (wait == 258) throw new TimeoutException("Isolated process exceeded its deadline.");
            uint exitCode;
            if (wait != 0 || !GetExitCodeProcess(child.Process, out exitCode)) throw new Win32Exception();
            return exitCode;
        } catch {
            TerminateProcess(child.Process, 1);
            throw;
        } finally {
            CloseHandle(child.Thread);
            CloseHandle(child.Process);
        }
    }

    public bool Owns(int pid) {
        IntPtr process = OpenProcess(0x1000, false, pid); // PROCESS_QUERY_LIMITED_INFORMATION
        if (process == IntPtr.Zero) return false;
        bool result;
        try { return IsProcessInJob(process, handle, out result) && result; }
        finally { CloseHandle(process); }
    }

    private Accounting ReadAccounting() {
        Accounting accounting;
        if (!QueryInformationJobObject(handle, 1, out accounting, Marshal.SizeOf(typeof(Accounting)), IntPtr.Zero))
            throw new Win32Exception();
        return accounting;
    }

    public uint Active() { return ReadAccounting().Active; }
    public uint Total() { return ReadAccounting().Total; }

    public uint Stop() {
        if (Active() != 0 && !TerminateJobObject(handle, 1)) throw new Win32Exception();
        for (int attempt = 0; attempt < 100; attempt++) {
            if (Active() == 0) return 0;
            Thread.Sleep(100);
        }
        return Active();
    }

    public void Dispose() {
        if (handle != IntPtr.Zero) CloseHandle(handle);
        handle = IntPtr.Zero;
    }
}
'@
}

function Invoke-FixtureEncode([string[]]$Arguments) {
    # Only generated file paths and literal fixture args are allowed; none end in a backslash.
    if ($Arguments | Where-Object { $_ -match '["\r\n]|\\$' }) { throw 'Unsafe fixture argument.' }
    $quoted = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $encodeJob = [ClipEx12SmokeJob]::new()
    try {
        $exitCode = $encodeJob.Run($ffmpeg, $root, "-hide_banner -loglevel error -nostdin $quoted", 20000)
        if ($exitCode -ne 0) { throw "FFmpeg fixture encode failed: $exitCode" }
    } finally {
        try { if ($encodeJob.Stop() -ne 0) { throw 'Fixture Job failed to stop.' } }
        finally { $encodeJob.Dispose() }
    }
}

function Invoke-IsolatedPass([string]$Phase) {
    $probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $probe.Start()
    try { $port = $probe.LocalEndpoint.Port } finally { $probe.Stop() }
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-address=127.0.0.1 --remote-debugging-port=$port"
    $job = [ClipEx12SmokeJob]::new()
    try {
        $appPid = $job.Launch($copy, $root)
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        $found = $false
        do {
            if (-not $job.Owns($appPid)) { throw 'Isolated ClipEX exited before CDP became available.' }
            foreach ($listener in @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)) {
                if ($listener.LocalAddress -notin '127.0.0.1', '::1' -or -not $job.Owns($listener.OwningProcess)) {
                    throw 'CDP listener is not exclusively loopback and owned by the isolated Job.'
                }
                if ($listener.LocalAddress -eq '127.0.0.1') { $found = $true }
            }
            if (-not $found) { Start-Sleep -Milliseconds 150 }
        } until ($found -or [DateTime]::UtcNow -ge $deadline)
        if (-not $found) { throw 'Isolated WebView2 CDP listener did not start.' }
        Write-Host "phase=$Phase; isolated_app_pid=$appPid; cdp_port=$port"
        & node (Join-Path $PSScriptRoot 'smoke-step12a.mjs') $port $library $Phase
        if ($LASTEXITCODE -ne 0) { throw "STEP 12A WebView2 assertions failed ($Phase)." }
        if (-not $job.Owns($appPid)) { throw 'Isolated main process exited before orderly close.' }
        $app = [Diagnostics.Process]::GetProcessById($appPid)
        try {
            $null = $app.Handle # Keep the native process handle open to read the exit code after close.
            if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(12000) -or $app.ExitCode -ne 0) {
                throw 'Isolated main process failed orderly native close.'
            }
            Write-Host "phase=$Phase; isolated_app_orderly_exit=$($app.ExitCode)"
        } finally { $app.Dispose() }
    } finally {
        try {
            $remaining = $job.Stop()
            $total = $job.Total()
            Write-Host "phase=$Phase; isolated_job_processes_total=$total; isolated_job_processes_remaining=$remaining"
            if ($remaining -ne 0) { throw 'Isolated Job failed to stop.' }
        } finally { $job.Dispose() }
    }
}

# The existing application smoke switch rejects any other TEMP parent or naming prefix.
$temp = (Resolve-Path -LiteralPath $env:TEMP).ProviderPath
$name = "clipex-step11a-$([guid]::NewGuid())"
$root = [IO.Path]::GetFullPath((Join-Path $temp $name))
if ([IO.Path]::GetDirectoryName($root) -ine $temp -or (Test-Path -LiteralPath $root)) {
    throw 'Refusing to use an existing or non-temporary smoke directory.'
}
$restore = @{}
$created = $false
try {
    $null = New-Item -ItemType Directory -Path $root
    $created = $true
    $library = Join-Path $root 'library'
    $copy = Join-Path $root 'ClipEX.exe'
    foreach ($subdir in 'library', 'roaming', 'local') {
        $null = New-Item -ItemType Directory -Path (Join-Path $root $subdir)
    }
    foreach ($var in 'APPDATA', 'LOCALAPPDATA', 'CLIPEX_MEDIA_SMOKE_ROOT', 'WEBVIEW2_USER_DATA_FOLDER',
        'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', 'FFREPORT') {
        $restore[$var] = [Environment]::GetEnvironmentVariable($var, 'Process')
    }
    $env:FFREPORT = $null
    Invoke-FixtureEncode @('-f','lavfi','-i','aevalsrc=0.501187*sin(2*PI*1000*t)|0.501187*sin(2*PI*1000*t):s=48000:d=12',
        '-c:a','pcm_s24le',(Join-Path $library 'probe-audio.wav'))
    Invoke-FixtureEncode @('-f','lavfi','-i','testsrc2=size=640x360:rate=30000/1001:duration=12',
        '-f','lavfi','-i','aevalsrc=0.050119*sin(2*PI*1000*t)|0.050119*sin(2*PI*1000*t):s=48000:d=12',
        '-shortest','-threads','2',
        '-c:v','libx264','-pix_fmt','yuv420p','-color_primaries','bt709','-color_trc','bt709',
        '-colorspace','bt709','-c:a','aac','-ac','2','-movflags','+faststart',(Join-Path $library 'probe-video.mp4'))
    Invoke-FixtureEncode @('-f','lavfi','-i','color=c=red@0.5:size=640x360,format=rgba','-frames:v','1',
        '-threads','1','-update','1',(Join-Path $library 'probe-image.png'))
    Invoke-FixtureEncode @('-f','lavfi','-i','sine=frequency=660:sample_rate=48000:duration=8',
        '-c:a','pcm_s16le',(Join-Path $root 'wheel.wav'))
    for ($i = 0; $i -lt 16; $i++) {
        Copy-Item -LiteralPath (Join-Path $root 'wheel.wav') -Destination (Join-Path $library "wheel-$i.wav")
    }
    [IO.File]::WriteAllText((Join-Path $library 'probe-broken.wav'), 'intentionally invalid WAV')
    Copy-Item -LiteralPath $exe -Destination $copy
    $copyHash = (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash
    if ($copyHash -cne $hash) { throw 'Executable copy SHA256 differs from the original.' }
    Write-Host "isolated_sha256=$copyHash"
    $env:APPDATA = Join-Path $root 'roaming'
    $env:LOCALAPPDATA = Join-Path $root 'local'
    $env:CLIPEX_MEDIA_SMOKE_ROOT = $root
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'webview'
    Invoke-IsolatedPass 'primary'
    Invoke-IsolatedPass 'restart'
    if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -cne $hash) {
        throw 'Formal Release changed during the smoke.'
    }
} finally {
    foreach ($var in $restore.Keys) {
        [Environment]::SetEnvironmentVariable($var, $restore[$var], 'Process')
    }
    if ($created -and (Test-Path -LiteralPath $root)) {
        $info = Get-Item -LiteralPath $root -Force
        if ($info.FullName -ine $root -or $info.Parent.FullName -ine $temp -or $info.Name -ine $name -or
            ($info.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing to remove a path other than the fresh smoke directory.'
        }
        for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
            try { Remove-Item -LiteralPath $root -Recurse -Force }
            catch { Start-Sleep -Milliseconds 250 }
        }
    }
    $rootExists = Test-Path -LiteralPath $root
    Write-Host "isolated_root_exists=$rootExists"
    if ($rootExists) { throw 'Isolation cleanup failed.' }
}
