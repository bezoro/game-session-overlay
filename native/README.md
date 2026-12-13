# Game Session Overlay for Windows

This work-in-progress host runs alongside the WPF project. Build from this directory with Rust MSVC, Windows SDK, WebView2 and Node installed.

```powershell
Set-Location web
npm ci
npm run check
npm run build
node test.mjs
Set-Location ..
cargo test --locked
cargo run --locked -- --demo
```

The browser checks use installed Chrome. Set GSO_SCREENSHOTS to an existing directory to capture the three tabs with test data.

Omit --demo to use real Windows applications, audio and playback. Window actions and volume changes then affect the desktop. Ctrl+Alt+F10 toggles visibility and Ctrl+Alt+F11 exits. Use --guide only when another overlay does not own the controller shortcut. The --verify flag cycles visibility and records timing beside the executable. Pair it with --demo for UI verification.

Profiles live in WebView storage. The host does not import installed settings. It uses placeholder artwork and the previous foreground window as session context. Store and Steam overlay previews currently require demo mode. Screenshot opens Windows screen clipping. This build has no installer, update feed, CLI or MCP replacement. Keep the installed application for those features.
Use --startup --guide to start hidden and open on Guide release. Add --diagnostics to append controller availability, focus and timing events to session.log beside the executable without cycling visibility.
