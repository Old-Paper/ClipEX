// 职责：在 Windows Job 中从挂起状态启动隔离 Release 副本，并证实子进程已回收。
// 输入：已验哈希的临时 EXE、工作目录与停止哨兵路径；继承隔离环境变量。
// 输出：APP_PID、FORCED_CLEANUP、JOB_REMAINING 证据；句柄关闭时兜底终止整个树。
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Step12dJob
{
    private const uint CreateSuspended = 0x4;
    private const uint KillOnJobClose = 0x2000;
    private const int BasicAccounting = 1;
    private const int ExtendedLimit = 9;

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo
    {
        public uint size;
        public IntPtr reserved, desktop, title;
        public uint x, y, width, height, xChars, yChars, fill, flags;
        public ushort showWindow, reservedBytes;
        public IntPtr reservedPointer, stdin, stdout, stderr;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo
    {
        public IntPtr process, thread;
        public uint pid, tid;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct BasicLimits
    {
        public long processTime, jobTime;
        public uint flags;
        public UIntPtr minWorkingSet, maxWorkingSet;
        public uint activeProcessLimit;
        public UIntPtr affinity;
        public uint priority, schedulingClass;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ExtendedLimits
    {
        public BasicLimits basic;
        public ulong readOperations, writeOperations, otherOperations;
        public ulong readBytes, writeBytes, otherBytes;
        public UIntPtr processMemory, jobMemory, peakProcessMemory, peakJobMemory;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Accounting
    {
        public long userTime, kernelTime, periodUserTime, periodKernelTime;
        public uint pageFaults, totalProcesses, activeProcesses, terminatedProcesses;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr CreateJobObject(IntPtr attributes, string name);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetInformationJobObject(IntPtr job, int infoClass, ref ExtendedLimits info, uint size);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool QueryInformationJobObject(IntPtr job, int infoClass, out Accounting info, uint size, IntPtr returnSize);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateProcess(string app, StringBuilder command, IntPtr processAttributes,
        IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment, string directory,
        ref StartupInfo startup, out ProcessInfo process);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint ResumeThread(IntPtr thread);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr process, out uint code);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr process, uint code);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateJobObject(IntPtr job, uint code);

    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    private static void Check(bool ok, string call)
    {
        if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error(), call);
    }

    private static uint Remaining(IntPtr job)
    {
        Accounting info;
        Check(QueryInformationJobObject(job, BasicAccounting, out info,
            (uint)Marshal.SizeOf(typeof(Accounting)), IntPtr.Zero), "QueryInformationJobObject");
        return info.activeProcesses;
    }

    public static void Run(string exe, string directory, string stopFile)
    {
        Run(exe, directory, stopFile, false);
    }

    public static void RunPublicWitness(string exe, string directory, string stopFile)
    {
        Run(exe, directory, stopFile, true);
    }

    private static void Run(string exe, string directory, string stopFile, bool publicWitness)
    {
        var job = CreateJobObject(IntPtr.Zero, null);
        Check(job != IntPtr.Zero, "CreateJobObject");
        ProcessInfo process = new ProcessInfo();
        bool assigned = false;
        try
        {
            var limits = new ExtendedLimits();
            limits.basic.flags = KillOnJobClose;
            Check(SetInformationJobObject(job, ExtendedLimit, ref limits,
                (uint)Marshal.SizeOf(typeof(ExtendedLimits))), "SetInformationJobObject");
            var startup = new StartupInfo();
            startup.size = (uint)Marshal.SizeOf(typeof(StartupInfo));
            var command = new StringBuilder("\"" + exe + "\" --isolated-media-smoke" +
                (publicWitness ? " --public-portal-witness" : ""));
            Check(CreateProcess(exe, command, IntPtr.Zero, IntPtr.Zero, false, CreateSuspended,
                IntPtr.Zero, directory, ref startup, out process), "CreateProcess");
            assigned = AssignProcessToJobObject(job, process.process);
            Check(assigned, "AssignProcessToJobObject");
            using (var app = Process.GetProcessById((int)process.pid))
            {
                Check(ResumeThread(process.thread) != uint.MaxValue, "ResumeThread");
                Console.WriteLine("APP_PID=" + process.pid);
                var deadline = Stopwatch.StartNew();
                int deadlineSeconds = Environment.GetEnvironmentVariable("CLIPEX_PORTAL_PHASE4") == "1" ? 1200 : 180;
                while (!System.IO.File.Exists(stopFile) && WaitForSingleObject(process.process, 100) == 258 &&
                    deadline.Elapsed.TotalSeconds < deadlineSeconds) { }

                if (WaitForSingleObject(process.process, 0) == 258 && app.CloseMainWindow())
                    WaitForSingleObject(process.process, 6000);
                uint rawExitCode;
                Check(GetExitCodeProcess(process.process, out rawExitCode), "GetExitCodeProcess");
                var exitCode = WaitForSingleObject(process.process, 0) == 0 ? rawExitCode.ToString() : "forced";
                var wait = Stopwatch.StartNew();
                // WebView2 exits its browser descendants asynchronously even after a clean app exit.
                while (Remaining(job) != 0 && wait.Elapsed.TotalSeconds < 12) Thread.Sleep(100);
                var forced = Remaining(job) != 0;
                var drainMilliseconds = wait.ElapsedMilliseconds;
                if (forced) Check(TerminateJobObject(job, 1), "TerminateJobObject");
                wait.Restart();
                while (Remaining(job) != 0 && wait.Elapsed.TotalSeconds < 5) Thread.Sleep(100);
                var remaining = Remaining(job);
                Console.WriteLine("APP_EXIT=" + exitCode);
                Console.WriteLine("JOB_DRAIN_MS=" + drainMilliseconds);
                Console.WriteLine("FORCED_CLEANUP=" + (forced ? 1 : 0));
                Console.WriteLine("JOB_REMAINING=" + remaining);
                if (remaining != 0) throw new InvalidOperationException("Isolation Job did not empty.");
            }
        }
        finally
        {
            if (!assigned && process.process != IntPtr.Zero) TerminateProcess(process.process, 1);
            if (process.thread != IntPtr.Zero) CloseHandle(process.thread);
            if (process.process != IntPtr.Zero) CloseHandle(process.process);
            CloseHandle(job);
        }
    }
}
