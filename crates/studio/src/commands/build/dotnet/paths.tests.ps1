#requires -Version 7.2
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/paths.ps1"
$root = Join-Path ([IO.Path]::GetTempPath()) 'App Test.app'
foreach ($resource in 'Images\icon.png', 'Images/icon.png', 'Other/../Images/icon.png') {
    if ((Resolve-BundlePath $root $resource) -cne (Join-Path $root 'Images/icon.png')) {
        throw "Incorrect resource path for $resource"
    }
}
$cases = @(
    @{item=@{Identity='Resources/Strings/probe.txt'}; prefixes='Resources'; expected='Strings/probe.txt'},
    @{item=@{Identity='Outside.txt'; Link='Platforms\iOS\Resources\value.txt'}; prefixes='Resources;Platforms/iOS/Resources'; expected='value.txt'},
    @{item=@{Identity='Resources/demo.txt'; LogicalName='Resources/custom.txt'}; prefixes='Resources'; expected='Resources/custom.txt'},
    @{item=@{Identity='Resources2/probe.txt'; Link=''; LogicalName=''}; prefixes='Resources'; expected='Resources2/probe.txt'},
    @{item=@{Identity='Resources\Base.lproj\Launch.storyboard'}; prefixes='Resources'; expected='Base.lproj/Launch.storyboard'}
)
foreach ($case in $cases) {
    $prefixes = @(Get-ResourcePrefixes $case.prefixes $root)
    $actual = Get-BundleResourceName $case.item $prefixes
    if ($actual -cne $case.expected) { throw "Expected $($case.expected), got $actual" }
}
$prefixes = @(Get-ResourcePrefixes ("./Resources/;" + (Join-Path $root 'Other/Assets')) $root)
if ((Get-BundleResourceName @{Identity='./Resources/value.txt'; Link='Resources/value.txt'} $prefixes) -cne 'value.txt' -or
    (Get-BundleResourceName @{Identity='Other/Assets/data.txt'} $prefixes) -cne 'data.txt') {
    throw 'Incorrect normalized resource prefix.'
}
[xml]$info = '<plist><dict><key>XSAppIconAssets</key><string>Assets.xcassets\Legacy.appiconset</string></dict></plist>'
if ((Get-AppIconName '' $info.plist.dict) -cne 'Legacy' -or
    (Get-AppIconName 'Explicit' $info.plist.dict) -cne 'Explicit') {
    throw 'Incorrect app icon selection.'
}
[xml]$info = '<plist><dict><key>CFBundleName</key><string>Sample</string></dict></plist>'
if (Get-AppIconName '' $info.plist.dict) { throw 'Unexpected app icon selection.' }
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) "xapp-resource-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $tempRoot | Out-Null
try {
    $app = Join-Path $tempRoot 'App.app'
    New-Item -ItemType Directory -Path $app | Out-Null
    $source = Join-Path $tempRoot 'source.txt'
    $other = Join-Path $tempRoot 'other.txt'
    Set-Content -LiteralPath $source -Value 'source' -NoNewline
    Set-Content -LiteralPath $other -Value 'other' -NoNewline
    $item = @{Identity='Resources/value.txt'; FullPath=$source}
    $duplicate = @{Identity='value.txt'; FullPath=$source; Link='value.txt'}
    $conflict = @{Identity='value.txt'; FullPath=$other}
    Copy-BundleResources $app @($item,$duplicate) 'Resources'
    $dest = Join-Path $app 'value.txt'
    if ((Get-Content -LiteralPath $dest -Raw) -cne 'source') { throw 'Incorrect resource contents.' }
    try {
        Copy-BundleResources $app @($conflict) 'Resources'
        throw 'Unexpected acceptance of a conflicting resource.'
    } catch {
        if ($_.Exception.Message -notlike 'Duplicate bundle resource *') { throw }
    }
    if ((Get-Content -LiteralPath $dest -Raw) -cne 'source') { throw 'Overwritten resource.' }
} finally {
    [IO.Directory]::Delete($tempRoot, $true)
}
$invalid = @('.', '..', '../out', '..\out', 'Images/../../out', '/tmp/out', 'C:\out', '../App Test.app2/out')
if ($IsLinux) { $invalid += '../app test.app/out' }
foreach ($resource in $invalid) {
    try {
        Resolve-BundlePath $root $resource
        throw "Unexpected acceptance of $resource"
    } catch {
        if ($_.Exception.Message -notlike 'Invalid bundle path *') { throw }
    }
}
