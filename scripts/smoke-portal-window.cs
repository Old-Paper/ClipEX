// 职责：在已验证且前台的测试 HWND 上验收最大化/还原与真实系统拖边。
// 输入：隔离应用 PID；该窗口可见、有可抓取的标准水平尺寸边框。
// 输出：物理客户区宽高、缩放状态、WM_NCHITTEST 结果及拖动前后宽差。
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Threading;

public static partial class PortalNetworkUi
{
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr w, out Rect bounds);
    [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SendMessageTimeout(
        IntPtr w, uint msg, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] private static extern short GetAsyncKeyState(int key);

    // Win32 cascades new windows when a normal ClipEX is already open; keep the test client above the taskbar.
    public static void PlaceWindow(int app)
    {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (old == IntPtr.Zero) throw new Win32Exception();
        try {
            var w = Window(app);
            Foreground(w);
            if (IsZoomed(w)) ShowWindow(w, 9);
            if (!SetWindowPos(w, IntPtr.Zero, 40, 40, 0, 0, 0x15)) throw new Win32Exception();
            DwmFlush();
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }

    public static string Zoom(int app, bool maximize)
    {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (old == IntPtr.Zero) throw new Win32Exception();
        try {
            var w = Window(app);
            Foreground(w);
            ShowWindow(w, maximize ? 3 : 9);
            for (int i = 0; i < 25 && IsZoomed(w) != maximize; i++) Thread.Sleep(30);
            DwmFlush();
            Rect client;
            Foreground(w);
            if (IsZoomed(w) != maximize || !GetClientRect(w, out client))
                throw new InvalidOperationException("Window zoom state did not settle");
            return String.Format("maximized={0}, client={1}x{2} physical", maximize, client.R, client.B);
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }

    private static Input MouseFlag(uint flag)
    {
        return new Input { Data = new Payload { Mouse = new Mouse { Flags = flag } } };
    }

    private static bool LocateEdge(IntPtr w, Rect frame, out Point start, out int hitCode)
    {
        int mid = (frame.T + frame.B) / 2;
        for (int margin = 1; margin <= 18; margin++) {
            foreach (int side in new[] { 11, 10 }) { // HTRIGHT, HTLEFT
                start = new Point { X = side == 11 ? frame.R - margin : frame.L + margin, Y = mid };
                if (WindowFromPoint(start) != w) continue;
                IntPtr hit;
                var packed = new IntPtr((start.X & 0xffff) | ((start.Y & 0xffff) << 16));
                if (SendMessageTimeout(w, 0x84, IntPtr.Zero, packed, 2, 250, out hit) != IntPtr.Zero && hit.ToInt64() == side) {
                    hitCode = side;
                    return true;
                }
            }
        }
        hitCode = 0;
        start = new Point();
        return false;
    }

    public static string DragEdge(int app)
    {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (old == IntPtr.Zero) throw new Win32Exception();
        try {
            var w = Window(app);
            Foreground(w);
            if (IsZoomed(w)) throw new InvalidOperationException("Restore the test window before dragging");
            Rect frame, before, after;
            Point saved, start;
            int side;
            if (!GetWindowRect(w, out frame) || !GetClientRect(w, out before) || !GetCursorPos(out saved)) throw new Win32Exception();
            if (!LocateEdge(w, frame, out start, out side)) throw new InvalidOperationException("No exposed HTLEFT/HTRIGHT on the isolated frame");
            if (GetAsyncKeyState(1) < 0 || GetAsyncKeyState(2) < 0) throw new InvalidOperationException("Mouse buttons already down");
            int delta = (int)Math.Ceiling(100 * GetDpiForWindow(w) / 96.0) * (side == 11 ? -1 : 1);
            bool pressed = false;
            try {
                if (!SetCursorPos(start.X, start.Y)) throw new Win32Exception();
                Foreground(w);
                if (WindowFromPoint(start) != w) throw new InvalidOperationException("Test resizing edge obscured");
                Send(new[] { MouseFlag(2) });
                pressed = true;
                Thread.Sleep(80);
                for (int i = 1; i <= 10; i++) {
                    Foreground(w);
                    if (!SetCursorPos(start.X + i * delta / 10, start.Y)) throw new Win32Exception();
                    Thread.Sleep(32);
                }
            }
            finally {
                if (pressed) Send(new[] { MouseFlag(4) });
                SetCursorPos(saved.X, saved.Y);
            }
            Thread.Sleep(125);
            DwmFlush();
            Foreground(w);
            if (!GetClientRect(w, out after)) throw new Win32Exception();
            if (before.R - after.R < Math.Abs(delta) / 2 || Math.Abs(before.B - after.B) > 2)
                throw new InvalidOperationException(String.Format("Physical edge drag did not shrink width: {0} -> {1}", before.R, after.R));
            return String.Format("physical mouse drag HT={0} start=({1},{2}) delta={3}, client={4}x{5} -> {6}x{7}",
                side, start.X, start.Y, delta, before.R, before.B, after.R, after.B);
        }
        finally { SetThreadDpiAwarenessContext(old); }
    }
}
