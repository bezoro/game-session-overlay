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
    cargo clippy --locked -p gso-control -p gso --all-targets -- -D warnings
    cargo test --locked --workspace
    ./build-dev.ps1 -WorkflowIdentity:$WorkflowIdentity -Release:$Release
    $build = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $configuration = if ($Release) { 'release' } else { 'debug' }
    $directory = Join-Path $build $configuration
    $hostExe = Get-Item -LiteralPath (Join-Path $directory 'game-session-overlay.exe')
    $cli = Get-Item -LiteralPath (Join-Path $directory 'gso.exe')
    $version = $hostExe.VersionInfo.ProductVersion
    $commit = git rev-parse HEAD
    if ($WorkflowIdentity) {
        if ($version -cne $env:OVERLAY_VERSION -or $commit -cne $env:OVERLAY_COMMIT) {
            throw 'The native host does not match the workflow identity.'
        }
    } elseif (!$version.EndsWith("-dev+$($commit.Substring(0,7))")) {
        throw 'The local build has a stale development stamp.'
    }
    if ($cli.VersionInfo.ProductVersion -cne $version -or
        $hostExe.VersionInfo.FileVersion -cne $version -or
        $cli.VersionInfo.FileVersion -cne $version -or
        (& $cli.FullName --version) -cne "Game Session Overlay $version") {
        throw 'The CLI and host version identities differ.'
    }
    if ($OfflineCheck) { node ./test-automation.mjs $cli.FullName $version offline }
    $binaries = foreach ($file in $hostExe,$cli) {
        [ordered]@{
            name = $file.Name
            bytes = $file.Length
            sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        }
    }
    if ($ReportDirectory) {
        [ordered]@{
            version = $version
            commit = $commit
            configuration = $configuration
            binaries = $binaries
            offlineCheck = [bool]$OfflineCheck
            screenshots = [bool]$Screenshots
        } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $reports 'native-build.json') -Encoding utf8NoBOM
    }
    Write-Host "Verified Game Session Overlay $version ($configuration)."
} finally {
    $env:GSO_SCREENSHOTS = $previousScreenshots
    Pop-Location
}
