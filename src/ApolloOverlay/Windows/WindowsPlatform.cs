using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Media;

namespace ApolloOverlay;

public sealed class WindowsPlatform : IPlatform, IWindowEffects, IWindowIconNotifications
{
    public ShortcutDispatch? LastShortcutDispatch
    {
        get;
        private set;
    }
    public int SteamOwnedKeys
    {
        get;
        private set;
    }

    private long shortcutRevision;
    private bool disposed;
    private readonly Func<Native.Input[], uint> keySender;
    private readonly WindowIconCache icons;
    public event Action<WindowRef>? IconAvailable
    {
        add => icons.Available += value;
        remove => icons.Available -= value;
    }

    public bool IsPreview => false;

    private readonly Dictionary<nint, long> generations = [];
    private long sequence;
    private readonly Native.WinEvent destroyCallback;
    private readonly nint hook;
    private readonly bool allowOwnedFixture;
    private static readonly HashSet<string> ProtectedProcesses = new(StringComparer.OrdinalIgnoreCase)
    {
        "explorer",
        "dwm",
        "ShellExperienceHost",
        "StartMenuExperienceHost",
        "SearchHost",
        "ApplicationFrameHost",
        "GameBar",
        "GameBarFTServer",
        "GameBarPresenceWriter",
        "gameoverlayui",
        "XboxGameBarWidgets",
        "steamwebhelper",
        "winlogon",
        "csrss"
    };
    public WindowsPlatform(bool allowOwnedFixture = false) : this(allowOwnedFixture, inputs => Native.SendInput((uint)inputs.Length, inputs, 40))
    {
    }

    internal WindowsPlatform(bool allowOwnedFixture, Func<Native.Input[], uint> keySender)
    {
        this.keySender = keySender;
        this.allowOwnedFixture = allowOwnedFixture;
        icons = new WindowIconCache(window => WindowIconReader.Load(window, Valid));
        destroyCallback = (_, _, hwnd, obj, child, _, _) =>
        {
            lock (generations)
            {
                if (hwnd != 0 && obj == 0 && child == 0 && generations.ContainsKey(hwnd))
                    generations[hwnd] = ++sequence;
            }
        };
        hook = Native.SetWinEventHook(0x8001, 0x8001, 0, destroyCallback, 0, 0, 0); // EVENT_OBJECT_DESTROY, OUTOFCONTEXT on this dispatcher.
    }

    private WindowRef? Read(nint hwnd)
    {
        lock (generations)
            return ReadCore(hwnd);
    }

    private WindowRef? ReadCore(nint hwnd)
    {
        if (ReadWindow(hwnd, allowOwnedFixture) is not { } current)
            return null;
        if (current.Started == 0)
            return current.Reference(hwnd, 0);
        if (!generations.ContainsKey(hwnd))
        {
            if (generations.Count >= 256)
            {
                foreach (var stale in generations.Keys.Where(h => !Native.IsWindow(h)).ToArray())
                    generations.Remove(stale);
                if (generations.Count >= 256)
                    return null;
            }

            generations[hwnd] = ++sequence;
        }

        return current.Reference(hwnd, generations[hwnd]);
    }

    private readonly record struct WindowDetails(int Pid, long Started, string Title, string ProcessName, bool Protected)
    {
        internal WindowRef Reference(nint handle, long generation) => new(handle, Pid, Started, Title, ProcessName, Protected, generation);
    }

    private static WindowDetails? ReadWindow(nint hwnd, bool allowOwnedFixture, bool requireClassName = false)
    {
        if (hwnd == 0 || !Native.IsWindow(hwnd))
            return null;
        Native.GetWindowThreadProcessId(hwnd, out var pid);
        var title = new StringBuilder(513);
        Native.GetWindowText(hwnd, title, title.Capacity);
        if (title.Length == 0)
            return null;
        var className = new StringBuilder(128);
        if (Native.GetClassName(hwnd, className, className.Capacity) == 0 && requireClassName)
            return null;
        try
        {
            using var process = Process.GetProcessById((int)pid);
            var name = process.ProcessName;
            var protectedTarget = pid == Environment.ProcessId && !allowOwnedFixture || ProtectedProcesses.Contains(name) || className.ToString() is "Progman" or "WorkerW" or "Shell_TrayWnd";
            return new((int)pid, process.StartTime.ToUniversalTime().Ticks, title.ToString(), name, protectedTarget);
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or ArgumentException)
        {
            return new((int)pid, 0, title.ToString(), "identity unavailable", true);
        }
    }

