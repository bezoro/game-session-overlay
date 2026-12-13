using System.Windows;
using System.Windows.Automation;

namespace ApolloOverlay;

public partial class MainWindow
{
    internal Action<string>? ResultNotificationRequest
    {
        private get;
        set;
    }

    private long operationGeneration;
    private bool closePending;
    private bool closeControllerReleased;
    private int closeControllerConnections;
    private int? dispatchSource;
    private CancellationTokenSource? pending;
    private CancellationTokenSource? effectCancellation;
    private WindowRef? effectFocusTarget;
    private bool effectFocusTransferred;
    private int effectPadConnections, effectGuideConnections;
    internal Func<PadFrame[]>? EffectFramesFixture
    {
        private get;
        set;
    }

    private bool EffectTargetValid(WindowRef target) => Controller.Platform.Valid(target) || Controller.Platform.CanSteamMenu(target);
    private bool EffectInputsNeutral(IReadOnlyList<PadFrame> frames)
    {
        if (frames.Count != 4
            || frames.Any(f => f.ReadFailed
            || f.Connected
            && (f.Buttons != 0
            || Math.Abs((int)f.X) >= Controller.Settings.Deadzone * 2 / 3
            || Math.Abs((int)f.Y) >= Controller.Settings.Deadzone * 2 / 3
            || Math.Abs((int)f.RX) >= Controller.Settings.Deadzone * 2 / 3
            || Math.Abs((int)f.RY) >= Controller.Settings.Deadzone * 2 / 3
            || f.LT >= 30
            || f.RT >= 30)))
            return false;
        var connected = 0;
        for (var i = 0; i < frames.Count; i++)
            if (frames[i].Connected)
                connected |= 1 << i;
        if ((effectPadConnections & ~connected) != 0)
            return false;
        effectPadConnections |= connected;
        if (guideBackend is { Active: true } backend)
        {
            if (!backend.SnapshotValid || backend.Held || (effectGuideConnections & ~backend.Connections) != 0)
                return false;
            effectGuideConnections |= backend.Connections;
        }
        else if (effectGuideConnections != 0)
            return false;
        return PhysicalKeysNeutral();
    }

    private void CancelCloseConfirmation()
    {
        nextConfirmationScroll = 0;
        closeControllerReleased = false;
        closeControllerConnections = 0;
        var restore = view.Current.Route == OverlayRoute.Confirmation;
        HeaderArea.Visibility = Visibility.Visible;
        TabArea.Visibility = Visibility.Visible;
        ConfirmPanel.Visibility = Visibility.Collapsed;
        ContentScroll.Visibility = Visibility.Visible;
        if (restore && view.Back())
        {
            SyncView();
            RefreshRows();
            ContentScroll.ScrollToVerticalOffset(view.Current.ScrollOffset);
            SetSelection();
        }

        UpdatePersistentState();
        UpdateHints();
    }

    internal bool Confirming => view.Current.Route == OverlayRoute.Confirmation;
    internal WindowRef? CloseTarget => Confirming ? view.Current.Target : null;

    internal void Confirm(WindowRef target)
    {
        if (busy || Confirming || TransitionPending || exiting || closeRequested)
            return;
        if (!target.CanClose || !Controller.Platform.Valid(target))
        {
            FeedbackText("Window protected or identity changed; closing blocked.");
            return;
        }

        ShowConfirmation(target, target.Title);
    }

    internal void ConfirmStandardMode(IReadOnlyList<WindowRef> games)
    {
        if (games.Count == 0)
            return;
        ShowConfirmation(null, games.Count == 1 ? games[0].Title : $"{games.Count} elevated apps");
    }

