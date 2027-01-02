# Game Session Overlay for Windows

Use PowerShell 7.4 or later and the repository SDK for versioned development builds. After building the web assets, run `./build-dev.ps1` for each commit. System → About and Windows product metadata use the same GitVersion core and short commit. Plain Cargo builds without a version stamp show an unversioned build.

Follow the [prioritized roadmap](PARITY.md#next-milestones), including [Mouse Mode](PARITY.md#mouse-mode) and the [gallery](PARITY.md#screenshot-gallery-by-game). See the [WPF reference checks](PARITY.md#wpf-reference-checks) for coverage and TV tests.

Version 1.0 ships the Rust/Tauri application and native automation tools only. It starts with its own settings. WPF settings and profiles are never read, converted or deleted. Build from this directory with Rust MSVC, Windows SDK, WebView2 and Node installed.

```powershell
dotnet tool restore
./verify.ps1
./target/debug/game-session-overlay.exe --demo
```

The verification script uses the pinned Rust toolchain, npm and Cargo lockfiles, production frontend, Chrome tests, Rust tests and Windows version checks. Use `-Release` for optimized binaries. Add `-OfflineCheck` on a machine with automation disabled to verify the CLI and the MCP handshake. `-ReportDirectory <path>` writes a compact JSON report. Add `-Screenshots` to include the three tabs. The Windows workflow supplies the existing build identity and keeps the native executables out of retained artifacts.

Choose **System → About** to [check published native versions](PACKAGING.md#check-or-change-a-version). Portable and elevated builds can browse releases. The installed app in standard mode can download and verify a version, then restart after confirmation.

See [Native Windows packages](PACKAGING.md) for local Setup validation, startup behavior and the isolated install, upgrade and rollback test.

The workspace also builds [gso.exe for the CLI and MCP](AUTOMATION.md). The standard native host accepts local commands only when started with `--automation`. Use the same output directory for both executables.

The browser checks use installed Chrome. Set GSO_SCREENSHOTS to an existing directory to capture the three tabs with test data.

Omit --demo to use real Windows applications, audio and playback. Window actions and volume changes then affect the desktop. Ctrl+Alt+F10 toggles visibility and Ctrl+Alt+F11 exits. For portable builds use --guide only when another overlay does not own the controller shortcut. The installed native build enables Guide support automatically and uses the saved activation preference. The --verify flag cycles visibility and records timing beside the executable. Pair it with --demo for UI verification.

Profiles live in WebView storage. The host reads local artwork for recognized games and uses a fallback when no art is available. The Steam action requires the Steam overlay renderer in the session process. Screenshot opens the game gallery and capture controls.
Only one native host runs per Windows session. Launch again to show a hidden panel. Duplicate --startup, --demo and --verify launches exit quietly. Exit the current host before switching modes.

Use `--startup --guide` to start hidden and open on Guide release.

### Diagnose a session

After a problem, open **System → About → Copy diagnostics** before restarting. The clipboard receives the build and up to 128 recent events from this process, with UTC timestamps. If the panel closed unexpectedly, reopen it first. Look for the opening source, Windows and WebView focus, permission state, restart requests, input handoff and the closing reason. A request to close a window only means Windows received the request. Confirm the application actually exited.

A normal launch keeps these events in memory. They disappear at exit, including a restart to change administrator access. The overlay excludes typed text, raw controller input, paths, window titles, and device names. It does not upload the report. Review it before sharing.

For a test spanning restarts, add `--diagnostics` to write `session.log` beside the executable. The `--verify` test mode also enables file logging. The worker keeps up to 128 pending events and compacts the file at 1 MiB, keeping approximately the last half. It skips unrelated files and links, retries on the next event after a write failure and spends at most 200 ms waiting for pending events at exit. With automation enabled, `gso status` and MCP `get_status` report failures and dropped events for this process.

Choose **System → Guide display → Priority list** to follow an ordered set of displays, launchers, a recognized game or the active window. Adding a device puts it first. Arrows move a rule, minus removes it and the primary display remains the fallback. Edits enable the list for the selected profile. Missing screens stay in the list for reconnection. The first profile layout uses the display selected at opening even if Windows moves the window during a DPI change. Within each explicit app rule, visible windows take precedence. A minimized launcher retains its previous monitor so starting a game does not move the overlay. The TV can therefore remain the control surface while **Move to this display** recovers a game on the PC. Other profiles keep their own selection.

The list shows current Windows monitor names and desktop resolutions while it is open. The resolution is in physical pixels, independent of Windows scaling and the game's internal rendering resolution. Identical monitors include their current display numbers. Windows may give a virtual monitor a different name from the streaming client. Reordering remembers the current labels for offline use. Refreshing the list does not edit your profile. Matching uses the monitor interface path, never the name or the display number.

In Follow game mode, Guide considers visible full-screen windows and games in common Steam, Xbox, Epic and GOG library paths. It favors the active candidate, then library matches, then the last eligible display and full-screen launchers. An ordinary desktop window on another screen does not by itself move the session. This is a heuristic. Other full-screen apps can qualify and custom library paths can be missed. Without a candidate the foreground window determines placement. The keyboard shortcut follows foreground focus. Use --primary to override placement for troubleshooting.

### Controller focus

The host starts without requesting focus while hidden. Controller navigation requires foreground ownership, a focused WebView and release of the previous window's keyboard focus. The panel fades in over 160 ms unless reduced motion is enabled. While visible, the host checks Playnite Fullscreen and Steam Big Picture windows discovered at opening, independently of the return target. For a confirmed split focus state, a temporary worker uses its own hidden Win32 window to release stale activation and detaches from the launcher input queue. Recovery is limited to one attempt per launcher window per opening. When a launcher regains foreground during that repair, the controller can request focus back once for the exact launcher within 600 ms, even after the initial six-second watch. Navigation remains suspended until focus is confirmed. This cannot prevent an app polling XInput in the background. Failed confirmation dismisses the panel. Guide remains available during acquisition.

Maximize and Restore activate the selected window and dismiss the panel. Display selection does not change the return target for Back.

Guide requires an initial release and a fresh press lasting at most two seconds. The default communications microphone is independent of the multimedia recording device.

The host waits for 120 ms of continuous neutral input from controllers and activation keys (Enter, Escape, Space, X and Y) before requesting an app launch, switching windows or explicitly returning focus. A missing participating controller cancels the pending switch. If a button or key stays held for three seconds, pending switches are cancelled and dismissal hides without requesting activation. Windows can still activate another window automatically. These checks do not prevent independent background polling by other applications.
System > Guide display sets placement per profile. The default is the primary display. Follow game uses the session heuristic. Active window follows foreground focus. Window options > Move to this display moves a restored or borderless window to the overlay monitor without changing game render settings.

### Steam Overlay

Use Y in Session when the Steam renderer is detected. The host reads the active Steam account's saved overlay binding from localconfig.vdf on demand. After the panel hides, the game has 300 ms to acquire keyboard focus. Steam can miss a shortcut during renderer recovery, so the host waits for one second of stable focus on a worker. Switching windows, reopening the panel or using the controller during this interval cancels the request. The host rechecks the game, renderer and binding before sending the shortcut once. Supported keys include letters, digits, F1 through F12, Tab, Space, Insert, Home, End and backquote, optionally with Shift, Ctrl or Alt. The host rejects unavailable, unsupported and reserved combinations instead of guessing a shortcut. Changes take effect when Steam writes its settings. A sent shortcut does not confirm that Steam displayed the overlay.
The Session card prefers a recognized game over its launcher, even if the launcher covers the game. Visible games take precedence over minimized ones. Ties prefer the session window and then window stacking order. Back retains the original focus target.

While a controller owns the focused overlay, the host temporarily moves a stationary pointer on the same display onto the panel margin. This lets the WebView hide the cursor even if it started over the game. Closing the panel, using the keyboard or losing focus restores its saved position only if the pointer has not moved. Mouse movement takes over at the new position. The host does not clip the pointer or replace system cursors.

### Profile actions

Use **System → Edit profile** to name a profile and remember the current game output and its Windows volume. Saving the profile or selecting it does not change audio. **Apply audio** asks for confirmation, switches both game and media defaults and then applies the saved level. Mute is independent. **Quick access** adds, hides and reorders Playnite, Steam Big Picture, Task View and Game Bar per profile. Task View and Game Bar use the corresponding Windows shortcuts.

To rename from the couch, select the **Profile name** field in **Edit profile** and press **A**. Compose up to 24 characters. **Accept** puts the name in the editor and focuses **Rename**. Press **A** again to save, or **B** inside the keyboard to cancel. This keyboard never types into a game.

**System → Undo profile switch** goes back to the previous profile. Each profile keeps its own edits, including changes made after the switch. Switching and undoing a switch leave Windows audio alone. Deleting the previous profile clears this option.

**System → Edit profile → Undo profile audio** asks before restoring the last confirmed profile audio change. Game and media can return to different outputs. The overlay first checks that the Windows defaults still match and the previous outputs are available. It restores the selected device's own level only if the precise volume still matches the applied value. Mute stays unchanged. If an output is missing, reconnect it and retry. Both undo actions last while the app runs, including when the panel is hidden.

### Playnite location

With **Automatic** selected, the Playnite shortcut switches to an open Playnite Fullscreen window or looks for the app in the default Playnite folders under Local AppData and Program Files. To use a portable copy, open **System → Quick access → Playnite location → Browse folders** in a standard session. Select a local drive and open the folder containing `Playnite.FullscreenApp.exe`. Use **A** to open a folder, **B** to go up one level and **Use this folder** to confirm your choice. Selecting a folder does not launch the app.

This choice applies to every profile. A custom location takes precedence over other copies. If the file changes after an update or its drive is unavailable, the shortcut stops and asks you to choose again. Reconnect the drive, reselect the installation or choose **Use automatic detection**. Choose only a trusted installation. The checks compare file identity, size and write time and do not authenticate the publisher. Launching a new process requires a standard session.

### Multiple controllers

Guide is tracked independently per XInput slot. A fresh input from a neutral controller takes over navigation and battery reporting. Changing slots cancels pending button releases and pressure repeats. A window switch requires 120 ms of continuous release across all connected controllers. If a controller disconnects during the switch, try again with the remaining controller or keyboard. The panel can stay open for the new command. Disconnected slots are probed every 400 ms. A forwarded controller can report no usable charge data. The header then shows only the controller icon.

### Choosing media

Select the cover in Session to view Windows media sessions. Choose a player to keep controlling it while another player becomes active. **Follow Windows** resumes automatic selection. A disappeared source cancels pending commands. Each source controls which transport buttons are enabled.

### Screenshots

Session → Screenshot → Capture this display saves the entire overlay monitor, including other visible windows, to Pictures/Game Session Overlay. The host waits for button release, hides the panel and checks that the previous window regained focus. Reopen Screenshot to browse the current game or All screenshots, twelve per page. Captures without a verified game on the selected display use the Desktop album. Deleting an image requires confirmation and uses the Recycle Bin. Protected content and exclusive fullscreen applications may produce blank images.

Open a thumbnail and use LB/RB or Page Up/Page Down to browse. Back returns to the selected thumbnail. The viewer uses the original PNG for 4K captures up to 4096 pixels on the longer edge, 8,847,360 pixels total and 32 MiB compressed. Larger supported captures use a reduced preview. The file on disk remains unchanged. Unavailable files keep their position on the page and cannot be recycled from a stale selection.

After building the frontend, run `cargo test --locked --bin game-session-overlay -- --ignored --nocapture --test-threads=1 hidden_gallery_webview full_resolution_gallery_fixture` to verify the original pixels and thumbnail dimensions through an isolated, hidden WebView2 window and in memory. The separate `live_recycle_fixture` check sends one generated temporary file to the Windows Recycle Bin.

### Controller keyboard and battery

Focus a text field before opening the panel. Choose Keyboard and compose up to 256 characters. Type text closes the overlay and sends Unicode key pairs only after the original window regains focus. It does not press Enter. The original window may change its focused field. Avoid sensitive text. Games that ignore Unicode input can use Windows keyboard instead. Composition is discarded when leaving the page.

The panel, CLI and MCP use the same slot and battery reading. Low and empty XInput readings trigger an in-panel warning for the active controller. A temporary read failure does not reset the warning. The header tooltip and accessible name explain when the charge is unknown. XInput describes the controller on the PC. It cannot identify the connection between a TV and its physical controller. A streaming client may report a virtual wired device without battery telemetry. For example, [Aurora](https://github.com/GuiDev1994/aurora-tv/blob/b7eed5e0c2d06ba48265e01d4c1e4d132d027986/src/app/stream/input/session_gamepad.c#L846-L888) can send approximate charge categories, but [Apollo 0.4.6](https://github.com/ClassicOldSong/Apollo/blob/0cd32abaaa141d262477d039ac447b38fe99c394/src/platform/windows/input.cpp#L1525-L1540) drops those events for its virtual Xbox 360 controller. A wired or virtual pad shows only the controller icon even if Windows reports full charge. Run `cargo test --locked live_controller_battery -- --ignored --nocapture` to inspect connected XInput slots without sending input. An empty list means no XInput pad was found.

### Read-only game checks

Keep a Steam game and Playnite Fullscreen running. The tests verify the local banner, app icon, Steam overlay module, per-application display rules and target priority using a copy of the window list. They also read the Steam binding, display status and Windows controller reports. They never activate a window or send a shortcut. Set the executable name for the current game, or omit it for Monster Hunter Wilds.

```powershell
$env:GSO_TEST_GAME_EXE = 'PathOfExileSteam.exe'
cargo test --locked --bin game-session-overlay -- --ignored --nocapture --test-threads=1 game_card_behind_playnite stream_rules_find_game_and_launcher_independently live_controller_battery live_steam_art live_display_details installed_binding
```

### Local artwork

The game card uses Steam library artwork when a local installation manifest matches the game directory and a cached hero or header JPEG is available. Apps uses local executable icons where available. Missing assets fall back to the built-in designs. No network lookup is required.

### Mouse Mode test

Open System → Controller shortcuts → Mouse Mode. Adjust speed, deadzone, acceleration and scrolling before choosing Test controls. These preferences are independent of normal menu navigation and persist across profiles.

Use the left stick to move the test cursor, the D-pad for small steps and the right stick to scroll. LT slows movement and RT speeds it up. A clicks, double-clicks or drags the target. X right-clicks. Y opens a local keyboard. B or the activation shortcut stops the test. The labels follow any A/B and X/Y swaps.

The test stays inside the overlay and never sends mouse actions or text to Windows. Losing focus, disconnecting the controller or leaving the test idle for 90 seconds cancels the session. Watch the application behind the panel during a safe test. If it moves in response to the controller, record the application, display mode and whether the session was streamed. Desktop control awaits input isolation checks.

### Controller shortcuts

System → Controller shortcuts stores the activation button and face button layout across profiles. With --guide, choose Guide, View + Menu on one controller, or Off. Release all shortcut buttons within the selected maximum hold time (two seconds by default). Stick deadzone adjusts directional navigation. Games can also receive View + Menu. Ctrl+Alt+F10 remains available when controller activation is off. Swapping A/B or X/Y affects only the overlay's controller input and prompts.

### Navigation sounds

Under System → Preferences → Navigation sounds, use All sounds or switch Open, Close, Selection and Slider individually. Each row has a preview button. All sounds keeps the individual choices. If Windows cannot save a preference, it still applies to the current session.

The audio worker mixes one short tick per slider point, including steps between consecutive drag positions. Muting a cue cancels its pending starts and remaining notes. Samples already handed to the device may finish. The worker reopens the default output after a confirmed output choice or profile audio operation.

On a Windows desktop with a playback device, run `cargo test --locked --bin game-session-overlay winmm_silent_output_round_trip -- --ignored --nocapture` from this directory. It submits two silent 10 ms buffers, checks that both return and repeats after reopening the output. It does not change Windows volume or verify audible playback.

### Appearance and motion

Use System → Appearance → Basic to start from Dark or Light. Both palettes include Amber, Ice and Mint. Switch between them while editing to compare colors without losing either draft. They share the name, layout, density, corner radius, opacity and blur. Apply saves the visible palette as a theme and selects it for the active profile. Editing a shared theme updates all profiles using it. Cancel discards the draft. Existing version 1 themes use their panel and base colors to select matching controls.

In System → Preferences, set Reduce motion to Always to disable the opening fade, route animations and button press movement across profiles. Follow Windows respects the Windows animation preference.

### Exchange themes

Open System → Appearance → Library. Export theme saves the current draft in Documents → Game Session Overlay Themes. Import theme shows the name, color samples and filename for up to 128 recent JSON files of at most 16 KiB each. Invalid themes cannot be selected. Preview a theme and choose Apply to save it. A duplicate name receives a numeric suffix. Back cancels a pending read. Press F9 or hold X + Y to recover readable defaults.

The [hidden WebView2 check](src/webview_check.rs) runs with the [gallery check](#screenshots) and during isolated Windows verification. It writes a draft to a temporary Documents folder through the native theme commands, reimports it, applies it to the active profile and cancels a duplicate. It checks stale export refusal and a broken file. Only the test host simulates ownership of the keyboard. It does not use personal theme files or take focus from another window.

### Administrator access

Use **Window options → Restart as administrator** when a game requires it. Approve the Windows prompt for the same account. Choose **System → Return to standard mode** at any time, or accept the prompt after the last elevated game closes. Neither choice changes Start with Windows or replays a previous game action.

With **Guide** selected, tap to open or hide the panel. While it is visible, press Guide again and keep holding. After the initial tap interval (220 ms), a bar at the top shows the destination mode. One second of continuous holding fills it and requests the restart immediately. Releasing during progress cancels without hiding the panel. Both listeners ignore the release after completion. Elevation requires Windows consent, which may appear only on the PC. Returning to standard mode uses Explorer. Neither operation changes future startup.

The controller listener can handle Guide independently while Steam Big Picture or Playnite Fullscreen owns input. If a launcher blocks activation, the panel offers a 15-second recovery window with ordinary navigation disabled. When an elevated game blocks access, wait for **Administrator access** and use the same controller. A disconnected pad, conflicting input, changed foreground or missing progress acknowledgement cancels the hold. Chord and Off retain their existing behavior.

Returning uses the [interactive Explorer desktop](https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643/) to open this executable with normal permissions. The current overlay stays active until the replacement has checked its account, privileges and display and loaded the interface. If Explorer is unavailable, exit the overlay with **Ctrl+Alt+F11** and open its usual shortcut from the desktop.

When returning to standard mode, Windows can focus the host while the document still has no keyboard input. The host checks the active panel and its own WebView2 browser before restoring their input link. Navigation stays disabled until the document confirms focus and the previous window releases input.

Run `cargo test --locked --bin game-session-overlay -- --ignored --exact focus::content::tests::restore_document_after_handoff` after building the frontend. The test runs two private WebView2 controls on a separate Windows desktop, reproduces the disconnected queues and checks recovery and three reopenings. It never switches the active desktop or requests administrator access. The offline Windows checks include this test.

On a desktop with Explorer running, run `cargo test --locked --bin game-session-overlay -- --ignored --exact restart::standard::desktop_starts_a_standard_process --nocapture` to verify the launch and acknowledgement with two test processes. It requests no elevation, never takes the Guide listener and runs without a game. Testing an actual privilege change requires an elevated parent.

### Windows integration

Left-click the tray icon to show or hide the panel. Right-click for the same toggle and Exit. **System → Preferences → Start with Windows** controls a per-user shortcut in the Windows Startup folder. The portable host uses **Game Session Overlay - Preview.lnk** and the installed host uses **Game Session Overlay.lnk**. Both start hidden with `--startup --guide` and honor your controller preference.

If Windows disables the shortcut, enable it in **Settings → Apps → Startup** and choose **Check again** in the overlay. **Remove startup shortcut** lets you opt out even while Windows has blocked it. The overlay never changes the Windows approval.

Windows can track a moved portable folder on the same local NTFS volume. The overlay recognizes the moved executable only if Windows confirms its new path, working directory and original arguments. Checking the setting does not rewrite the shortcut. Windows can update it when it launches the link. Before copying to another drive or switching to an installed version, turn startup off in the original copy. Enable it again from the new one. A conflicting or unrecognized shortcut is preserved.

On a monitor change, the host verifies physical bounds before showing the panel and again when applying the profile side. Diagnostics report the detected screen and actual panel rectangle.

### Windows HDR

Open **System → Display details** and select the display. Check its resolution and refresh rate. Choose **Turn HDR on** or **Turn HDR off** and **Try change**. If the new image looks right, select **Keep** within 15 seconds. Revert is focused by default. Back, hiding the panel or the native deadline cancels the trial. A normal exit waits for recovery.

The control needs an unambiguous active display path, Windows HDR support and a confirmed current setting. Mirrored displays and mismatched or restricted status stay read-only. The overlay never retries on a different display. If a display disappears or recovery cannot be confirmed, check **Windows Settings → System → Display → HDR** after reconnecting. Profiles do not change HDR.

### Outside clicks

System → Preferences → Dismiss on outside click defaults to On. While the panel has focus, a primary click starting outside is consumed through release. Dragging a slider outside still works. Pending confirmation, keyboard text and profile name edits stay open. With dismissal disabled, clicks pass through. While the visible panel is in the background it temporarily registers Esc, subject to Windows shortcut availability. Hiding the panel releases Esc.