    public WindowRef? Foreground() => Read(Native.GetForegroundWindow());
    public IReadOnlyList<WindowRef> Windows()
    {
        var windows = new List<WindowRef>();
        Native.EnumWindows((hwnd, _) =>
        {
            if (Relevant(hwnd) && Read(hwnd) is { } window && (window.ProcessName.Equals("explorer", StringComparison.OrdinalIgnoreCase) || !window.Protected))
                windows.Add(window);
            return true;
        }, 0);
        return windows;
    }

    private bool Relevant(nint hwnd) => Relevant(hwnd, allowOwnedFixture);

    private static bool Relevant(nint hwnd, bool allowOwnedFixture)
    {
        if (!Native.IsWindowVisible(hwnd) || Native.GetWindow(hwnd, 4) != 0 || (Native.GetWindowLongPtr(hwnd, -20).ToInt64() & 0x80) != 0)
            return false;
        Native.GetWindowThreadProcessId(hwnd, out var pid);
        if (pid == Environment.ProcessId && !allowOwnedFixture)
            return false;
        var type = new StringBuilder(128);
        Native.GetClassName(hwnd, type, type.Capacity);
        if (type.ToString() is "Progman" or "WorkerW" or "Shell_TrayWnd" or "Shell_SecondaryTrayWnd")
            return false;
        return Native.DwmGetWindowAttribute(hwnd, 14, out var cloaked, 4) != 0 || cloaked == 0;
    }

    public bool Valid(WindowRef window)
    {
        if (Volatile.Read(ref disposed))
            return false;
        var current = Read(window.Handle);
        return current is not null
            && window.Same(current)
            && Relevant(window.Handle)
            && (!current.Protected
            || current.ProcessName.Equals("explorer", StringComparison.OrdinalIgnoreCase))
            && hook != 0;
    }

    public IReadOnlyList<SessionTargetCandidate> ScanSessionTargets(string? displayId, WindowRef? foreground, CancellationToken token,
        Action<IReadOnlyList<SessionTargetCandidate>> reportVerified)
    {
        bool OnDisplay(WindowRef window) => displayId is null || OnSessionDisplay(window, displayId);

        var live = new List<WindowRef>();
        foreach (var window in Windows())
        {
            token.ThrowIfCancellationRequested();
            if (!window.Protected && OnDisplay(window) && Valid(window))
                live.Add(window);
        }

        var candidates = live.Select(window => new SessionTargetCandidate(window)
        {
            CoversDisplay = window.Same(foreground) && CoversDisplay(window.Handle)
        }).ToList();
        if (foreground is not null && OnDisplay(foreground) && CanSteamMenu(foreground))
            candidates.Add(new(foreground, ResumeOnly: true));
        reportVerified(candidates);
        token.ThrowIfCancellationRequested();
        var games = SteamLaunchContext.LauncherDescendants(live, SteamLaunchContext.Capture(), SteamLaunchContext.ReadIdentity, token);
        token.ThrowIfCancellationRequested();
        for (var i = 0; i < live.Count; i++)
            if (games.Contains(live[i]))
                candidates[i] = new(live[i], LauncherDescendant: true);
        return candidates;
    }

    // A launcher can exit after starting its game. Only the opening foreground
    // gets this fallback, and a maximized work area is not a full display.
    private static bool CoversDisplay(nint window)
    {
        var monitor = Native.MonitorFromWindow(window, 0);
        var info = new Native.MonitorInfo { Size = Marshal.SizeOf<Native.MonitorInfo>(), Device = "" };
        return monitor != 0 && Native.GetMonitorInfo(monitor, ref info) && GetWindowRect(window, out var bounds)
            && bounds.Left == info.Monitor.Left && bounds.Top == info.Monitor.Top
            && bounds.Right == info.Monitor.Right && bounds.Bottom == info.Monitor.Bottom;
    }

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(nint window, out Native.Rect bounds);

