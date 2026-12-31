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

function Assert-NativeRuntime([IO.FileInfo] $File) {
    $image = [Reflection.PortableExecutable.PEReader]::new($File.OpenRead())
    try {
        if ($image.HasMetadata) { throw "Unexpected managed application: $($File.Name)." }
        # Each PE import descriptor has a DLL name RVA at byte 12. A zeroed
        # descriptor terminates the table. Read only imports from this image.
        $table = $image.PEHeaders.PEHeader.ImportTableDirectory
        $imports = $image.GetSectionData($table.RelativeVirtualAddress).GetReader(0, $table.Size)
        for ($offset = 0; $offset + 20 -le $table.Size; $offset += 20) {
            $imports.Offset = $offset + 12
            $name = $imports.ReadInt32()
            if (!$name -and $offset) { return }
            if (!$name) { break }
            $reader = $image.GetSectionData($name).GetReader()
            $bytes = $reader.ReadBytes([Math]::Min(260, $reader.RemainingBytes))
            $length = [Array]::IndexOf($bytes, [byte]0)
            if ($length -lt 1) { break }
            $dll = [Text.Encoding]::ASCII.GetString($bytes, 0, $length)
            if ($dll -match '^(vcruntime\d+\w*|msvcp\d+\w*|msvcr\d+\w*|mscoree|hostfxr|hostpolicy|coreclr|clr)\.dll$') {
                throw "$($File.Name) requires $dll, which is outside the native installer prerequisites."
            }
        }
        throw "Missing or invalid PE import table in $($File.Name)."
    } finally { $image.Dispose() }
}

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
    if ($Release) {
        Assert-NativeRuntime $hostExe
        Assert-NativeRuntime $cli
    }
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