    private void ShowConfirmation(WindowRef? target, string title)
    {
        var standard = target is null;
        var acceptId = standard ? "confirm-standard" : "confirm-close";
        var acceptText = standard ? "Switch mode" : "Close window";
        SaveView();
        view.Open(new(OverlayRoute.Confirmation, target, standard ? acceptId : "confirm-cancel"));
        SyncView();
        closeControllerReleased = false;
        closeControllerConnections = controllerMask;
        entries.Clear();
        RegisterFixed("confirm-cancel", CancelCloseButton, Back, true, standard ? "Stay in administrator mode" : "Keep this window open");
        RegisterFixed(acceptId, ConfirmCloseButton, CommitCloseConfirmation, true, standard ? "Return to standard mode" : "Request closing this window");
        ConfirmationHeading.Text = standard ? "Return to standard mode?" : "Close this window?";
        ConfirmationWarning.Text = standard
            ? "Elevated apps will stay open. You may need Windows approval to open the overlay again."
            : "Unsaved work may be lost.";
        ConfirmCloseButton.Content = new IconLabel(this, standard ? "standard-restart" : "confirm-close", acceptText);
        ConfirmCloseButton.SetResourceReference(ForegroundProperty, standard ? "TextFillColorPrimaryBrush" : "SystemFillColorCriticalBrush");
        AutomationProperties.SetName(ConfirmCloseButton, acceptText);
        AutomationProperties.SetName(CancelCloseButton, standard ? "Stay in administrator mode" : "Cancel closing");
        HeaderArea.Visibility = Visibility.Collapsed;
        TabArea.Visibility = Visibility.Collapsed;
        ConfirmTarget.Text = title;
        ConfirmTarget.ToolTip = title;
        AutomationProperties.SetName(ConfirmTarget, title);
        ContentScroll.Visibility = Visibility.Collapsed;
        ConfirmPanel.Visibility = Visibility.Visible;
        ConfirmScroll.ScrollToTop();
        FeedbackText("");
        UpdatePersistentState();
        UpdateHints();
        SetSelection();
    }

    private void CommitCloseConfirmation()
    {
        var target = CloseTarget;
        if (!Confirming || (target is null && navigation.Id != "confirm-standard")
            || dispatchSource is null
            || dispatchSource == -1 && !CloseKeysReleased()
            || busy || TransitionPending || !ValidateNavigationOwnership())
            return;

        var activatingSlot = dispatchSource > 0 ? dispatchSource - 1 : null;
        var frames = ReadControllerFrames();
        if (!CloseControllerAvailable(frames))
            return;
        for (var slot = 0; slot < frames.Length; slot++)
            if (frames[slot].Buttons.HasFlag(PadButtons.A) != (slot == activatingSlot))
                return;

        // Remove the confirmation before dispatch so a re-entrant activation cannot send twice.
        CancelCloseConfirmation();
        if (target is null)
            BeginAdministratorRestart(fromTray: false, confirmed: true);
        else
            OperationTask = RunClose(target);
    }

    private async Task RunClose(WindowRef target)
    {
        if (busy || exiting)
            return;
        using var command = BeginCommand("close", target);
        Exception? commandError = null;
        long? consentCycle = null;
        busy = true;
        closePending = true;
        using var request = new CancellationTokenSource();
        pending = request;
        RetainOperation("Pending", "Waiting for the window to close…", "close", target);
        bool PrepareForConsent()
        {
            if (exiting || closeRequested || !IsVisible || !IsActive || !OwnForeground || request.IsCancellationRequested)
                return false;
            consentCycle = focusCycle;
            ownedDialog = true;
            RevokeFocus("administrator-close", supersede: false);
            return true;
        }

        ActionResult result;
        try
        {
            result = !target.CanClose || !Controller.Platform.Valid(target) || !ValidateNavigationOwnership() || closeRequested
                ? new(ResultKind.Unavailable, "Window unavailable or focus changed. No close request was sent.")
                : await Controller.Platform.CloseConfirmed(target, request.Token, PrepareForConsent);
        }
        catch (OperationCanceledException)
        {
            result = new(ResultKind.Unknown, "Observation interrupted after sending. Check the window and any save dialogs.");
        }
        catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            commandError = e;
            result = new(ResultKind.Failed, "Could not request closing.");
        }
        finally
        {
            pending = null;
            if (consentCycle.HasValue)
                ownedDialog = false;
            closePending = false;
            busy = false;
        }

