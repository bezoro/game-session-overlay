#Requires -Version 7.4
# Check the package against the build report kept outside the packaging directory.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Directory,
    [Parameter(Mandatory)] [string] $ExpectedReport
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $Directory).Path
$config = Get-Content -LiteralPath "$PSScriptRoot/tauri.conf.json" -Raw | ConvertFrom-Json
$id = $config.identifier
$expected = Get-Content -LiteralPath $ExpectedReport -Raw | ConvertFrom-Json
$version = $expected.version.Split('+')[0]
$channel = if ($version.Contains('-preview.')) { 'testing' } else { 'stable' }
$reportHash = (Get-FileHash -LiteralPath $ExpectedReport).Hash
if ((Get-FileHash -LiteralPath (Join-Path $root 'build-info.json')).Hash -cne $reportHash) {
    throw 'The package report differs from the verified build.'
}
$feed = Get-Content -LiteralPath (Join-Path $root "releases.$channel.json") -Raw | ConvertFrom-Json
$asset = @($feed.Assets)
$name = "$id-$version-$channel-full.nupkg"
if ($asset.Count -ne 1 -or $asset[0].PackageId -cne $id -or
    $asset[0].Version -cne $version -or $asset[0].FileName -cne $name -or
    [string]$asset[0].Type -notin @('Full','1')) {
    throw 'Unexpected native update feed identity or artifact list.'
}
$package = Get-Item -LiteralPath (Join-Path $root $name)
$setup = Get-Item -LiteralPath (Join-Path $root "$id-$channel-Setup.exe")
if ($setup.Length -le 0 -or $package.Length -ne $asset[0].Size -or
    (Get-FileHash -LiteralPath $package.FullName).Hash -ine $asset[0].SHA256) {
    throw 'Missing installer or invalid native package hash or size.'
}

$zip = [IO.Compression.ZipFile]::OpenRead($package.FullName)
function Get-NativePackageEntry([string] $Name) {
    $entries = @($zip.Entries | Where-Object { $_.FullName -ieq $Name })
    if ($entries.Count -ne 1 -or $entries[0].FullName -cne $Name -or $entries[0].Length -le 0) {
        throw "Missing or ambiguous package entry $Name."
    }
    return $entries[0]
}
function Confirm-NativePayload([string] $Name, [string] $Digest, [long] $Length) {
    $entry = Get-NativePackageEntry "lib/app/$Name"
    if ($entry.Length -ne $Length) { throw "Unexpected package length for $Name." }
    $stream = $entry.Open()
    try {
        if ([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) -cne $Digest) {
            throw "The package contains an unverified $Name."
        }
    } finally { $stream.Dispose() }
}
try {
    $spec = Get-NativePackageEntry "$id.nuspec"
    if ($spec.Length -gt 131072) { throw 'Oversize package metadata.' }
    $source = $spec.Open()
    $settings = [Xml.XmlReaderSettings]::new()
    $settings.DtdProcessing = [Xml.DtdProcessing]::Prohibit
    $settings.XmlResolver = $null
    $reader = [Xml.XmlReader]::Create($source,$settings)
    $xml = [Xml.XmlDocument]::new()
    $xml.XmlResolver = $null
    try { $xml.Load($reader) } finally { $reader.Dispose(); $source.Dispose() }
    $meta = $xml.package.metadata
    if ($meta.id -cne $id -or $meta.version -cne $version -or $meta.channel -cne $channel -or
        $meta.mainExe -cne 'game-session-overlay.exe' -or $meta.runtimeDependencies -ine 'webview2') {
        throw 'Invalid native manifest, entry point or WebView2 prerequisite.'
    }
    if ($meta.rid -cne 'win-x64' -or $meta.title -cne $config.productName -or
        $meta.shortcutLocations -cne 'StartMenuRoot') {
        throw 'Unexpected target platform or shortcut identity.'
    }
    $stream = $spec.Open()
    try { $specHash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) }
    finally { $stream.Dispose() }
    Confirm-NativePayload 'sq.version' $specHash $spec.Length
    $files = @('game-session-overlay.exe','gso.exe')
    foreach ($exe in $files) {
        $item = @($expected.binaries | Where-Object name -CEQ $exe)
        if ($item.Count -ne 1) { throw "Missing expected build identity for $exe." }
        Confirm-NativePayload $exe $item[0].sha256 $item[0].bytes
    }
    Confirm-NativePayload 'build-info.json' $reportHash (Get-Item -LiteralPath $ExpectedReport).Length
    # Velopack adds its updater and the stable root launcher to the package.
    $stub = "$($config.productName)_ExecutionStub.exe"
    $null = Get-NativePackageEntry "lib/app/$stub"
    $null = Get-NativePackageEntry 'lib/app/Squirrel.exe'
    $allowed = @($files + @('build-info.json','Squirrel.exe','sq.version',$stub) | ForEach-Object { "lib/app/$_" })
    foreach ($entry in $zip.Entries) {
        if ($entry.FullName -like 'lib/*' -and $entry.FullName -cnotin $allowed) {
            throw "Unexpected installation payload $($entry.FullName)."
        }
    }
} finally { $zip.Dispose() }
[pscustomobject]@{
    Id=$id; Version=$version; Channel=$channel; Setup=$setup.FullName; Package=$package.FullName
    SetupSha256=(Get-FileHash -LiteralPath $setup.FullName).Hash
    SetupBytes=$setup.Length; PackageBytes=$package.Length; PackageSha256=$asset[0].SHA256
}
