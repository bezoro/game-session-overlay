$ErrorActionPreference = 'Stop'
$identity = & "$PSScriptRoot/../scripts/get-build-version.ps1"
$version = "$($identity.CoreVersion)-dev+$($identity.Commit.Substring(0, 7))"
$previous = $env:TAURI_CONFIG
Push-Location $PSScriptRoot
try {
    $config = if ($previous) { $previous | ConvertFrom-Json -AsHashtable } else { @{} }
    $config['version'] = $version
    $env:TAURI_CONFIG = $config | ConvertTo-Json -Depth 100 -Compress
    cargo build --locked --workspace
    if ($LASTEXITCODE) { throw 'Native build failed.' }
    Write-Output "Game Session Overlay $version"
} finally {
    $env:TAURI_CONFIG = $previous
    Pop-Location
}
