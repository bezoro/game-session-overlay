#Requires -Version 7.4
# Confirm both Windows resources and the version advertised to CLI/MCP clients.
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
if ($ReportDirectory) {
    $reports = [IO.Path]::GetFullPath($ReportDirectory, $PWD.Path)
    [void][IO.Directory]::CreateDirectory($reports)
}
Push-Location -LiteralPath $PSScriptRoot
try {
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
} finally { Pop-Location }
