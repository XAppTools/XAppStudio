#requires -Version 7.2
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/paths.ps1"
. "$PSScriptRoot/native-assets.ps1"
$first = Join-Path ([IO.Path]::GetTempPath()) "xapp-nuget-$([guid]::NewGuid())"
$second = Join-Path ([IO.Path]::GetTempPath()) "xapp-nuget-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $first,$second | Out-Null
try {
    $path = Join-Path $second 'native/1.0.0/runtimes/ios-arm64/native'
    $framework = Join-Path $path 'Sample.framework'
    New-Item -ItemType Directory -Path $framework -Force | Out-Null
    New-Item -ItemType File -Path "$framework/Info.plist","$framework/Sample","$path/libSample.dylib" | Out-Null
    $assets = @{
        targets = @{
            'net11.0-ios/ios-arm64' = @{
                'Native/1.0.0' = @{type='package'; native=@{
                    'runtimes/ios-arm64/native/Sample.framework/Info.plist'=@{}
                    'runtimes/ios-arm64/native/Sample.framework/Sample'=@{}
                    'runtimes/ios-arm64/native/libSample.dylib'=@{}
                    'runtimes/ios-arm64/native/_._'=@{}
                }}
            }
            'net11.0-ios/iossimulator-arm64' = @{
                'Unused/1.0.0' = @{type='package'; native=@{'simulator.dylib'=@{}}}
            }
        }
        libraries = @{
            'Native/1.0.0' = @{path='native/1.0.0'}
            'Unused/1.0.0' = @{path='unused/1.0.0'}
        }
        packageFolders = [ordered]@{$first=@{}; $second=@{}}
    }
    $references = @(Get-NativePackageReferences $assets 'net11.0-ios')
    if ($references.Count -ne 2 -or $references.path -notcontains $framework -or
        $references.path -notcontains (Join-Path $path 'libSample.dylib')) {
        throw 'Expected only the framework and device dylib from the second package root.'
    }
    Remove-Item -LiteralPath "$path/libSample.dylib"
    try {
        Get-NativePackageReferences $assets 'net11.0-ios' | Out-Null
        throw 'Unexpected acceptance of a missing native asset.'
    } catch {
        if ($_.Exception.Message -notlike 'Missing native asset *') { throw }
    }
    $item = @{Frameworks='CoreMotion Foundation'; WeakFrameworks='CoreHaptics'}
    [xml]$binding = '<NativeReference><Frameworks>CoreMotion Foundation</Frameworks><WeakFrameworks>CoreHaptics</WeakFrameworks></NativeReference>'
    foreach ($reference in $item,$binding.NativeReference) {
        $arguments = @(Get-NativeFrameworkArguments $reference)
        if (($arguments -join ' ') -cne '-framework CoreMotion -framework Foundation -weak_framework CoreHaptics') {
            throw 'Incorrect native framework arguments.'
        }
    }
    try {
        Get-NativeFrameworkArguments @{LinkerFlags='-unsupported'}
        throw 'Unexpected acceptance of unsupported flags.'
    } catch {
        if ($_.Exception.Message -notlike 'Unrecognized native reference linker flags:*') { throw }
    }
} finally {
    [IO.Directory]::Delete($first, $true)
    [IO.Directory]::Delete($second, $true)
}
