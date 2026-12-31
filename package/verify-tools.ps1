#requires -Version 7.2
# Exercise the packaged CLI before the release exists. Use only its matching archives.
param([Parameter(Mandatory)][string]$Cli)
$ErrorActionPreference = 'Stop'
if (!$env:RUNNER_TEMP -or !$env:XAPP_PACKS) { throw 'Missing release metadata' }
$profileDir = Join-Path $env:RUNNER_TEMP 'first-use'
$data = "$profileDir/XAppSigner"
$project = "$profileDir/Example.xcodeproj"
New-Item -ItemType Directory -Path "$data/downloads",$project,"$profileDir/bin" | Out-Null
$packs = $env:XAPP_PACKS | ConvertFrom-Json
foreach ($pack in $packs.swift,$packs.rust,$packs.dotnet,$packs.xibtool) {
    New-Item -ItemType HardLink -Path "$data/downloads/$($pack.name)" -Target (Resolve-Path "dist/$($pack.name)") | Out-Null
}
$exe = Join-Path "$profileDir/bin" (Split-Path $Cli -Leaf)
Copy-Item -LiteralPath $Cli -Destination $exe
if ($IsWindows) {
    Copy-Item (Join-Path (Split-Path $Cli) 'vcruntime140.dll') "$profileDir/bin"
    $env:LOCALAPPDATA = $profileDir
    $env:PATH = "$env:SystemRoot\System32"
} else {
    $env:XDG_CONFIG_HOME = $profileDir
    New-Item -ItemType SymbolicLink -Path "$profileDir/bin/gzip" -Target /usr/bin/gzip | Out-Null
    $env:PATH = "$profileDir/bin"
}
Set-Content "$profileDir/main.c" 'int main(void) { return 0; }' -Encoding ascii
$desktopSdk = "$profileDir/MacOSX.sdk"
New-Item -ItemType Directory -Path "$desktopSdk/usr/lib" -Force | Out-Null
'{"CanonicalName":"macosx14.0","Version":"14.0"}' | Set-Content "$desktopSdk/SDKSettings.json" -Encoding ascii
@'
--- !tapi-tbd
tbd-version: 4
targets: [ arm64-macos, x86_64-macos ]
install-name: '/usr/lib/libSystem.B.dylib'
exports:
  - targets: [ arm64-macos, x86_64-macos ]
    symbols: [ dyld_stub_binder ]
...
'@ | Set-Content "$desktopSdk/usr/lib/libSystem.tbd" -Encoding ascii
@'
{
  "localizations":{"development":"en"},"configurations":["Release"],"default-configuration":"Release",
  "build-settings":{"IPHONEOS_DEPLOYMENT_TARGET":"16.0","SDKROOT":"iphoneos","GENERATE_INFOPLIST_FILE":"YES"},
  "files":[{"path":"main.c","target-membership":["Main/compile-sources"]}],
  "targets":[{"name":"Main","id":"111111111111111111111111","product-type":"application",
    "build-settings":{"PRODUCT_BUNDLE_IDENTIFIER":"org.example.client"},"build-phases":["compile-sources","frameworks"]}]
}
'@ | Set-Content "$project/project.xcproj" -Encoding ascii
& $exe build $project --plan --json
if ($LASTEXITCODE -or (Test-Path "$data/tools")) { throw 'Unexpected installation during analysis' }
foreach ($pass in 'first','cached') {
    $output = "$profileDir/$pass.ipa"
    $result = & $exe build $project --output $output --json | ConvertFrom-Json
    if ($LASTEXITCODE -or !$result.ok -or !$result.ipa -or !(Test-Path $output)) { throw "Failed $pass build: $($result.error)" }
    foreach ($pack in $packs.swift,$packs.rust) {
        if (!(Test-Path "$data/tools/$($pack.sha256)")) { throw "Missing $($pack.name)" }
    }
    foreach ($desktopArch in 'arm64','x86_64') {
        $appName = "$pass-$desktopArch"
        $app = "$profileDir/$appName.app"
        & $exe tools macos "$profileDir/main.c" $desktopSdk $app org.example.desktop --arch $desktopArch --minimum 13.0
        if ($LASTEXITCODE -or !(Test-Path "$app/Contents/Info.plist") -or !(Test-Path "$app/Contents/MacOS/$appName")) {
            throw "Failed $pass macOS $desktopArch build"
        }
    }
    if ($IsWindows -and $pass -eq 'first') {
        & $Cli setup-ios --tools-only
        if ($LASTEXITCODE -or (Test-Path "$data/tools/$($packs.xibtool.sha256)")) {
            throw 'Bundled setup must use the installed xibtool'
        }
    }
    & $exe setup-ios --tools-only
    if ($LASTEXITCODE) { throw "Failed $pass tool setup" }
    foreach ($pack in $packs.dotnet,$packs.xibtool) {
        if (!(Test-Path "$data/tools/$($pack.sha256)")) { throw "Missing $($pack.name)" }
    }
    if ($IsLinux) {
        $shell = "$data/tools/$($packs.dotnet.sha256)/pwsh/pwsh"
        $version = & $shell -NoProfile -NonInteractive -Command '$PSVersionTable.PSVersion.ToString()'
        if ($LASTEXITCODE -or $version -ne $PSVersionTable.PSVersion.ToString()) {
            throw "Failed $pass PowerShell check. Got version '$version'"
        }
    }
    $ibDir = "$data/tools/$($packs.xibtool.sha256)/xibtool"
    if (!(Test-Path -LiteralPath "$ibDir/LICENSE-Paron" -PathType Leaf)) { throw 'Missing Interface Builder attribution' }
    $compiler = if ($IsWindows) { "$ibDir/xibtool.exe" } else { "$ibDir/xibtool" }
    $panel = "$profileDir/$pass.nib"
    & $compiler --compile $panel "$PSScriptRoot/../../xibtool/tests/fixtures/Panel.xib" --minimum-deployment-target 27.0 --module Demo
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $panel).Hash -ne '58111baa416defde4ed8633f67b1e4d17ff9093c8e3fa7501f44e8dfb30db343') {
        throw "Invalid $pass NIB from the installed compiler"
    }
    if ($pass -eq 'first') { Rename-Item "$data/downloads" 'used' }
}
