#Requires -Version 7.4
<#
Exercise real Setup and Update executables only on a disposable hosted runner.
Never install, register, or remove software on a developer workstation.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $ReportDirectory
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'Native installation checks require an isolated GitHub-hosted Windows runner.'
}
$reports = (Resolve-Path -LiteralPath $ReportDirectory).Path
$work = Join-Path $env:RUNNER_TEMP ('gso-install-' + [guid]::NewGuid().ToString('N'))
$root = Join-Path $work 'app'
$hostExe = Join-Path $root 'current/game-session-overlay.exe'
$cli = Join-Path $root 'current/gso.exe'
$updater = Join-Path $root 'Update.exe'
$config = Get-Content -LiteralPath "$PSScriptRoot/tauri.conf.json" -Raw | ConvertFrom-Json
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$($config.identifier)"
$link = Join-Path ([Environment]::GetFolderPath('Startup')) 'Game Session Overlay.lnk'
$startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Game Session Overlay.lnk'
foreach ($path in $work,$key,$link,$startMenu) {
    if (Test-Path -LiteralPath $path) { throw "Existing installation or link at $path." }
}
if (Get-Process -Name 'game-session-overlay','Game Session Overlay' -ErrorAction SilentlyContinue) {
    throw 'The runner must not have another overlay running.'
}
[void][IO.Directory]::CreateDirectory($work)
$previousData = $env:WEBVIEW2_USER_DATA_FOLDER
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $work 'WebView'
$realVersion = $env:OVERLAY_VERSION
$actualReport = Join-Path $reports 'native-build.json'
$fixtureReports = Join-Path $work 'fixture-reports'
$fixtureReport = Join-Path $fixtureReports 'native-build.json'

function Invoke-PackageTool([string]$Program,[string[]]$Arguments, [string]$Stage) {
    $log = Join-Path $work "$Stage.log"
    $Arguments += @('--log',$log)
    Write-Host "Testing native $Stage."
    $command = $Arguments | ForEach-Object {
        if ($_.Contains('"')) { throw 'Unexpected quote in package input.' }
        '"' + $_ + '"'
    }
    $process = Start-Process -FilePath $Program -WindowStyle Hidden -ArgumentList $command -WorkingDirectory $work -PassThru
    if (!$process.WaitForExit(90000)) { throw "Native $Stage exceeded 90 seconds." }
    if ($process.ExitCode -ne 0) {
        if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 16 | Write-Host }
        throw "Native $Stage failed with exit code $($process.ExitCode)."
    }
    Write-Host "Native $Stage completed."
}

function Confirm-InstalledBuild([string]$Report) {
    $identity = Get-Content -LiteralPath $Report -Raw | ConvertFrom-Json
    foreach ($file in $identity.binaries) {
        $installed = Join-Path $root "current/$($file.name)"
        if ((Get-FileHash -LiteralPath $installed).Hash -cne $file.sha256) {
            throw "Installed bytes do not match $($file.name)."
        }
    }
    if ((& $cli --version) -cne "Game Session Overlay $($identity.version)" -or
        !(Test-Path -LiteralPath $key) -or !(Test-Path -LiteralPath $startMenu) -or
        !(Test-Path -LiteralPath $updater)) { throw 'Installed CLI, shortcut or registration is missing.' }
}

function Start-InstalledCheck {
    $log = Join-Path $root 'current/session.log'
    $start = if (Test-Path -LiteralPath $log) { @(Get-Content -LiteralPath $log).Count } else { 0 }
    $process = Start-Process -FilePath $hostExe -WindowStyle Hidden -ArgumentList '--verify --demo --diagnostics' -PassThru
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 250
        if ($process.HasExited) { throw "Installed WebView exited early with code $($process.ExitCode)." }
        if (Test-Path -LiteralPath $log) {
            $lines = @(Get-Content -LiteralPath $log | Select-Object -Skip $start)
            if (($lines -match ' installed=true$') -and ($lines -match ' ready$') -and
                ($lines -match ' Tray registered$') -and ($lines -match ' frame_ms=')) {
                return $process
            }
        }
    } while ($timeout.Elapsed.TotalSeconds -lt 30)
    throw 'The installed native host did not report a frame.'
}

function Apply-NativePackage($Package, [string]$Report, [string]$Label) {
    # Velopack drops superseded packages during startup. Stage a rollback
    # only after startup cleanup has finished and a real frame was reported.
    $process = Start-InstalledCheck
    $cache = Join-Path $root 'packages'
    $staged = Join-Path $cache (Split-Path -Leaf $Package.Package)
    Copy-Item -LiteralPath $Package.Package -Destination $staged -Force
    if ((Get-FileHash -LiteralPath $staged).Hash -ine $Package.PackageSha256) { throw 'Staged package changed.' }
    # The native verification session exits normally after its visibility checks.
    Invoke-PackageTool $updater @('apply','--package',$staged,'--rootDir',$root,
        '--waitPid',[string]$process.Id,'--silent','--norestart') $Label
    if (!$process.HasExited -or $process.ExitCode -ne 0) { throw 'The original host failed to shut down normally.' }
    Confirm-InstalledBuild $Report
    if (!(Test-Path -LiteralPath $link)) { throw 'Update lost the startup choice.' }
}

