#Requires -Version 7.4
<#
Build a native per-user installation in a new local output directory. No
publication or changes to an installed app are made by this script.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $ReportPath,
    [Parameter(Mandatory)] [string] $OutputDirectory
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (-not $IsWindows) { throw 'A Windows release build is required.' }
$report = (Resolve-Path -LiteralPath $ReportPath).Path
$destination = [IO.Path]::GetFullPath($OutputDirectory, $PWD.Path)
if (Test-Path -LiteralPath $destination) { throw 'Choose a new package directory.' }
$identity = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
$config = Get-Content -LiteralPath "$PSScriptRoot/tauri.conf.json" -Raw | ConvertFrom-Json
$commit = git -C $PSScriptRoot rev-parse HEAD
$version = [string]$identity.version
if ($identity.configuration -cne 'release' -or $identity.commit -cne $commit -or
    $version -cnotmatch '^\d+\.\d+\.\d+(-preview\.\d+\.\d+\+[a-f0-9]{7})?$' -or
    ($version.Contains('+') -and !$version.EndsWith('+' + $commit.Substring(0,7)))) {
    throw 'Use a verified Windows release build for this commit with a workflow identity.'
}
$channel = if ($version.Contains('-preview.')) { 'testing' } else { 'stable' }
$packageVersion = $version.Split('+')[0]
$stage = [IO.Directory]::CreateTempSubdirectory('gso-payload-').FullName
Push-Location -LiteralPath $PSScriptRoot
try {
    $target = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $directory = Join-Path $target 'release'
    $executables = @('game-session-overlay.exe', 'gso.exe')
    foreach ($name in $executables) {
        $file = Get-Item -LiteralPath (Join-Path $directory $name)
        $expected = @($identity.binaries | Where-Object name -CEQ $name)
        if ($expected.Count -ne 1 -or $file.VersionInfo.ProductVersion -cne $version -or
            $file.VersionInfo.FileVersion -cne $version -or $file.Length -ne $expected[0].bytes) {
            throw "Unexpected version or length for $name."
        }
        $copy = Copy-Item -LiteralPath $file.FullName -Destination $stage -PassThru
        if ((Get-FileHash -LiteralPath $copy.FullName).Hash -cne $expected[0].sha256) {
            throw "The verified $name changed before packaging."
        }
    }
    $metadata = Join-Path $stage 'build-info.json'
    Copy-Item -LiteralPath $report -Destination $metadata
    $icon = Join-Path $PSScriptRoot 'icons/icon.ico'
    $arguments = @('tool','run','vpk','--','[win]','pack',
        '--packId',$config.identifier, '--packVersion',$packageVersion,
        '--packTitle',$config.productName,'--packAuthors','Bezoro',
        '--packDir',$stage,'--mainExe',$executables[0],
        '--channel',$channel,'--runtime','win-x64','--framework','webview2',
        '--outputDir',$destination,'--icon',$icon,'--shortcuts','StartMenuRoot',
        '--instLocation','PerUser','--noPortable','--delta','None','--skip-updates')
    dotnet @arguments
    Copy-Item -LiteralPath $metadata -Destination $destination
    ./check-package.ps1 -Directory $destination -ExpectedReport $report
} finally {
    Pop-Location
    if ([IO.Path]::GetDirectoryName($stage) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($stage).StartsWith('gso-payload-') -and
        (Resolve-Path -LiteralPath $stage).Path -eq $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
