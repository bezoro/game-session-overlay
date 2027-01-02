# Native Windows packages

The native app has its own per-user installation identity, `com.bezoro.gamesessionoverlay.native`. Setup uses the product title **Game Session Overlay**. The Rust host and `gso.exe` share the same GitVersion stamp. Velopack 1.2.161 installs WebView2 when required. The payload includes the two native executables, build metadata, launcher, update utility and package manifest. The .NET SDK is used for build tools only. The host and CLI link the Visual C++ runtime statically and use the Universal CRT included in Windows. Release verification checks both executable import tables for direct dependencies on an external VC runtime or .NET host.

The installed host enables Guide support at launch and honors the saved controller shortcut. It handles Velopack callbacks before claiming the session or opening WebView2. Applying a previously downloaded package at startup is disabled. Start with Windows is optional. Uninstall removes only the exact Startup shortcut belonging to the installed executable and leaves native WebView settings intact.

Portable previews keep their own Startup shortcut. To move from an earlier portable **native** build, turn off its Startup preference, exit it and enable startup in the installed app if desired. The single-instance guard prevents two native Guide listeners. WPF settings, tasks and update history are outside the native package.

## Check or change a version

1. Go to **System → About**, choose **Stable** or **Testing**, then select **Check for updates**. The app starts with the channel of the running build. Changing the selection only changes the search. There is no background polling.
2. Select a version to review its size and release notes. Use the D-pad to read long notes. An earlier version is marked as a rollback.
3. Choose **Download update** or **Download earlier version**. Progress and cancellation appear in the panel. Back cancels a transfer or discards a finished download. Closing the overlay invalidates the selection. A blocked network read may need to time out before another request can start.
4. Select **Install update** or **Restore this version**, then confirm **Restart overlay**. Only the standard, installed app can apply a package. A portable preview and an elevated app can browse. Demo mode skips live requests. Games stay open and the overlay restarts hidden. Check the running version in **About** after restarting.

### What is checked

Each query uses the public [project releases](https://github.com/bezoro/game-session-overlay/releases) on GitHub. It displays up to six recent native versions from the latest 30 releases. Each needs a matching tag, channel, full Windows package and GitHub SHA-256 digest. WPF releases and drafts are excluded. A channel can be empty before its first native publication.

The host rechecks the publication before downloading and before applying. It holds at most one download of up to 64 MiB in memory. It checks the exact length and digest, both package manifests, native application ID, version, architecture, WebView2 requirement, embedded build identity and hashes of both executables. After confirmation it stages the package in the installed app's cache, checks the on-disk digest and calls the installed Velopack updater. A different existing file with that package name stops the operation. The web interface, CLI and MCP cannot supply an update URL, file path or program arguments. These checks rely on the project release account and HTTPS. They do not verify a separate publisher signature.

If a check or transfer fails, reopen **About** and check again. A missing or changed release requires a fresh selection. If the updater cannot start, the running build remains available. If a restart fails, open the app from Start and verify its version before retrying. Use the official native installer for repair if needed. Never copy a different version over a cached package.

## Local package validation

Use the repository SDK, PowerShell 7.4 or later, Rust MSVC, the Windows SDK, Node and Chrome. From the repository root, a disposable local test build can be prepared with the following commands. Use an empty destination. The scripts do not publish, install or start Setup.

```powershell
dotnet tool restore
$id = ./scripts/get-build-version.ps1 -Channel testing -BuildNumber 2140000001 -Attempt 1
$env:OVERLAY_VERSION = $id.Version
$env:OVERLAY_COMMIT = $id.Commit
$test = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
./native/verify.ps1 -WorkflowIdentity -Release -ReportDirectory $test
./native/pack.ps1 -ReportPath "$test/native-build.json" -OutputDirectory "$test/package"
./native/check-package.ps1 -ExpectedReport "$test/native-build.json" -Directory "$test/package"
```

Use a separate PowerShell session for test identity overrides. Fixture versions are local verification inputs only. Never publish them. A package build requires a matching commit and Windows version resources on both executables. The checker compares the feed, package size, SHA-256, application ID, channel, entry point, WebView2 requirement, installed manifest and individual payload hashes with the verified build. These checks establish consistency with the local build. They do not establish an external publisher's identity.

## Windows verification

The [Windows workflow](../.github/workflows/windows-checks.yml) runs the native checks on manual validation and relevant main-branch changes. The [installation test](test-install.ps1) runs only on an isolated GitHub-hosted Windows machine. It refuses existing app registrations, matching links and running overlays. It builds a private second version and uses official Setup and Update tools to check installation, startup, upgrade, rollback, restart and uninstall. The same reader used by the app validates both archives and rejects mismatched release metadata. Binary hashes and CLI output are checked at each version. Only small reports and explicitly requested screenshots enter the CI report directory. No native setup or update package is published.

Before 1.0, repeat the end-user flow against actual native GitHub releases on clean Windows without a .NET runtime or a separate Visual C++ redistributable. Check channel choice, cancellation, failure recovery, upgrade and rollback with a controller. At the 1.0 cut, remove the WPF application, build, clients, tests and publication steps. Use only the native artifacts for the new distribution.
