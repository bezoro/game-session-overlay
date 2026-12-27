# Native Windows packages

The native app has its own per-user installation identity, `com.bezoro.gamesessionoverlay.native`. Setup uses the product title **Game Session Overlay**. The Rust host and `gso.exe` share the same GitVersion stamp. Velopack 1.2.161 installs WebView2 when required. The payload includes the two native executables, build metadata, launcher, update utility and package manifest. The .NET SDK is used for build tools only.

The installed host enables Guide support at launch and honors the saved controller shortcut. It handles Velopack callbacks before claiming the session or opening WebView2. Applying a previously downloaded package at startup is disabled. Start with Windows is optional. Uninstall removes only the exact Startup shortcut belonging to the installed executable and leaves native WebView settings intact.

Portable previews keep their own Startup shortcut. To move from an earlier portable **native** build, turn off its Startup preference, exit it and enable startup in the installed app if desired. The single-instance guard prevents two native Guide listeners. WPF settings, tasks and update history are outside the native package.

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

The [Windows workflow](../.github/workflows/windows-checks.yml) runs the native checks on manual validation and relevant main-branch changes. The [installation test](test-install.ps1) runs only on an isolated GitHub-hosted Windows machine. It refuses existing app registrations, matching links and running overlays. It builds a private second version and uses official Setup and Update tools to check installation, startup, upgrade, rollback, restart and uninstall. Binary hashes and CLI output are checked at each version. Only small reports and explicitly requested screenshots enter the CI report directory. No native setup or update package is published.

Before 1.0, verify end-user channel choice, download cancellation, failed update recovery, clean Windows installation without the .NET runtime and controller operation. At the 1.0 cut, remove the WPF application, build, clients, tests and publication steps. Use only the native artifacts for the new distribution.
