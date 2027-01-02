#Requires -Version 7.0
<#
Run from an interactive, standard Windows account with the overlay stopped.
Each process uses disposable WebView data. The default run stays hidden.
-ShowPanel briefly opens the real panel and must have the desktop to itself.
-LiveProviders also queries real devices and pins a card in the disposable
host. It never activates a target or changes Windows audio.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $BinaryDirectory,
    [switch] $ShowPanel,
    [switch] $LiveProviders
)
$ErrorActionPreference = 'Stop'
$hostExe = (Resolve-Path -LiteralPath (Join-Path $BinaryDirectory 'game-session-overlay.exe')).Path
$cli = (Resolve-Path -LiteralPath (Join-Path $BinaryDirectory 'gso.exe')).Path
if ((Get-Item $hostExe).VersionInfo.ProductVersion -ne (Get-Item $cli).VersionInfo.ProductVersion) {
    throw 'Native executable versions differ.'
}
$offline = & $cli status | ConvertFrom-Json
if ($offline.Outcome -ne 'Unavailable') { throw 'An automation host is already running.' }
if (Get-Process -Name 'game-session-overlay','Game Session Overlay' -ErrorAction SilentlyContinue) {
    throw 'Exit the existing native host before running this test.'
}

if (-not ('OverlayProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class OverlayProbe {
    private delegate bool Visit(IntPtr hwnd,IntPtr unused);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Visit each,IntPtr param);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr window,StringBuilder value,int size);
    [DllImport("user32.dll")] private static extern bool PostMessage(IntPtr window,uint message,IntPtr w,IntPtr l);
    public static bool CloseTestHost(int process) {
        bool sent = false;
        EnumWindows((window,unused)=>{
            uint pid;
            GetWindowThreadProcessId(window,out pid);
            if (pid != process) return true;
            var cls = new StringBuilder(128);
            GetClassName(window,cls,cls.Capacity);
            if (cls.ToString() == "Tauri Window") {
                sent = PostMessage(window,0x10,IntPtr.Zero,IntPtr.Zero);
                return false;
            }
            return true;
        },IntPtr.Zero);
        return sent;
    }
}
'@
}

$root = [IO.Directory]::CreateTempSubdirectory('gso-automation-').FullName
$previous = $env:WEBVIEW2_USER_DATA_FOLDER
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $root 'WebView'
try {
    $initial = if ($ShowPanel) { 'interactive' } else { 'demo' }
    $modes = @($initial, 'persisted')
    if ($LiveProviders) { $modes += 'live' }
    foreach ($mode in $modes) {
        $flags = @('--startup', '--automation')
        if ($mode -ne 'persisted') { $flags += '--diagnostics' }
        if ($mode -ne 'live') { $flags += '--demo' }
        $testHost = Start-Process -FilePath $hostExe -WorkingDirectory $root -WindowStyle Hidden -ArgumentList $flags -PassThru
        try {
            & node "$PSScriptRoot/test-automation.mjs" $cli $testHost.Id $mode
            if ($LASTEXITCODE) { throw "Automation test failed in mode $mode." }
        } finally {
            if (-not $testHost.HasExited -and $testHost.Path -eq $hostExe) {
                if (-not [OverlayProbe]::CloseTestHost($testHost.Id) -or -not $testHost.WaitForExit(8000)) {
                    throw "Check test host $($testHost.Id) before retrying."
                }
            }
        }
        if ($testHost.ExitCode -ne 0) { throw "Host failed in mode $mode." }
        if ((& $cli status | ConvertFrom-Json).Outcome -ne 'Unavailable') { throw 'Unexpected host after shutdown.' }
    }
} finally {
    $env:WEBVIEW2_USER_DATA_FOLDER = $previous
    if ((Resolve-Path -LiteralPath $root).Path -eq $root -and
        [IO.Path]::GetDirectoryName($root) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($root).StartsWith('gso-automation-') -and
        (!$testHost -or $testHost.HasExited)) {
        for ($attempt=0; $attempt -lt 10; $attempt++) {
            try { Remove-Item -LiteralPath $root -Recurse -Force; break }
            catch { if ($attempt -eq 9) { throw }; Start-Sleep -Milliseconds 300 }
        }
    }
}

$global:LASTEXITCODE = 0