    public bool OnSessionDisplay(WindowRef window, string displayId)
    {
        var monitor = Native.MonitorFromWindow(window.Handle, 0);
        var info = new Native.MonitorInfo { Size = Marshal.SizeOf<Native.MonitorInfo>(), Device = "" };
        return monitor != 0 && Native.GetMonitorInfo(monitor, ref info) && info.Device.Equals(displayId, StringComparison.OrdinalIgnoreCase);
    }

    public Task<ActionResult> ResumeBigPicture(WindowRef window, CancellationToken token) =>
        new GuardedActions(this).ResumeBigPicture(window, token, () => CanSteamMenu(window));

    public IReadOnlyList<DisplayRef> Displays()
    {
        var displays = new List<DisplayRef>();
        Native.EnumDisplayMonitors(0, 0, (monitor, _, _, _) =>
        {
            var info = new Native.MonitorInfo
            {
                Size = Marshal.SizeOf<Native.MonitorInfo>(),
                Device = ""
            };
            if (Native.GetMonitorInfo(monitor, ref info))
                displays.Add(new(info.Device, info.Work.Left, info.Work.Top, info.Work.Right - info.Work.Left, info.Work.Bottom - info.Work.Top, (info.Flags & 1) != 0));
            return true;
        }, 0);
        return displays;
    }

    public ModuleEvidence SteamEvidence(WindowRef? window)
    {
        if (window is null || !Valid(window))
            return ModuleEvidence.Unknown;
        try
        {
            using var process = Process.GetProcessById(window.Pid);
            foreach (ProcessModule module in process.Modules)
            {
                var loaded = module.ModuleName.Equals("gameoverlayrenderer.dll", StringComparison.OrdinalIgnoreCase) || module.ModuleName.Equals("gameoverlayrenderer64.dll", StringComparison.OrdinalIgnoreCase);
                if (loaded)
                    return Valid(window) ? ModuleEvidence.Loaded : ModuleEvidence.Unknown;
            }

            return ModuleEvidence.Absent;
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or ArgumentException)
        {
            return ModuleEvidence.Denied;
        }
    }

    public bool HasSteamLaunchContext(WindowRef? window) => window is not null && SteamLaunchContext.Observe(window, Valid);
    public Task<ActionResult> Switch(WindowRef window) => new GuardedActions(this).Switch(window);
    public ImageSource? Icon(WindowRef window) => icons.Get(window);
    public Task<ActionResult> Close(WindowRef window, CancellationToken cancellation) =>
        new GuardedActions(this).Close(window, cancellation, TryPostClose);

    public Task<ActionResult> CloseConfirmed(WindowRef window, CancellationToken cancellation, Func<bool> prepareForConsent)
    {
        var thread = Native.GetWindowThreadProcessId(window.Handle, out _);
        return new GuardedActions(this).Close(window, cancellation,
            (target, token) => TryPostClose(target, thread, token),
            (target, token) => ElevatedWindowClose.RequestAsync(target, thread, prepareForConsent,
                () => CanPostClose(target) && HasOwner(target.Handle, target.Pid, thread), token));
    }
    public Task<ActionResult> Minimize(WindowRef window, CancellationToken cancellation) => new GuardedActions(this).Minimize(window, cancellation);
    public bool SupportsMinimize => true;

    public bool IsMinimized(WindowRef window) => Valid(window) && Native.IsIconic(window.Handle);
    public bool RequestMinimize(WindowRef window) => !disposed && !window.Protected && Valid(window) && Native.ShowWindowAsync(window.Handle, 6);

    public Task<ActionResult> MaximizeOrRestore(WindowRef window, CancellationToken cancellation)
    {
        var thread = Native.GetWindowThreadProcessId(window.Handle, out _);
        return new GuardedActions(this).MaximizeOrRestore(window, cancellation,
            () => ReadWindowShowState(window, thread),
            initial => PostWindowState(window, thread, initial, cancellation));
    }

