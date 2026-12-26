# Stage a release for CI transport, or restore a downloaded artifact in place.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $ReleasePath,
    [string] $UploadPath
)

$ErrorActionPreference = 'Stop'
$ReleasePath = (Resolve-Path -LiteralPath $ReleasePath).ProviderPath
$feed = @(Get-ChildItem -LiteralPath $ReleasePath -File -Filter 'releases.*.json')
$setup = @(Get-ChildItem -LiteralPath $ReleasePath -File -Filter '*-Setup.exe')
if ($feed.Count -ne 1 -or $setup.Count -ne 1) { throw 'Expected one feed and one installer.' }
$assets = (Get-Content -LiteralPath $feed[0].FullName -Raw | ConvertFrom-Json).Assets
$full = @($assets | Where-Object Type -eq 'Full')
if ($full.Count -ne 1 -or $full[0].FileName -notmatch '^[A-Za-z0-9._+-]+-full\.nupkg$') {
    throw 'Expected one full package with a safe file name.'
}
$package = $full[0]
$path = Join-Path $ReleasePath $package.FileName
if ($UploadPath) {
    if ((Get-FileHash -LiteralPath $path).Hash -ne $package.SHA256) { throw 'Invalid original package.' }
    $null = New-Item -ItemType Directory -Path $UploadPath
    Get-ChildItem -LiteralPath $ReleasePath -Force | Where-Object Name -ne $package.FileName |
        Copy-Item -Destination $UploadPath -Recurse
} elseif (Test-Path -LiteralPath $path) {
    if ((Get-FileHash -LiteralPath $path).Hash -ne $package.SHA256) { throw 'Invalid downloaded package.' }
    return
}

# Velopack currently appends the full package verbatim. Only omit verified duplicates.
$stream = $setup[0].OpenRead()
try {
    $offset = $stream.Length - [long]$package.Size
    if ($offset -ge 0) {
        $stream.Position = $offset
        if ((Get-FileHash -InputStream $stream).Hash -eq $package.SHA256) {
            if (!$UploadPath) {
                $stream.Position = $offset
                $output = [IO.File]::Open($path, 'CreateNew', 'Write')
                try { $stream.CopyTo($output) } finally { $output.Dispose() }
            }
            return
        }
    }
} finally { $stream.Dispose() }

if (!$UploadPath) { throw 'Installer does not contain the validated package.' }
Write-Warning 'Installer layout changed. Uploading the full package separately.'
Copy-Item -LiteralPath $path -Destination $UploadPath
