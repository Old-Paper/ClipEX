// 职责：仅在已验证的夹具 PID 上定位托盘上下文菜单并选择“完全退出”。
// 输入：Job 宿主 PID，已销毁的主窗口及已验证的专属浏览器进程。
// 输出：通过 tray-icon 的实际菜单命令退出，不全局移动鼠标、不终止进程。
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Phase4Tray {
    private delegate bool EnumWindowsProc(IntPtr window, IntPtr arg);
    [DllImport("user32")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32")] private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr arg);
    [DllImport("user32")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr window, StringBuilder name, int cap);
    [DllImport("user32")] private static extern bool PostMessage(IntPtr window, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32")] private static extern IntPtr SendMessageTimeout(IntPtr window, uint msg, IntPtr w,
        IntPtr l, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32")] private static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32")] private static extern uint GetMenuItemID(IntPtr menu, int pos);
    [DllImport("user32", CharSet = CharSet.Unicode)]
    private static extern int GetMenuString(IntPtr menu, uint pos, StringBuilder text, int cap, uint flags);

    private static IntPtr Find(uint pid, string cls) {
        var found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr window, IntPtr arg) {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            var name = new StringBuilder(96);
            if (owner == pid && GetClassName(window, name, 96) > 0 && name.ToString() == cls) {
                if (found != IntPtr.Zero) { found = new IntPtr(-1); return false; }
                found = window;
            }
            return true;
        }, IntPtr.Zero);
        return found == new IntPtr(-1) ? IntPtr.Zero : found;
    }

    public static void Quit(uint pid) {
        var zero = IntPtr.Zero;
        var tray = Find(pid, "tray_icon_app");
        // tray-icon 0.25: the taskbar reports WM_RBUTTONUP through registered callback 6002.
        if (tray == zero || !PostMessage(tray, 6002, zero, new IntPtr(0x205)))
            throw new InvalidOperationException("Isolated tray owner not found");
        var clock = Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < 4500) {
            var popup = Find(pid, "#32768");
            IntPtr menu;
            // MN_GETHMENU: read actual menu, do not guess dynamic command identifiers.
            if (popup != zero && SendMessageTimeout(popup, 0x1e1, zero, zero, 2, 300, out menu) != zero) {
                for (int i = 0; i < GetMenuItemCount(menu); i++) {
                    var name = new StringBuilder(80);
                    GetMenuString(menu, (uint)i, name, 80, 0x400);
                    if (name.ToString() != "\u5b8c\u5168\u9000\u51fa") continue;
                    var command = GetMenuItemID(menu, i);
                    if (command == 0xffffffff || command == 0 || Find(pid, "tray_icon_app") != tray) break;
                    if (!PostMessage(tray, 0x1f, zero, zero) || !PostMessage(tray, 0x111, new IntPtr(command), zero))
                        throw new InvalidOperationException("Fixture tray menu dispatch failed");
                    return;
                }
            }
            Thread.Sleep(70);
        }
        throw new InvalidOperationException("Could not verify isolated tray quit menu");
    }
}
