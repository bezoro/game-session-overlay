# Windows overlay roadmap and parity checklist

Compare WPF on main at `ed760f2` with the Rust/Tauri preview at `76794c2`. This is the original source audit with subsequent implementation notes below. The [WPF behavior guide](../docs/runtime-behavior.md) and [pilot checklist](../docs/pilot-checklist.md) define the baseline. The [native build instructions](README.md) describe the test host.

**Present** means a real implementation exists for the named action. **Partial** means at least one behavior differs. **Missing** means the preview lacks the workflow. **New** identifies a design addition outside WPF parity. Check a box only after the acceptance check passes and record the build, environment and result. A checked implementation does not establish compatibility with every game.

## Version 1.0 scope

Version 1.0 replaces WPF completely. The product consists of the Rust/Tauri host, the Svelte interface and native tools. A fresh installation starts with native defaults. Existing native profiles remain native. WPF profiles, settings, scheduled tasks, automation endpoints and update history stay outside the new product. Leave user files untouched.

- [ ] Remove the WPF application, C# clients, legacy projects, tests and packaging from the release tree at the 1.0 cut. Preserve historical references in Git.
- [ ] Build, install and use the native host, CLI and MCP on a clean Windows machine without a WPF installation or a .NET runtime. Exercise native-only repair, update, rollback and uninstall. Keep a single Guide listener.
- [ ] Verify that native startup, settings, diagnostics and automation work without reading a previous installation or falling back to a WPF process.

## Next milestones

Work from the top down. P0 protects control of the session. P1 adds tools for playing from the couch. P2 covers personalization. The historical behavior tables are reference material. Prioritize the native 1.0 acceptance checks.

