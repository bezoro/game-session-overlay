# Session controls

Open the panel over your game to switch windows, adjust audio or reach your libraries. It works on Windows 11 with an XInput controller connected to the PC or supplied by an Apollo stream. Apollo does not need to be running for local use.

## First run

1. Download **GameSessionOverlay-testing-Setup.exe** from [Releases](https://github.com/bezoro/game-session-overlay/releases). If an older instance is running, exit it from the tray.
2. Run the Game Session Overlay Setup. Velopack installs the app, creates shortcuts and adds the Windows uninstall entry.
3. In **System**, choose the monitor, panel side and interface scale. Select the Playnite folder if you use it. Choose **Save** to keep the changes.

At the next Windows sign-in, the overlay starts hidden. A short press of **Guide**, the illuminated Xbox button in the middle of the controller, opens the panel when released. You can also double-click the tray icon or choose **Open overlay** from its context menu.

## Controller navigation

The overlay checks controller charge in the background and requests a Windows notification when the battery is low. It warns at 20% or below when an actual percentage is available, or when XInput reports Low. A critical warning may follow at 5% or Empty. Charging, wired and unknown batteries do not trigger alerts. Apollo must expose battery information for streaming alerts to work. Windows notification settings and Do Not Disturb control whether and where the notification appears.

| Control | Action |
| --- | --- |
| D-pad or left stick | Move selection |
| A | Activate the selected action |
| B | Go back; hide the panel from Session |
| LB / RB | Switch tabs |
| X | Open window options in Session and Apps |
| Y on the game card | Open Steam Overlay when supported |
| Guide | Open or hide the panel |
| Left / right on a volume control | Adjust in 5% steps |

Release the buttons and sticks when returning to the game. The panel waits for release before handing focus back. If direction and A arrive together, only the selection changes; press A again to activate it.

Select the **game card** and press **A** to return. The card shows the available Xbox controls. **Y** opens Steam Overlay and appears dimmed when unavailable. On a keyboard, press Y with the card selected. **X** opens options for that window, including its audio, minimize, maximize or restore, details and close. To close, choose **Close window…**, then select **Close window** in the confirmation. **Cancel** is selected first. Press **B** or **Esc** to go back.

If Windows blocks the request because the app runs as administrator, it may ask you to approve closing that window. The overlay keeps running in standard mode. The app can still ask you to save before it closes.

Controller input may still reach the game while the panel is open. Foreground focus does not block every other application's controller reads. Pause the game before navigating if an unintended action could disrupt play.

## Set up your TV

In **System**, start with automatic monitor selection. It follows the active window; when opened from the tray, it tries the preserved session window. Choose a specific monitor to keep the panel on Apollo's virtual display or another screen.

Increase the scale until titles are readable from your usual seat. The panel scrolls when space is limited. A clear outline and a soft repeating highlight identify the selected control. Activating a control adds a brief press highlight. Windows animation restrictions and high contrast are respected.

In **Customize quick access**, keep the actions you use and put frequent actions first. Sounds and vibration are separate opt-ins, both off by default. Changes persist only after **Save**; **Discard** restores the saved settings.

Use **Test feedback** in System to try the enabled channels. Confirming, going back and attempting an unavailable action have distinct sounds and short controller pulses. Moving the selection does not vibrate the controller. A completion sound follows a verified result. Separate text and symbols distinguish pending, completed and uncertain outcomes.

Use **Output** on the Session page to adjust the PC's volume, or open **Audio** for more controls. Application audio in window options affects the identified audio sessions of that process.

**Appearance** offers warm charcoal, amber and off-white defaults, presets, and separate dark/light color palettes. Edit colors with RGB controls or local hexadecimal entry. **Keep color** adds the edit to the draft; **Save colors** persists it without saving unrelated settings changes. Unsafe intermediate colors remain editable while navigation keeps its last readable palette. Windows high contrast uses system colors.

## Update and restore an earlier version

The version appears in the header and in **System → Version and updates**. Build and commit identifiers distinguish the changes being tested.

1. Choose **Testing** for approved preview builds or **Stable** for releases from the main branch.
2. The repository is public. No GitHub account connection or token is required.
3. Choose **Check for updates**, select a version and read its changes.
4. Choose **Download update**. B / Esc cancels preparation without changing the installed version.
5. After verification, save or discard pending settings and choose **Install and restart**.

Earlier packages are preserved in a history folder separate from Velopack's cache. Restoration is an explicit choice; there is no automatic application-health rollback.

Use the earlier-version list to select a local build and confirm **Restore and restart**. This path works offline. Compatible settings preserved for that version are restored too. Local history lists versions that ran and had their package preserved.

Updates are published after their configured checks, without replacing earlier releases. An installation lacking the updater needs the current Setup once; after that, update navigation works with the controller and without authentication. See [update details](docs/updates.md).

## Troubleshooting

| Situation | What to try |
| --- | --- |
| Guide does not open the panel | Open it from the tray, check Guide in System, and release a short press within the configured limit. Guide polling is experimental. |
| Steam or Game Bar opens too | Disable their Guide-button activation settings. |
| Windows refuses overlay focus | The failed opening hides instead of leaving an unusable panel over the game. Open it again from the tray. For an elevated game, use **Restart as administrator** and approve Windows consent. |
| Panel does not appear over the game | Try borderless windowed mode. Exclusive fullscreen is not guaranteed. |
| Panel appears on the wrong screen | Choose the monitor in System and save. Recheck after adding or removing displays. |
| Playnite is not found | In System, browse drives and folders to its installation, select the offered Playnite folder and save. |
| An action result is uncertain | Use **Read** to inspect the full result and check the window before retrying. |

Mouse and keyboard are supported: click actions and tabs, use the wheel to scroll, arrows to navigate, Tab/Shift+Tab to move between actions, Enter/Space to select and Esc to go back or hide. Detail readers return to actions with Tab/Shift+Tab. On the Guide-limit control, Tab enters the slider and arrows adjust it. Prompts follow the last deliberate input source.

During focus recovery, navigation does not execute the action beneath it. Release and select again after focus is confirmed. To exit, open the tray menu and choose **Exit**.

The installation also includes a [CLI for agents and terminals](docs/cli.md) to query versions, update and restore preserved builds.

## Startup and removal

Normal startup does not require administrator privileges. Toggle **Start with Windows** in System, or disable it under **Windows Settings → Apps → Startup**. If you move the app folder, run it once from the new location to refresh its existing registration.

If Windows prevents the overlay from taking focus over an elevated game, **Restart as administrator** requests Windows consent for this session only. After an approved restart, **Administrator startup** separately configures the current user's highest-privilege startup task. Startup Off and Windows opt-outs remain respected. Elevation does not isolate controller input.

The installed `startup-task.ps1` is also available for explicit administrative setup. From PowerShell running as the intended user with administrator privileges, run `./startup-task.ps1 -Action Install` in the permanent installation folder. `./startup-task.ps1 -Action Uninstall` removes that task and disables its startup. Test the real sign-in session after configuring it.

To uninstall, exit from the tray and use **Windows Settings → Apps → Game Session Overlay → Uninstall**. Remove an elevated startup task if one remains. Settings and logs remain in `%LOCALAPPDATA%\Bezoro\GameSessionOverlay` until you delete them.

Known limits are documented in the [physical validation checklist](docs/pilot-checklist.md) and [controller focus and isolation](docs/controller-isolation.md). Build and diagnostic information is in the [README](README.md).

## Temporary administrator mode

If Windows refuses focus over an elevated game, a short Guide press can open Windows administrator approval. This also covers protected apps when Windows denies both input attachment and a privilege check. Rejecting the request keeps the standard overlay running. A shield by the version identifies administrator mode. A separate shield on the card means the selected app's elevation was verified.

To leave administrator mode, select the session card, press Left, then A on **Return to standard mode**. The same action is available in System and the tray. If a monitored app is still running as administrator, press A again to switch or B to stay in administrator mode. You may need Windows approval to reopen the overlay over that app. Only the overlay restarts. Save or discard drafts first. The switch does not change your Windows startup preference. When the last monitored elevated app exits, a tray reminder offers the shortcut. If Windows cannot verify a standard session, the elevated instance stays open.
