# Windows overlay parity checklist

Compare WPF on main at `ed760f2` with the Rust/Tauri preview at `76794c2`. This is the original source audit with subsequent implementation notes below. The [WPF behavior guide](../docs/runtime-behavior.md) and [pilot checklist](../docs/pilot-checklist.md) define the baseline. The [native build instructions](README.md) describe the test host.

**Present** means a real implementation exists for the named action. **Partial** means at least one behavior differs. **Missing** means the preview lacks the workflow. **New** identifies a design addition outside WPF parity. Check a box only after the acceptance check passes and record the build, environment and result. A checked implementation does not establish compatibility with every game.

## 1. Keep the TV session controllable

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Open and hide | Partial | [Host](src/main.rs) uses Ctrl+Alt+F10, Ctrl+Alt+F11 for exit and opt-in `--guide`. Guide, View + Menu, Off and face button swaps persist. Stick deadzone and maximum hold use selectable presets. Test starting held, long hold, reconnect and one short press. |
| [ ] Navigate and adjust | Present | [UI](web/src/App.svelte), [navigation](web/src/navigation.ts) and [slider](web/src/Volume.svelte) support keyboard, pointer and controller. Check D-pad traversal past the slider, LT/RT single steps and acceleration, drag, mute without losing the value, prompts and cursor takeover on both monitors. |
| [ ] Open over a launcher | Partial | [Focus checks](src/focus.rs) gate navigation. Test Playnite fullscreen and Steam Big Picture independently. Confirm one navigation event reaches only the panel. Refuse activation and verify recovery. Foreground focus cannot guarantee exclusive XInput access. |
| [ ] Return focus safely | Partial | A 120 ms quiet interval checks controller state and selected keys. A disconnected slot counts as quiet. Compare with [WPF handoff](../docs/controller-isolation.md). Hold A/B, Enter and Escape, disconnect mid-press, change focus and cancel before dispatch. No unintended launch, back or repeated shortcut. |
| [ ] Choose the display | Partial | [Placement](src/display.rs) and [profiles](web/src/profiles.ts) offer Primary, Follow game and Active window. Restore persistent display identity. With a game on the PC, open on the TV, bring the game over and return to the actual prior window on Back. Check mixed DPI, virtual display removal and reconnect. |
| [ ] Order display priorities | New | Add a per-profile ordered list with an explicit TV choice, launcher, game, active and primary candidates. Test missing candidates and a game on the wrong display. Keep card choice independent of placement. No Apollo process prerequisite. |
| [ ] Mute the intended microphone | Partial | [WPF](../src/ApolloOverlay/Audio/CoreSystemAudioBackend.cs) uses capture role 2 (communications). [Rust](src/audio.rs) uses `eMultimedia` for capture. Assign distinct defaults and verify only the communications endpoint changes. Reject stale endpoint IDs after a device swap. |
| [ ] Switch outputs and adjust master level | Partial | Originally [Sound settings](src/desktop.rs) opens Windows Settings. Restore in-panel device selection, independent Windows master mute and volume, readback and unplug recovery. Verify TV → headset → TV with the controller alone. |
| [ ] Adjust app audio | Partial | [Mixer](src/audio.rs) reads the default multimedia output. The card selects the first matching PID channel. Test two sessions from one process, inactive audio, different outputs, external changes and PID reuse against [WPF](../src/ApolloOverlay/Audio/ApplicationAudio.cs). Never fall back to master volume. |

## 2. Finish Session and Apps

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Identify and resume a game | Partial | [Targets](src/targets.rs) use process and library heuristics. Test Steam, Epic, GOG, standalone and launcher-only sessions, two games and a closed target. Verify the selected window identity on resume. |
| [ ] Identify apps visually | Partial | The [card and list](web/src/App.svelte) use placeholder art and limited store indicators. Verify real app icons, long titles, missing artwork and unknown store. Store branding beyond WPF is an enhancement. |
| [ ] Open Steam Overlay | Present | [Steam](src/steam.rs) checks the renderer and reads the configured binding. Test a changed binding, disabled overlay and unsupported game. Record actual visibility separately from successful key delivery. |
| [ ] Manage windows | Partial | [Actions](src/desktop.rs) include minimize, maximize, restore, pin, bring, details and confirmed close. Maximize and Restore now hand off focus. Verify observed results, timeout, cancellation, protected windows and stale targets. A sent request alone cannot confirm success. |
| [ ] Handle privilege differences | Partial | Details distinguish app and overlay elevation. Restore consent-based elevated close, session-only administrator restart and safe return to standard mode. Test consent refusal without losing the running instance. |
| [ ] Return to recent apps | Partial | Verify [Recent](../src/ApolloOverlay/Session/RecentWindows.cs), Previous window and clearing selection. Only successful switches should populate the five-entry history. |
| [ ] Customize quick access | Partial | Steam Big Picture and Playnite exist. Restore configured Playnite path, Task View, Game Bar and [ordering and visibility](../src/ApolloOverlay/Settings/SessionHubSettings.cs). Test without a running game and after restart. |
| [ ] Control media | Partial | [Playback](src/media.rs) binds transport to the observed session. Restore source selection and command availability. Switch between two tabs from one browser before pressing Pause and verify neither stale nor unavailable commands affect the new source. |
| [ ] Capture screenshots | Partial | Native PNG capture and a 96-image gallery are available. WPF capture history remains separate. Verify selected display, no overlay in the image, gallery navigation and image preview. |
| [ ] Enter text from the couch | Partial | Windows OSK opens. Restore [targeted text entry](../src/ApolloOverlay/Session/SessionTextEntry.cs). Test accents, emoji, focus change and cancellation in an owned editor without implicit Enter. |