| Order | Priority | Work | Acceptance criterion |
| --- | --- | --- | --- |
| 1 | P0 · Done | [Stale audio writes](#audio-after-reopening) | Earlier requests cannot overwrite newer adjustments. |
| 2 | P0 | [Live session reliability](#next-live-session) | Focus, input, audio and display recovery pass on desktop and TV. |
| 3 | P0 | [Session elevation](#session-elevation) | Manage elevated games with consent and return safely to standard mode. |
| 4 | P1 | [Mouse Mode](#mouse-mode) and keyboard | Complete a launcher dialog without duplicate actions or stuck input. |
| 5 | P1 | [Screenshot gallery](#screenshot-gallery-by-game) | Capture, browse and recycle by game and across the library. |
| 6 | P1 | [Manual HDR](#windows-hdr-per-display) | Switch and recover on one supported display without affecting others. |
| 7 | P2 | [Navigation sounds](#navigation-sounds) | Four cues and independent mute choices work across restarts. |
| 8 | P2 | [Themes](#controller-first-theme-editor), profiles and layout | Customize, switch and recover a theme by controller alone. |
| 9 | Release | [Distribution](#before-replacing-the-installed-overlay) | Verify native CLI/MCP operations, performance, clean installation, update and rollback for 1.0. |

Record blocked hardware checks and continue independent work. Verify accessibility and controller navigation at each step.

### Audio after reopening

- [x] Reproduce the [audio review finding](https://github.com/bezoro/game-session-overlay/pull/26#discussion_r4969475967). Delay a volume write, hide and reopen the panel, then adjust the same channel before the old request finishes. Repeat with mute and with a failed write. Verify the latest choice persists, stale errors stay hidden and mixer refreshes resume.

[Chrome regression tests](web/test.mjs) against the production frontend with simulated native responses reproduced 35% replacing 81% on the previous build. The fixed build preserved 81%, ignored stale mute and error results, and accepted a fresh mixer snapshot while an old write was still pending.

- [x] [Navigate while writing Windows volume](https://github.com/bezoro/game-session-overlay/pull/26#discussion_r5060095669). With a simulated pending Windows write, Audio output to Advanced mixer used to restore 35% after 81% was confirmed. The fixed browser test retains 81%, retains mute across the same transition and accepts a subsequent external change to 62%.

- [x] [Order group and member writes](https://github.com/bezoro/game-session-overlay/pull/26#discussion_r5063780354). The production browser test reproduced a delayed two-session write leaving one session at 35% while its slider showed 81%. Verify the final simulated levels for both write orders, a failed earlier group, coalesced slider steps and an unrelated application that remains adjustable.

### Next live session

The first Guide opening after a 4K stream reconnect over Playnite Fullscreen recorded another Guide toggle 73 ms later, before the panel gained focus. The following opening completed normally. The source of the repeated input is unknown. The reader now ignores repeated controller shortcut releases within 180 ms of the accepted release, including overlapping slots. A queued controller toggle also expires when panel visibility changes. Tests reproduced both duplicate sequences before the fix and verified the boundary and immediate Back afterward. Repeat the first-opening test after a reconnect with a real controller.

On `d48b175`, exiting Monster Hunter Wilds over Apollo triggered a delayed Steam Big Picture activation during cloud sync. Guide focus returned to the panel, confirmed by the user and the foreground window. A separate forced activation exercised automatic dismissal after a queue conflict. Retest Playnite separately. The user confirmed Game Bar opens. Its visibility over Apollo and the recipient of a shortcut during a focus change remain separate checks.

The earlier Apollo run passed initial Guide sizing and placement at 4K/144 DPI and 1080p/96 DPI. Native discovery found the Wilds renderer, artwork, card behind Playnite and independent monitor rules. Run `cargo test --locked hidden_panel_desktop -- --ignored --nocapture` for placement on both sides of each available display. Run `hidden_panel_mixed_dpi` with the same flags after reconnecting displays at distinct scales. A single desktop at 1920 pixels wide and 96 DPI passed the former. The latter requires a second display.

On the Windows desktop with the streaming display connected, the hidden-panel tests passed on both sides at 1920/96 DPI and 3840/144 DPI. Discovery selected Playnite Fullscreen while another application was active. The playback check counted three outputs and seventeen sessions with shared microphone defaults. The media check returned no active sessions. The Steam binding and installed Startup shortcut checks passed. These are read-only observations, not a reconnect or physical controller test.

The desktop rerun found three outputs, eight audio sessions, a shared capture default and zero media sessions. The Steam binding and Startup shortcut passed read-only checks. Split microphone defaults and media transport remain unverified.

- [ ] **Input and handoff.** With a slow or unavailable media provider, navigate immediately after opening. From Quick access, open Game Bar and confirm it targets the game. Change focus or close the game during handoff and check that no shortcut reaches another app. Test the configured Steam Overlay binding separately. Browser tests cover pending reads and dispatch, not the recipient of Win+G.
- [ ] **TV and desktop.** Start a fresh stream with mixed DPI and check the very first opening at 4K. Disconnect and reconnect the virtual display. Keep the TV first in the profile priority list and move a misplaced game to it. Repeat without Apollo. A correct panel size does not establish the game’s render resolution.
- [ ] **Repeat opening.** Compare B and Guide from Session. Hold and release A/B over Steam Big Picture and Playnite. Check that no command leaks through, no tab slide plays on reopen and the same game keeps its cached cover. Switch games and verify that the previous cover disappears.
- [ ] **Pointer and keyboard.** Verify that small pointer movements preserve keyboard selection, clicks clear it, and controller use hides the pointer. Test cursor parking with Path of Exile 2 and recovery on mouse use. Check outside-click dismissal on and off, drag beyond the panel, pending edits and Esc with another app focused. Confirm Esc returns to that app after dismissal.
- [ ] **TV readability.** Check long game names, store badges, focus rings and divider spacing from couch distance. Verify matching corners on the microphone and output buttons. Test parent labels and Back in nested settings. Switch between controller and keyboard/mouse prompts without shifting the layout.

### Session elevation

Required for the native release. A standard overlay may be unable to control an elevated game. Keep normal startup unelevated.

The native preview now offers a per-process prompt, a manual restart under Window options and a return under System. It verifies the target before requesting UAC and waits for a replacement WebView in the same Windows account before relinquishing the single-instance event. It never queues a pending game action across a restart. Rust tests cover process lifetime, account-scoped signals and invalid arguments. Browser tests cover dismissal, a new game instance, simulated refusal and return. Two test processes on the same Windows account also exercised the ready signal with a grant and with a withheld grant. The host selects the handoff target before the first WebView snapshot, never the transient foreground window. The [desktop launch test](src/restart/standard.rs) confirmed cancellation before dispatch, a standard child and the same-account acknowledgement through the local Explorer desktop. A separate hidden standard WebView reported readiness alongside the elevated preview and exited when authorization was withheld. An isolated Windows test also ran with UAC consent. Windows reported an elevated parent, the Explorer-launched child verified standard access, and both completed the same-account handshake. This exercised neither the live Guide listener nor a game.

**Guide access toggle.** The physical Guide can request either mode from a visible panel, including over Steam Big Picture. The top bar completes without waiting for release. The original release-based recovery test below predates this gesture. Repeat both directions on the TV, including early release, UAC refusal and holding through restart. Check a launcher with controller focus and an elevated game separately.

On the same 4K session, both the previous build and its replacement reported WebView focus on two Guide openings each while an elevated Neverness to Everness retained Windows foreground and keyboard focus. Both closed before the restart offer could be used. The [Guide recovery](src/focus/recovery.rs) keeps navigation disabled in that state. Native tests cover a fresh hold and release, a stale or missing prompt, a different window or controller, short and excessive holds, interrupted input and disconnect. Browser tests check the instructions, ignored navigation and cancellation. On the 4K TV with Neverness to Everness, the test build recorded the rendered instructions, a fresh Guide hold and release, Windows consent, the elevated replacement and confirmed input. Returning via Explorer restored standard access, but in two runs Windows focused the host and the WebView continued reporting no focus on subsequent openings, including over Steam Big Picture. A full restart restored input. The next build requests WebView2 focus inside the active host before giving up. If an elevated game was the original target, the guarded Guide prompt also covers a focused panel with a missing document focus. Repeat two consecutive round trips with the new build.

**Focus after returning to standard mode.** On `dd8f724`, the 4K session recorded a cancelled consent request, a successful Guide elevation and a confirmed return to a standard process. Windows focused the panel but the browser input queue was inactive. The panel closed on restart and on later Guide openings. The [isolated Windows regression](src/focus/content/tests.rs) recreates this split. A successful MoveFocus call alone left the document unfocused. The host now checks for a disconnected browser belonging to the current WebView2 controller and uses live document focus events. Verify two consecutive round trips on the TV, including navigation immediately after return and after hiding and reopening the panel. Confirm one listener and no changes to profiles, display or next startup.

- [ ] **Offer help in context.** On opening the panel or changing the session target, compare the game and overlay privileges. For a confirmed elevated game and standard overlay, name the game and explain that closing it or opening Steam Overlay may fail. Offer Restart as administrator and Not now. Never infer elevation from an unknown status or a game title. After dismissal, keep a manual action available without repeatedly prompting for the same game instance.
- [ ] **Restart with consent.** Recheck the target before requesting Windows consent. Keep the existing overlay usable on refusal or failure. Preserve the active profile, display and session target across restart, with only one Guide listener. Confirm the resulting privilege level. Never replay a pending close or shortcut automatically.
- [ ] **Offer to return.** Track the game instance across focus changes and minimization. When it exits, check for other elevated games in the session. After the last one exits, offer Return to standard mode or Stay elevated. If the panel is hidden, queue the prompt for the next opening without stealing focus. Allow manual return at any time. Leave future startup and saved privileges unchanged.
- [ ] **Verify on Windows.** Test Zenless Zone Zero and Arknights: Endfield. Check the actual result of a confirmed close and, where available, Steam Overlay visibility. Cover declined consent, failed restart, a game exiting during the prompt, two elevated games and a successful return to a standard process.

### Mouse Mode

The [controller test](README.md#mouse-mode-test) is available in System → Controller shortcuts → Mouse Mode. The test surface consumes input from one controller and only moves a cursor inside the panel. Rust tests cover neutral entry, motion, scrolling, face button swaps, a disconnect during drag, controller changes, stale openings and inactivity. Production browser tests cover click and double-click, a local keyboard, drag cancellation, missing controllers and stale replies. No system cursor input or confinement is enabled. Use this test to establish whether a launcher or game also responds before enabling a temporary desktop mode.

- [ ] **Prove isolation first.** Test Playnite, Steam Big Picture and a game polling XInput directly, locally and via Apollo. Verify that clicks never trigger game actions. Limit availability to verified contexts if focus alone cannot prevent duplicate input.
- [ ] **Enter and exit.** Wait for button release, hide the panel, reveal the pointer and show a subtle mode indicator. B returns to the application. Guide or the configured shortcut returns to the panel. Consume exit input through release and restore normal cursor behavior.
- [ ] **Movement.** Left stick moves, D-pad nudges and right stick scrolls on both axes. LT enables precision and RT accelerates. Offer sensitivity, acceleration, deadzone, scroll speed, inversion and optional confinement to the selected display.
- [ ] **Actions.** A clicks, two presses double-click and holding A while moving drags. X right-clicks. Y opens the controller keyboard and returns to pointer mode on dismissal. Suspend panel and slider bindings in pointer mode.
- [ ] **Recovery.** Release simulated buttons and remove confinement on exit, disconnect, display loss or shutdown. Test unplugging during a drag, monitor changes, keyboard cancellation and resuming play without a stray click.

### Screenshot gallery by game

The preview saves 4K-capable PNGs under Pictures / Game Session Overlay. A verified game window on the captured monitor gets a readable album with a stable executable-path suffix. Other targets use Desktop. The gallery includes existing flat files without moving them. It requests 12 thumbnails per page, supports full-display viewing and rechecks file identity before using the Windows Recycle Bin. The live disposable-file test verified cancellation, file disappearance and a Recycle Bin count increase. Tests cover an empty album, two games with the same name, 101 images and a file replaced after selection. Physical and in-game validation remains pending.

The [browser regression](web/gallery.test.mjs) delayed both directory and image reads in a 108-image gallery. After 25 rapid advances, only two thumbnail reads and one viewer read remained in flight. Resuming read access displayed image 26 and Back focused the same grid cell. The test also exercises corrupt data and an unavailable file. A [hidden WebView2 check](src/webview_check.rs) verified stale session rejection, a 320-pixel thumbnail and twelve 3840 × 2160 open and close cycles with a pixel readback and canvas cleanup. The disposable Recycle Bin check passed with a thumbnail handle still open. See [Screenshots](README.md#screenshots) for the commands.

- [ ] **Save by game.** At capture time associate the selected display with the game actually shown there. Use a stable game identity and a safe, readable folder such as `Pictures/Game Session Overlay/Monster Hunter Wilds/`. Keep title changes from splitting a library and distinguish games with identical names. Use `Desktop/` for unattributed captures. A launcher or a game on another monitor must not claim a desktop capture.
- [ ] **Open in context.** Keep Capture this display easy to reach in Session → Screenshot. Show recent thumbnails and a count for the current game. Default to that game only, with an explicit All screenshots option. Without a game, default to All screenshots. Keep an empty game gallery empty and offer a way to switch views.
- [ ] **Browse from the couch.** Provide a thumbnail grid and full-screen viewer. LB/RB moves within the current gallery. Back restores focus and scroll position. Load older pages beyond the current 96-image window.
- [ ] **Manage safely.** Confirm a single capture before moving it to the Windows Recycle Bin. Recheck its identity and location. Skip missing, replaced or unrelated files. Report failures without permanent deletion. Keep existing flat captures in All screenshots without moving them or guessing a game. Keep WPF history separate.
- [ ] **Protect capture quality and responsiveness.** Preserve original resolution including 4K. Keep the overlay out of the image. Generate thumbnails off the input path and load only what the view needs. Test rapid captures, unavailable storage, corrupt images and a large library.
- [ ] **Acceptance run.** Capture in Monster Hunter Wilds, Path of Exile 2 and on the desktop. Restart, verify each game’s folder and filtered count, then find all three and a legacy PNG in All screenshots. With only a controller, inspect a full-resolution image, cancel deletion, recycle one capture and verify unrelated files remain intact.

### Windows HDR per display

System → Display details offers a manual HDR trial with native readback and a 15-second confirmation. Real discovery showed an unsupported 60 Hz monitor and an active 120 Hz HDR display. Only the latter was eligible. Simulations cover both directions, timeout, session loss, display removal, policy, cloning, external restoration and exit. No live HDR setting was changed. Keep Quick access gated on physical and streamed recovery checks.

- [ ] **Identify the target.** Show the selected display name, resolution, refresh rate and Windows HDR state. Default to the display hosting the panel and allow explicit selection. Distinguish On, Off, Unsupported and Unknown. Disable changes when the target or its capabilities are uncertain.
- [ ] **Switch one display.** Use native Windows display controls. Revalidate the display identity just before changing HDR and read back the resulting state. Cancel on disconnect or ambiguous identity. Never redirect a pending change to the primary monitor. Refresh on external changes and report failures.
- [ ] **Verify recovery.** Test both directions locally and over an Apollo stream with a second monitor attached. Compare the Windows setting, the image on the client and the unaffected monitor separately. Verify controller navigation after the change. Test disconnect and reconnect during confirmation. Provide timed rollback for an unconfirmed change on the same verified display before exposing the toggle in Quick access.
- [ ] **Quick access.** Offer an optional manual HDR toggle with the display name and current state. Switching profiles must leave HDR unchanged.

### Navigation sounds

The preview uses a native PCM worker independent of WebView suspension. Browser checks cover individual and global choices across reloads, plus 70 to 75 to 73 and an unchanged boundary. The [native checks](src/sounds/tests.rs) verified seven distinct starts for five steps up and two down, mute followed by immediate re-enable, an output change and bounded synthesis after a stalled output. A Windows playback endpoint returned two silent buffers twice across a reopen. The browser also verified that muting reaches the worker even when saving preferences fails. Audible playback and stream latency remain pending.

In System → Preferences → Navigation sounds, provide an All sounds master switch and an independent switch for each cue below. Make every switch and preview accessible by controller. Turning off All sounds silences all overlay cues and previews without changing individual choices, game audio or Windows volume. Restore the chosen combination when re-enabled. Persist both levels across restarts.

- [ ] **Settings check.** Disable only Slider and confirm the other three cues still play. Turn off All sounds, restart and verify silence. Turn it back on and verify Slider remains off. Repeat for each individual cue.

- [ ] **Open.** Play once when the panel becomes visible. Skip hidden startup, refreshes and tab changes.
- [ ] **Close.** Play once when the panel hides, consistently across Guide, B, Esc and outside clicks. Do not play on Back within a submenu or a cancelled dismissal.
- [ ] **Selection.** Play a short cue when selection moves to another control. Avoid duplicate cues on initial focus, layout refresh or repeated movement against a boundary.
- [ ] **Slider.** Play one very short, soft, distinct tick for every point traversed by user input, including accelerated trigger holds and mouse drags. Preserve every step even when one pointer event crosses several values. Use a gentle attack and quick decay to keep rapid runs pleasant. Do not throttle or merge ticks. Stay silent at unchanged limits and during background synchronization.
- [ ] **Slider check.** Moving from 70 to 75 must produce five ticks, and returning to 73 must produce two more. Verify single steps, fast sweeps and reversals without clipping, lingering sound after release or input lag.

Test rapid navigation, mute, output changes and device loss. Feedback must never delay input or focus handoff.

### Controller-first theme editor

The native preview includes System > Appearance with a draft preview, palette, layout and a per-profile library. F9 or X + Y opens recovery with default colors. JSON exchange uses Documents / Game Session Overlay Themes. Browser checks cover preset cancellation, picker cancellation, application across reload and recovery without deleting the saved theme. Windows temporary-folder tests round-trip files, reject oversize and invalid UTF-8 input and cancel a stale export. Browser tests verify read cancellation, an older read completing last, duplicate export requests, invalid themes and applying or cancelling a copy. A [hidden WebView2 run](src/webview_check.rs) used a temporary Documents folder and simulated focus. The production UI exported Mint, rejected a stale write, blocked an invalid document, reapplied the original palette to the active profile and cancelled a duplicate without changing the library. Real controller use, TV readability and redirected user folders still need checks.

Plan for System → Appearance. Every operation, including naming, file selection and recovery, must work from the couch without a mouse or physical keyboard.

- [ ] **Shared theme settings.** Use one set of named colors, dimensions and effects across tabs, dialogs, notifications and control states. Preserve the current appearance and each profile’s saved accent when introducing themes. Check that microphone and output buttons share the standard button radius.
- [ ] **Basic and Advanced.** Basic offers presets, accent color and density. Advanced exposes individual settings. Preview edits live on the actual panel. Keep changes in a draft until applied. Support cancellation, resetting a single property and restoring the full default theme.
- [ ] **Palette.** Allow editing all interface colors, including panel backgrounds and opacity, primary and secondary text, icons, dividers, borders, selection, focus, hover, disabled states, slider tracks and fills, indicators, notifications, success, warning and error. Derive gradients and selection glow from the shared palette.
- [ ] **Controller color picker.** Use the left stick for saturation and value, LB/RB for hue, LT/RT for opacity and the D-pad for precise steps. Show the original and preview swatches, recent colors and favorite palettes. Support hexadecimal entry with the on-screen keyboard. A accepts the color into the draft and B cancels. Keep tab navigation and audio adjustments inactive while the picker owns those inputs.
- [ ] **Shape and effects.** Share one corner radius across the panel, cards and buttons. Offer opacity, blur, interface scale and compact, standard or spacious density. Check focus visibility and reachability at both extremes.
- [ ] **Theme library.** Create, duplicate, rename, delete, import and export themes. Assign a theme per profile. Validate imported settings before applying them and handle deletion of an assigned theme with a visible fallback.
- [ ] **Recovery and accessibility.** Warn about poor contrast. Provide a controller shortcut that opens a readable recovery screen independent of the custom theme, even after restart. Allow restoring defaults without losing profiles. Respect forced colors and reduced motion.
- [ ] **Layout.** Reorder Session sections with the controller. Keep settings and recovery reachable.
- [ ] **TV acceptance run.** Using only a controller, customize and save a theme, cancel a second edit, restart, switch profiles and round-trip a theme through export and import. Verify focus and text at 1080p and 4K. Recover from matching foreground and background colors and reject an invalid import without changing the active theme.

### Before replacing the installed overlay

- [x] **Native automation preview.** Run the [two-client checks](AUTOMATION.md#verify-a-build) in an isolated WebView profile. A standard Windows logon passed the live and demo checks. Both clients observed the same unavailable battery reading for the active virtual pad during streaming. Diagnostic history is session-local and excludes window titles. The shipping installer and access tests across different Windows accounts remain separate checks.
- [x] **Private Windows package acceptance.** The native steps in [run 52285544835](https://github.com/bezoro/game-session-overlay/actions/runs/52285544835) installed, upgraded, rolled back and uninstalled two private testing packages for `91eb968`. The duplicate Guide listener was rejected. The separate WPF foreground tests failed on that run. [Run 52347358499](https://github.com/bezoro/game-session-overlay/actions/runs/52347358499) at `ed2723b` ran the foreground suite first and passed all 1,151 WPF tests and the native package checks. It retained only the 782,989-byte test report archive.
- [x] **Streamed game discovery.** On a mixed-DPI desktop with a 4K 120 Hz stream and a 1080p monitor, the [read-only checks](README.md#read-only-game-checks) at `2f49a3d` found the Steam overlay, local artwork and icon for Path of Exile while Playnite and Steam were running. The selected virtual Xbox controller supplied no real charge level. Physical input and TV readability remain separate checks.
- [ ] **Published native updates.** Exercise [version selection](PACKAGING.md#check-or-change-a-version) with real published native packages in both channels, including a withdrawal, interrupted transfer, recovery and rollback. The local fixtures and simulated browser provider do not establish a published update path.
- [ ] **Performance.** Repeat the measurements below on the packaged build after a real game session and repeated 4K gallery browsing. Investigate sustained growth and input delays before tuning caches.
- [ ] **Installation and identity.** Carry Game Session Overlay branding and the GitVersion identity from System → About and Copy build info through packaging, diagnostics and updates. Preserve the Start with Windows choice when moving from the portable shortcut. Test opt-out, upgrade and rollback with only native artifacts. Ensure only one Guide listener runs.
- [x] **CI storage.** The [earlier run](https://github.com/bezoro/game-session-overlay/actions/runs/49050488607) retained 175,922,543 bytes of package data plus 771,142 bytes of reports. Three subsequent checks on main retained only 770,772 to [771,478 bytes](https://github.com/bezoro/game-session-overlay/actions/runs/50425101083) each. Keep full packages opt-in for validation.

#### Hidden startup and opening measurements

Compared development builds of `0a7e372` with and without suspending the WebView at hidden startup. Launched with `--demo --startup --diagnostics` on the same desktop using separate test data directories. Counted the host and all its WebView2 children. The table reports the last sample after three 4-second intervals and a repeat in reverse order after four 5-second intervals. One extra WebView2 child appeared in the second reference run. The sum of working sets can include shared pages more than once. Private bytes are committed memory, not resident RAM.

| Run | Processes | Private MiB | Working sets MiB | CPU % of one core across intervals |
| --- | ---: | ---: | ---: | ---: |
| Original | 7 | 166.0 | 380.7 | 0 |
| Suspended | 7 | 159.9 | 320.1 | 1.12–3.34 |
| Suspended, repeat | 7 | 154.2 | 303.5 | 0 |
| Original, repeat | 8 | 181.8 | 403.3 | 0–1.81 |

With `--demo --startup --verify` on a 1920 × 1080 display, startup suspension and all three post-hide suspensions succeeded. The first frame callback arrived 72 ms after the first open request, followed by 21, 18 and 18 ms. Native and WebView focus were confirmed on each opening. Initial process startup and physical display latency are separate.

In a separate Chrome run, 40 gallery open, view, page and close cycles with fixture data retained 724 DOM nodes and 29 event listeners from the first cycle onward. After garbage collection the JS heap changed from 3.98 to 4.22 MB between cycles 10 and 40. This does not measure native image decoding or long-session GPU use.

In a Chrome stress check with 552 distinct synthetic 320 × 180 thumbnails, backing storage after garbage collection rose from 1.61 to 65.59 MiB with data URLs. Binary PNGs drawn to page-owned canvases stayed at 0.18 to 0.19 MiB. A separate 500-cycle 4K check found no retained ImageBitmap objects after closing the viewer. The grid kept one canvas for its single test thumbnail. These are isolated browser measurements. They exclude native and GPU allocations.

An isolated optimized WebView2 test based on `50a38ef` opened and closed a 3840 × 2160 PNG 120 times and checked a decoded pixel and canvas disposal each time. The host and seven WebView2 processes used 702.3 MiB of private bytes and 665.3 MiB of combined working sets at cycle 120. After the panel released the gallery and WebView2 confirmed suspension, the 30-second totals were 548.4 MiB private and 75.7 MiB of working sets. The reopened panel reached 341.0 MiB private and 182.4 MiB of working sets. The host alone stayed between 7.9 and 8.1 MiB private. This test used one generated image and a hidden window, so the packaged in-game check remains open.

### Deferred and excluded work

Revisit gallery zoom, pan, advanced filters and multi-select, automated HDR per profile, [automatic game-to-profile binding](../src/ApolloOverlay/Session/SessionProfiles.cs) and broader CLI/MCP parity.

Exclude the setup wizard, navigation vibration, custom panel images, separate gradient and shadow editors and per-element sizing from the native roadmap.

## WPF reference checks

### Keep the TV session controllable

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Open and hide | Partial | [Host](src/main.rs) uses Ctrl+Alt+F10, Ctrl+Alt+F11 for exit and opt-in `--guide`. Guide, View + Menu, Off and face button swaps persist. Stick deadzone and maximum hold use selectable presets. Test starting held, long hold, reconnect and one short press. |
| [ ] Navigate and adjust | Present | [UI](web/src/App.svelte), [navigation](web/src/navigation.ts) and [slider](web/src/Volume.svelte) support keyboard, pointer and controller. Check D-pad traversal past the slider, LT/RT single steps and acceleration, drag, mute without losing the value, prompts and cursor takeover on both monitors. |
| [ ] Open over a launcher | Partial | [Focus checks](src/focus.rs) gate navigation. Test Playnite fullscreen and Steam Big Picture independently. Confirm one navigation event reaches only the panel. Refuse activation and verify recovery. Foreground focus cannot guarantee exclusive XInput access. |
| [ ] Return focus safely | Partial | The [handoff](src/focus/handoff.rs) requires 120 ms of quiet across controllers and selected keys. Simulated slot loss cancelled the pending switch, including after slot reuse. A fresh press from another controller worked in the same panel. Browser tests covered a cancelled Steam shortcut and a fresh Y press. Repeat on physical controllers. Compare with [WPF handoff](../docs/controller-isolation.md). Hold A/B, Enter and Escape, disconnect mid-press, change focus and cancel before dispatch. No unintended launch, back or repeated shortcut. |
| [ ] Choose the display | Partial | [Placement](src/display.rs) and [profiles](web/src/profiles.ts) offer Primary, Follow game and Active window. Verify persistent display identity. With a game on the PC, open on the TV, bring the game over and return to the actual prior window on Back. Check mixed DPI, virtual display removal and reconnect. |
| [ ] Order display priorities | Present | Verify the per-profile ordered list with an explicit TV choice, launcher, game, active and primary candidates. Test missing candidates and a game on the wrong display. Keep card choice independent of placement. No Apollo process prerequisite. |
| [ ] Mute the intended microphone | Partial | [WPF](../src/ApolloOverlay/Audio/CoreSystemAudioBackend.cs) uses capture role 2 (communications). [Rust](src/audio.rs) rechecks the communications endpoint before muting. Assign distinct defaults and verify only the communications endpoint changes. Reject stale endpoint IDs after a device swap. |
| [ ] Switch outputs and adjust master level | Partial | Verify in-panel device selection, independent Windows master mute and volume, readback, unplug recovery and the [Windows Settings fallback](src/desktop.rs). Verify TV → headset → TV with the controller alone. |
| [ ] Adjust app audio | Partial | [Mixer](src/audio.rs) groups active sessions by PID across outputs. Advanced mixer exposes each session. Test two sessions from one process, inactive audio, different outputs, external changes and PID reuse against [WPF](../src/ApolloOverlay/Audio/ApplicationAudio.cs). Never fall back to master volume. |

### Finish Session and Apps

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Identify and resume a game | Partial | [Targets](src/targets.rs) use process and library heuristics. Test Steam, Epic, GOG, standalone and launcher-only sessions, two games and a closed target. Verify the selected window identity on resume. |
| [ ] Identify apps visually | Partial | The [card and list](web/src/App.svelte) distinguish Steam Big Picture and Playnite Fullscreen from their desktop clients. Verify the bundled launcher artwork, friendly game titles and independent elevation shields. Verify real app icons, long titles, missing artwork and unknown store. Store branding beyond WPF is an enhancement. |
| [ ] Open Steam Overlay | Present | [Steam](src/steam.rs) checks the renderer and reads the configured binding. Test a changed binding, disabled overlay and unsupported game. Record actual visibility separately from successful key delivery. |
| [ ] Manage windows | Partial | [Actions](src/desktop.rs) include minimize, maximize, restore, pin, bring, details and confirmed close. Maximize and Restore now hand off focus. Verify observed results, timeout, cancellation, protected windows and stale targets. A sent request alone cannot confirm success. |
| [ ] Restart as administrator | Partial | Keep separate game and overlay elevation indicators. Complete the required [session elevation flow](#session-elevation). Test consent-based elevated close separately. |
| [ ] Return to recent apps | Partial | Verify [Recent](../src/ApolloOverlay/Session/RecentWindows.cs), Previous window and clearing selection. Only successful switches should populate the five-entry history. |
| [ ] Customize quick access | Partial | Verify per-profile ordering and visibility for Steam Big Picture, Playnite, Task View and Game Bar. [Custom Playnite folders](README.md#playnite-location) work across profiles. Verify launching the chosen copy on a real controller after restart. |
| [ ] Control media | Partial | [Playback](src/media.rs) binds transport to the observed session. Verify source selection and command availability. Switch between two tabs from one browser before pressing Pause and verify neither stale nor unavailable commands affect the new source. |
| [ ] Capture screenshots | Partial | See [Screenshot gallery by game](#screenshot-gallery-by-game). WPF capture history remains separate. Verify selected display, no overlay in the image, gallery navigation and image preview. |
| [ ] Enter text from the couch | Partial | Verify the controller keyboard, Windows OSK fallback and [targeted text entry](../src/ApolloOverlay/Session/SessionTextEntry.cs). Test accents, emoji, focus change and cancellation in an owned editor without implicit Enter. |

### Native settings and installed behavior

| Check | State | Evidence and acceptance check |
| --- | --- | --- |
| [ ] Edit profiles | Partial | [Web storage](web/src/profiles.ts) holds active profile, side, scale, placement and accent. New profiles copy the current one with a generated name. Verify the header picker, edit shortcut, per-profile delete confirmation, last-profile protection and saved audio output and volume. [Undo](README.md#profile-actions) keeps subsequent profile edits and checks audio separately. Test physical routing and undo with an external volume adjustment. |
| [ ] First launch | New | Start with usable defaults and expose preferences directly in System. Persist native activation and sound choices across restarts. |
| [ ] Support accessible appearance | Partial | [Styles](web/src/style.css) include forced colors and reduced motion. Check focus visibility, labels, text overflow, both sides and all four scales from the TV. Light and dark schemes use the same version 1 theme format. Reduce motion follows Windows or stays on across profiles. Browser tests covered controller selection, draft color retention, failed saves, reload, profile switching, forced colors and reduced motion. Six viewport and scale combinations passed horizontal layout checks through 150%. See the [controller-first theme editor](#controller-first-theme-editor). |
| [ ] Report controller state | Partial | [Polling](src/main.rs) tracks the active slot. [Battery](src/battery.rs) reports categories or unavailable. Test two pads, reconnect, wired, Bluetooth and a forwarded virtual pad. Verify active-slot tracking, low-battery warnings and recovery. Show unknown when the stream exposes no physical battery data. |
| [ ] Navigation sounds | Partial | Keep optional [sound feedback](../src/ApolloOverlay/Feedback/). Verify the [four initial cues](#navigation-sounds) with controller, keyboard and mouse. |
| [ ] Start and recover | Partial | [Host](src/main.rs) supports hidden startup and hotkeys. The native host routes repeat launches through a session-local event. Tray controls and per-user Startup shortcut management are available. Explorer started one hidden native preview with Guide at sign-in on `8387dd3`. A disposable [shortcut](src/integration/startup_link.rs) followed a same-volume folder move on Windows. Checking the setting left its bytes intact. Shell launch updated the path and working directory and passed both expected arguments. Opt-out preserved foreign and hard-linked files. Simulated Windows blocking covered recheck and removal. Startup opt-in, repeated checks and removal passed with long paths, abbreviated 8.3 paths and different capitalization. The Windows shell normalizes only the known executable for comparison. Verify disabled status in the real Startup Apps UI and repeat opt-out and exit after installation. |
| [ ] Essential automation | Partial | [Native CLI and MCP](AUTOMATION.md) share a local, opt-in Rust service. The live Windows test confirmed show, hide, session pinning, profile persistence across a hidden restart, read-only provider queries and action receipts. Tests cover expired clients, cancellation, route changes, revision mismatch and a mismatched session. Repeat cross-account and elevated denial on clean installations. |
| [ ] Diagnose failures | Partial | System → About copies the last 128 in-memory overlay events and the build on request. The history includes focus, restart and dismissal reasons. Opt-in diagnostics keep a bounded local file. CLI and MCP status expose file logger health. Tests exercise locked destinations, linked and unrelated files, queue saturation and recovery. Compare remaining [command reporting needs](../docs/diagnostics.md) without importing WPF history. |
| [ ] Install, update and roll back | Partial | The [Windows workflow](../.github/workflows/windows-checks.yml) includes [locked native checks](verify.ps1), CLI and MCP smoke tests and matching build identities. The [native packaging test](PACKAGING.md) checks the WebView2 prerequisite, installer, upgrade, rollback, restart and uninstall on a disposable Windows runner. System → About lists native releases with explicit download and restart consent. Repeat with published packages and a clean machine without the .NET runtime before 1.0. |

## Implementation notes after the audit

- A live Aurora TV stream on Apollo 0.4.6 used a ViGEm Xbox 360 controller. XInput returned wired type 1 and level 3. Windows Gaming Input advertised a wired controller with 1000 of 1000 capacity. Both are synthetic. The [Apollo Windows backend](https://github.com/ClassicOldSong/Apollo/blob/0cd32abaaa141d262477d039ac447b38fe99c394/src/platform/windows/input.cpp#L1525-L1540) forwards battery events only to its DualShock 4 device. Keep the Xbox virtual pad level unknown. This check does not establish the TV's physical charge or DualShock support.

- Open Media sources from the player cover to choose a session or follow Windows. Playback controls honor per-session capabilities. Verify two active tabs from one browser and removal of the selected source.

- Apps now shows Previous window and Recent when another eligible identity is live. The history is process-local and limited to five, with current titles resolved from fresh discovery. Test reuse of a handle and an interrupted switch.

- The reader now tracks Guide independently for four slots and follows fresh activity for controller ownership and battery reporting. Test two physical controllers, a remote virtual controller and disconnect during navigation.
- App shortcuts now address the observed audio instances of a process across active playback endpoints. The grouped slider shows the highest level and reports mute when all members are muted. Advanced mixer retains individual session controls. Test app output routing and session replacement with real devices.

- Edit profile now supports names, saved output and master level with explicit confirmation. Quick access supports four actions per profile. [Playnite selection](web/playnite.test.mjs) covers controller paging, Back, cancellation, unavailable drives, file replacement, saved selection after reload, automatic detection and switching to an open window. The native read-only check found the local installation without starting it. [Profile checks](web/profiles.test.mjs) cover undo after a rename and quick access edits, a missing previous profile, interrupted storage, delayed audio, default-cancel confirmation, disconnection, retry and focus recovery. [Playback tests](src/outputs/profile.rs) cover different previous game and media defaults, precise volume checks, later edits and a failed restore. Verify real endpoint changes on the TV separately.

- Guide display now supports an ordered list per profile, including monitor interface paths and named launchers. Display details and priority rules show the current Windows device name and physical desktop resolution. Read-only checks returned the same 1920×1080 and 3840×2160 modes on DPI-unaware and per-monitor-aware threads. The browser test covers a stale response, hotplug, a failed query, changed resolution and preserved priority IDs. Verify display identity after a real stream disconnect and reconnect.

- Guide now requires a fresh short press. Slot loss during a pending handoff cancels the explicit switch. The communications capture role is selected and rechecked before mute. Verify the physical split-default and disconnect cases.
- Audio output now lists active endpoints and switches the game and media roles with separate checks. Windows volume and mute target the console endpoint. Keep the Windows Settings fallback for unsupported audio policy implementations. Check both roles after changing device on a real TV.

## Historical evidence

- At `76794c2`, 16 Rust tests passed and four environment-dependent tests were skipped. Svelte checks, the frontend build and [Chrome scenarios](web/test.mjs) passed during this iteration. The staged executable registered its toggle hotkey. No controller was reported at that startup.
- Earlier streaming trials demonstrated Guide, Playnite and Steam Big Picture on one setup. They also exposed button leakage. Repeat the live session checks on the current build before treating the issue as closed.
- Include split microphone defaults and a held or disconnected controller. Then test TV placement with a game deliberately on the other monitor. Record the foreground app before opening, the selected display, the expected recipient of the next input and what actually happened.
- Validate physical input isolation, device telemetry and display compatibility on the native release candidate.
