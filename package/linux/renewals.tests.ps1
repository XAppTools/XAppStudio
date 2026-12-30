#requires -Version 7.2
# Exercise user timers without an active systemd session or an Apple account.
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
$previous = $env:XDG_CONFIG_HOME
$original = $env:LOCALAPPDATA
$installerPath = (Resolve-Path "$PSScriptRoot/../../install.ps1").Path
$calls = [Collections.Generic.List[string]]::new()
function systemctl {
    $global:LASTEXITCODE = 0
    if ($args[0] -ne '--user') { throw 'Expected a user manager' }
    $calls.Add(($args -join ' '))
    if ($args[1] -eq 'show') {
        if ($args[3] -eq '--property=UnitFileState') { 'enabled' } else { '42' }
    }
    if ($args[1] -eq 'enable' -and $reject) { $global:LASTEXITCODE = 1 }
}
function Get-ScheduledTask($TaskPath) { @() }
try {
    $env:XDG_CONFIG_HOME = $root
    $env:LOCALAPPDATA = $root
    [void][IO.Directory]::CreateDirectory($root)
    $null = . $installerPath -ListSchedules
    . "$PSScriptRoot/renewals.ps1"
    $units = Join-Path $root 'systemd/user'
    $launcher = @('/opt/Sign App/XApp.AppImage', '--xapp-install')
    $first = [datetime]::new(2030, 1, 25)
    foreach ($days in -1, 0, 1, 5, 6, 12, 13) {
        $expected = $first.AddDays(6 * [Math]::Ceiling($days/6)).AddHours(19)
        if ((Get-IntervalDate $first $first.AddDays($days)) -ne $expected) { throw 'Wrong interval' }
    }
    $job = [ordered]@{
        ipa='/tmp/Test [è] "quoted" $HOME %i.ipa'; device='ABCD-1234'
        multicast=$true; logon=$true; due='20300125'
    }
    $name = Get-RenewalName $job.ipa $job.device
    Register-UserRenewal $job $launcher $units
    $service = Get-ChildItem -LiteralPath $units -Filter '*.service'
    $body = [IO.File]::ReadAllText($service.FullName)
    if (!$body.Contains('"/opt/Sign App/XApp.AppImage" "--xapp-install"') -or
        !$body.Contains('\"quoted\" $$HOME %%i.ipa"') -or !$body.Contains('"-AllowMissingMulticast"') -or
        $body.Contains('-FixedInterval') -or $calls[1] -notlike '--user enable --now *.timer') { throw 'Incorrect launch command' }
    $timer = [IO.Path]::ChangeExtension($service.FullName, 'timer')
    if (![IO.File]::ReadAllText($timer).Contains('OnStartupSec=30s')) { throw 'Missing login trigger' }
    $items = @(Get-UserRenewals $launcher $units)
    if ($items.Count -ne 1 -or $items[0].ipa -cne $job.ipa -or !$items[0].logon -or
        !$items[0].enabled -or $items[0].result -ne 42 -or $items[0].name -ne $name) { throw 'Invalid timer list' }
    if (@(Get-UserRenewals @('/other') $units).Count) { throw 'Foreign timer exposed' }
    try {
        Register-UserRenewal $job $launcher $units
        throw 'Overwrote registered timer'
    } catch { if ($_.Exception.Message -notlike 'Rinnovo già presente*') { throw } }
    [IO.File]::AppendAllText($timer, 'changed')
    try {
        Get-UserRenewals $launcher $units $name
        throw 'Removed a modified timer'
    } catch { if ($_.Exception.Message -notlike 'Rinnovo non trovato*') { throw } }
    [IO.File]::WriteAllText($timer, (New-RenewalUnits $job $launcher).timer)
    Get-UserRenewals $launcher $units $name
    if ([IO.File]::Exists($timer) -or [IO.File]::Exists($service.FullName)) { throw 'Timer not removed' }
    $job.logon = $false
    $fixed = New-RenewalUnits $job $launcher
    if (!$fixed.service.Contains('"-FixedInterval"') -or $fixed.timer.Contains('OnStartupSec') -or
        !$fixed.timer.Contains('OnCalendar=*-*-* 19:00:00')) { throw 'Incorrect fixed timer' }
    $reject = $true
    try {
        Register-UserRenewal $job $launcher $units
        throw 'Failed registration reported success'
    } catch { if ($_.Exception.Message -notlike 'systemctl --user enable*') { throw } }
    if ((Get-ChildItem -LiteralPath $units).Count) { throw 'Left partial registration' }
    $reject = $false
    if ($IsLinux) {
        $ipa = Join-Path $root 'Test [è] & app.ipa'
        [IO.File]::WriteAllText($ipa, '')
        & $installerPath -Schedule -Ipa $ipa -Udid 1111 -AtLogon
        $list = @(& $installerPath -ListSchedules | ConvertFrom-Json)
        if ($list.Count -ne 1 -or $list[0].ipa -cne $ipa) { throw 'Cannot list from install.ps1' }
        & $installerPath -RemoveSchedule $list[0].name
    }
    if ((& $installerPath -ListSchedules) -ne '[]') { throw 'Expected an empty schedule list' }
    'Linux renewal checks passed'
} finally {
    $env:XDG_CONFIG_HOME = $previous
    $env:LOCALAPPDATA = $original
    if ((Resolve-Path -LiteralPath $root).Path -cne $root) { throw 'Unexpected test directory.' }
    Remove-Item -LiteralPath $root -Recurse -Force
}