        command?.Complete(result.Kind, "window-close-result", commandError);
        if (exiting)
            return;
        if (consentCycle is { } cycle && CurrentCycle(cycle) && !closeRequested)
        {
            if (IsActive && OwnForeground)
                await AcquireFocus(cycle, FocusForeground());
            else
                // Consent can return directly to the game, without another Deactivated event.
                HideNow(false, immediate: true);
        }
        if (exiting)
            return;
        RecordOperationResult(result, "close", target,
            dispatched: result.Kind is ResultKind.Requested or ResultKind.Unknown or ResultKind.Completed or ResultKind.Simulated);
        try
        {
            await Controller.Refresh();
            if (!exiting)
                RefreshRows();
        }
        catch (OperationCanceledException)
        {
        }
    }

    private void RecordResult(ActionResult result, string action, WindowRef? target = null) =>
        RecordOperationResult(result, action, target, dispatched: true);

    private void RecordOperationResult(ActionResult result, string action, WindowRef? target, bool dispatched)
    {
        RetainOperation(result.ToString().Split(" · ")[0], result.Message, action, target, dispatched, result.Summary);
        FeedbackText(result.ToString());
        if (result.Kind == ResultKind.Completed)
            RequestCue(FeedbackCue.Completion);
        else if (result.Kind is ResultKind.Failed or ResultKind.Unknown or ResultKind.Partial or ResultKind.Unavailable)
            RequestCue(FeedbackCue.Unavailable);
        if (!IsVisible && result.Kind is ResultKind.Failed or ResultKind.Unknown or ResultKind.Partial or ResultKind.Unavailable or ResultKind.Cancelled)
            RequestResultNotification(result.ToString());
    }

    private void RequestResultNotification(string message)
    {
        if (exiting)
            return;
        if (ResultNotificationRequest is { } request)
        {
            request(message);
            return;
        }

        if (!diagnostic && !Controller.Platform.IsPreview)
            tray?.NotifyResult(message);
    }

    private void RunEffect(Func<Task<ActionResult>> effect, Func<bool>? valid = null) => RunEffect((_, _) => effect(), valid);
    private void RunEffect(Func<CancellationToken, Func<bool>, Task<ActionResult>> effect, Func<bool>? valid = null, WindowRef? focusTarget = null)
    {
        var action = navigation.Id;
        var target = action == "session-card" ? Controller.Session.CardTarget : view.Current.Target ?? Controller.Session.Anchor;
        QueueHandoff(() => OperationTask = BeginEffectCore(effect, action, target, focusTarget), valid);
    }

    internal Task OperationTask
    {
        get;
        private set;
    } = Task.CompletedTask;

    private async Task BeginEffectCore(Func<CancellationToken, Func<bool>, Task<ActionResult>> effect, string action, WindowRef? target, WindowRef? focusTarget)
    {
        if (busy || exiting)
            return;
        using var command = BeginCommand(action, target);
        Exception? commandError = null;
        busy = true;
        input.Cancel();
        using var cancellation = new CancellationTokenSource();
        effectCancellation = cancellation;
        effectFocusTarget = focusTarget;
        effectFocusTransferred = false;
        effectPadConnections = 0;
        effectGuideConnections = 0;
        if (lastInputSample is { } baseline)
        {
            for (var i = 0; i < Math.Min(4, baseline.Pads.Count); i++)
                if (baseline.Pads[i].Connected)
                    effectPadConnections |= 1 << i;
            effectGuideConnections = baseline.GuideConnections;
        }

        bool Continuing()
        {
            if (exiting || closeRequested || cancellation.IsCancellationRequested)
                return false;
            var context = InputContext;
            var own = context.Confirmed && context.Visible && context.Active && context.OwnForeground && !context.OwnedDialog;
            var targetForeground = focusTarget is not null && FocusForeground() == focusTarget.Handle && EffectTargetValid(focusTarget);
            if (effectFocusTransferred && !targetForeground)
            {
                cancellation.Cancel();
                return false;
            }

            if (!own && !targetForeground)
            {
                cancellation.Cancel();
                return false;
            }

            if (!own && targetForeground && !effectFocusTransferred)
            {
                effectFocusTransferred = true;
                UpdatePolling();
            }

            guideBackend?.PollForOverlay(IsVisible, focusCycle, Environment.TickCount64, Controller.Settings.GuideOpenMaxHoldMs);
            if (!EffectInputsNeutral(EffectFramesFixture?.Invoke() ?? Enumerable.Range(0, 4).Select(i => Native.ReadPad((uint)i)).ToArray()))
            {
                cancellation.Cancel();
                return false;
            }

            return true;
        }

        RetainOperation("Pending", "Request sent; waiting for the result.", action, target, true);
        ActionResult result;
        var dispatched = false;
        try
        {
            if (action == "taskview")
            {
                if (!Continuing())
                    throw new OperationCanceledException(cancellation.Token);
                HideNow(false, preserveEffect: true, immediate: true);
                if (IsVisible)
                    throw new InvalidOperationException("The panel could not be hidden before opening Task View.");
            }
            dispatched = true;
            result = await effect(cancellation.Token, Continuing);
        }
        catch (OperationCanceledException)
        {
            result = dispatched
                ? new(ResultKind.Unknown, "Observation interrupted; check the app before trying again.")
                : new(ResultKind.Cancelled, "Cancelled before sending; no external command was sent.");
        }
        catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            commandError = e;
            result = new(ResultKind.Failed, "The request could not be completed.");
        }
        finally
        {
            effectCancellation = null;
            effectFocusTarget = null;
            effectFocusTransferred = false;
            busy = false;
        }

        command?.Complete(result.Kind, "external-effect-result", commandError);
        if (exiting)
            return;
        RecordResult(result, action, target);
        if (!cancellation.IsCancellationRequested && result.Kind is (ResultKind.Requested or ResultKind.Completed or ResultKind.Simulated))
        {
            if (IsVisible)
                HideNow(false);
        }

        UpdatePolling();
        UpdatePersistentState();
    }

    private void OpenGameBar()
    {
        var target = Controller.Session.Anchor;
        if (target is null)
        {
            FeedbackText("No valid window for this shortcut.");
            return;
        }

        RunEffect((c, keep) => Controller.Platform.Shortcut(target, "Win+G", c, keep), () => Controller.Platform.Valid(target), target);
    }

    private void RunInPlace(WindowRef target, Func<CancellationToken, Task<ActionResult>> effect, string action, Func<bool>? stillCurrent = null) =>
        QueueHandoff(() => OperationTask = RunInPlaceCore(target, effect, action), () => Controller.Platform.Valid(target)
            && (stillCurrent?.Invoke() ?? (view.Current.Target ?? Controller.Session.Anchor)?.Same(target) == true));
    private async Task RunInPlaceCore(WindowRef target, Func<CancellationToken, Task<ActionResult>> effect, string action)
    {
        if (busy || exiting)
            return;
        using var command = BeginCommand(action, target);
        Exception? commandError = null;
        var generation = ++operationGeneration;
        busy = true;
        pending = new();
        RetainOperation("Pending", "Request sent; waiting for confirmation.", action, target, true);
        ActionResult result;
        try
        {
            result = await effect(pending.Token);
        }
        catch (OperationCanceledException)
        {
            result = new(ResultKind.Unknown, "Observation interrupted; the sent command cannot be undone. Check the app.");
        }
        catch (Exception error) when (error is InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            commandError = error;
            result = new(ResultKind.Failed, "Could not confirm the operation; there will be no automatic retry.");
        }
        finally
        {
            pending.Dispose();
            pending = null;
            busy = false;
        }

        command?.Complete(result.Kind, "in-place-effect-result", commandError);
        if (exiting || generation != operationGeneration)
            return;
        RecordResult(result, action, target);
        UpdatePersistentState();
    }

}
