using System.Windows.Interop;

namespace ApolloOverlay;

public partial class MainWindow
{
    internal Func<OverlayInputContext>? InputContextReader
    {
        private get;
        set;
    }
    private OverlayInputContext InputContext => InputContextReader?.Invoke() ?? new(focusConfirmed, IsVisible, IsActive, OwnForeground, ownedDialog, exiting);
    internal Func<nint> FocusForeground
    {
        private get;
        set;
    } = Native.GetForegroundWindow;
    internal Func<nint, bool> FocusRequest
    {
        private get;
        set;
    } = Native.SetForegroundWindow;
    internal Func<nint, nint, CancellationToken, Task<bool>>? FocusFallbackRequest
    {
        private get;
        set;
    }
    internal Func<nint, nint, CancellationToken, Task<bool>>? FocusAcquisitionRequest
    {
        private get; set;
    }

    private readonly IsolatedWindowActivation? nativeActivation;
    private CancellationTokenSource? activationCancellation;
    internal Func<Task>? RefreshFocusFixture
    {
        private get;
        set;
    }
    internal Task OpeningTask
    {
        get;
        private set;
    } = Task.CompletedTask;

    private long focusCycle;
    private bool focusConfirmed, navigationKeysArmed = true;
    internal void Toggle() => Toggle(false);
    private void Toggle(bool trustedDismiss) => RunSemanticCommand("overlay-toggle", () => ToggleCore(trustedDismiss));
    private void ToggleCore(bool trustedDismiss)
    {
        if (updateBusy)
        {
            CancelUpdateInteraction();
            if (!IsVisible && !updateCommitting)
                OpeningTask = OpenPanelCore();
            return;
        }

        CancelSteamOwner("Reopen requested; no new shortcut sent.");
        if (busy && steamOwner is null)
        {
            effectCancellation?.Cancel();
            return;
        }

        if (fadingOut)
            OpenPanel();
        else if (IsVisible)
            HidePanel(true, trustedDismiss);
        else if (!TransitionPending)
            OpenPanel(fromGuide: trustedDismiss);
    }

    internal void OpenPanel() => OpenPanel(fromGuide: false);

    private void OpenPanel(bool fromGuide)
    {
        if (!diagnostic && !Controller.Platform.IsPreview)
            ShowUpdateRecoveryNotice();
        CancelSteamOwner("Panel reopened; previous request cancelled.");
        if (exiting || closeRequested)
            return;
        if (updateBusy && !updateCommitting)
        {
            OpeningTask = OpenPanelCore();
            return;
        }

        if (busy && steamOwner is null)
        {
            if (effectCancellation is not null)
            {
                effectCancellation.Cancel();
                if (!IsVisible || fadingOut)
                    OpeningTask = OpenPanelCore();
                else
                    FeedbackText("Request cancelled; waiting for the result.");
            }

            return;
        }

        OpeningTask = OpenPanelCore(fromGuide);
    }

    private async Task OpenPanelCore(bool fromGuide = false)
    {
        using var command = BeginCommand("overlay-open");
        var foreground = FocusForeground();
        var wasVisible = IsVisible;
        var captureActivation = !wasVisible || foreground != new WindowInteropHelper(this).Handle;
        var reversingFade = fadingOut && wasVisible && IsActive && OwnForeground;
        var interruptedOpacity = reversingFade ? Math.Clamp(Opacity, 0, 1) : 0;
        fadeGeneration++;
        fadingOut = false;
        CancelOpenAnimation();
        RevokeFocus("request");
        if (reversingFade)
            Opacity = interruptedOpacity;
        var cycle = focusCycle;
        CancelHandoff();
        CancelCloseConfirmation();
        input.Cancel();
        if (captureActivation)
        {
            activeDisplayId = ActiveDisplay.Capture(foreground, new WindowInteropHelper(this).Handle, WindowDisplayReader, CursorDisplayReader);
            Controller.CaptureReturn();
        }
        opening = true;
        try
        {
            if (captureActivation)
            {
                if (!wasVisible)
                    TraceFocus("show-start", ResultKind.Requested);
                Place();
                if (!wasVisible)
                {
                    PrepareOpenAnimation();
                    Show();
                    TraceFocus("show-ready", ResultKind.Completed);
                }
            }
        }
        finally
        {
            opening = false;
        }

        if (captureActivation)
            _ = ResolveOpeningCard(cycle, placedDisplayId);

        UpdatePolling();
        TraceFocus("audio-start", ResultKind.Requested);
        audio.SetVisible(!Controller.Platform.IsPreview);
        TraceFocus("audio-observation-scheduled", ResultKind.Requested);
        TraceFocus("rows-start", ResultKind.Requested);
        RefreshRows();
        TraceFocus("rows-ready", ResultKind.Completed);
        var acquired = await AcquireFocus(cycle, foreground, command, fromGuide && !wasVisible);
        // Refusal is recorded before hiding revokes this cycle. Remaining false
        // results represent a cancelled or replaced opening.
        command?.Complete(acquired ? ResultKind.Completed : ResultKind.Cancelled,
            acquired ? "foreground-confirmed" : "opening-cancelled");
        if (!acquired)
            return;
        if (captureActivation)
            _ = WatchElevatedApp(Controller.ReturnTarget);
        try
        {
            await (RefreshFocusFixture?.Invoke() ?? Controller.Refresh());
            if (!CurrentCycle(cycle))
                return;
            TraceFocus("refresh", ResultKind.Completed);
            if (!ValidateNavigationOwnership())
                return;
            Place();
            RefreshRows();
            SetSelection();
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception e) when (e is InvalidOperationException or System.ComponentModel.Win32Exception)
        {
            LogCommandResult("refresh-windows", ResultKind.Failed, "refresh-after-open-failed", e);
            if (CurrentCycle(cycle))
                FeedbackText("Could not refresh windows. Try opening again from the tray.");
        }
    }

