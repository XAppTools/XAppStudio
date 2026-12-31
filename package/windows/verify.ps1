$ErrorActionPreference = 'Stop'
$arch = $env:ARCH
$setup = "XApp-Signer-windows-$arch-setup.exe"
$checksums = Get-Content "dist\SHA256SUMS-windows-$arch"
$filesToCheck = @($setup) + @('swift','rust','dotnet','xibtool' | ForEach-Object { "XApp-Tools-windows-$arch-$_.tar.gz" })
if ($checksums.Count -ne $filesToCheck.Count) { throw 'Incomplete checksums' }
foreach ($file in $filesToCheck) {
    $hash = (Get-FileHash -LiteralPath "dist\$file").Hash
    if ($checksums -notcontains "$hash  $file") { throw "Invalid checksum for $file" }
}
$payload = "$env:RUNNER_TEMP\windows-package\payload"
$dir = "$env:LOCALAPPDATA\Programs\XAppStudio"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\XAppSigner_is1'
$links = 'DesktopDirectory','Programs' | ForEach-Object { Join-Path ([Environment]::GetFolderPath($_)) 'XAppStudio.lnk' }
$uninstaller = "$dir\unins000.exe"
$flags = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'

function Assert-Clean {
    foreach ($path in @($key,$dir) + $links) {
        if (Test-Path -LiteralPath $path) { throw "Unexpected installation component $path" }
    }
}

Assert-Clean
$preference = "$env:LOCALAPPDATA\XAppSigner\language.txt"
if (Test-Path -LiteralPath $preference) { throw "Expected a clean test profile without $preference" }
$shell = New-Object -ComObject WScript.Shell
foreach ($pass in 'install','update') {
    $language = if ($pass -eq 'install') { 'chinesesimplified' } else { 'japanese' }
    $process = Start-Process ".\dist\$setup" -ArgumentList "$flags /LANG=$language" -Wait -PassThru -WindowStyle Hidden
    if ($process.ExitCode) { throw "Failed to $pass ($($process.ExitCode))" }
    if ((Get-Content -LiteralPath $preference -Raw) -cne 'zh') { throw "Incorrect language after $pass" }
    $entry = Get-ItemProperty -LiteralPath $key
    if ($entry.InstallLocation.TrimEnd('\') -ne $dir -or $entry.UninstallString.Trim('"') -ne $uninstaller) {
        throw 'Invalid uninstall registration'
    }
    foreach ($link in $links) {
        if ($shell.CreateShortcut($link).TargetPath -ne "$dir\dist\xapp-gui.exe") { throw "Invalid link $link" }
    }
    $version = & "$dir\dist\xapp-signer.exe" --version
    if ($LASTEXITCODE -or $version -ne "xapp-signer $($entry.DisplayVersion)") { throw 'Invalid installed CLI' }
}

$expected = @(
    'dist\xapp-signer.exe','dist\xapp-gui.exe','dist\vcruntime140.dll',
    'toolchain\assetkit\xactool.exe','toolchain\xibtool\xibtool.exe','crates\xibtool\LICENSE-Paron',
    'crates\xactool\build.rs','crates\xactool\THIRD-PARTY.txt',
    'package\windows\LICENSE.ChineseSimplified',
    'crates\xsigner\toolchain\vendor\omnisette\LICENSE',
    'README.md','LICENSE','install.ps1','setup-assets.ps1','setup-xibtool.ps1'
)
foreach ($crate in 'xibtool','xactool') {
    $expected += @('Cargo.toml','Cargo.lock','README.md','LICENSE' | ForEach-Object { "crates\$crate\$_" })
    $source = (Resolve-Path -LiteralPath "../$crate").Path
    $folders = @("$source\src","$source\tests")
    if ($crate -eq 'xactool') { $folders += "$source\swift","$source\vendor" }
    $expected += @(Get-ChildItem -LiteralPath $folders -File -Recurse |
        ForEach-Object { "crates\$crate\" + [IO.Path]::GetRelativePath($source, $_.FullName) })
}
foreach ($file in $expected) {
    if ((Get-FileHash -LiteralPath "$dir\$file").Hash -ne (Get-FileHash -LiteralPath "$payload\$file").Hash) {
        throw "Installed file differs from build output $file"
    }
}
$actual = Get-ChildItem -LiteralPath $dir -Recurse -File -Force | ForEach-Object { [IO.Path]::GetRelativePath($dir,$_.FullName) }
$diff = Compare-Object ($expected + 'unins000.exe' + 'unins000.dat') $actual
if ($diff) { throw "Unexpected installation contents $diff" }
& "$dir\toolchain\assetkit\xactool.exe" --version --output-format human-readable-text
if ($LASTEXITCODE) { throw 'Installed xactool is unavailable' }
$panel = Join-Path $env:RUNNER_TEMP "$([guid]::NewGuid()).nib"
& "$dir\toolchain\xibtool\xibtool.exe" --compile $panel "$dir\crates\xibtool\tests\fixtures\Panel.xib" --minimum-deployment-target 27.0 --module Demo
if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $panel).Hash -ne '58111baa416defde4ed8633f67b1e4d17ff9093c8e3fa7501f44e8dfb30db343') {
    throw 'Invalid NIB from bundled xibtool'
}
Remove-Item -LiteralPath $panel
$machine = @{x64=0x8664; arm64=0xaa64}[$arch]
foreach ($pe in 'xapp-signer.exe','xapp-gui.exe','vcruntime140.dll') {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead("$dir\dist\$pe"))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $machine) { throw "Invalid $arch file $pe" }
    } finally { $reader.Dispose() }
}

