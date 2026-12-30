#requires -Version 7.2
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/runtime-image.ps1"
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
$pack = Join-Path $root 'microsoft.netcore.app.runtime.ios-arm64/11.0.1/runtimes/ios-arm64/lib/net11.0'
$frameworks = Join-Path $root 'Frameworks'
$appCore = Join-Path $root 'System.Private.CoreLib.dll'
$image = 'Microsoft.NETCore.App.r2r.dylib'
New-Item -ItemType Directory -Path $root | Out-Null
try {
    New-Item -ItemType Directory -Path $pack,$frameworks | Out-Null
    Set-Content -LiteralPath $appCore -Value 'test core'
    Set-Content -LiteralPath "$pack/System.Private.CoreLib.dll" -Value 'unrelated core'
    Set-Content -LiteralPath "$pack/$image" -Value 'test image'
    $params = @{CoreLib=$appCore; Version='11.0.1'; PackageRoots=@($root); Frameworks=$frameworks}
    try {
        Copy-CoreRuntimeImage @params
        throw 'Accepted an incompatible runtime pack.'
    } catch {
        if ($_.Exception.Message -notlike 'Restore Microsoft.NETCore.App.Runtime.ios-arm64*') { throw }
    }
    Copy-Item -LiteralPath $appCore -Destination $pack
    $path = Copy-CoreRuntimeImage @params
    if ($path -ne (Join-Path $frameworks $image) -or (Get-Content -LiteralPath $path) -ne 'test image') {
        throw 'The matching runtime image was not copied into Frameworks.'
    }
} finally {
    if ((Resolve-Path -LiteralPath $root).Path -ne $root) { throw 'Unexpected test directory.' }
    Remove-Item -LiteralPath $root -Recurse -Force
}
