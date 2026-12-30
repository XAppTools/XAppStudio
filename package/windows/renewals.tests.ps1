#requires -Version 7.2
# Exercise install.ps1 without registering a task or contacting a device.
$ErrorActionPreference = 'Stop'
$install = (Resolve-Path "$PSScriptRoot\..\..\install.ps1").Path
$testTasks = [Collections.Generic.List[object]]::new()
function New-ScheduledTaskAction($Execute, $Argument) {
    [pscustomobject]@{Execute=$Execute; Arguments=$Argument}
}
function New-ScheduledTaskTrigger([switch]$Daily, $DaysInterval, $At, [switch]$AtLogOn, $User) {
    [pscustomobject]@{Daily=$Daily; Days=$DaysInterval; At=$At; Logon=$AtLogOn; User=$User}
}
function New-ScheduledTaskSettingsSet($MultipleInstances, [switch]$AllowStartIfOnBatteries,
    [switch]$DontStopIfGoingOnBatteries, $ExecutionTimeLimit) {
    if ($MultipleInstances -ne 'IgnoreNew') { throw 'Concurrent checks' }
    return @{}
}
function Register-ScheduledTask($TaskName, $Action, $Trigger, $Settings) {
    $testTasks.Add([pscustomobject]@{TaskName=$TaskName; Actions=@($Action); Triggers=@($Trigger); State='Ready'})
}
function Get-ScheduledTask($TaskPath) { $testTasks }
function Get-ScheduledTaskInfo($InputObject) {
    [pscustomobject]@{NextRunTime=$InputObject.Triggers[0].At; LastTaskResult=0}
}
function Unregister-ScheduledTask($InputObject, [switch]$Confirm) {
    if (!$testTasks.Remove($InputObject)) { throw 'Unknown task' }
}
$temp = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$ipa = Join-Path $temp 'Test [è] & app.ipa'
$original = $env:LOCALAPPDATA
$stamp = $null
try {
    $env:LOCALAPPDATA = $temp
    [void][IO.Directory]::CreateDirectory($temp)
    [IO.File]::WriteAllText($ipa, '')
    & $install -Schedule -Ipa $ipa -Udid 1111 -AtLogon -AllowMissingMulticast
    & $install -Schedule -Ipa $ipa -Udid 2222
    if ($testTasks.Count -ne 2 -or $testTasks[0].Triggers.Count -ne 2 -or
        !$testTasks[0].Triggers[1].Logon -or !$testTasks[0].Triggers[1].User -or
        $testTasks[1].Triggers[0].Days -ne 6) { throw 'Incorrect triggers' }
    $items = @(& $install -ListSchedules | ConvertFrom-Json)
    if ($items.Count -ne 2 -or !$items[0].logon -or $items[1].logon -or
        $items[0].ipa -ne $ipa -or $items[0].next -ne [datetime]::Today.AddDays(6).ToString('dd/MM/yyyy')) {
        throw 'Incorrect task metadata'
    }
    $today = [datetime]::Today.ToString('yyyyMMdd')
    $stamp = Join-Path $temp "XAppSigner\renewals\$($items[0].name).last"
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($stamp))
    [IO.File]::WriteAllText($stamp, '')
    # A recent success must suppress a new installation even if the IPA is gone.
    Remove-Item -LiteralPath $ipa
    & $install -Install -Ipa $ipa -Udid 1111 -DueFrom $today
    [IO.File]::SetLastWriteTime($stamp, [datetime]::Today.AddDays(-6))
    try {
        & $install -Install -Ipa $ipa -Udid 1111 -DueFrom $today
        throw 'Due renewal was skipped'
    } catch {
        if ($_.Exception.Message -ne 'Indica un file IPA esistente.') { throw }
    }
    & $install -RemoveSchedule $items[0].name
    if ($testTasks.Count -ne 1 -or $testTasks[0].TaskName -ne $items[1].name) { throw 'Wrong task removed' }
    $testTasks[0].Actions[0].Arguments = $testTasks[0].Actions[0].Arguments.Replace($install, 'C:\other\install.ps1')
    if ((& $install -ListSchedules) -ne '[]') { throw 'Foreign task exposed' }
    try {
        & $install -RemoveSchedule $items[1].name
        throw 'Foreign task accepted'
    } catch {
        if ($_.Exception.Message -notlike 'Rinnovo non trovato*') { throw }
    }
    'Renewal checks passed'
} finally {
    $env:LOCALAPPDATA = $original
    if (Test-Path -LiteralPath $ipa) { Remove-Item -LiteralPath $ipa }
    if ($stamp -and (Test-Path -LiteralPath $stamp)) { Remove-Item -LiteralPath $stamp }
    foreach ($folder in @("$temp\XAppSigner\renewals", "$temp\XAppSigner", $temp)) {
        if ([IO.Directory]::Exists($folder)) { [IO.Directory]::Delete($folder) }
    }
}