    private async Task ResolveOpeningCard(long cycle, string? displayId)
    {
        var profileKeys = sessionProfiles.Items.Select(profile => profile.GameKey).OfType<string>().ToHashSet(StringComparer.OrdinalIgnoreCase);
        await Controller.ResolveCardTarget(displayId, profileKeys);
        if (CurrentCycle(cycle))
            RefreshRows();
    }

    private bool CurrentCycle(long cycle) => cycle == focusCycle && !exiting && IsVisible;
    private bool OwnForeground => FocusForeground() == new WindowInteropHelper(this).Handle;

    private bool PreserveEffectOnDeactivation()
    {
        var cancellation = effectCancellation;
        var target = effectFocusTarget;
        if (cancellation is null || target is null || cancellation.IsCancellationRequested || !EffectTargetValid(target))
            return false;
        var foreground = FocusForeground();
        if (foreground == target.Handle)
        {
            effectFocusTransferred = true;
            return true;
        }
        if (effectFocusTransferred || foreground != 0 && foreground != new WindowInteropHelper(this).Handle)
            return false;

        // Synchronous activation can deliver WPF Deactivated before Win32 updates foreground.
        // Observe once after that native call unwinds; this never authorizes input dispatch.
        Dispatcher.InvokeAsync(() =>
        {
            if (effectCancellation != cancellation || cancellation.IsCancellationRequested)
                return;
            if (FocusForeground() == target.Handle && EffectTargetValid(target))
            {
                effectFocusTransferred = true;
                UpdatePolling();
            }
            else
                cancellation.Cancel();
        });
        return true;
    }

    private void TraceFocus(string checkpoint, ResultKind kind, string detail = "")
    {
        if (!CommandLoggingEnabled)
            return;
        var actual = FocusForeground();
        var window = new WindowInteropHelper(this).Handle;
        Controller.Diagnostics.Log($"focus/{focusCycle}/{checkpoint}/foreground={actual == window}/active={IsActive}/actual=0x{actual:X}/window=0x{window:X}{detail}", kind);
    }

    private void RevokeFocus(string reason, bool supersede = true)
    {
        ResetControllerBadge();
        StopSelectionMotion();
        foreach (var entry in entries)
            InteractionMotion.Stop(entry.Button);
        activationCancellation?.Cancel();
        SuspendSessionFeatures();
        CancelPlayniteScan();
        feedbackService.Suspend();
        applicationAudio.Suspend();
        audioGeneration++;
        audioTarget = null;
        nextBatteryRead = 0;
        CancelOpenAnimation();
        if (supersede)
            focusCycle++;
        focusConfirmed = false;
        navigationKeysArmed = false;
        input.Cancel();
        CancelCloseConfirmation();
        TraceFocus(reason, ResultKind.Cancelled);
    }

    internal bool NavigationAllowed => InputContext.AllowsNavigation;

    // Input and operation boundaries explicitly revoke an obsolete admission.
    // Rendering can inspect NavigationAllowed without cancelling work or rebuilding rows.
    private bool ValidateNavigationOwnership()
    {
        var context = InputContext;
        if (context.Confirmed && context.Visible && !context.OwnedDialog && !context.Exiting
            && (!context.Active || !context.OwnForeground))
        {
            RevokeFocus("lost");
            FeedbackFocusUnavailable("Window focus lost.");
            return false;
        }
        return context.AllowsNavigation;
    }