function Remove-TestInstall {
    Invoke-PackageTool $updater @('uninstall','--silent','--rootDir',$root) 'uninstall'
    for ($i = 0; $i -lt 80; $i++) {
        if (!(Test-Path -LiteralPath $hostExe) -and !(Test-Path -LiteralPath $key) -and
            !(Test-Path -LiteralPath $link) -and !(Test-Path -LiteralPath $startMenu)) { return }
        Start-Sleep -Milliseconds 250
    }
    throw 'Native uninstall left application files, registration or a managed shortcut.'
}

try {
    # Produce a second unpublished testing build through the same GitVersion tool.
    # Reuse the verified web assets. Only the embedded version changes.
    $realDirectory = Join-Path $work 'candidate'
    & "$PSScriptRoot/pack.ps1" -ReportPath $actualReport -OutputDirectory $realDirectory
    $candidate = & "$PSScriptRoot/check-package.ps1" -Directory $realDirectory -ExpectedReport $actualReport
    $other = & "$PSScriptRoot/../scripts/get-build-version.ps1" -Channel testing -BuildNumber 2140000001 -Attempt 2
    $env:OVERLAY_VERSION = $other.Version
    & "$PSScriptRoot/build-dev.ps1" -WorkflowIdentity -Release
    & "$PSScriptRoot/inspect-build.ps1" -WorkflowIdentity -Release -ReportDirectory $fixtureReports -OfflineCheck
    $fixtureDirectory = Join-Path $work 'alternate'
    & "$PSScriptRoot/pack.ps1" -ReportPath $fixtureReport -OutputDirectory $fixtureDirectory
    $alternate = & "$PSScriptRoot/check-package.ps1" -Directory $fixtureDirectory -ExpectedReport $fixtureReport
    if ($candidate.Version -ceq $alternate.Version) { throw 'Two different versions are required.' }
    # Exercise the same native code that reads a downloaded release. No public
    # feed or personal installation is involved in the fixture check.
    $previousFixture = $env:GSO_NATIVE_FIXTURE
    Push-Location -LiteralPath $PSScriptRoot
    try {
        foreach ($directory in $realDirectory, $fixtureDirectory) {
            $env:GSO_NATIVE_FIXTURE = $directory
            cargo test --locked --release --bin game-session-overlay validate_unpublished_native_package -- --ignored --nocapture
        }
    } finally {
        Pop-Location
        $env:GSO_NATIVE_FIXTURE = $previousFixture
    }
    $env:OVERLAY_VERSION = $realVersion
    if ([semver]$candidate.Version -gt [semver]$alternate.Version) {
        $first = $alternate; $firstReport = $fixtureReport
        $second = $candidate; $secondReport = $actualReport
    } else {
        $first = $candidate; $firstReport = $actualReport
        $second = $alternate; $secondReport = $fixtureReport
    }

    if ((Get-FileHash -LiteralPath $first.Setup).Hash -cne $first.SetupSha256) { throw 'Setup changed.' }
    Invoke-PackageTool $first.Setup @('--silent','--installto',$root) 'install'
    Confirm-InstalledBuild $firstReport
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($link)
    $shortcut.TargetPath = $hostExe
    $shortcut.Arguments = '--startup --guide'
    $shortcut.Save()
    Apply-NativePackage $second $secondReport 'upgrade'
    Apply-NativePackage $first $firstReport 'rollback'
    $restored = Start-InstalledCheck
    # A second startup must exit without taking the active Guide listener.
    $duplicate = Start-Process -FilePath $hostExe -WindowStyle Hidden -ArgumentList '--startup --guide --demo' -PassThru
    if (!$duplicate.WaitForExit(6000) -or $duplicate.ExitCode -ne 0 -or $restored.HasExited) {
        throw 'The installed host did not retain its single-instance activation event.'
    }
    if (!$restored.WaitForExit(35000) -or $restored.ExitCode -ne 0) { throw 'Restored application failed.' }
    Remove-TestInstall
    [ordered]@{
        installed = $first.Version
        upgraded = $second.Version
        restored = $first.Version
        singleInstance = $true
        removed = $true
        setupBytes = $candidate.SetupBytes
        packageBytes = $candidate.PackageBytes
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $reports 'native-install.json') -Encoding utf8NoBOM
} finally {
    $env:OVERLAY_VERSION = $realVersion
    $env:WEBVIEW2_USER_DATA_FOLDER = $previousData
}
