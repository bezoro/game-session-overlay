using System.Diagnostics;
using System.Windows;
using ApolloOverlay.Automation;

namespace ApolloOverlay;

public partial class MainWindow
{
    private readonly bool administratorMode = AutomationPipeSecurity.Elevated();
    internal bool StandardModeRowFixture
    {
        private get; set;
    }
    private bool ShowStandardMode => diagnostic ? StandardModeRowFixture : administratorMode && !Controller.Platform.IsPreview;
    private readonly Dictionary<(int Pid, long Started), WindowRef> elevatedApps = [];
    private readonly CancellationTokenSource endMonitoring = new();
    private WindowRef? shieldTarget;

    private async Task UpdateGameShield(WindowRef? target)
    {
        if (diagnostic || Controller.Platform.IsPreview)
        {
            GameShield.Visibility = StandardModeRowFixture && target is not null ? Visibility.Visible : Visibility.Collapsed;
            return;
        }
        if (target is not null && target.Same(shieldTarget))
            return;
        shieldTarget = target;
        GameShield.Visibility = Visibility.Collapsed;
        if (target is null || target.Started <= 0)
            return;
        var elevated = await Task.Run(() => IsElevatedGame(target));
        if (elevated && !exiting && ReferenceEquals(shieldTarget, target) && Controller.CardTargetAvailable(target))
            GameShield.Visibility = Visibility.Visible;
    }

    private async Task WatchElevatedApp(WindowRef? target)
    {
        if (!administratorMode || diagnostic || Controller.Platform.IsPreview || target is null
            || !SessionTracker.PossibleGame(target) || target.Started <= 0
            || !elevatedApps.TryAdd((target.Pid, target.Started), target))
            return;
        var token = endMonitoring.Token;
        var ended = false;
        try
        {
            ended = await Task.Run(async () =>
            {
                using var process = Process.GetProcessById(target.Pid);
                if (process.StartTime.ToUniversalTime().Ticks != target.Started || !IsElevatedGame(target))
                    return false;
                await process.WaitForExitAsync(token);
                return true;
            }, token);
        }
        catch (Exception error) when (error is OperationCanceledException || AdministratorRestart.RestartError(error))
        {
            // Unknown identity or lifetime cannot establish a game exit.
        }
        finally
        {
            elevatedApps.Remove((target.Pid, target.Started));
        }
        if (ended && elevatedApps.Count == 0 && !token.IsCancellationRequested && !exiting && !closeRequested)
            tray?.NotifyInformation("Administrator mode is still on. Open the overlay and press Left on the game card to return to standard mode.");
    }

    private void AddStandardMode()
    {
        if (!ShowStandardMode)
            return;
        AddRow("standard-restart", "Return to standard mode",
            Controller.SettingsDirty ? "Save or discard your changes first" : "Administrator mode is on · Only the overlay will restart",
            () => BeginAdministratorRestart(fromTray: false), !Controller.SettingsDirty);
    }

    internal Task AdministratorRestartTask { get; private set; } = Task.CompletedTask;

    private void AddAdministratorMode(StartupStatus startup)
    {
        if (diagnostic || Controller.Platform.IsPreview)
        {
            AddRow("administrator-restart", "Restart as administrator", "Available outside preview · Windows approval is required", () => { }, false);
            return;
        }

        if (!administratorMode)
        {
            AddRow("administrator-restart", "Restart as administrator",
                Controller.SettingsDirty ? "Save or discard settings before restarting"
                    : "For elevated games · Windows approval required · this session only",
                () => BeginAdministratorRestart(fromTray: false), !Controller.SettingsDirty);
            return;
        }

        AddStandardMode();
        AddRow("administrator-startup", "Administrator startup · " + (startup.Elevated ? "On" : "Off"),
            startup.Available
                ? "Current session: administrator · " + (startup.Enabled ? "applies at the next sign-in" : "Windows startup remains off")
                : "Current session: administrator · install with Setup to remember this mode",
            () => StartSessionAction("administrator-startup", token => ApplyStartupChange(() => StartupRegistration.SetElevated(!startup.Elevated, token), token)),
            startup.Available && startupStatusFresh);
    }

    private void RestartAdministratorFromTray() => BeginAdministratorRestart(fromTray: true);

