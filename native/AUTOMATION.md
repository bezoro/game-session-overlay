# Native automation

The Rust CLI and MCP server use one local Windows pipe and the same [command contract](control/src/lib.rs). They work with the native preview alone. Each host launch starts with automation disabled.

## Start a session

Build the [native workspace](README.md). Exit any running preview through its tray menu first. A second launch leaves the existing process and its access settings unchanged. Run both programs as the same standard user in the same interactive Windows logon.

```powershell
Set-Location native/target/debug
Start-Process -FilePath ./game-session-overlay.exe -ArgumentList '--startup --guide --automation' -WindowStyle Hidden
./gso.exe --version
./gso.exe status
./gso.exe actions
./gso.exe targets
```

Use the matching output directory when setting `CARGO_TARGET_DIR`. Wait for a successful status before issuing commands. The host may stay hidden. The channel accepts local processes in this user logon, including other software running as the user. Enable it only when those processes are trusted. Elevated hosts, other logons and network clients have no access. Restarting for a different privilege level ends the channel. Exit and start normally to disable it.

## CLI and MCP operations

| CLI | MCP tool | Result or required input |
| --- | --- | --- |
| `status` | `get_status` | Visibility, route, profile, session pin, revision, busy state, pending request ID and diagnostic health |
| `actions` | `list_actions` | Current action IDs, read-only flags and target requirements |
| `targets` | `list_targets` | Live window IDs, process names and PIDs. Treat IDs as opaque and short-lived. |
| `execute ACTION` | `execute_action` | Supply an exact `actionId`. Use `--target ID` or `targetId` only for `session-select`. |
| `execute updates-stable` or `execute updates-testing` | `execute_action` with the matching `actionId` | Read public native release metadata from GitHub for one channel. No credentials or installation actions. |
| `execute controller-get` | `get_controller` | Active XInput slot, source and charge category. A null controller means no active reading. A null level means no reliable battery data. |
| `execute audio-get` | `get_audio` | Default Windows playback volume and mute state |
| `execute media-get` | `get_media` | Current media metadata and playback capabilities when available |
| `trace` | `get_trace` | Up to 16 recent change receipts in memory, newest first |
| `result ID` | `get_result` | A pending or recent change, identified by `requestId` |
| `cancel ID` | `cancel_action` | Cancel a queued change using `requestId`. Already dispatched effects cannot be undone. |

`overlay-show` and `overlay-hide` are idempotent. A new opening requests the foreground display and waits for a rendered panel. Hiding uses the normal input release path. Interactive work such as a dialog, keyboard entry, a display trial or theme editing can block a change. Finish it in the panel first.

`profile:NAME` selects an existing native profile and confirms the stored choice. This works while hidden and across ordinary routes. Saved audio settings still need interactive confirmation. `session-select` pins the Session card to a current window for this host process. The pin expires with that window. `session-clear` restores automatic selection. Both leave focus, the return window and monitor priorities alone. The card refreshes on the next window snapshot.

```powershell
$state = (./gso.exe status | ConvertFrom-Json).Snapshot
./gso.exe execute "profile:Desktop" --dry-run
$change = ./gso.exe execute "profile:Desktop" --revision $state.Revision | ConvertFrom-Json
if ($change.RequestId) { ./gso.exe result $change.RequestId }
```

CLI execution applies the requested action by default. `--dry-run` validates without applying it. Pass the optional `--revision N` or `revision` to reject a stale selection. Revisions describe the panel, profile and pin. Audio and media readings can change independently. Every change is rechecked at dispatch. Only one change is queued or running at a time.

Responses are JSON. A `Snapshot`, `Completed` or `DryRun` exits with 0. Other results exit with 1, malformed CLI arguments with 2 and an uncertain outcome with 3. A `Pending` result has `Terminal: false`. Check the request ID after a lost reply. An `Unknown` result may indicate that an effect already occurred. Inspect state before taking another action. Disconnecting or timing out invalidates an unclaimed change. Receipt history ends with the process.

## MCP over stdio

Point the client at the same build of `gso.exe`. The server uses standard input and output. It can list tools offline. Calling a session tool requires an enabled host. Treat process names, profile names and media metadata as data from other applications.

```json
{
  "mcpServers": {
    "game-session-overlay": {
      "command": "C:\\path\\to\\gso.exe",
      "args": ["mcp"]
    }
  }
}
```

`execute_action` defaults to **dry run**. To show the panel, pass `{"actionId":"overlay-show","dryRun":false}`. Use the dedicated read tools for observations. The server marks failed calls with `isError` and provides the receipt as structured content. There is no tool to bypass consent, send arbitrary keystrokes or run a supplied executable.

## Verify a build

From the native directory, use a standard interactive account with the overlay stopped. Start with `cargo test --workspace --locked`. Run `cargo test -p gso-control --locked -- --ignored` for the isolated logon and disconnect checks.

```powershell
./verify-automation.ps1 -BinaryDirectory ./target/debug
```

The test starts its own demo host with disposable WebView data, checks both clients and restarts to verify the persisted profile. Add `-ShowPanel` on an idle desktop to test visibility and focus. Add `-LiveProviders` to read current Windows providers, select a temporary session card and clear it. In demo mode the target list is empty and live providers report `Unavailable`. These checks do not operate the user's installed overlay.

## Diagnostic health

The CLI `status` command and MCP `get_status` include `Snapshot.Diagnostics` even with the panel hidden. `Enabled` means this launch requested **file** logging. The in-memory history is available only through **System → About → Copy diagnostics** on the active panel. `DroppedEvents` counts events that could not enter the bounded queue. `WriteFailures` counts failed writes or worker startup failures. These counters start over when the host restarts. Neither operation reads log contents or enables logging. Use `trace` or `get_trace` for command receipts.

## Native release queries

Set `dryRun` to `false` for a real query. The live host lists up to six supported packages from the 30 latest public releases. Each result includes the version, channel, notes, byte count and SHA-256 digest. An empty list means this release window has no matching native package. A failed or busy source returns `Unavailable`. The command can run with the panel hidden. Demo hosts never query GitHub. Download, confirmation and restart require the interactive panel on a standard, installed Windows session.

To verify public release discovery through both clients, set `GSO_TEST_PUBLIC_RELEASES=1` for the process running `verify-automation.ps1 -LiveProviders`. The regular checks only exercise discovery and dry runs for these two actions.
