#Requires -Version 7.4
[CmdletBinding()]
param([switch] $WorkflowIdentity, [switch] $Release)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$previous = $env:TAURI_CONFIG
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($WorkflowIdentity) {
        $version = $env:OVERLAY_VERSION
        $commit = git rev-parse HEAD
        if ($commit -cne $env:OVERLAY_COMMIT -or $commit -cnotmatch '^[0-9a-f]{40}$' -or
            $version -cnotmatch '^\d+\.\d+\.\d+(-preview\.\d+\.\d+\+[0-9a-f]{7})?$' -or
            ($version.Contains('+') -and !$version.EndsWith('+' + $commit.Substring(0,7)))) {
            throw 'Missing or mismatched workflow identity.'
        }
    } else {
        $identity = & "$PSScriptRoot/../scripts/get-build-version.ps1"
        $version = "$($identity.CoreVersion)-dev+$($identity.Commit.Substring(0, 7))"
    }
    $config = if ($previous) { $previous | ConvertFrom-Json -AsHashtable } else { @{} }
    $config['version'] = $version
    $env:TAURI_CONFIG = $config | ConvertTo-Json -Depth 100 -Compress
    $options = @('build','--locked','--workspace')
    if ($Release) { $options += '--release' }
    cargo @options
    Write-Output "Game Session Overlay $version"
} finally {
    $env:TAURI_CONFIG = $previous
    Pop-Location
}
