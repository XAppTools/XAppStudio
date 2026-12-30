#requires -Version 7.2
param(
    [Parameter(Mandatory)][string]$Project,
    [Parameter(Mandatory)][string]$App,
    [string]$Properties,
    [string]$Prepare
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/paths.ps1"
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE = 'true'
$env:CARGO_NET_OFFLINE = 'true'
$cache = if ($env:XAPP_DOTNET_CACHE) { [IO.Path]::GetFullPath($env:XAPP_DOTNET_CACHE) } else { Join-Path $PWD 'artifacts/dotnet-ios' }
$App = [IO.Path]::GetFullPath($App)
$work = Join-Path $PSScriptRoot 'work'
$frameworks = Join-Path $App 'Frameworks'
New-Item -ItemType Directory -Force -Path $work,$cache,$frameworks | Out-Null
$lease = [IO.File]::Open("$cache/build.lock",'OpenOrCreate','ReadWrite','None')
try {
    $packages = if ($env:NUGET_PACKAGES) { $env:NUGET_PACKAGES } else { "$HOME/.nuget/packages" }
    $options = @('-p:Configuration=Release','-p:RuntimeIdentifier=ios-arm64','-p:Registrar=dynamic',
        '-p:PublishReadyToRun=false','-p:NuGetAudit=false',
        "-p:ArtifactsPath=$cache/managed")
    if ($env:XAPP_DOTNET_RESTORE -ne '1') { $options += "-p:RestoreSources=$packages" }
    # Xamarin.Shared.props otherwise enables Mac build tasks on every non-Windows host.
    if ($IsLinux) { $options += '-p:IsMacEnabled=false' }
    if ($Properties) { $options += "-p:$Properties" }
    $initial = & dotnet msbuild $Project @options -nologo -getProperty:TargetFrameworks,TargetFramework,NuGetLockFilePath,MSBuildProjectDirectory
    if ($LASTEXITCODE) { throw "Cannot evaluate target frameworks. $initial" }
    $initial = ($initial | ConvertFrom-Json).Properties
    if ($initial.TargetFrameworks) {
        $targets = @($initial.TargetFrameworks.Split(';') -match '^net11\.0-ios[\d.]*$')
        if ($targets.Count -ne 1) { throw 'Select exactly one net11.0-ios target.' }
        $options += "-p:TargetFramework=$($targets[0])"
    } elseif ($initial.TargetFramework -notmatch '^net11\.0-ios[\d.]*$') {
        throw 'This compiler requires a .NET 11 iOS application.'
    }
    $lock = if ($initial.NuGetLockFilePath) { $initial.NuGetLockFilePath } else { 'packages.lock.json' }
    if (Test-Path -LiteralPath ([IO.Path]::GetFullPath($lock,$initial.MSBuildProjectDirectory))) { $options += '-p:RestoreLockedMode=true' }
    & dotnet build $Project @options
    if ($LASTEXITCODE) { throw 'Managed iOS build failed. Check the local NuGet cache and workload.' }
    $query = & dotnet msbuild $Project @options -nologo -getProperty:TargetDir,AssemblyName,ApplicationId,ApplicationVersion,ApplicationDisplayVersion,ApplicationTitle,SupportedOSPlatformVersion,AppBundleManifest,ProjectAssetsFile,NetCoreRoot,TargetFramework,IntermediateOutputPath,MSBuildProjectDirectory,AppIcon,CodesignEntitlements,OutputType -getItem:BundleResource,Content,NativeReference,ImageAsset,InterfaceDefinition
    if ($LASTEXITCODE) { throw "Cannot evaluate the iOS project. $query" }
    $model = $query | ConvertFrom-Json
    $p = $model.Properties
    $bin = $p.TargetDir
    $name = $p.AssemblyName
    $minimum = $p.SupportedOSPlatformVersion
    if ($p.OutputType -ne 'Exe' -or $name -notmatch '^[\w.-]+$' -or $name -in '.', '..' -or
        $minimum -notmatch '^\d+\.\d+(\.\d+)?$' -or [version]$minimum -gt [version]$env:XAPP_SDK_VERSION) {
        throw 'Select a .NET 11 iOS application and a matching iPhoneOS SDK.'
    }
    $config = Get-Content -Raw -LiteralPath "$bin/$name.runtimeconfig.json" | ConvertFrom-Json -AsHashtable
    $ios = ($config.runtimeOptions.includedFrameworks | Where-Object name -eq 'Microsoft.iOS').version
    $version = [version]$ios
    $native = "$($p.NetCoreRoot)packs/Microsoft.iOS.Runtime.ios-arm64.net11.0_$($version.Major).$($version.Minor)/$ios/runtimes/ios-arm64/native"
    $env:IPHONEOS_DEPLOYMENT_TARGET = $minimum
    $swift = $env:XAPP_SWIFT_RESOURCES
    $sdk = $env:SDKROOT
    $link = @('-arch','arm64','-platform_version','ios',$minimum,$env:XAPP_SDK_VERSION,
        '-syslibroot',$sdk,'-rpath','@executable_path/Frameworks','-L',"$sdk/usr/lib/swift",
        '-L',"$swift/iphoneos",'-F',$frameworks,'-dead_strip','-export_dynamic','-ObjC')
    $clang = if ($env:XAPP_CC) { $env:XAPP_CC } else { (Get-Command clang -CommandType Application | Select-Object -First 1).Source }

    $manifest = $p.AppBundleManifest
    if (!$manifest) { $manifest = 'Info.plist' }
    $manifest = [IO.Path]::GetFullPath($manifest, $p.MSBuildProjectDirectory)
    [xml]$info = Get-Content -LiteralPath $manifest -Raw
    $dict = $info.plist.dict
    function Set-PlistValue([string]$Key,[string]$Type,[string]$Value) {
        $node = $dict.SelectSingleNode("key[.='$Key']")
        if (!$Value -and $Type -eq 'string') { return }
        if ($node) { $node.NextSibling.InnerText = $Value; return }
        $node = $info.CreateElement('key')
        $node.InnerText = $Key
        [void]$dict.AppendChild($node)
        $node = $info.CreateElement($Type)
        $node.InnerText = $Value
        [void]$dict.AppendChild($node)
    }
    Set-PlistValue CFBundleExecutable string $name
    Set-PlistValue CFBundleName string $name
    Set-PlistValue CFBundleDisplayName string $p.ApplicationTitle
    Set-PlistValue CFBundleIdentifier string $p.ApplicationId
    Set-PlistValue CFBundleVersion string $p.ApplicationVersion
    Set-PlistValue CFBundleShortVersionString string $p.ApplicationDisplayVersion
    Set-PlistValue CFBundleInfoDictionaryVersion string '6.0'
    Set-PlistValue CFBundlePackageType string APPL
    Set-PlistValue MinimumOSVersion string $minimum
    Set-PlistValue DTPlatformName string iphoneos
    Set-PlistValue DTSDKName string "iphoneos$env:XAPP_SDK_VERSION"
    if (!$dict.SelectSingleNode("key[.='UILaunchScreen' or .='UILaunchStoryboardName']")) {
        Set-PlistValue UILaunchScreen dict ''
    }
    if (!$dict.SelectSingleNode("key[.='CFBundleSupportedPlatforms']")) {
        Set-PlistValue CFBundleSupportedPlatforms array ''
        $dict.LastChild.InnerXml = '<string>iPhoneOS</string>'
    }
    $intermediate = [IO.Path]::GetFullPath($p.IntermediateOutputPath, $p.MSBuildProjectDirectory)
    $catalogs = @(foreach ($asset in $model.Items.ImageAsset) {
        if ($asset.FullPath -match '^(.+?\.xcassets)(?:[\\/]|$)') { $Matches[1] }
    })
    $catalogs += @(Get-ChildItem -LiteralPath $intermediate -Recurse -Directory -Filter '*.xcassets' | ForEach-Object FullName)
    if ($catalogs.Count) {
        $catalogs = @($catalogs | Sort-Object -Unique)
        $flags = @('--compile',$App,'--platform','iphoneos','--minimum-deployment-target',$minimum,'--output-partial-info-plist',"$work/icons.plist")
        if ($p.AppIcon) { $flags += '--app-icon',$p.AppIcon }
        foreach ($family in $dict.SelectNodes("key[.='UIDeviceFamily']/following-sibling::*[1]/integer")) {
            $flags += '--target-device',$(if ($family.InnerText -eq '2') { 'ipad' } else { 'iphone' })
        }
        $actool = $env:XAPP_ACTOOL ?? 'xactool'
        & $actool @flags @catalogs
        if ($LASTEXITCODE) { throw 'Asset catalog compilation failed.' }
        [xml]$partial = Get-Content "$work/icons.plist" -Raw
        foreach ($key in $partial.SelectNodes('/plist/dict/key')) {
            if ($key.InnerText -notin 'CFBundleIcons','CFBundleIcons~ipad','CFBundleIconName','CFBundleIconFiles','NSAccentColorName') { throw "Unexpected asset key $($key.InnerText)" }
            $old = $dict.SelectSingleNode("key[.='$($key.InnerText)']")
            if ($old) {
                [void]$dict.RemoveChild($old.NextSibling)
                [void]$dict.RemoveChild($old)
            }
            [void]$dict.AppendChild($info.ImportNode($key,$true))
            [void]$dict.AppendChild($info.ImportNode($key.NextSibling,$true))
        }
    }
    $info.Save("$App/Info.plist")
    if ($p.CodesignEntitlements) {
        Copy-Item -LiteralPath ([IO.Path]::GetFullPath($p.CodesignEntitlements,$p.MSBuildProjectDirectory)) -Destination "$App/XApp.entitlements"
    }
    foreach ($item in $model.Items.BundleResource + $model.Items.Content) {
        $relative = $item.LogicalName ?? $item.Link ?? $item.Identity
        $dest = Resolve-BundlePath $App $relative
        New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
        Copy-Item -LiteralPath $item.FullPath -Destination $dest
    }
    Copy-Item "$bin/*.dll","$bin/$name.runtimeconfig.json" -Destination $App
    foreach ($file in Get-ChildItem $bin -Recurse -File -Include '*.ttf','*.otf','*.resources.dll') {
        $dest = Join-Path $App ([IO.Path]::GetRelativePath($bin,$file.FullName))
        New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
        Copy-Item -LiteralPath $file.FullName -Destination $dest
    }
    foreach ($lib in Get-ChildItem $bin -File -Filter '*.dylib' | Where-Object Name -Match '^lib(coreclr|clrjit|System\..+)\.dylib$') {
        Copy-Item -LiteralPath $lib.FullName -Destination $frameworks
        $link += "$frameworks/$($lib.Name)"
    }
    $references = @()
    foreach ($ref in $model.Items.NativeReference) {
        $references += @{path=$ref.FullPath; force=($ref.ForceLoad -eq 'true')}
    }
    foreach ($zip in Get-ChildItem $bin -File -Filter '*.resources.zip') {
        $directory = Join-Path $work $zip.BaseName
        [IO.Compression.ZipFile]::ExtractToDirectory($zip.FullName,$directory)
        [xml]$binding = Get-Content -Raw -LiteralPath "$directory/manifest"
        foreach ($ref in $binding.SelectNodes('/BindingAssembly/NativeReference')) {
            $path = Resolve-BundlePath $directory $ref.GetAttribute('Name')
            $references += @{path=$path; force=($ref.ForceLoad -eq 'true')}
            foreach ($framework in ($ref.Frameworks -split '\s+')) { if ($framework) { $link += '-framework',$framework } }
            foreach ($framework in ($ref.WeakFrameworks -split '\s+')) { if ($framework) { $link += '-weak_framework',$framework } }
            if ($ref.LinkerFlags) { throw "Unrecognized binding linker flags: $($ref.LinkerFlags)" }
        }
    }
    $assets = Get-Content $p.ProjectAssetsFile -Raw | ConvertFrom-Json -AsHashtable
    # PublishReadyToRun controls the app compilation. The runtime pack can already contain composite assemblies.
    $coreLib = Join-Path $App 'System.Private.CoreLib.dll'
    $stream = [IO.File]::OpenRead($coreLib)
    try {
        $reader = [System.Reflection.PortableExecutable.PEReader]::new($stream)
        try { $hasImage = $reader.PEHeaders.CorHeader.ManagedNativeHeaderDirectory.Size -gt 0 }
        finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
    $registration = ''
    $declaration = ''
    if ($hasImage) {
        . "$PSScriptRoot/runtime-image.ps1"
        $coreVersion = ($config.runtimeOptions.includedFrameworks | Where-Object name -eq 'Microsoft.NETCore.App').version
        $runtimeImage = Copy-CoreRuntimeImage -CoreLib $coreLib -Version $coreVersion -PackageRoots $assets.packageFolders.Keys -Frameworks $frameworks
        $link += $runtimeImage
        $declaration = @"
extern "C" char RTR_HEADER;
static xamarin_r2r_module runtime_modules[] = {{"$([IO.Path]::GetFileName($runtimeImage))", &RTR_HEADER}};
"@
        $registration = 'xamarin_r2r_modules = runtime_modules; xamarin_r2r_module_count = 1;'
    }
    foreach ($entry in $assets.libraries.Values) {
        if ($entry.type -ne 'package') { continue }
        foreach ($file in @($entry.files) -match '^runtimes/ios/native/[^/]+\.framework/Info.plist$') {
            $folder = Split-Path "$packages/$($entry.path)/$file"
            $references += @{path=$folder;force=$false}
        }
    }
    if ($Prepare) {
        $extra = & $Prepare -App $App -Output $bin -Work $work -Cache $cache -Toolchain $PSScriptRoot
        if ($extra) { $link += $extra }
    }
    $keys = $config.runtimeOptions.configProperties.Keys
    $keyList = ($keys | ForEach-Object { ConvertTo-Json -InputObject $_ -Compress }) -join ','
    $valueList = ($keys | ForEach-Object { ConvertTo-Json -InputObject ([string]$config.runtimeOptions.configProperties[$_]) -Compress }) -join ','
    @"
#include <xamarin/main.h>
extern "C" int xamarin_main(int, char **, enum XamarinLaunchMode);
extern "C" void xamarin_initialize_dynamic_registrar();
$declaration
static const char *keys[] = {$keyList};
static const char *values[] = {$valueList};
static void setup() {
    $registration
    xamarin_executable_name = "$name.dll";
    xamarin_arch_name = "arm64";
    xamarin_supports_dynamic_registration = true;
    // Populate the Objective-C trampolines before the managed runtime registers UIKit types.
    xamarin_initialize_dynamic_registrar();
    xamarin_runtime_config_property_count = sizeof(keys) / sizeof(*keys);
    xamarin_runtime_config_property_keys = keys;
    xamarin_runtime_config_property_values = values;
}
int main(int argc, char **argv) {
    xamarin_setup = setup;
    return xamarin_main(argc, argv, XamarinLaunchModeApp);
}
"@ | Set-Content "$work/main.mm" -Encoding utf8NoBOM
    & $clang -target "arm64-apple-ios$minimum" -isysroot $sdk -I $native -c "$work/main.mm" -o "$work/main.o"
    if ($LASTEXITCODE) { throw 'Failed to compile the CoreCLR application entry point.' }
    # Managed __Internal imports resolve by name. Native references alone omit the UIKit binding objects.
    $link += "$work/main.o",'-force_load',"$native/libxamarin-dotnet-coreclr.a","$swift/clang/lib/darwin/libclang_rt.ios.a",'-lSystem','-lobjc','-lc++','-lz','-licucore'
    foreach ($framework in 'Foundation','UIKit','CoreFoundation','CoreGraphics','Security','CFNetwork','QuartzCore','CoreText','CoreVideo','CoreMedia','AVFoundation','AudioToolbox','Metal','ImageIO','CoreImage','CoreServices','SystemConfiguration') {
        $link += '-framework',$framework
    }
    $interfaces = @(foreach ($item in $model.Items.InterfaceDefinition) {
        $logical = $item.LogicalName ?? $item.Link ?? $item.Identity
        @{source=$item.FullPath; name=$logical.Replace('\', '/')}
    })
    @{
        arguments=$link
        references=$references
        executable=$name
        interfaces=$interfaces
        minimum=$minimum
    } | ConvertTo-Json -Depth 4 | Set-Content "$work/link.json" -Encoding utf8NoBOM
} finally {
    $lease.Dispose()
}