    private WindowShowState? ReadWindowShowState(WindowRef target, uint thread)
    {
        var placement = new Native.WindowPlacement { Length = Marshal.SizeOf<Native.WindowPlacement>() };
        if (!HasOwner(target.Handle, target.Pid, thread) || !Native.GetWindowPlacement(target.Handle, ref placement))
            return null;
        var current = Read(target.Handle);
        if (disposed || current is null || !current.CanClose || current.SessionLauncher || !current.Same(target)
            || !Relevant(target.Handle) || hook == 0 || !HasOwner(target.Handle, target.Pid, thread))
            return null;
        return placement.ShowState is WindowShowState.Normal or WindowShowState.Minimized or WindowShowState.Maximized
            ? placement.ShowState
            : null;
    }

    private WindowStatePost PostWindowState(WindowRef target, uint thread, WindowShowState initial, CancellationToken cancellation)
    {
        const int styleIndex = -16;
        const int maximizeBox = 0x00010000;
        const uint systemCommand = 0x0112;
        const int maximize = 0xF030;
        const int restore = 0xF120;
        if (ReadWindowShowState(target, thread) != initial
            || initial == WindowShowState.Normal && (Native.GetWindowLongPtr(target.Handle, styleIndex).ToInt64() & maximizeBox) == 0
            || !HasOwner(target.Handle, target.Pid, thread))
            return WindowStatePost.Unavailable;
        if (cancellation.IsCancellationRequested)
            return WindowStatePost.Cancelled;

        // Post the app's system command without explicitly activating it or escalating access.
        return Native.PostMessage(target.Handle, systemCommand, initial == WindowShowState.Maximized ? restore : maximize, 0)
            ? WindowStatePost.Accepted
            : WindowStatePost.Rejected;
    }

    public Task<ActionResult> Shortcut(WindowRef window, string keys) => keys is "Win+G" or "Shift+Tab" or "Ctrl+Tab" ? new GuardedActions(this).Shortcut(window, keys) : Task.FromResult(new ActionResult(ResultKind.Unavailable, "Shortcut not allowed in this flow."));
    public Task<ActionResult> Shortcut(WindowRef window, string keys, CancellationToken cancellation, Func<bool> continuing) => keys is "Win+G" or "Shift+Tab" or "Ctrl+Tab" ? new GuardedActions(this).Shortcut(window, keys, cancellation, continuing) : Task.FromResult(new ActionResult(ResultKind.Unavailable, "Shortcut not allowed."));
    public Task<ActionResult> Shortcut(WindowRef window, string keys, CancellationToken cancellation, Func<bool> continuing, Action<ShortcutDispatch> progress) => keys is "Shift+Tab" or "Ctrl+Tab" ? new GuardedActions(this, _ => progress(LastShortcutDispatch!.Value)).Shortcut(window, keys, cancellation, continuing) : Task.FromResult(new ActionResult(ResultKind.Unavailable, "Shortcut not allowed."));
    public Task<ActionResult> Focus(WindowRef window, CancellationToken cancellation, Func<bool> continuing) => new GuardedActions(this).FocusStable(window, cancellation, continuing);
    public WindowObservation ObserveWindow(WindowRef window) => ClosureObservation.Classify(window, Probe(window.Handle));
    private WindowProbe Probe(nint hwnd)
    {
        long generation;
        lock (generations)
            generation = generations.GetValueOrDefault(hwnd);
        if (!Native.IsWindow(hwnd))
            return new(false, null, null, generation, "");
        Native.GetWindowThreadProcessId(hwnd, out var pid);
        var caption = new StringBuilder(513);
        Native.GetWindowText(hwnd, caption, caption.Capacity);
        try
        {
            using var process = Process.GetProcessById((int)pid);
            return new(true, (int)pid, process.StartTime.ToUniversalTime().Ticks, generation, caption.ToString());
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or ArgumentException)
        {
            return new(Native.IsWindow(hwnd), pid == 0 ? null : (int)pid, null, generation, caption.ToString());
        }
    }

