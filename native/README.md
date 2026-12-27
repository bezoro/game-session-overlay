# Game Session Overlay for Windows

Use PowerShell 7 and the repository SDK for versioned development builds. After building the web assets, run `./build-dev.ps1` for each commit. System → About and Windows product metadata use the same GitVersion core and short commit. Plain Cargo builds without a version stamp show an unversioned build.

Follow the [prioritized roadmap](PARITY.md#next-milestones), including [Mouse Mode](PARITY.md#mouse-mode) and the [gallery](PARITY.md#screenshot-gallery-by-game). See the [WPF reference checks](PARITY.md#wpf-reference-checks) for coverage and TV tests.

This work-in-progress host runs alongside the WPF project. Build from this directory with Rust MSVC, Windows SDK, WebView2 and Node installed.

```powershell
Set-Location web
npm ci
npm run check
npm run build
node test.mjs
Set-Location ..
cargo test --locked
dotnet tool restore
./build-dev.ps1
./target/debug/game-session-overlay.exe --demo
```

The browser checks use installed Chrome. Set GSO_SCREENSHOTS to an existing directory to capture the three tabs with test data.

Omit --demo to use real Windows applications, audio and playback. Window actions and volume changes then affect the desktop. Ctrl+Alt+F10 toggles visibility and Ctrl+Alt+F11 exits. Use --guide only when another overlay does not own the controller shortcut. The --verify flag cycles visibility and records timing beside the executable. Pair it with --demo for UI verification.

Profiles live in WebView storage. The host does not import installed settings. It uses placeholder artwork and the previous foreground window as session context. The Steam action requires the Steam overlay renderer in the session process. Screenshot opens the game gallery and capture controls. This build has no installer, update feed, CLI or MCP replacement. Keep the installed application for those features.
Only one native host runs per Windows session. Launch again to show a hidden panel. Duplicate --startup, --demo and --verify launches exit quietly. Exit the current host before switching modes. The WPF application remains separate.

Use --startup --guide to start hidden and open on Guide release. Add --diagnostics to append controller availability, focus and timing events to session.log beside the executable without cycling visibility.

Choose **System → Guide display → Priority list** to follow an ordered set of displays, launchers, a recognized game or the active window. Adding a device puts it first. Arrows move a rule, minus removes it and the primary display remains the fallback. Edits enable the list for the selected profile. Missing screens stay in the list for reconnection. Within each explicit app rule, visible windows take precedence. A minimized launcher retains its previous monitor so starting a game does not move the overlay. The TV can therefore remain the control surface while **Move to this display** recovers a game on the PC. Other profiles keep their own selection.

In Follow game mode, Guide considers visible full-screen windows and games in common Steam, Xbox, Epic and GOG library paths. It favors the active candidate, then library matches, then the last eligible display and full-screen launchers. An ordinary desktop window on another screen does not by itself move the session. This is a heuristic. Other full-screen apps can qualify and custom library paths can be missed. Without a candidate the foreground window determines placement. The keyboard shortcut follows foreground focus. Use --primary to override placement for troubleshooting.

### Controller focus

The host starts without requesting focus while hidden. Controller navigation requires foreground ownership, a focused WebView and release of the previous window's keyboard focus. The panel fades in over 160 ms unless reduced motion is enabled. While visible, the host checks Playnite Fullscreen and Steam Big Picture windows discovered at opening, independently of the return target. For a confirmed split focus state, a temporary worker uses its own hidden Win32 window to release stale activation and detaches from the launcher input queue. Recovery is limited to one attempt per launcher window per opening. This cannot prevent an app polling XInput in the background. Failed confirmation dismisses the panel. Guide remains available during acquisition.

Maximize and Restore activate the selected window and dismiss the panel. Display selection does not change the return target for Back.

Guide requires an initial release and a fresh press lasting at most two seconds. The default communications microphone is independent of the multimedia recording device.

The host waits for 120 ms of continuous neutral input from controllers and activation keys (Enter, Escape, Space, X and Y) before requesting an app launch, switching windows or explicitly returning focus. A missing participating controller cancels the pending switch. If a button or key stays held for three seconds, pending switches are cancelled and dismissal hides without requesting activation. Windows can still activate another window automatically. These checks do not prevent independent background polling by other applications.
System > Guide display sets placement per profile. The default is the primary display. Follow game uses the session heuristic. Active window follows foreground focus. Window options > Move to this display moves a restored or borderless window to the overlay monitor without changing game render settings.

### Steam Overlay

Use Y in Session when the Steam renderer is detected. The host reads the active Steam account's saved overlay binding from localconfig.vdf on demand. It checks the target and binding again after restoring focus. Supported keys include letters, digits, F1 through F12, Tab, Space, Insert, Home, End and backquote, optionally with Shift, Ctrl or Alt. The host rejects unavailable, unsupported and reserved combinations instead of guessing a shortcut. Changes take effect when Steam writes its settings. A sent shortcut does not confirm that Steam displayed the overlay.
The Session card prefers a recognized game over its launcher, even if the launcher covers the game. Visible games take precedence over minimized ones. Ties prefer the session window and then window stacking order. Back retains the original focus target.

While a controller owns the focused overlay, the host temporarily moves a stationary pointer on the same display onto the panel margin. This lets the WebView hide the cursor even if it started over the game. Closing the panel, using the keyboard or losing focus restores its saved position only if the pointer has not moved. Mouse movement takes over at the new position. The host does not clip the pointer or replace system cursors.

### Profile actions

Use **System → Edit profile** to name a profile and remember the current game output and its Windows volume. Saving the profile or selecting it does not change audio. **Apply audio** asks for confirmation, switches both game and media defaults and then applies the saved level. Mute is independent. **Quick access** adds, hides and reorders Playnite, Steam Big Picture, Task View and Game Bar per profile. Task View and Game Bar use the corresponding Windows shortcuts.

### Multiple controllers

Guide is tracked independently per XInput slot. A fresh input from a neutral controller takes over navigation and battery reporting. Changing slots cancels pending button releases and pressure repeats. Disconnected slots are probed every 400 ms. A forwarded controller can report no usable charge data. The header then shows only the controller icon.

### Choosing media

Select the cover in Session to view Windows media sessions. Choose a player to keep controlling it while another player becomes active. **Follow Windows** resumes automatic selection. A disappeared source cancels pending commands. Each source controls which transport buttons are enabled.

### Screenshots

Session → Screenshot → Capture this display saves the entire overlay monitor, including other visible windows, to Pictures/Game Session Overlay. The host waits for button release, hides the panel and checks that the previous window regained focus. Reopen Screenshot to browse the current game or All screenshots, twelve per page. Captures without a verified game on the selected display use the Desktop album. Deleting an image requires confirmation and uses the Recycle Bin. WPF history is unchanged. Protected content and exclusive fullscreen applications may produce blank images.

### Controller keyboard and battery

Focus a text field before opening the panel. Choose Keyboard and compose up to 256 characters. Type text closes the overlay and sends Unicode key pairs only after the original window regains focus. It does not press Enter. The original window may change its focused field. Avoid sensitive text. Games that ignore Unicode input can use Windows keyboard instead. Composition is discarded when leaving the page.

Low and empty XInput readings trigger an in-panel warning. A streaming client may report a virtual wired device without battery telemetry.

### Local artwork

The game card uses Steam library artwork when a local installation manifest matches the game directory and a cached hero or header JPEG is available. Apps uses local executable icons where available. Missing assets fall back to the built-in designs. No network lookup is required.

### Mouse Mode test

Open System → Controller shortcuts → Mouse Mode. Adjust speed, deadzone, acceleration and scrolling before choosing Test controls. These preferences are independent of normal menu navigation and persist across profiles.

Use the left stick to move the test cursor, the D-pad for small steps and the right stick to scroll. LT slows movement and RT speeds it up. A clicks, double-clicks or drags the target. X right-clicks. Y opens a local keyboard. B or the activation shortcut stops the test. The labels follow any A/B and X/Y swaps.

The test stays inside the overlay and never sends mouse actions or text to Windows. Losing focus, disconnecting the controller or leaving the test idle for 90 seconds cancels the session. Watch the application behind the panel during a safe test. If it moves in response to the controller, record the application, display mode and whether the session was streamed. Desktop control awaits input isolation checks.

### Controller shortcuts

System → Controller shortcuts stores the activation button and face button layout across profiles. With --guide, choose Guide, View + Menu on one controller, or Off. Release all shortcut buttons within the selected maximum hold time (two seconds by default). Stick deadzone adjusts directional navigation. Games can also receive View + Menu. Ctrl+Alt+F10 remains available when controller activation is off. Swapping A/B or X/Y affects only the overlay's controller input and prompts.

### Exchange themes

Open System → Appearance → Library. Export theme saves the current draft in Documents → Game Session Overlay Themes. Import theme shows the name, color samples and filename for up to 128 recent JSON files of at most 16 KiB each. Invalid themes cannot be selected. Preview a theme and choose Apply to save it. A duplicate name receives a numeric suffix. Back cancels a pending read. Press F9 or hold X + Y to recover readable defaults.

### Import previous settings

System → Preferences → Previous settings reads the previous WPF files under `%LOCALAPPDATA%\Bezoro\GameSessionOverlay`. Check the proposed profiles and shared preferences, then choose Import a copy and confirm. A conflicting profile name gets a numeric suffix. Your active profile stays selected. A disabled Guide shortcut stays disabled. Ctrl + Alt + F10 and the tray remain available.

The import copies layout, supported quick actions, complete audio presets, Guide hold time, stick deadzone and the master sound switch. Choose displays again in Guide display. Importing does not change live audio devices, Windows startup, launcher paths or the original files.

Return here to restore the backup, including after a restart. Restoration replaces profiles and shared preferences with their pre-import values, including edits made since import. Keep settings and remove backup discards this recovery point. Review the current backup before another import.

### Windows integration

Left-click the tray icon to show or hide the panel. Right-click for the same toggle and Exit. System → Preferences → Start with Windows controls the per-user Game Session Overlay - Preview.lnk shortcut in the Windows Startup folder. It launches the current executable with --startup --guide and respects the saved activation preference. Windows Startup Apps can disable the shortcut independently. A conflicting shortcut is preserved. Before moving this portable build, turn startup off and enable it from the new location. The WPF scheduled task is managed separately.

On a monitor change, the host verifies physical bounds before showing the panel and again when applying the profile side. Diagnostics report the detected screen and actual panel rectangle.

### Windows HDR

Open **System → Display details** and select the display. Check its resolution and refresh rate. Choose **Turn HDR on** or **Turn HDR off** and **Try change**. If the new image looks right, select **Keep** within 15 seconds. Revert is focused by default. Back, hiding the panel or the native deadline cancels the trial. A normal exit waits for recovery.

The control needs an unambiguous active display path, Windows HDR support and a confirmed current setting. Mirrored displays and mismatched or restricted status stay read-only. The overlay never retries on a different display. If a display disappears or recovery cannot be confirmed, check **Windows Settings → System → Display → HDR** after reconnecting. Profiles do not change HDR.

### Outside clicks

System → Preferences → Dismiss on outside click defaults to On. While the panel has focus, a primary click starting outside is consumed through release. Dragging a slider outside still works. Pending confirmation, keyboard text and profile name edits stay open. With dismissal disabled, clicks pass through. While the visible panel is in the background it temporarily registers Esc, subject to Windows shortcut availability. Hiding the panel releases Esc.
