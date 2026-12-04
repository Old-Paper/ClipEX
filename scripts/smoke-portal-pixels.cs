// 职责：对隔离素材网窗口采集 DPI 感知的桌面像素、原生层级及工具栏命中证据。
// 输入：隔离应用与 Portal 浏览器 PID、预期模式、页面见证文字和六位 RGB。
// 输出：逐区实际像素比例、HWND 几何及角色与可诊断的通过条件；不发送输入。
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Automation;

public static class PortalPixels
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Box
    {
        public int L, T, R, B;
        public int Width { get { return R - L; } }
        public int Height { get { return B - T; } }
    }
    public sealed class Native
    {
        public long Hwnd { get; set; }
        public string Class { get; set; }
        public bool Visible { get; set; }
        public Box Bounds { get; set; }
    }
    public sealed class Region
    {
        public string Name { get; set; }
        public Box Bounds { get; set; }
        public double Feature { get; set; }
        public double Ink { get; set; }
        public string Hits { get; set; }
        public string CenterRgb { get; set; }
    }
    public sealed class Result
    {
        public bool Pass { get { return Failures.Count == 0; } }
        public List<string> Failures { get; private set; }
        public List<Region> Regions { get; private set; }
        public Result() { Failures = new List<string>(); Regions = new List<Region>(); }
        public Native[] PortalWindows { get; set; }
        public long Hwnd { get; set; }
        public uint Dpi { get; set; }
        public Box Client { get; set; }
        public Box ExpectedViewport { get; set; }
        public string FeatureRgb { get; set; }
    }
    [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(IntPtr w);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr w);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr w, uint flag);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr w, StringBuilder value, int len);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr w, out Box rect);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr w, out Box rect);
    [DllImport("user32.dll")] private static extern bool ClientToScreen(IntPtr w, ref Point point);
    [DllImport("user32.dll")] private static extern IntPtr MonitorFromRect(ref Box rect, uint flags);
    [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] private static extern IntPtr GetDC(IntPtr w);
    [DllImport("user32.dll")] private static extern int ReleaseDC(IntPtr w, IntPtr dc);
    [DllImport("gdi32.dll")] private static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] private static extern IntPtr CreateDIBSection(IntPtr dc, [In] int[] info, uint usage, out IntPtr bits, IntPtr section, uint offset);
    [DllImport("gdi32.dll")] private static extern IntPtr SelectObject(IntPtr dc, IntPtr obj);
    [DllImport("gdi32.dll")] private static extern bool DeleteObject(IntPtr obj);
    [DllImport("gdi32.dll")] private static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] private static extern bool GdiFlush();
    [DllImport("gdi32.dll")] private static extern bool BitBlt(IntPtr dest, int x, int y, int w, int h, IntPtr src, int sx, int sy, uint rop);
    [DllImport("dwmapi.dll")] private static extern int DwmFlush();
    [DllImport("user32.dll", EntryPoint = "GetMonitorInfoW")] private static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
    [StructLayout(LayoutKind.Sequential)] private struct MonitorInfo { public int Size; public Box Monitor, Work; public uint Flags; }
    private delegate bool Enumerate(IntPtr w, IntPtr unused);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr w, Enumerate callback, IntPtr unused);

    private static uint Owner(IntPtr w) { uint pid; GetWindowThreadProcessId(w, out pid); return pid; }
    private static string ClassName(IntPtr w)
    {
        var name = new StringBuilder(128);
        return GetClassName(w, name, name.Capacity) == 0 ? "(none)" : name.ToString();
    }
    private static Box Make(int l, int t, int r, int b) { return new Box { L = l, T = t, R = r, B = b }; }
    private static Box FromUia(System.Windows.Rect r)
    {
        return r.IsEmpty ? default(Box) : Make((int)Math.Floor(r.Left), (int)Math.Floor(r.Top),
            (int)Math.Ceiling(r.Right), (int)Math.Ceiling(r.Bottom));
    }
    private static bool Contains(Box a, Box b)
    {
        return b.Width > 0 && b.Height > 0 && b.L >= a.L && b.T >= a.T && b.R <= a.R && b.B <= a.B;
    }
    private static bool Near(Box a, Box b, int n)
    {
        return Math.Abs(a.L - b.L) <= n && Math.Abs(a.T - b.T) <= n && Math.Abs(a.R - b.R) <= n && Math.Abs(a.B - b.B) <= n;
    }
    private static IntPtr Branch(IntPtr w, IntPtr root)
    {
        if (w == IntPtr.Zero || GetAncestor(w, 2) != root) return IntPtr.Zero;
        while (w != root) {
            var parent = GetAncestor(w, 1);
            if (parent == root || parent == IntPtr.Zero) return w;
            w = parent;
        }
        return root;
    }
    private static string Hit(IntPtr root, HashSet<IntPtr> portal, Point p)
    {
        var w = WindowFromPoint(p);
        var b = Branch(w, root);
        string role = b == IntPtr.Zero ? "outside" : portal.Contains(b) ? "portal" : ClassName(b) == "WRY_WEBVIEW" ? "host" : "other";
        return String.Format("{0}/{1}:{2}/{3}", role, Owner(w), ClassName(w), ClassName(b));
    }
    private static Box Find(AutomationElement root, ControlType type, string name)
    {
        foreach (AutomationElement e in root.FindAll(TreeScope.Descendants, new AndCondition(
            new PropertyCondition(AutomationElement.ControlTypeProperty, type), new PropertyCondition(AutomationElement.NameProperty, name))))
            if (!e.Current.IsOffscreen) return FromUia(e.Current.BoundingRectangle);
        return default(Box);
    }
    private static Box Marker(AutomationElement root, string marker, Box viewport)
    {
        foreach (AutomationElement doc in root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Document))) {
            object pat;
            if (doc.Current.IsOffscreen || !doc.TryGetCurrentPattern(TextPattern.Pattern, out pat)) continue;
            var text = ((TextPattern)pat).DocumentRange.FindText(marker, false, false);
            if (text == null) continue;
            foreach (var rect in text.GetBoundingRectangles()) {
                var box = FromUia(rect);
                if (Contains(viewport, box)) return box;
            }
        }
        return Find(root, ControlType.Text, marker);
    }
    private static int Delta(int a, int b, int shift) { return Math.Abs(((a >> shift) & 255) - ((b >> shift) & 255)); }
    private static int[] Desktop(Box b)
    {
        var screen = GetDC(IntPtr.Zero);
        if (screen == IntPtr.Zero) throw new InvalidOperationException("Desktop DC unavailable");
        var dc = CreateCompatibleDC(screen);
        var info = new[] { 40, b.Width, -b.Height, 0x00200001, 0, 0, 0, 0, 0, 0 }; // top-down BGRA, BI_RGB
        IntPtr bits;
        var image = CreateDIBSection(screen, info, 0, out bits, IntPtr.Zero, 0);
        var old = dc == IntPtr.Zero || image == IntPtr.Zero ? IntPtr.Zero : SelectObject(dc, image);
        try {
            if (old == IntPtr.Zero || old == new IntPtr(-1) || bits == IntPtr.Zero ||
                !BitBlt(dc, 0, 0, b.Width, b.Height, screen, b.L, b.T, 0x40CC0020) || !GdiFlush()) // CAPTUREBLT | SRCCOPY
                throw new InvalidOperationException("Composed desktop capture unavailable");
            var pixels = new int[checked(b.Width * b.Height)];
            Marshal.Copy(bits, pixels, 0, pixels.Length);
            return pixels;
        }
        finally {
            if (old != IntPtr.Zero && old != new IntPtr(-1)) SelectObject(dc, old);
            if (image != IntPtr.Zero) DeleteObject(image);
            if (dc != IntPtr.Zero) DeleteDC(dc);
            ReleaseDC(IntPtr.Zero, screen);
        }
    }
    private static int Pixel(Result r, int[] pixels, int x, int y)
    {
        return pixels[(y - r.Client.T) * r.Client.Width + x - r.Client.L] & 0xFFFFFF;
    }
    private static void Probe(Result r, IntPtr root, HashSet<IntPtr> portal, int[] pixels, Box b, int rgb,
        string name, string role, double min, double max, bool ink = false)
    {
        if (!Contains(r.Client, b)) { r.Failures.Add(name + ": invalid or missing geometry"); return; }
        int step = ink ? 1 : Math.Max(1, Math.Min(b.Width, b.Height) / 15);
        int count = 0, feature = 0, contrast = 0;
        int tolerance = rgb == 0x121212 ? 2 : 12;
        for (int y = b.T + step / 2; y < b.B; y += step)
            for (int x = b.L + step / 2; x < b.R; x += step) {
                int sample = Pixel(r, pixels, x, y);
                if ((Delta(sample, rgb, 0) <= tolerance && Delta(sample, rgb, 8) <= tolerance && Delta(sample, rgb, 16) <= tolerance) ||
                    (role == "host" && rgb == 0xFFFFFF && sample == 0x121212)) ++feature;
                if (rgb == 0x121212 ? (sample & 255) > 180 && ((sample >> 8) & 255) > 180 && (sample >> 16) > 180
                    : (sample & 255) < 80 && ((sample >> 8) & 255) < 80 && (sample >> 16) < 80) ++contrast;
                ++count;
            }
        var hits = new SortedSet<string>();
        for (int y = 1; y <= 5; y += 2)
            for (int x = 1; x <= 5; x += 2)
                hits.Add(Hit(root, portal, new Point { X = b.L + b.Width * x / 6, Y = b.T + b.Height * y / 6 }));
        var region = new Region { Name = name, Bounds = b, Feature = (double)feature / count, Ink = (double)contrast / count,
            Hits = String.Join(", ", hits), CenterRgb = Pixel(r, pixels, (b.L + b.R) / 2, (b.T + b.B) / 2).ToString("X6") };
        r.Regions.Add(region);
        if (hits.Any(h => !h.StartsWith(role + "/", StringComparison.Ordinal))) r.Failures.Add(name + ": wrong HWND layer or occlusion");
        if (region.Feature < min || region.Feature > max) r.Failures.Add(name + ": feature color coverage outside expected range");
        if (ink && (region.Ink < .008 || region.Ink > .70)) r.Failures.Add(name + ": expected visible contrasting text on feature background");
    }

    public static Result Capture(int appPid, int portalBrowserPid, string mode, string marker, string rgb)
    {
        if (mode != "full" && mode != "drawer" && mode != "settings" && mode != "library") throw new ArgumentException("Unknown capture mode");
        if (rgb == null || rgb.Length != 6 || String.IsNullOrWhiteSpace(marker) || appPid <= 0 || portalBrowserPid == appPid)
            throw new ArgumentException("Invalid capture identity or fixture");
        int color = Int32.Parse(rgb, NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture);
        var dpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (dpi == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetThreadDpiAwarenessContext(PMv2)");
        var result = new Result();
        try {
            using (var app = Process.GetProcessById(appPid)) Inspect(result, app.MainWindowHandle, appPid, portalBrowserPid, mode, marker, color);
        }
        catch (InvalidOperationException e) { result.Failures.Add(e.Message); }
        catch (ElementNotAvailableException) { result.Failures.Add("UIA surface changed during capture"); }
        finally { SetThreadDpiAwarenessContext(dpi); }
        return result;
    }
    private static void Inspect(Result r, IntPtr root, int app, int browser, string mode, string marker, int color)
    {
        r.Hwnd = root.ToInt64();
        r.Dpi = GetDpiForWindow(root);
        Box size;
        var origin = new Point();
        if (root == IntPtr.Zero || Owner(root) != app || GetAncestor(root, 2) != root || r.Dpi == 0 ||
            !GetClientRect(root, out size) || !ClientToScreen(root, ref origin)) throw new InvalidOperationException("Isolated root HWND or client geometry unavailable");
        Box client = Make(origin.X, origin.Y, origin.X + size.Width, origin.Y + size.Height);
        r.Client = client;
        var monitor = MonitorFromRect(ref client, 0);
        var info = new MonitorInfo { Size = Marshal.SizeOf(typeof(MonitorInfo)) };
        if (GetForegroundWindow() != root || !IsWindowVisible(root) || IsIconic(root) || monitor == IntPtr.Zero ||
            !GetMonitorInfo(monitor, ref info) || !Contains(info.Monitor, client))
            throw new InvalidOperationException("Use an unlocked desktop with foreground ClipEX entirely on one monitor");
        var portal = new HashSet<IntPtr>();
        var webviews = new HashSet<IntPtr>();
        EnumChildWindows(root, (w, unused) => {
            var branch = Branch(w, root);
            if (branch == IntPtr.Zero || branch == root || ClassName(branch) == "WRY_WEBVIEW") return true;
            bool nativeChild = w != branch && ClassName(w) == "WRY_WEBVIEW" && Owner(branch) == app;
            if (nativeChild) webviews.Add(w);
            if (nativeChild || (browser > 0 && Owner(w) == browser)) portal.Add(branch);
            return true;
        }, IntPtr.Zero);
        r.PortalWindows = portal.Concat(webviews).Select(w => {
            Box b;
            GetWindowRect(w, out b);
            return new Native { Class = ClassName(w), Hwnd = w.ToInt64(), Visible = IsWindowVisible(w), Bounds = b };
        }).ToArray();
        bool shown = mode == "full" || mode == "drawer";
        var uia = AutomationElement.FromHandle(root);
        var anchor = Find(uia, ControlType.Button, mode == "library" ? "素材浏览器" : mode == "settings" ? "关闭浏览器设置" : "返回素材库");
        var address = shown ? Find(uia, ControlType.Edit, "网址") : default(Box);
        var drawer = mode == "drawer" ? Find(uia, ControlType.Button, "关闭嗅探抽屉") : default(Box);
        int pad = (int)Math.Round(7 * r.Dpi / 96.0);
        int drawerWidth = mode == "drawer" ? (int)Math.Round(Math.Min(340 * r.Dpi / 96.0, client.Width * .48)) : 0;
        var viewport = Make(client.L, shown ? address.B + pad : client.T, client.R - drawerWidth, client.B);
        r.ExpectedViewport = viewport;
        var text = shown ? Marker(uia, marker, viewport) : default(Box);
        var visible = r.PortalWindows.Where(w => w.Visible).ToArray();
        if (shown && (visible.Length != 2 || visible.Count(w => w.Class == "WRY_WEBVIEW") != 1))
            r.Failures.Add("expected one visible Portal HWND branch and one visible WRY surface");
        if (shown && visible.Any(w => !Near(w.Bounds, viewport, 3)))
            r.Failures.Add("Portal host or WRY bounds do not match toolbar/client/drawer geometry");
        if (!shown && r.PortalWindows.Any(w => w.Visible)) r.Failures.Add("Portal HWND still visible in " + mode);
        Marshal.ThrowExceptionForHR(DwmFlush());
        var pixels = Desktop(client);
        // The public robots document follows WebView2's theme; the host viewport is #15191A, not #121212.
        if (shown && color == 0xFFFFFF && Contains(client, viewport) &&
            Enumerable.Range(0, 9).Count(i => Pixel(r, pixels, viewport.L + viewport.Width * (1 + 2 * (i % 3)) / 6,
                viewport.T + viewport.Height * (1 + 2 * (i / 3)) / 6) == 0x121212) >= 5) color = 0x121212;
        r.FeatureRgb = color.ToString("X6");
        Probe(r, root, portal, pixels, anchor, color, "host control", "host", 0, .08);
        if (shown) {
            Probe(r, root, portal, pixels, address, color, "address bar", "host", 0, .08);
            if (anchor.Height > 0 && address.Height > 0) {
                var tabs = Make(client.L + pad, anchor.T, client.R - pad, anchor.B);
                Probe(r, root, portal, pixels, tabs, color, "tab row", "host", 0, .08);
                var navigation = Make(client.L + pad, address.T, client.R - pad, address.B);
                Probe(r, root, portal, pixels, navigation, color, "navigation row", "host", 0, .08);
            }
            if (mode == "drawer") {
                var side = Make(viewport.R, viewport.T, client.R, client.B);
                Probe(r, root, portal, pixels, drawer, color, "drawer close", "host", 0, .08);
                Probe(r, root, portal, pixels, side, color, "drawer body", "host", 0, .02);
                if (!Contains(side, drawer)) r.Failures.Add("drawer close is not in the reserved right strip");
            }
            if (!Contains(viewport, text)) r.Failures.Add("page marker lacks a visible text rectangle inside the viewport");
            else Probe(r, root, portal, pixels, text, color, "marker ink", "portal", .20, .98, true);
        }
        for (int y = 0; y < 3; ++y)
            for (int x = 0; x < 3; ++x) {
                var slice = Make(viewport.L + viewport.Width * x / 3 + pad, viewport.T + viewport.Height * y / 3 + pad,
                    viewport.L + viewport.Width * (x + 1) / 3 - pad, viewport.T + viewport.Height * (y + 1) / 3 - pad);
                Probe(r, root, portal, pixels, slice, color, String.Format("viewport-{0}-{1}", y + 1, x + 1),
                    shown ? "portal" : "host", shown ? .72 : 0, shown ? 1 : .06);
            }
        var after = new Point();
        Box end;
        if (GetForegroundWindow() != root || IsIconic(root) || !GetClientRect(root, out end) || !ClientToScreen(root, ref after) ||
            !Near(client, Make(after.X, after.Y, after.X + end.Width, after.Y + end.Height), 0))
            r.Failures.Add("window moved, resized, minimized or lost foreground during capture");
    }
}