    public bool IsForeground(WindowRef window) => !disposed && Native.GetForegroundWindow() == window.Handle;
    public bool RequestFocus(WindowRef window)
    {
        if (disposed)
            return false;
        if (Native.IsIconic(window.Handle))
            // A foreign window may have stopped pumping messages. Queue restoration
            // so its UI thread cannot block our dispatcher before observation begins.
            Native.ShowWindowAsync(window.Handle, 9);
        return !disposed && Native.SetForegroundWindow(window.Handle);
    }

    public bool PostClose(WindowRef window) => TryPostClose(window, CancellationToken.None) == ClosePost.Accepted;

    private ClosePost TryPostClose(WindowRef window, CancellationToken cancellation) =>
        TryPostClose(window, Native.GetWindowThreadProcessId(window.Handle, out _), cancellation);

    private ClosePost TryPostClose(WindowRef window, uint thread, CancellationToken cancellation)
    {
        if (!CanPostClose(window) || !HasOwner(window.Handle, window.Pid, thread))
            return ClosePost.Rejected;
        return cancellation.IsCancellationRequested ? ClosePost.Cancelled : PostCloseMessage(window.Handle);
    }

    private bool CanPostClose(WindowRef window)
    {
        if (Volatile.Read(ref disposed))
            return false;
        var current = Read(window.Handle);
        return current is not null && current.CanClose && window.Same(current) && Relevant(window.Handle) && hook != 0;
    }

    internal static bool HasOwner(nint handle, int pid, uint thread) =>
        thread != 0 && Native.GetWindowThreadProcessId(handle, out var currentPid) == thread && currentPid == pid;

    internal static bool CanPostElevatedClose(nint handle, int pid, uint thread, long started) =>
        ReadWindow(handle, allowOwnedFixture: false, requireClassName: true) is { } current
        && current.Pid == pid && current.Started == started && current.Reference(handle, 0).CanClose
        && Relevant(handle, allowOwnedFixture: false)
        && HasOwner(handle, pid, thread);

    internal static ClosePost PostCloseMessage(nint handle)
    {
        const uint closeMessage = 0x10;
        const int accessDenied = 5;
        if (Native.PostMessage(handle, closeMessage, 0, 0))
            return ClosePost.Accepted;
        return Marshal.GetLastPInvokeError() == accessDenied ? ClosePost.AccessDenied : ClosePost.Rejected;
    }

    public Task Wait(int milliseconds) => Task.Delay(milliseconds);
    public SteamKeyReceipt SendSteamEvent(ushort key, bool up)
    {
        if (key is not (16 or 9) || disposed && !up)
            return new(false, 0);
        var bit = key == 16 ? 1 : 2;
        if (up && (SteamOwnedKeys & bit) == 0)
            return new(false, 0);
        var input = Native.KeyInputs("Shift+Tab")[key == 16 ? (up ? 3 : 0) : (up ? 2 : 1)];
        var previous = SteamOwnedKeys;
        if (!up)
            SteamOwnedKeys |= bit;
        try
        {
            var count = keySender([input]);
            if (!up && count == 0)
                SteamOwnedKeys = previous;
            return new(true, count);
        }
        catch (Exception)
        {
            return new(true, null);
        }
    }

    public bool SteamKeysReleased(int mask) => ((mask & 1) == 0
        || (Native.GetAsyncKeyState(16) & 0x8000) == 0
        && (Native.GetAsyncKeyState(0xA0) & 0x8000) == 0
        && (Native.GetAsyncKeyState(0xA1) & 0x8000) == 0)
        && ((mask & 2) == 0
        || (Native.GetAsyncKeyState(9) & 0x8000) == 0);
    public void SteamOwnership(int mask) => SteamOwnedKeys = mask;
    public void RecordSteamSequence(Automation.SteamSequenceEvidence evidence)
    {
        var normal = evidence.Events.Where(e => !e.Cleanup).ToArray();
        var cleanup = evidence.Events.Where(e => e.Cleanup).ToArray();
        uint? Count(Automation.SteamKeyEvent[] entries) => entries.Any(e => e.Accepted is null || e.Accepted > 1) ? null : (uint)entries.Sum(e => (long)e.Accepted!.Value);
        LastShortcutDispatch = new(++shortcutRevision, 4, Count(normal), cleanup.Length, Count(cleanup), evidence);
    }