$ipa = Join-Path $env:RUNNER_TEMP "$([guid]::NewGuid()).ipa"
$tasks = @()
try {
    New-Item -ItemType File -Path $ipa | Out-Null
    $tasks += & "$dir\dist\xapp-signer.exe" renewal add $ipa --udid 1111 --at-logon
    $tasks += & "$payload\dist\xapp-signer.exe" renewal add $ipa --udid 2222
    if ($tasks.Count -ne 2) { throw 'Missing test renewals' }
    $items = @(& "$dir\dist\xapp-signer.exe" renewal list | ConvertFrom-Json)
    if ($items.Count -ne 1 -or !$items[0].logon -or $items[0].name -ne $tasks[0]) {
        throw 'Incorrect logon renewal or installation scope'
    }
    $lock = [IO.File]::Open("$dir\dist\xapp-gui.exe",'Open','Read','None')
    try {
        $process = Start-Process $uninstaller -ArgumentList $flags -Wait -PassThru -WindowStyle Hidden
        if (!$process.ExitCode -or !(Test-Path $key)) { throw 'Locked installation was not protected' }
    } finally { $lock.Dispose() }
    Get-ScheduledTask -TaskPath '\' -TaskName $tasks[0] -ErrorAction Stop | Out-Null
    $process = Start-Process $uninstaller -ArgumentList $flags -Wait -PassThru -WindowStyle Hidden
    if ($process.ExitCode) { throw "Uninstall failed ($($process.ExitCode))" }
    if ((Get-Content -LiteralPath $preference -Raw) -cne 'zh') { throw 'Language preference lost' }
    Assert-Clean
    $remaining = Get-ScheduledTask -TaskPath '\' | Select-Object -ExpandProperty TaskName
    if ($tasks[0] -in $remaining -or $tasks[1] -notin $remaining) { throw 'Incorrect renewal cleanup' }
} finally {
    foreach ($task in $tasks) {
        if (Get-ScheduledTask -TaskPath '\' -TaskName $task -ErrorAction SilentlyContinue) {
            Unregister-ScheduledTask -TaskPath '\' -TaskName $task -Confirm:$false
        }
    }
    Remove-Item -LiteralPath $ipa
}
$custom = Join-Path $env:RUNNER_TEMP "Custom folder $([guid]::NewGuid())"
New-Item -ItemType Directory -Path "$custom\toolchain" | Out-Null
Set-Content "$custom\toolchain\keep.txt" 'user data'
$process = Start-Process ".\dist\$setup" -ArgumentList "$flags /DIR=`"$custom`"" -Wait -PassThru -WindowStyle Hidden
if ($process.ExitCode) { throw 'Custom installation failed' }
$process = Start-Process "$custom\unins000.exe" -ArgumentList $flags -Wait -PassThru -WindowStyle Hidden
if ($process.ExitCode -or (Get-Content "$custom\toolchain\keep.txt") -ne 'user data') { throw 'Custom cleanup failed' }
Assert-Clean
if ((Get-Content -LiteralPath $preference -Raw) -cne 'zh') { throw 'Reinstallation altered the saved language' }
Remove-Item -LiteralPath $preference
Remove-Item -LiteralPath "$custom\toolchain\keep.txt"
[IO.Directory]::Delete("$custom\toolchain")
[IO.Directory]::Delete($custom)
Write-Output "$version - Windows $arch verified"