    private void BeginAdministratorRestart(bool fromTray, bool confirmed = false)
    {
        if (diagnostic || Controller.Platform.IsPreview || exiting || closeRequested)
            return;
        if (busy || updateBusy || updateCommitting || ownedDialog || TransitionPending || Confirming)
        {
            ReportAdministratorRestartBlocked("Finish or cancel the current operation before switching modes.");
            return;
        }
        if (Controller.SettingsDirty || view.Current.Route is OverlayRoute.ProfileEdit or OverlayRoute.Keyboard)
        {
            ReportAdministratorRestartBlocked("Save or discard your settings, profile or text draft before switching modes.");
            return;
        }

        if (!confirmed && !AdministratorRestartTask.IsCompleted)
            return;
        if (administratorMode && !confirmed)
        {
            var apps = elevatedApps.Values.ToList();
            if (Controller.Session.CardTarget is { } card && SessionTracker.PossibleGame(card) && Controller.CardTargetAvailable(card))
                apps.Add(card);
            var games = apps.DistinctBy(app => (app.Pid, app.Started)).ToArray();
            if (games.Length != 0)
            {
                AdministratorRestartTask = CheckStandardMode(games, fromTray);
                return;
            }
        }
        if (fromTray)
            AdministratorRestartTask = RestartAdministratorCore();
        else if (NavigationAllowed)
            QueueHandoff(() => AdministratorRestartTask = RestartAdministratorCore());
    }

    private async Task CheckStandardMode(WindowRef[] candidates, bool fromTray)
    {
        var cycle = focusCycle;
        var route = view.Current;
        var games = await Task.Run(() => candidates.Where(IsElevatedGame).ToArray());
        if (cycle != focusCycle || route != view.Current || exiting || closeRequested || busy || Confirming || TransitionPending)
            return;
        if (games.Length == 0)
        {
            BeginAdministratorRestart(fromTray, confirmed: true);
            return;
        }
        if (fromTray && !NavigationAllowed)
        {
            OpenPanel();
            await OpeningTask;
        }
        if (ValidateNavigationOwnership() && !busy && !TransitionPending && !Confirming && !ownedDialog && !exiting && !closeRequested)
            ConfirmStandardMode(games);
    }

    private static bool IsElevatedGame(WindowRef game)
    {
        try
        {
            var peer = AutomationPipeSecurity.ReadPeer(game.Pid);
            return peer.Started == game.Started && peer.Elevated
                && AutomationPipeSecurity.SameSession(AutomationPipeSecurity.Current(), peer);
        }
        catch (Exception error) when (AdministratorRestart.RestartError(error))
        {
            return false;
        }
    }

    private void ReportAdministratorRestartBlocked(string message)
    {
        FeedbackText(message);
        RequestCue(FeedbackCue.Unavailable);
        if (!NavigationAllowed)
            RequestResultNotification(message);
    }

    private async Task RestartAdministratorCore()
    {
        if (exiting || closeRequested || busy || ownedDialog || updateBusy || updateCommitting)
            return;
        var commandId = administratorMode ? "standard-restart" : "administrator-restart";
        using var command = BeginCommand(commandId);
        var visible = IsVisible;
        var generation = ++operationGeneration;
        using var request = new CancellationTokenSource();
        pending = request;
        busy = true;
        ownedDialog = true;
        RevokeFocus(commandId);
        var cycle = focusCycle;
        RetainOperation("Pending", administratorMode ? "Returning to standard mode…" : "Waiting for Windows administrator approval…", commandId);
        ActionResult result;
        try
        {
            result = administratorMode
                ? await StandardRestart.RequestAsync(request.Token, reason =>
                    Controller.Diagnostics.Commands.Record(commandId, ResultKind.Failed, "system", reason))
                : await AdministratorRestart.RequestAsync(request.Token);
            command?.Complete(result.Kind, commandId + "-result");
        }
        finally
        {
            if (ReferenceEquals(pending, request))
                pending = null;
            ownedDialog = false;
            busy = false;
        }

        if (exiting || generation != operationGeneration)
            return;
        if (result.Kind == ResultKind.Completed)
        {
            // The verified child waits for this process to exit before acquiring the singleton.
            Close();
            return;
        }

        RecordResult(result, commandId);
        if (!visible)
            RequestResultNotification(result.Message);
        if (visible && CurrentCycle(cycle))
        {
            var focus = AcquireFocus(cycle, FocusForeground());
            OpeningTask = focus;
            if (await focus && CurrentCycle(cycle))
            {
                RefreshRows();
                SetSelection();
            }
        }
    }
}