    public uint SendKeys(string keys)
    {
        if (disposed)
            return 0;
        var inputs = Native.KeyInputs(keys);
        if (inputs.Length == 0)
            return 0;
        var sent = keySender(inputs);
        LastShortcutDispatch = new(++shortcutRevision, inputs.Length, sent, 0, 0);
        // Cleanup only key-up events after a partial insertion; never retry the action/key-down.
        if (sent != inputs.Length && !disposed)
        {
            var release = inputs.Where(i => i.Flags == 2).ToArray();
            var cleanup = keySender(release);
            LastShortcutDispatch = new(shortcutRevision, inputs.Length, sent, release.Length, cleanup);
        }

        return sent;
    }

    public Task<ActionResult> TaskView() => Task.FromResult(disposed ? new ActionResult(ResultKind.Cancelled, "Overlay closed; no shortcut was sent.") : Outcome.Keys(SendKeys("Win+Tab"), 4));
    internal static bool BigPictureIdentity(WindowRef window) => window.Started > 0
        && window.ProcessName.Equals("steamwebhelper", StringComparison.OrdinalIgnoreCase)
        && window.Title.Equals("Steam Big Picture Mode", StringComparison.OrdinalIgnoreCase);
    public bool CanSteamMenu(WindowRef? window)
    {
        if (disposed || window is null || hook == 0 || !BigPictureIdentity(window))
            return false;
        var current = Read(window.Handle);
        if (current is null || !window.Same(current) || !BigPictureIdentity(current) || !Relevant(window.Handle))
            return false;
        try
        {
            using var process = Process.GetProcessById(window.Pid);
            var path = process.MainModule?.FileName;
            if (path is null || !Path.GetFileName(path).Equals("steamwebhelper.exe", StringComparison.OrdinalIgnoreCase))
                return false;
            var folder = Directory.GetParent(path);
            while (folder is not null)
            {
                if (File.Exists(Path.Combine(folder.FullName, "steam.exe")))
                {
                    var relative = Path.GetRelativePath(folder.FullName, path);
                    return relative.StartsWith("bin" + Path.DirectorySeparatorChar + "cef" + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase);
                }

                folder = folder.Parent;
            }

            return false;
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or ArgumentException or IOException or UnauthorizedAccessException)
        {
            return false;
        }
    }

    public Task<ActionResult> SteamMenu(WindowRef window) => SteamMenu(window, CancellationToken.None, () => true);
    public Task<ActionResult> SteamMenu(WindowRef window, CancellationToken cancellation, Func<bool> continuing) => new GuardedActions(this).SteamMenu(window, cancellation, continuing, () => !disposed && CanSteamMenu(window));
    public ActionResult Launch(bool playnite, string? path)
    {
        if (disposed)
            return new(ResultKind.Cancelled, "Overlay closed; no launch command was sent.");
        try
        {
            ProcessStartInfo info;
            if (playnite)
            {
                if (path is null || !Path.IsPathFullyQualified(path) || !File.Exists(path) || !Path.GetFileName(path).Equals("Playnite.FullscreenApp.exe", StringComparison.OrdinalIgnoreCase))
                    return new(ResultKind.Unavailable, "Select Playnite.FullscreenApp.exe in System.");
                info = new(path)
                {
                    UseShellExecute = false
                };
                info.ArgumentList.Add("--startfullscreen");
            }
            else
                info = new("steam://open/bigpicture")
                {
                    UseShellExecute = true
                };
            using var process = Process.Start(info);
            return new(ResultKind.Requested, playnite ? "Playnite launch requested; mode and focus are not yet confirmed." : "Steam URI sent; Big Picture is not yet confirmed.");
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or IOException)
        {
            return new(ResultKind.Failed, "Windows rejected the launch. Check the installation in System.");
        }
    }

    public void Dispose()
    {
        if (disposed)
            return;
        Volatile.Write(ref disposed, true);
        icons.Dispose();
        if (hook != 0)
            Native.UnhookWinEvent(hook);
        GC.KeepAlive(destroyCallback);
    }
}
