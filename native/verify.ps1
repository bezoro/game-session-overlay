#Requires -Version 7.4
<#
Verify both native executables and the production web assets. The optional
report contains only build identity, sizes and hashes. Use -OfflineCheck on
an isolated runner without an enabled automation host.
#>
[CmdletBinding()]
param(
    [string] $ReportDirectory,
    [switch] $Screenshots,
    [switch] $WorkflowIdentity,
    [switch] $OfflineCheck,
    [switch] $Release
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (-not $IsWindows) { throw 'The native application requires Windows.' }
if ($Screenshots -and !$ReportDirectory) { throw 'Specify a report directory for screenshots.' }
$reports = $null
if ($ReportDirectory) {
    $reports = [IO.Path]::GetFullPath($ReportDirectory, $PWD.Path)
    [void][IO.Directory]::CreateDirectory($reports)
}
$previousScreenshots = $env:GSO_SCREENSHOTS
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:GSO_SCREENSHOTS = if ($Screenshots) {
        [IO.Directory]::CreateDirectory((Join-Path $reports 'native-ui')).FullName
    }
    Push-Location -LiteralPath web
    try {
        npm ci --no-audit --no-fund
        npm run check
        npm run build
        node test.mjs
    } finally { Pop-Location }

    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    $testOptions = @('test','--locked','--workspace')
    if ($Release) { $testOptions += '--release' }
    cargo @testOptions
    if ($OfflineCheck) {
        # These opt-in checks use disposable media and isolated WebView2 windows.
        cargo @testOptions --bin game-session-overlay -- --ignored --nocapture --test-threads=1 hidden_gallery_webview full_resolution_gallery_fixture restore_document_after_handoff
    }
    ./build-dev.ps1 -WorkflowIdentity:$WorkflowIdentity -Release:$Release
    ./inspect-build.ps1 -ReportDirectory $reports -Screenshots:$Screenshots -WorkflowIdentity:$WorkflowIdentity -OfflineCheck:$OfflineCheck -Release:$Release
} finally {
    $env:GSO_SCREENSHOTS = $previousScreenshots
    Pop-Location
}