## 3. Preserve settings and installed behavior

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Edit profiles | Partial | [Web storage](web/src/profiles.ts) holds active profile, side, scale, placement and accent. New profiles copy the current one with a generated name. Verify switching, deleting and protecting the last profile. Restore [display, output, volume, presentation and game binding](../src/ApolloOverlay/Session/SessionProfiles.cs), explicit apply and undo that preserves subsequent edits. |
| [ ] Migrate preferences | Missing | Import a copy of [settings](../src/ApolloOverlay/Settings/UserSettings.cs) and profiles with version validation, backup and recovery. Test corrupt input, explicit Guide opt-out and returning to WPF with the original files intact. |
| [ ] Configure first use | Missing | Restore optional setup, skip, reopen, draft retention, explicit save and discard. Verify a skipped setup changes no input or feedback preference. |
| [ ] Support accessible appearance | Partial | [Styles](web/src/style.css) include forced colors and reduced motion. Check focus visibility, labels, text overflow, both sides and all four scales from the TV. Restore light mode, custom palette and saved motion preference. |
| [ ] Report controller state | Partial | [Polling](src/main.rs) selects the first readable slot. [Battery](src/desktop.rs) reports categories or unavailable. Test two pads, reconnect, wired, Bluetooth and a forwarded virtual pad. Restore active-slot tracking, low-battery warnings and recovery. Show unknown when the stream exposes no physical battery data. |
| [ ] Provide feedback | Missing | Restore independent opt-in sounds, vibration and test feedback from [WPF](../src/ApolloOverlay/Feedback/). Test disabled defaults, disconnect and cancellation. |
| [ ] Start and recover | Partial | [Host](src/main.rs) supports hidden startup and hotkeys. The native host routes repeat launches through a session-local event. Tray controls and per-user Startup shortcut management are available. Automatic repair after relocating the portable executable remains pending. Verify second launch, opt-out, startup recovery and exit without duplicate Guide listeners. |
| [ ] Expose automation | Missing | Match the [CLI](../docs/cli.md), [MCP](../docs/mcp.md) and [protocol](../src/ApolloOverlay/Automation/AutomationProtocol.cs) through one backend. Exercise discovery, status, audio, settings, media, history, updates, cancellation, logs and restricted bridge access from both clients while hidden and on each route. |
| [ ] Diagnose failures | Partial | Preview diagnostics write a local session log. Compare [production diagnostics](../docs/diagnostics.md), bounded command traces, privacy and failure reporting. Verify recovery with a locked or unwritable log directory. |
| [ ] Install, update and roll back | Missing | The [Windows workflow](../.github/workflows/windows-checks.yml) validates WPF. Add locked Rust and frontend checks, build identity, WebView2 prerequisites, installer and [update lifecycle](../docs/updates.md). Verify clean install, upgrade, channel selection, cancellation, failed update, rollback, restart and uninstall on an isolated installation. |

## Implementation notes after the audit

- Open Media sources from the player cover to choose a session or follow Windows. Playback controls honor per-session capabilities. Verify two active tabs from one browser and removal of the selected source.

- Apps now shows Previous window and Recent when another eligible identity is live. The history is process-local and limited to five, with current titles resolved from fresh discovery. Test reuse of a handle and an interrupted switch.

- The reader now tracks Guide independently for four slots and follows fresh activity for controller ownership and battery reporting. Test two physical controllers, a remote virtual controller and disconnect during navigation.
- App shortcuts now address the observed audio instances of a process across active playback endpoints. The grouped slider shows the highest level and reports mute when all members are muted. Advanced mixer retains individual session controls. Test app output routing and session replacement with real devices.

- Edit profile now supports names, saved output and master level with explicit confirmation. Quick access supports four actions per profile. Profile undo, game binding and custom Playnite paths still need coverage.

- Guide display now supports an ordered list per profile, including monitor interface paths and named launchers. Verify display identity after a real stream disconnect and reconnect.

- Guide now requires a fresh short press. Slot loss during a pending handoff cancels the explicit switch. The communications capture role is selected and rechecked before mute. Verify the physical split-default and disconnect cases.
- Audio output now lists active endpoints and switches the game and media roles with separate checks. Windows volume and mute target the console endpoint. Keep the Windows Settings fallback for unsupported audio policy implementations. Check both roles after changing device on a real TV.

## Evidence and next run

- At `76794c2`, 16 Rust tests passed and four environment-dependent tests were skipped. Svelte checks, the frontend build and [Chrome scenarios](web/test.mjs) passed during this iteration. The staged executable registered its toggle hotkey. No controller was reported at that startup.
- Earlier streaming trials demonstrated Guide, Playnite and Steam Big Picture on one setup. They also exposed button leakage. Repeat the first section on this build before treating the issue as closed.
- Start with the split microphone defaults and a held or disconnected controller. Then test TV placement with a game deliberately on the other monitor. Record the foreground app before opening, the selected display, the expected recipient of the next input and what actually happened.
- Keep the installed WPF build available until migration and rollback are proven. A source audit cannot establish physical input isolation, device telemetry or display compatibility.