    private async Task<bool> AcquireFocus(long cycle, nint foreground, CommandLogOperation? command = null, bool guideOpening = false)
    {
        if (!CurrentCycle(cycle) || ownedDialog)
            return false;
        using var activation = new CancellationTokenSource();
        activationCancellation = activation;
        var needsReveal = Opacity < 1 || !IsActive || !OwnForeground;
        var revealFrom = IsActive && OwnForeground ? Math.Clamp(Opacity, 0, 1) : 0;
        opening = true;
        if (needsReveal)
            PrepareOpenAnimation();
        try
        {
            var window = new WindowInteropHelper(this).Handle;
            var activated = false;
            var requested = false;
            var accessDenied = false;
            var openingThread = Native.GetWindowThreadProcessId(foreground, out var openingPid);
            if (FocusAcquisitionRequest is not null || nativeActivation is not null)
            {
                TraceFocus("isolated-request", ResultKind.Requested);
                requested = OwnForeground || (FocusAcquisitionRequest is { } isolated
                    ? await isolated(window, foreground, activation.Token)
                    : await nativeActivation!.RequestAsync(window, foreground, activation.Token, onAccessDenied: () => accessDenied = true));
            }
            else
            {
                activated = Activate();
                requested = FocusRequest(window);
            }

            // An accepted request can still be awaiting delivery to WPF. Observe it
            // before deciding whether this explicit opening needs the broker.
            if (requested && !OwnForeground)
                await Task.Delay(50, activation.Token);
            if (!CurrentCycle(cycle) || ownedDialog || activation.IsCancellationRequested)
                return false;
            if (FocusAcquisitionRequest is null && nativeActivation is null && !OwnForeground && FocusForeground() == foreground && FocusFallbackRequest is { } fallback)
            {
                requested = await fallback(new WindowInteropHelper(this).Handle, foreground, activation.Token);
                if (!CurrentCycle(cycle) || ownedDialog || activation.IsCancellationRequested)
                    return false;
            }

            TraceFocus("request-native", ResultKind.Requested, $"/activate={activated}/request={requested}");
            for (var attempt = 0; attempt <= 6; attempt++)
            {
                if (!CurrentCycle(cycle) || ownedDialog || activation.IsCancellationRequested)
                    return false;
                if (IsActive && OwnForeground)
                {
                    focusConfirmed = true;
                    navigationKeysArmed = heldKeys.Count == 0 && PhysicalKeysNeutral();
                    input.Cancel();
                    UpdateHints();
                    TrackApplicationAudio();
                    ResumeSessionFeatures();
                    TraceFocus("confirmed", ResultKind.Completed);
                    command?.Complete(ResultKind.Completed, "foreground-confirmed");
                    FeedbackText("Panel ready. Navigate with your preferred input.");
                    if (needsReveal)
                        AnimateOpen(revealFrom);
                    return true;
                }

                // A native return value is not the final foreground observation: WPF or
                // Windows can complete the explicit activation on a later dispatcher turn.
                if (attempt == 6)
                {
                    TraceFocus("unconfirmed", requested ? ResultKind.Unknown : ResultKind.Failed);
                    command?.Complete(requested ? ResultKind.Unknown : ResultKind.Failed, "foreground-not-confirmed");
                    var refusal = ForegroundPrivilege.Inspect(FocusForeground());
                    LogCommandResult("focus/refused/" + refusal.Diagnostic, ResultKind.Unavailable, "foreground-refused");
                    FeedbackFocusUnavailable(refusal.Message);
                    // An unusable panel must not cover a game while its input still
                    // belongs to that game. A later explicit opening gets a fresh attempt.
                    HideNow(false, immediate: true);
                    var sameWindow = foreground != 0 && openingThread != 0 && FocusForeground() == foreground
                        && Native.GetWindowThreadProcessId(foreground, out var pid) == openingThread && pid == openingPid;
                    if (refusal.ShouldOfferRestart(guideOpening, sameWindow, accessDenied) && !diagnostic && !Controller.Platform.IsPreview
                        && !administratorMode)
                        BeginAdministratorRestart(fromTray: true);
                    else
                        tray?.NotifyResult(refusal.Message);
                    return false;
                }

                await Task.Delay(50, activation.Token);
            }

            return false;
        }
        catch (OperationCanceledException) when (activation.IsCancellationRequested)
        {
            return false;
        }
        finally
        {
            if (ReferenceEquals(activationCancellation, activation))
            {
                activationCancellation = null;
                opening = false;
            }
        }
    }

    private bool CanRecoverLocalFocus => !focusConfirmed && IsVisible && IsActive && OwnForeground && !ownedDialog && !Confirming && !TransitionPending && !busy && !opening && !exiting && !closeRequested;
}
