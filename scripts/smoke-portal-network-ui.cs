// 职责：在隔离桌面窗口内按 UI Automation 名称定位控件，并发送真实鼠标与键盘输入。
// 输入：本轮隔离 ClipEX PID、可见控件名称及固定测试地址；不启动应用或调试端口。
// 输出：有归属的物理命中坐标、窄窗尺寸、控件和页面的可访问性状态。
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;

public static partial class PortalNetworkUi
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Mouse { public int X, Y; public uint Data, Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Key { public ushort Vk, Scan; public uint Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)]
    private struct Payload {
        [FieldOffset(0)] public Mouse Mouse;
        [FieldOffset(0)] public Key Key;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct Input { public uint Type; public Payload Data; }

    [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr hwnd, int action);
    [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr hwnd, uint mode);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] private static extern bool BringWindowToTop(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool AttachThreadInput(uint id, uint other, bool attach);
    [DllImport("kernel32.dll")] private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr hwnd, IntPtr insertAfter, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll", SetLastError = true)] private static extern uint SendInput(uint count, Input[] input, int size);
    [DllImport("dwmapi.dll")] private static extern int DwmFlush();
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr CommandLineToArgvW(string command, out int argc);
    [DllImport("kernel32.dll")] private static extern IntPtr LocalFree(IntPtr memory);

    public static string[] ParseCommandLine(string command)
    {
        int count;
        var args = CommandLineToArgvW(command, out count);
        if (args == IntPtr.Zero) throw new Win32Exception();
        try {
            var result = new string[count];
            for (int i = 0; i < count; i++) result[i] = Marshal.PtrToStringUni(Marshal.ReadIntPtr(args, i * IntPtr.Size));
            return result;
        }
        finally { LocalFree(args); }
    }

    private static IntPtr Window(int app)
    {
        using (var p = Process.GetProcessById(app)) {
            IntPtr w = p.MainWindowHandle;
            if (w == IntPtr.Zero || Owner(w) != app || GetAncestor(w, 2) != w)
                throw new InvalidOperationException("Isolated main window unavailable");
            return w;
        }
    }

    private static uint Owner(IntPtr window)
    {
        uint pid;
        GetWindowThreadProcessId(window, out pid);
        return pid;
    }

    private static string Class(IntPtr window)
    {
        var name = new StringBuilder(128);
        GetClassName(window, name, name.Capacity);
        return name.ToString();
    }

    private static void Foreground(IntPtr window)
    {
        if (GetForegroundWindow() != window || IsIconic(window))
            throw new InvalidOperationException("Isolated target is not the unobstructed foreground window");
    }

    // Chromium content may expose the robots marker either as a static text name or via Document TextPattern.
    public static string Page(int app, string needle, string url)
    {
        var window = Window(app);
        var address = Element(window, "edit", "网址");
        object candidate;
        if (address == null || !address.TryGetCurrentPattern(ValuePattern.Pattern, out candidate) ||
            ((ValuePattern)candidate).Current.Value != url) return "";
        var root = AutomationElement.FromHandle(window);
        foreach (AutomationElement el in root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Document))) {
            if (el.Current.IsOffscreen) continue;
            object text;
            if (el.TryGetCurrentPattern(TextPattern.Pattern, out text) &&
                ((TextPattern)text).DocumentRange.GetText(16384).Contains(needle))
                return "Document TextPattern: " + needle;
            foreach (AutomationElement match in el.FindAll(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Text))) {
                if (!match.Current.IsOffscreen && (match.Current.Name ?? "").Contains(needle))
                    return "Document static text: " + needle;
            }
        }
        return "";
    }

    private static ControlType Type(string role)
    {
        switch (role) {
            case "button": return ControlType.Button;
            case "edit": return ControlType.Edit;
            case "radio": return ControlType.RadioButton;
            case "tab": return ControlType.TabItem;
            case "text": return ControlType.Text;
            default: throw new ArgumentException("Unknown automation role: " + role);
        }
    }

    private static AutomationElement Element(IntPtr window, string role, string needle)
    {
        var root = AutomationElement.FromHandle(window);
        var matches = root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, Type(role)));
        foreach (AutomationElement el in matches) {
            var info = el.Current;
            if (info.IsOffscreen || !info.IsEnabled) continue;
            string name = info.Name ?? "";
            if ((needle.StartsWith("^") && name.StartsWith(needle.Substring(1), StringComparison.Ordinal)) || name == needle)
                return el;
        }
        return null;
    }

    public static bool Visible(int app, string role, string name)
    {
        try { return Element(Window(app), role, name) != null; }
        catch (ElementNotAvailableException) { return false; }
        catch (InvalidOperationException) { return false; }
        catch (ArgumentException) { return false; }
    }

    public static string Dump(int app)
    {
        var root = AutomationElement.FromHandle(Window(app));
        var lines = new List<string>();
        foreach (AutomationElement el in root.FindAll(TreeScope.Descendants, Condition.TrueCondition)) {
            var value = el.Current;
            if (!value.IsOffscreen && !String.IsNullOrEmpty(value.Name)) {
                string text = value.Name.Replace('\n', ' ').Replace('\r', ' ');
                lines.Add(value.ControlType.ProgrammaticName + ": " + text.Substring(0, Math.Min(100, text.Length)));
                if (lines.Count == 100) break;
            }
        }
        return String.Join(" | ", lines);
    }

    public static void Activate(int app)
    {
        var w = Window(app);
        if (IsIconic(w)) ShowWindow(w, 9);
        if (GetForegroundWindow() != w) SetForegroundWindow(w);
        if (GetForegroundWindow() != w) {
            uint unused;
            uint other = GetWindowThreadProcessId(GetForegroundWindow(), out unused);
            uint current = GetCurrentThreadId();
            bool attached = other != 0 && other != current && AttachThreadInput(current, other, true);
            try {
                BringWindowToTop(w);
                SetForegroundWindow(w);
            }
            finally { if (attached) AttachThreadInput(current, other, false); }
            Thread.Sleep(160);
        }
        Foreground(w);
    }

    public static string Narrow(int app)
    {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (old == IntPtr.Zero) throw new Win32Exception();
        try {
            var w = Window(app);
            Foreground(w);
            if (IsZoomed(w)) ShowWindow(w, 9);
            double scale = GetDpiForWindow(w) / 96.0;
            if (!SetWindowPos(w, IntPtr.Zero, 12, 12, (int)Math.Ceiling(960 * scale),
                (int)Math.Ceiling(630 * scale), 0x14)) throw new Win32Exception();
            DwmFlush();
            Rect client;
            if (!GetClientRect(w, out client)) throw new Win32Exception();
            double logicalWidth = client.R / scale;
            if (logicalWidth < 900 || logicalWidth > 975) throw new InvalidOperationException("Window did not become narrow: " + logicalWidth);
            return String.Format("client={0}x{1} physical, width={2:F1} CSS px, dpi={3}", client.R, client.B, logicalWidth, GetDpiForWindow(w));
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }

    private static void Send(Input[] input)
    {
        if (SendInput((uint)input.Length, input, Marshal.SizeOf(typeof(Input))) != input.Length)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput");
    }

    private static Input Keyboard(ushort vk, ushort scan, uint flags)
    {
        return new Input { Type = 1, Data = new Payload { Key = new Key { Vk = vk, Scan = scan, Flags = flags } } };
    }

    public static void TypeIntoForeground(int app, string text, bool select, bool enter)
    {
        var foreground = GetForegroundWindow();
        if (Owner(foreground) != app) throw new InvalidOperationException("Refusing to type into non-isolated window");
        var input = new List<Input>();
        if (select) input.AddRange(new[] { Keyboard(0x11, 0, 0), Keyboard(0x41, 0, 0), Keyboard(0x41, 0, 2), Keyboard(0x11, 0, 2) });
        foreach (char c in text) input.AddRange(new[] { Keyboard(0, c, 4), Keyboard(0, c, 6) });
        if (enter) input.AddRange(new[] { Keyboard(0x0D, 0, 0), Keyboard(0x0D, 0, 2) });
        if (input.Count > 0) Send(input.ToArray());
    }

    public static void NavigateFromEdit(int app, string name, string url)
    {
        var w = Window(app);
        Foreground(w);
        var edit = Element(w, "edit", name);
        if (edit == null) throw new InvalidOperationException("Address field not visible: " + name);
        edit.SetFocus();
        for (int i = 0; i < 15 && !edit.Current.HasKeyboardFocus; i++) Thread.Sleep(30);
        if (!edit.Current.HasKeyboardFocus) throw new InvalidOperationException("Address field did not receive keyboard focus: " + name);
        TypeIntoForeground(app, url, true, true);
    }

    public static string Click(int app, string role, string name, bool hostOnly)
    {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (old == IntPtr.Zero) throw new Win32Exception();
        try {
            var w = Window(app);
            Foreground(w);
            var el = Element(w, role, name);
            if (el == null) throw new InvalidOperationException("Missing visible UI control: " + name);
            var r = el.Current.BoundingRectangle;
            var p = new Point { X = (int)(r.Left + r.Width / 2), Y = (int)(r.Top + r.Height / 2) };
            var hit = WindowFromPoint(p);
            if (hit == IntPtr.Zero || GetAncestor(hit, 2) != w) {
                object pattern;
                if (!hostOnly && role == "button" && el.TryGetCurrentPattern(InvokePattern.Pattern, out pattern)) {
                    ((InvokePattern)pattern).Invoke();
                    return name + " (UIA Invoke; physical coordinates obscured)";
                }
                throw new InvalidOperationException("Mouse destination is obscured or outside ClipEX: " + name);
            }
            bool host = false;
            for (var child = hit; child != w && child != IntPtr.Zero; child = GetAncestor(child, 1))
                if (GetAncestor(child, 1) == w && Owner(child) == app && Class(child) == "WRY_WEBVIEW") host = true;
            if (hostOnly && !host)
                throw new InvalidOperationException("Return click intercepted before input; HWND hit " + Class(hit));
            Point saved;
            if (!GetCursorPos(out saved)) throw new Win32Exception();
            try {
                if (!SetCursorPos(p.X, p.Y)) throw new Win32Exception();
                Foreground(w);
                if (WindowFromPoint(p) != hit) throw new InvalidOperationException("Mouse destination changed");
                Send(new[] { new Input { Data = new Payload { Mouse = new Mouse { Flags = 2 } } },
                    new Input { Data = new Payload { Mouse = new Mouse { Flags = 4 } } } });
                Thread.Sleep(90);
            }
            finally { SetCursorPos(saved.X, saved.Y); }
            return String.Format("{0} ({1},{2}) HWND={3}, wry-host={4}", name, p.X, p.Y, Class(hit), host);
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }
}
