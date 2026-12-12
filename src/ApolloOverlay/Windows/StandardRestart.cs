using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Principal;
using ApolloOverlay.Automation;
using Microsoft.CSharp.RuntimeBinder;

namespace ApolloOverlay;

/// <summary>Return this executable to the desktop user's standard session, without changing startup.</summary>
internal static class StandardRestart
{
    internal const string HostArgument = "--standard-restart";
    private const string Prefix = "Bezoro.GameSessionOverlay.Standard.";
    private const int TimeoutMs = 15000;

    internal static Task<ActionResult> RequestAsync(CancellationToken cancellation, Action<string>? diagnostic = null) =>
        Task.Run(() => Request(cancellation, diagnostic), CancellationToken.None);

    private static ActionResult Request(CancellationToken cancellation, Action<string>? diagnostic)
    {
        var stage = "identity";
        try
        {
            cancellation.ThrowIfCancellationRequested();
            var parent = AutomationPipeSecurity.Current();
            if (!parent.Elevated || !AdministratorRestart.OwnExecutable(out var image))
                return new(ResultKind.Unavailable, "Standard mode is already active or the application is unavailable.");
            var request = new AdministratorRestart.Request(parent, Convert.ToHexString(RandomNumberGenerator.GetBytes(32)));
            using var server = AutomationPipeSecurity.CreateOneShot(Prefix + request.Nonce);
            stage = "desktop";
            StartFromDesktop(image, request, cancellation);
            stage = "child";
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
            timeout.CancelAfter(TimeoutMs);
            server.WaitForConnectionAsync(timeout.Token).GetAwaiter().GetResult();
            var pid = AutomationPipeSecurity.ClientProcessId(server);
            var expected = AutomationPipeSecurity.ReadPeer(pid);
            using var child = Process.GetProcessById(pid);
            var actual = AutomationPipeSecurity.ReadPeer(pid);
            if (ValidPair(parent, expected, actual) && !child.HasExited
                && AdministratorRestart.SameExecutable(AdministratorRestart.ProcessImage(pid), image)
                && AutomationPipeSecurity.IsClientProcess(server, pid))
            {
                timeout.Token.ThrowIfCancellationRequested();
                server.WriteAsync(new byte[] { 1 }, timeout.Token).AsTask().GetAwaiter().GetResult();
                return new(ResultKind.Completed, "Standard mode is ready.");
            }
            diagnostic?.Invoke("handoff-unconfirmed");
        }
        catch (OperationCanceledException)
        {
            return new(ResultKind.Cancelled, "Restart cancelled. Administrator mode is still active.");
        }
        catch (Exception error) when (AdministratorRestart.RestartError(error) || error is COMException or RuntimeBinderException or TimeoutException)
        {
            diagnostic?.Invoke($"{stage}-{error.GetType().Name}-{(error is Win32Exception native ? native.NativeErrorCode : error.HResult)}");
            return new(ResultKind.Failed, "Could not start standard mode. Administrator mode is still active.");
        }
        return new(ResultKind.Failed, "Windows did not verify standard mode. Administrator mode is still active.");
    }

    internal static bool ValidPair(AutomationPipeSecurity.Peer parent, AutomationPipeSecurity.Peer expected,
        AutomationPipeSecurity.Peer child) => parent.Elevated && !expected.Elevated && !child.Elevated
        && parent.Pid != child.Pid && AdministratorRestart.MatchesPeer(expected, child, parent, false);

    internal static int? Bootstrap(ref string[] args)
    {
        if (!args.Contains(HostArgument, StringComparer.Ordinal))
            return null;
        if (args is not [HostArgument, var encoded] || !AdministratorRestart.TryDecode(encoded, out var request))
            return 2;
        try
        {
            var current = AutomationPipeSecurity.Current();
            var parent = AutomationPipeSecurity.ReadPeer(request!.Parent.Pid);
            if (request.Parent != parent || !ValidPair(parent, current, current)
                || !AdministratorRestart.OwnExecutable(out var image)
                || !AdministratorRestart.SameExecutable(AdministratorRestart.ProcessImage(parent.Pid), image))
                return 2;
            using var process = Process.GetProcessById(parent.Pid);
            if (process.StartTime.ToUniversalTime().Ticks != parent.Started || process.HasExited)
                return 2;
            using var pipe = new NamedPipeClientStream(".", Prefix + request.Nonce, PipeDirection.InOut,
                PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
            using var timeout = new CancellationTokenSource(TimeoutMs);
            pipe.Connect(TimeoutMs);
            var reply = new byte[1];
            if (!AutomationPipeSecurity.IsServerProcess(pipe, parent.Pid)
                || pipe.ReadAsync(reply, timeout.Token).AsTask().GetAwaiter().GetResult() != 1
                || reply[0] != 1 || !process.WaitForExit(TimeoutMs))
                return 2;
            // The foreground game may still be elevated. Return control without
            // immediately retrying the focus request that required elevation.
            args = ["--hidden"];
            return null;
        }
        catch (Exception error) when (AdministratorRestart.RestartError(error) || error is OperationCanceledException or TimeoutException)
        {
            return 2;
        }
    }

    // Ask the desktop's Explorer instance to launch its own standard user process.
    // ShellExecute supplies no process handle. The one-shot pipe identifies the child.
    private static void StartFromDesktop(string image, AdministratorRestart.Request request, CancellationToken cancellation)
    {
        var objects = new Stack<object>();
        dynamic Keep(object value)
        {
            ArgumentNullException.ThrowIfNull(value);
            objects.Push(value);
            return value;
        }
        try
        {
            var type = Type.GetTypeFromProgID("Shell.Application") ?? throw new InvalidOperationException();
            dynamic shell = Keep(Activator.CreateInstance(type)!);
            dynamic windows = Keep(shell.Windows());
            object location = 0, root = 0;
            int handle = 0;
            const int desktopClass = 8, needDispatch = 1;
            dynamic desktop = Keep(windows.FindWindowSW(ref location, ref root, desktopClass, out handle, needDispatch));
            dynamic view = Keep(desktop.Document);
            dynamic application = Keep(view.Application);
            cancellation.ThrowIfCancellationRequested();
            application.ShellExecute(image, HostArgument + " " + AdministratorRestart.Encode(request), Path.GetDirectoryName(image)!, "open", 0);
        }
        finally
        {
            while (objects.TryPop(out var value))
                if (Marshal.IsComObject(value))
                    Marshal.ReleaseComObject(value);
        }
    }
}
