#requires -Version 7.2
param(
    [Parameter(Mandatory)][string]$SwiftBin,
    [string]$Scratch = (Join-Path ([IO.Path]::GetTempPath()) 'XAppMacros')
)
$ErrorActionPreference = 'Stop'
$revision = '4c5d7cad3c01f50629ac06141a112bcdaf17a77e'
$source = Join-Path (Split-Path -Parent $PSScriptRoot) 'helpers/OpenAppleMacros'
$SwiftBin = (Resolve-Path -LiteralPath $SwiftBin).Path
$ext = if ($IsWindows) { '.exe' } else { '' }
if (!(Test-Path -LiteralPath $source)) {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $source))
    git clone --depth 1 --branch v1.5.0 https://github.com/xtool-org/OpenAppleMacros.git $source
    if ($LASTEXITCODE) { throw 'Cannot fetch OpenAppleMacros' }
}
$head = git -C $source rev-parse HEAD
if ($LASTEXITCODE -or $head -ne $revision) { throw 'Expected OpenAppleMacros v1.5.0' }
$changes = git -C $source status --porcelain
if ($LASTEXITCODE -or $changes) { throw 'Use an unmodified OpenAppleMacros checkout' }
$options = @('--package-path',$source,'--scratch-path',$Scratch,'--build-system','native',
    '--only-use-versions-from-resolved-file','--disable-index-store','-c','release')
& "$SwiftBin/swift$ext" build @options -j 3 --product OpenAppleMacrosServer
if ($LASTEXITCODE) { throw 'Cannot build OpenAppleMacrosServer' }
$output = & "$SwiftBin/swift$ext" build @options --show-bin-path
if ($LASTEXITCODE) { throw 'Cannot find macro server' }
$licenses = "$SwiftBin/OpenAppleMacros-licenses"
[void][IO.Directory]::CreateDirectory($licenses)
Copy-Item "$source/LICENSE.md" "$licenses/OpenAppleMacros.md"
Copy-Item "$source/Sources/FoundationMacros/Vendored/LICENSE.md" "$licenses/Foundation.md"
Copy-Item "$source/Sources/FoundationMacros/Vendored/NOTICE.txt" $licenses
Copy-Item "$Scratch/checkouts/swift-syntax/LICENSE.txt" "$licenses/SwiftSyntax.txt" -Force
Copy-Item "$output/OpenAppleMacrosServer$ext" $SwiftBin
