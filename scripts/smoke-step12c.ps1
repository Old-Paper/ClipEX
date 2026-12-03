# 职责：用原位 Release 的同 SHA 临时副本验收 STEP 12-C 工作区并回收隔离进程。
# 输入：必填的原位 Release SHA-256、FFmpeg / FFprobe、Node.js 22+ 与 Windows WebView2。
# 输出：哈希、工作区交互及重启证据，以及各轮进程 Job 与临时目录的清理状态。
[CmdletBinding()]
param([Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows is required.' }
$repo = Split-Path -Parent $PSScriptRoot
$exe = (Resolve-Path -LiteralPath (Join-Path $repo 'src-tauri/target/release/ClipEX.exe')).ProviderPath
if ((Get-Item -LiteralPath $exe).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Expected a regular formal ClipEX.exe, not a reparse point.'
}
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
if ($hash -ine $ExpectedSha256) { throw 'Release differs from the expected SHA256.' }
Write-Host "formal_sha256=$hash; formal_bytes=$((Get-Item -LiteralPath $exe).Length)"
$node = (Get-Command node.exe -CommandType Application | Select-Object -First 1).Source
& $node -e "if(typeof WebSocket!=='function')process.exit(1)"
if ($LASTEXITCODE -ne 0) { throw 'Node.js 22+ with native WebSocket is required.' }
$null = Get-Command ffmpeg.exe -CommandType Application
$null = Get-Command ffprobe.exe -CommandType Application

if (-not ('ClipEx12CJob' -as [type])) {
    # Same suspended-before-assignment and accounting protocol as the STEP 12-B harness.
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public sealed class ClipEx12CJob : IDisposable {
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
    private static extern bool CloseHandle(IntPtr handle);

    private IntPtr handle;

    public ClipEx12CJob() {
        handle = CreateJobObject(IntPtr.Zero, null);
        if (handle == IntPtr.Zero) throw new Win32Exception();
        var limits = new Limits { Flags = 0x2000 }; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if (!SetInformationJobObject(handle, 9, ref limits, Marshal.SizeOf(limits))) {
            var error = new Win32Exception();
            Dispose();
            throw error;
        }
    }

    public int Launch(string exe, string cwd) {
        var startup = new StartupInfo { Size = (uint)Marshal.SizeOf(typeof(StartupInfo)) };
        var args = new StringBuilder("\"" + exe + "\" --isolated-media-smoke");
        const uint suspended = 4, noWindow = 0x08000000;
        ProcessInfo child;
        if (!CreateProcess(exe, args, IntPtr.Zero, IntPtr.Zero, false, suspended | noWindow,
            IntPtr.Zero, cwd, ref startup, out child)) throw new Win32Exception();
        try {
            if (!AssignProcessToJobObject(handle, child.Process) || ResumeThread(child.Thread) == uint.MaxValue)
                throw new Win32Exception();
            return (int)child.Pid;
        } catch {
            TerminateProcess(child.Process, 1);
            throw;
        } finally {
            CloseHandle(child.Thread);
            CloseHandle(child.Process);
        }
    }

    public bool Owns(int pid) {
        var process = OpenProcess(0x1000, false, pid); // PROCESS_QUERY_LIMITED_INFORMATION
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
    public void Terminate() {
        if (Active() != 0 && !TerminateJobObject(handle, 1) && Active() != 0) throw new Win32Exception();
    }
    public void Dispose() {
        if (handle != IntPtr.Zero) CloseHandle(handle);
        handle = IntPtr.Zero;
    }
}
'@
}

function Wait-EmptyJob([ClipEx12CJob]$Job) {
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    do {
        $remaining = $Job.Active()
        if ($remaining -eq 0) { return 0 }
        Start-Sleep -Milliseconds 100
    } until ([DateTime]::UtcNow -ge $deadline)
    return $Job.Active()
}

function Invoke-IsolatedPass([string]$Phase) {
    $probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $probe.Start()
    try { $port = $probe.LocalEndpoint.Port } finally { $probe.Stop() }
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-address=127.0.0.1 --remote-debugging-port=$port"
    if ((Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash -cne $hash) {
        throw 'Temporary executable SHA256 changed before launch.'
    }
    $job = [ClipEx12CJob]::new()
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
        & $node (Join-Path $PSScriptRoot 'smoke-step12c.mjs') $port $Phase
        if ($LASTEXITCODE -ne 0) { throw "STEP 12-C WebView2 assertions failed ($Phase)." }
        if (-not $job.Owns($appPid)) { throw 'Isolated main process exited before orderly close.' }
        $app = [Diagnostics.Process]::GetProcessById($appPid)
        try {
            $null = $app.Handle # Keep the native handle open to read the exit code after close.
            if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(12000) -or $app.ExitCode -ne 0) {
                throw 'Isolated main process failed orderly native close.'
            }
            Write-Host "phase=$Phase; isolated_app_orderly_exit=$($app.ExitCode)"
        } finally { $app.Dispose() }
        if ((Wait-EmptyJob $job) -ne 0) { throw 'Isolated Job did not drain after normal exit.' }
    } finally {
        try {
            $forced = $job.Active() -ne 0
            if ($forced) { $job.Terminate() }
            $remaining = Wait-EmptyJob $job
            Write-Host "phase=$Phase; isolated_job_processes_total=$($job.Total()); isolated_job_processes_remaining=$remaining; forced_cleanup=$forced"
            if ($remaining -ne 0) { throw 'Isolated Job failed to stop.' }
        } finally { $job.Dispose() }
    }
}

# The existing isolated app entry point validates this specific UUID namespace.
$temp = (Resolve-Path -LiteralPath $env:TEMP).ProviderPath
if ((Get-Item -LiteralPath $temp -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Refusing to use a reparse point as the temporary parent.'
}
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
    $copy = Join-Path $root 'ClipEX.exe'
    foreach ($subdir in 'PaperLib', 'SfxLib', 'roaming', 'local') {
        $null = New-Item -ItemType Directory -Path (Join-Path $root $subdir)
    }
    foreach ($var in 'APPDATA', 'LOCALAPPDATA', 'CLIPEX_MEDIA_SMOKE_ROOT', 'WEBVIEW2_USER_DATA_FOLDER',
        'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', 'FFREPORT', 'TMP') {
        $restore[$var] = [Environment]::GetEnvironmentVariable($var, 'Process')
    }
    $env:APPDATA = Join-Path $root 'roaming'
    $env:LOCALAPPDATA = Join-Path $root 'local'
    $env:CLIPEX_MEDIA_SMOKE_ROOT = $root
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'webview'
    $env:FFREPORT = $null
    $env:TMP = $temp # Win32 and Rust must resolve the same system TEMP parent.
    Copy-Item -LiteralPath $exe -Destination $copy
    $copyHash = (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash
    if ($copyHash -cne $hash) { throw 'Executable copy SHA256 differs from the original.' }
    Write-Host "isolated_sha256=$copyHash"
    Invoke-IsolatedPass 'primary'
    Invoke-IsolatedPass 'restart'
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
    $finalHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    Write-Host "formal_sha256_after=$finalHash"
    if ($finalHash -cne $hash) { throw 'Formal Release changed during the smoke.' }
}
