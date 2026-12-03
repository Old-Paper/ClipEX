# 职责：隔离启动 Windows Release，运行 STEP 11-B 的 WebView2 冒烟并清理进程和文件。
# 输入：正式 ClipEX.exe、离线 Rust 样本测试、Node.js 22+ 与 Windows WebView2 Runtime。
# 输出：正式与临时副本的 SHA256、UI 冒烟证据、临时 Job 及目录清理结果。
[CmdletBinding()]
param([string]$ReleaseExe)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Run this smoke with Windows PowerShell or pwsh on Windows.' }
$repo = Split-Path -Parent $PSScriptRoot
if (-not $ReleaseExe) { $ReleaseExe = Join-Path $repo 'src-tauri/target/release/ClipEX.exe' }
$exe = (Resolve-Path -LiteralPath $ReleaseExe).ProviderPath
if ((Split-Path -Leaf $exe) -ine 'ClipEX.exe') { throw 'Expected the formal ClipEX.exe.' }
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
Write-Host "formal_sha256=$hash"
& node -e "if(typeof WebSocket!=='function')process.exit(1)"
if ($LASTEXITCODE -ne 0) { throw 'Node.js 22+ with native WebSocket is required.' }

if (-not ('ClipExSmokeJob' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public sealed class ClipExSmokeJob : IDisposable {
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

    public ClipExSmokeJob() {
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
        var startup = new StartupInfo { Size = (uint)Marshal.SizeOf(typeof(StartupInfo)) };
        var args = new StringBuilder("\"" + exe + "\" --isolated-media-smoke");
        ProcessInfo child;
        if (!CreateProcess(exe, args, IntPtr.Zero, IntPtr.Zero, false, 4, IntPtr.Zero, cwd, ref startup, out child))
            throw new Win32Exception(); // CREATE_SUSPENDED: no descendant can start before Job assignment.
        try {
            if (!AssignProcessToJobObject(handle, child.Process) || ResumeThread(child.Thread) == uint.MaxValue)
                throw new Win32Exception();
            return child.Pid;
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

# Isolated app mode validates this exact STEP 11-A directory prefix and WebView2 profile location.
$temp = (Resolve-Path -LiteralPath $env:TEMP).ProviderPath
$root = [IO.Path]::GetFullPath((Join-Path $temp "clipex-step11a-$([guid]::NewGuid())"))
if ([IO.Path]::GetDirectoryName($root) -ine $temp -or (Test-Path -LiteralPath $root)) {
    throw 'Refusing to use an existing or non-temporary smoke directory.'
}
$restore = @{}
$job = $null
$created = $false
try {
    New-Item -ItemType Directory -Path $root | Out-Null
    $created = $true
    $library = Join-Path $root 'library'
    New-Item -ItemType Directory -Path $library | Out-Null
    foreach ($name in 'CLIPEX_STILL_FIXTURES_DIR', 'CLIPEX_MEDIA_SMOKE_ROOT', 'WEBVIEW2_USER_DATA_FOLDER',
        'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS') {
        $restore[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
    }
    $env:CLIPEX_STILL_FIXTURES_DIR = $library
    Push-Location (Join-Path $repo 'src-tauri')
    try {
        if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
            $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
        }
        & cmd /c cargo test --offline --test stage4a_still_preview
        if ($LASTEXITCODE -ne 0) { throw "Fixture test failed: exit $LASTEXITCODE." }
    } finally { Pop-Location }
    Remove-Item Env:CLIPEX_STILL_FIXTURES_DIR

    $copy = Join-Path $root 'ClipEX.exe'
    Copy-Item -LiteralPath $exe -Destination $copy
    $copyHash = (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash
    if ($copyHash -cne $hash) { throw 'Executable copy SHA256 differs from the original.' }
    Write-Host "isolated_sha256=$copyHash"

    $probe = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $probe.Start()
    try { $port = $probe.LocalEndpoint.Port } finally { $probe.Stop() }
    $env:CLIPEX_MEDIA_SMOKE_ROOT = $root
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'webview'
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-address=127.0.0.1 --remote-debugging-port=$port"
    $job = [ClipExSmokeJob]::new()
    $appPid = $job.Launch($copy, $root)
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    $found = $false
    do {
        if (-not $job.Owns($appPid)) { throw 'The isolated ClipEX.exe exited before CDP became available.' }
        $listeners = @(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)
        foreach ($listener in $listeners) {
            if ($listener.LocalAddress -notin '127.0.0.1', '::1' -or -not $job.Owns($listener.OwningProcess)) {
                throw 'The CDP listener is not exclusively loopback and owned by this smoke Job.'
            }
            if ($listener.LocalAddress -eq '127.0.0.1') { $found = $true }
        }
        if (-not $found) { Start-Sleep -Milliseconds 150 }
    } until ($found -or [DateTime]::UtcNow -ge $deadline)
    if (-not $found) { throw 'Isolated WebView2 CDP listener did not start.' }
    Write-Host "isolated_app_pid=$appPid; cdp_port=$port"

    & node (Join-Path $PSScriptRoot 'smoke-step11b.mjs') $port $library
    if ($LASTEXITCODE -ne 0) { throw 'STEP 11-B WebView2 assertions failed.' }
} finally {
    foreach ($name in $restore.Keys) {
        [Environment]::SetEnvironmentVariable($name, $restore[$name], 'Process')
    }
    $remaining = 0
    $total = 0
    try {
        if ($job) {
            $remaining = $job.Stop()
            $total = $job.Total()
        }
    } finally {
        if ($job) { $job.Dispose() }
        if ($created) {
            for ($attempt = 0; $attempt -lt 20 -and (Test-Path -LiteralPath $root); $attempt++) {
                try { Remove-Item -LiteralPath $root -Recurse -Force }
                catch { Start-Sleep -Milliseconds 250 }
            }
        }
    }
    $rootExists = Test-Path -LiteralPath $root
    Write-Host "isolated_job_processes_total=$total; isolated_job_processes_remaining=$remaining; isolated_root_exists=$rootExists"
    if ($remaining -ne 0 -or $rootExists) { throw 'Isolation cleanup failed.' }
}
