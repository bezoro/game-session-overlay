using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using ApolloOverlay.Automation;
using Microsoft.Win32.SafeHandles;

namespace ApolloOverlay;

/// <summary>Return this executable to the current user's linked standard token, without changing startup.</summary>
internal static class StandardRestart
{
    internal const string HostArgument = "--standard-restart";
    private const string Prefix = @"Local\Bezoro.GameSessionOverlay.Standard.";
    private const int TimeoutMs = 15000;

    internal static Task<ActionResult> RequestAsync(CancellationToken cancellation) =>
        Task.Run(() => Request(cancellation), CancellationToken.None);

    private static ActionResult Request(CancellationToken cancellation)
    {
        try
        {
            cancellation.ThrowIfCancellationRequested();
            var parent = AutomationPipeSecurity.Current();
            if (!parent.Elevated || !AdministratorRestart.OwnExecutable(out var image))
                return new(ResultKind.Unavailable, "Standard mode is already active or the application is unavailable.");
            var request = new AdministratorRestart.Request(parent, Convert.ToHexString(RandomNumberGenerator.GetBytes(32)));
            using var child = Start(image, request, cancellation);
            var expected = AutomationPipeSecurity.ReadPeer(child.Id);
            var deadline = Environment.TickCount64 + TimeoutMs;
            // The standard child owns the event so it never needs write access to
            // an elevated object. Its presence signals that it verified the parent.
            while (!child.HasExited && Environment.TickCount64 < deadline)
            {
                cancellation.ThrowIfCancellationRequested();
                if (EventWaitHandle.TryOpenExisting(Prefix + request.Nonce, out var accept))
                {
                    using (accept)
                    {
                        var actual = AutomationPipeSecurity.ReadPeer(child.Id);
                        if (!ValidPair(parent, expected, actual) || child.HasExited
                            || !AdministratorRestart.SameExecutable(AdministratorRestart.ProcessImage(child.Id), image))
                            break;
                        cancellation.ThrowIfCancellationRequested();
                        if (accept.Set())
                            return new(ResultKind.Completed, "Standard mode is ready.");
                        break;
                    }
                }
                cancellation.WaitHandle.WaitOne(50);
            }
        }
        catch (OperationCanceledException)
        {
            return new(ResultKind.Cancelled, "Restart cancelled. Administrator mode is still active.");
        }
        catch (Exception error) when (AdministratorRestart.RestartError(error))
        {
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
            using var accepted = new EventWaitHandle(false, EventResetMode.ManualReset, Prefix + request.Nonce, out var created);
            if (!created || !accepted.WaitOne(TimeoutMs) || !process.WaitForExit(TimeoutMs))
                return 2;
            args = ["--show"];
            return null;
        }
        catch (Exception error) when (AdministratorRestart.RestartError(error))
        {
            return 2;
        }
    }

    private static Process Start(string image, AdministratorRestart.Request request, CancellationToken cancellation)
    {
        using var identity = WindowsIdentity.GetCurrent(TokenAccessLevels.Query);
        const int tokenLinkedToken = 19;
        if (!GetTokenInformation(identity.AccessToken, tokenLinkedToken, out var linked, IntPtr.Size, out _))
            throw new Win32Exception(Marshal.GetLastPInvokeError());
        using var token = new SafeAccessTokenHandle(linked);
        using var standard = new WindowsIdentity(linked);
        if (standard.User != identity.User || new WindowsPrincipal(standard).IsInRole(WindowsBuiltInRole.Administrator))
            throw new InvalidOperationException("Missing standard token for this user.");
        var command = new StringBuilder($"\"{image}\" {HostArgument} {AdministratorRestart.Encode(request)}");
        var startup = new StartupInfo { Size = Marshal.SizeOf<StartupInfo>() };
        cancellation.ThrowIfCancellationRequested();
        if (!CreateProcessWithTokenW(token, 0, image, command, 0, 0, Path.GetDirectoryName(image)!, ref startup, out var info))
            throw new Win32Exception(Marshal.GetLastPInvokeError());
        using var process = new SafeProcessHandle(info.Process, ownsHandle: true);
        using var thread = new SafeWaitHandle(info.Thread, ownsHandle: true);
        return Process.GetProcessById(info.ProcessId);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo
    {
        public int Size;
        public nint Reserved, Desktop, Title;
        public int X, Y, Width, Height, Columns, Rows, Fill, Flags;
        public short Show, ReservedSize;
        public nint ReservedData, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInfo
    {
        public nint Process, Thread;
        public int ProcessId, ThreadId;
    }

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool GetTokenInformation(SafeAccessTokenHandle token, int kind, out nint value, int size, out int length);

    [DllImport("advapi32.dll", ExactSpelling = true, CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateProcessWithTokenW(SafeAccessTokenHandle token, int logonFlags, string application,
        StringBuilder command, int flags, nint environment, string directory, ref StartupInfo startup, out ProcessInfo info);
}
