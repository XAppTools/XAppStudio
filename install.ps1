#requires -Version 7.2
[CmdletBinding(SupportsShouldProcess, DefaultParameterSetName='Package')]
param(
    [Parameter(Mandatory,ParameterSetName='Package',Position=0)][string]$Ipa,
    [Parameter(ParameterSetName='Package')][switch]$Install,
    [Parameter(ParameterSetName='Package')][switch]$AllowMissingMulticast,
    [Parameter(ParameterSetName='Package')][ValidatePattern('^[0-9A-Fa-f-]+$')][string]$Udid
)
$ErrorActionPreference = 'Stop'
if ($IsLinux) {
    if ($PSScriptRoot.EndsWith('/share/xapp-signer', [StringComparison]::Ordinal)) {
        $signer = [IO.Path]::GetFullPath('../../bin/xapp-signer', $PSScriptRoot)
    } else {
        $arch = switch ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
            'X64' { 'x86_64' }
            'Arm64' { 'aarch64' }
            default { throw 'Architettura Linux non supportata.' }
        }
        $signer = Join-Path $PSScriptRoot "dist/linux/xapp-signer-linux-$arch"
    }
    if (![IO.File]::Exists($signer)) { throw 'Esegui make linux o installa la CLI insieme alla GUI.' }
} else {
    $signer = if (Test-Path -LiteralPath "$PSScriptRoot/Cargo.toml") {
        Join-Path $PSScriptRoot 'dist/windows/xapp-signer.exe'
    } else {
        Join-Path $PSScriptRoot 'dist/xapp-signer.exe'
    }
    if (!(Test-Path -LiteralPath $signer -PathType Leaf)) { throw 'Eseguire prima .\build.ps1' }
}
if (!(Test-Path -LiteralPath $Ipa -PathType Leaf) -or [IO.Path]::GetExtension($Ipa) -ne '.ipa') {
    throw 'Indica un file IPA esistente.'
}
$path = (Get-Item -LiteralPath $Ipa).FullName
if (!$Install) {
    & $signer inspect $path
} else {
    if (!$PSCmdlet.ShouldProcess($path, 'Registra, firma e installa via USB')) { return }
    $options = @('sign','--preserve-capabilities','--apple-id','--package',$path,'--register-and-install')
    if ($Udid) { $options += @('--udid',$Udid) }
    if ($AllowMissingMulticast) { $options += '--allow-missing-multicast' }
    & $signer @options
}
if ($LASTEXITCODE -ne 0) { throw "XAppStudio ha restituito $LASTEXITCODE." }
