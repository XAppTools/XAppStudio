# Build the sample applications on Windows or Linux with an authorized SDK.
param(
    [Parameter(Mandatory = $true)][string]$Cli,
    [Parameter(Mandatory = $true)][string]$Sdk,
    [Parameter(Mandatory = $true)][string]$Output,
    [ValidateSet('arm64','x86_64','universal')][string]$Architecture = 'arm64',
    [ValidateSet('unsigned','ad-hoc')][string]$Signing = 'unsigned'
)

$ErrorActionPreference = 'Stop'
$cliPath = (Resolve-Path -LiteralPath $Cli).Path
$sdkPath = (Resolve-Path -LiteralPath $Sdk).Path
$outputPath = [System.IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $outputPath) {
    throw "Select a new output directory: $outputPath"
}
New-Item -ItemType Directory -Path $outputPath | Out-Null
$project = Join-Path $PSScriptRoot 'MacOSFixtures.xcodeproj'
$triple = "$Architecture-apple-macosx13.0"
$targets = @('SwiftUIApp','AssetsApp','AppKitApp','MainMenu','LocalizedPackage','FrameworkApp','StoryboardApp')
foreach ($target in $targets) {
    $app = Join-Path $outputPath "$target.app"
    & $cliPath build $project --scheme $target --configuration Release --triple $triple --sdk $sdkPath --mac-signing $Signing --output $app --json
    if ($LASTEXITCODE -ne 0) {
        throw "$target failed. Review the build diagnostics."
    }
}
