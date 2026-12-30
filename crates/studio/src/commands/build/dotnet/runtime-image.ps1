# Resolve the precompiled CoreCLR image from the same pack as the bundled assemblies.
function Copy-CoreRuntimeImage {
    param([string]$CoreLib, [string]$Version, [string[]]$PackageRoots, [string]$Frameworks)
    if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?$') {
        throw 'Missing or invalid Microsoft.NETCore.App version in runtimeconfig.json.'
    }
    $relative = "microsoft.netcore.app.runtime.ios-arm64/$Version/runtimes/ios-arm64/lib/net11.0"
    $image = 'Microsoft.NETCore.App.r2r.dylib'
    $hash = (Get-FileHash -LiteralPath $CoreLib -Algorithm SHA256).Hash
    foreach ($root in $PackageRoots) {
        $pack = Join-Path $root $relative
        $candidate = Join-Path $pack 'System.Private.CoreLib.dll'
        if (!(Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
        if ((Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash -ne $hash) { continue }
        $source = Join-Path $pack $image
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { continue }
        $destination = Join-Path $Frameworks $image
        Copy-Item -LiteralPath $source -Destination $destination -ErrorAction Stop
        return $destination
    }
    throw "Restore Microsoft.NETCore.App.Runtime.ios-arm64 $Version. No $image matches the bundled System.Private.CoreLib.dll."
}
