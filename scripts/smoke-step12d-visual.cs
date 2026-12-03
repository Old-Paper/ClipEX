// 职责：从真实前台桌面确认窗口命中、可见像素和可信鼠标输入。
// 输入：本轮隔离 ClipEX PID、由 CSS 坐标换算的客户区物理点和有限窗口操作。
// 输出：脱敏 HWND 类、命中关联、RGB 证据与窗口客户区尺寸。
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Step12dVisual
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    private struct MouseInput
    {
        public int X, Y;
        public uint Data, Flags, Time;
        public UIntPtr ExtraInfo;
    }
    // INPUT's union is sized/aligned by MOUSEINPUT, its largest member.
    [StructLayout(LayoutKind.Sequential)]
    private struct Input { public uint Type; public MouseInput Mouse; }

    [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message,
        IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder name, int max);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool SetWindowPos(IntPtr hwnd, IntPtr after,
        int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] private static extern IntPtr ChildWindowFromPointEx(IntPtr hwnd, Point point, uint flags);
    [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll", SetLastError = true)] private static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError = true)] private static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] private static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] private static extern uint GetPixel(IntPtr dc, int x, int y);
    [DllImport("dwmapi.dll")] private static extern int DwmFlush();

    public sealed class Sample
    {
        public string Name { get; set; }
        public string Hit { get; set; }
        public string HitClass { get; set; }
        public string TopChildClass { get; set; }
        public string DirectChildClass { get; set; }
        public string DirectHit { get; set; }
        public string[] Rgb { get; set; }
    }

    public sealed class Result
    {
        public long Hwnd { get; set; }
        public int Width { get; set; }
        public int Height { get; set; }
        public uint Dpi { get; set; }
        public bool Foreground { get; set; }
        public bool Minimized { get; set; }
        public bool Responsive { get; set; }
        public Sample[] Samples { get; set; }
    }

    private static void Check(bool ok, string call)
    {
        if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error(), call);
    }

    private static uint WindowPid(IntPtr hwnd)
    {
        uint pid;
        GetWindowThreadProcessId(hwnd, out pid);
        return pid;
    }

    private static IntPtr RootWindow(int appPid, long pinned)
    {
        // Process.MainWindowHandle can select an auxiliary HWND once the actual main window is iconic.
        using (var app = Process.GetProcessById(appPid))
        {
            var hwnd = pinned == 0 ? app.MainWindowHandle : new IntPtr(pinned);
            if (hwnd == IntPtr.Zero || WindowPid(hwnd) != appPid || GetAncestor(hwnd, 2) != hwnd)
                throw new InvalidOperationException("Isolated ClipEX main HWND is unavailable.");
            return hwnd;
        }
    }

    private static string ClassName(IntPtr hwnd)
    {
        var name = new StringBuilder(256);
        return GetClassName(hwnd, name, name.Capacity) > 0 ? name.ToString() : "(none)";
    }

    private static string Classify(IntPtr root, IntPtr hit, int app, int host, int portal, out IntPtr child)
    {
        child = IntPtr.Zero;
        if (hit == IntPtr.Zero || GetAncestor(hit, 2) != root) return "outside";
        bool hostWindow = false, portalWindow = false;
        for (var current = hit; current != root && current != IntPtr.Zero; current = GetAncestor(current, 1))
        {
            child = current;
            var pid = WindowPid(current);
            var name = ClassName(current);
            hostWindow |= pid == host || (pid == app && name == "WRY_WEBVIEW");
            portalWindow |= (portal > 0 && pid == portal) || (pid == app &&
                (name == "ClipEXPortalHost" || name.StartsWith("Chrome_WidgetWin_", StringComparison.Ordinal)));
        }
        if (hostWindow) return "host";
        return portalWindow ? "portal" : "unclassified";
    }

    private static void RequireForeground(IntPtr hwnd)
    {
        if (GetForegroundWindow() != hwnd || IsIconic(hwnd))
            throw new InvalidOperationException("Isolated ClipEX is not foreground. Use an unobstructed, unlocked interactive desktop.");
    }

    private static string Pixel(IntPtr dc, int x, int y)
    {
        uint color = GetPixel(dc, x, y);
        if (color == uint.MaxValue) throw new InvalidOperationException("Desktop pixel is unavailable.");
        return String.Format("#{0:X2}{1:X2}{2:X2}", color & 255, (color >> 8) & 255, (color >> 16) & 255);
    }

    private static void MouseClick(IntPtr root, IntPtr hit, Point point)
    {
        Point previous;
        Check(GetCursorPos(out previous), "GetCursorPos");
        try
        {
            Check(SetCursorPos(point.X, point.Y), "SetCursorPos");
            RequireForeground(root);
            if (WindowFromPoint(point) != hit)
                throw new InvalidOperationException("Desktop mouse destination changed before injection.");
            var inputs = new[] { new Input { Mouse = new MouseInput { Flags = 2 } },
                new Input { Mouse = new MouseInput { Flags = 4 } } };
            int size = Marshal.SizeOf(typeof(Input));
            uint sent = SendInput(2, inputs, size);
            if (sent == 1) SendInput(1, new[] { inputs[1] }, size);
            Check(sent == 2, "SendInput(left click)");
            Thread.Sleep(80);
        }
        finally { SetCursorPos(previous.X, previous.Y); }
    }

    private static Sample Measure(IntPtr root, Point origin, Rect client, int app, int host, int portal,
        string name, int x, int y, string clickRole)
    {
        RequireForeground(root);
        if (x < 3 || y < 3 || x >= client.Right - 3 || y >= client.Bottom - 3)
            throw new ArgumentOutOfRangeException("Point is not safely within the isolated client rectangle.");
        var point = new Point { X = origin.X + x, Y = origin.Y + y };
        var hit = WindowFromPoint(point);
        IntPtr child;
        string role = Classify(root, hit, app, host, portal, out child);
        var direct = ChildWindowFromPointEx(root, new Point { X = x, Y = y }, 7);
        IntPtr directChild;
        var sample = new Sample { Name = name, Hit = role, HitClass = ClassName(hit), TopChildClass = ClassName(child),
            DirectChildClass = ClassName(direct), DirectHit = Classify(root, direct, app, host, portal, out directChild) };
        if (clickRole != null)
        {
            if (role != clickRole || sample.DirectHit != clickRole)
                throw new InvalidOperationException(String.Format("Refusing physical click at {0}: expected {1}, hits {2}/{3} ({4}/{5}).",
                    name, clickRole, role, sample.DirectHit, sample.TopChildClass, sample.DirectChildClass));
            MouseClick(root, hit, point);
        }
        // A composed desktop read, not CDP, PrintWindow, or capture of an occluded renderer.
        if (role == "outside") throw new InvalidOperationException("Probe point is obscured by another desktop window.");
        var dc = GetDC(IntPtr.Zero);
        Check(dc != IntPtr.Zero, "GetDC(desktop)");
        try
        {
            sample.Rgb = new[] { Pixel(dc, point.X, point.Y), Pixel(dc, point.X - 2, point.Y),
                Pixel(dc, point.X + 2, point.Y), Pixel(dc, point.X, point.Y - 2), Pixel(dc, point.X, point.Y + 2) };
            RequireForeground(root);
        }
        finally { ReleaseDC(IntPtr.Zero, dc); }
        return sample;
    }

    private static void SystemCommand(IntPtr hwnd, int command)
    {
        // Queue the same WM_SYSCOMMAND as the caption controls on the owning UI thread.
        Check(PostMessage(hwnd, 0x0112, new IntPtr(command), IntPtr.Zero), "PostMessage(WM_SYSCOMMAND)");
    }

    public static Result Run(int app, long pinned, int host, int portal, string action, string[] names, int[] xs, int[] ys)
    {
        var previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4)); // PER_MONITOR_AWARE_V2
        Check(previousDpi != IntPtr.Zero, "SetThreadDpiAwarenessContext(PMv2)");
        try
        {
            var hwnd = RootWindow(app, pinned);
            switch (action)
            {
                case "foreground": SetForegroundWindow(hwnd); break;
                case "resize":
                    RequireForeground(hwnd);
                    Rect bounds;
                    Check(GetWindowRect(hwnd, out bounds), "GetWindowRect");
                    Check(SetWindowPos(hwnd, IntPtr.Zero, 0, 0, (bounds.Right - bounds.Left) * 4 / 5,
                        (bounds.Bottom - bounds.Top) * 4 / 5, 0x16), "SetWindowPos(resize)"); // no move, z-order, activation
                    break;
                case "minimize": RequireForeground(hwnd); SystemCommand(hwnd, 0xF020); break; // SC_MINIMIZE
                case "restore": SystemCommand(hwnd, 0xF120); break; // SC_RESTORE
                case "state": case "sample": case "clickHost": case "clickPortal": break;
                default: throw new ArgumentException("Unknown physical probe action.");
            }
            int dwm = DwmFlush();
            if (dwm != 0) Marshal.ThrowExceptionForHR(dwm);
            Rect client;
            var origin = new Point();
            Check(GetClientRect(hwnd, out client), "GetClientRect");
            Check(ClientToScreen(hwnd, ref origin), "ClientToScreen");
            var clickRole = action == "clickHost" ? "host" : action == "clickPortal" ? "portal" : null;
            if ((clickRole != null && names.Length != 1) || names.Length != xs.Length || xs.Length != ys.Length || names.Length > 12)
                throw new ArgumentException("Invalid physical probe point count.");
            var samples = new Sample[names.Length];
            for (int i = 0; i < names.Length; ++i)
                samples[i] = Measure(hwnd, origin, client, app, host, portal, names[i], xs[i], ys[i], clickRole);
            UIntPtr messageResult;
            var responsive = SendMessageTimeout(hwnd, 0, IntPtr.Zero, IntPtr.Zero, 0x22, 350, out messageResult) != IntPtr.Zero;
            return new Result { Hwnd = hwnd.ToInt64(), Width = client.Right, Height = client.Bottom, Dpi = GetDpiForWindow(hwnd),
                Foreground = GetForegroundWindow() == hwnd, Minimized = IsIconic(hwnd), Responsive = responsive, Samples = samples };
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
