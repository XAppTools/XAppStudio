#requires -Version 7.2
[CmdletBinding(SupportsShouldProcess, DefaultParameterSetName='Package')]
param(
    [Parameter(Mandatory,ParameterSetName='Package',Position=0)][string]$Ipa,
    [Parameter(ParameterSetName='Package')][switch]$Install,
    [Parameter(ParameterSetName='Package')][switch]$AllowMissingMulticast,
    [Parameter(ParameterSetName='Package')][ValidatePattern('^[0-9A-Fa-f-]+$')][string]$Udid,
    [Parameter(ParameterSetName='Package')][switch]$Schedule,
    [Parameter(ParameterSetName='Package')][switch]$AtLogon,
    [Parameter(ParameterSetName='Package')][switch]$FixedInterval,
    [Parameter(ParameterSetName='Package')][ValidatePattern('^[0-9]{8}$')][string]$DueFrom,
    [Parameter(Mandatory,ParameterSetName='List')][switch]$ListSchedules,
    [Parameter(Mandatory,ParameterSetName='Remove')][ValidatePattern('^XApp Signer - [0-9A-F]{12}$')][string]$RemoveSchedule
)
$ErrorActionPreference = 'Stop'
if ($IsLinux) {
    . "$PSScriptRoot/package/linux/renewals.ps1"
    $config = if ([IO.Path]::IsPathFullyQualified([string]$env:XDG_CONFIG_HOME)) { $env:XDG_CONFIG_HOME } else { "$HOME/.config" }
    $units = Join-Path $config 'systemd/user'
    $launcher = @("$PSHOME/pwsh", '-NoProfile', '-NonInteractive', '-File', $PSCommandPath)
    if ($env:APPIMAGE -and $env:APPDIR -and $PSCommandPath -ceq "$env:APPDIR/usr/share/xapp-signer/install.ps1") {
        # The mount path changes each time. Start the original AppImage instead.
        $launcher = @($env:APPIMAGE, '--xapp-install')
    }
} else {
    $config = $env:LOCALAPPDATA
}
$renewals = Join-Path $config 'XAppSigner/renewals'

function Get-RenewalName([string]$Path, [string]$Device) {
    $bytes = [Text.Encoding]::UTF8.GetBytes("$Path|$Device")
    $suffix = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).Substring(0,12)
    "XApp Signer - $suffix"
}

function Get-RenewalDate([string]$Name, [string]$FirstDate) {
    $due = [datetime]::ParseExact($FirstDate, 'yyyyMMdd', [cultureinfo]::InvariantCulture)
    $stamp = Join-Path $renewals "$Name.last"
    if (Test-Path -LiteralPath $stamp -PathType Leaf) {
        $next = (Get-Item -LiteralPath $stamp).LastWriteTime.Date.AddDays(6)
        if ($next -gt $due) { return $next }
    }
    return $due
}

if ($ListSchedules -or $RemoveSchedule) {
    if ($IsLinux) {
        $items = @(Get-UserRenewals -Launcher $launcher -Directory $units -Remove $RemoveSchedule)
        if (!$RemoveSchedule) { ConvertTo-Json -InputObject $items -Compress }
        return
    }
    $prefix = [regex]::Escape(' -File "' + $PSCommandPath + '" -Ipa "')
    $pattern = '^-NoProfile( -NonInteractive -WindowStyle Hidden)?' + $prefix + '(?<ipa>[^"]+\.ipa)" -Install -Udid (?<device>[0-9a-f-]+)( -AllowMissingMulticast)?( -DueFrom (?<due>[0-9]{8}))?$'
    $items = foreach ($task in Get-ScheduledTask -TaskPath '\') {
        if ($task.TaskName -notmatch '^XApp Signer - [0-9A-F]{12}$' -or $task.Actions.Count -ne 1) { continue }
        $action = $task.Actions[0]
        if ([IO.Path]::GetFileName($action.Execute) -ne 'pwsh.exe' -or $action.Arguments -notmatch $pattern) { continue }
        $file = $Matches.ipa
        $device = $Matches.device
        $firstDate = $Matches.due
        if ($task.TaskName -ne (Get-RenewalName $file $device)) { continue }
        if ($RemoveSchedule) {
            if ($task.TaskName -ne $RemoveSchedule) { continue }
            if ($PSCmdlet.ShouldProcess($task.TaskName, 'Elimina rinnovo automatico')) {
                Unregister-ScheduledTask -InputObject $task -Confirm:$false
            }
            return
        }
        $info = Get-ScheduledTaskInfo -InputObject $task
        [pscustomobject]@{
            name = $task.TaskName
            ipa = $file
            device = $device
            next = if ($firstDate) { (Get-RenewalDate $task.TaskName $firstDate).ToString('dd/MM/yyyy') }
                   elseif ($info.NextRunTime) { $info.NextRunTime.ToString('dd/MM/yyyy HH:mm') } else { '' }
            logon = [bool]$firstDate
            enabled = $task.State -ne 'Disabled'
            result = $info.LastTaskResult
        }
    }
    if ($RemoveSchedule) { throw "Rinnovo non trovato per questa copia. Aggiorna l’elenco." }
    ConvertTo-Json -InputObject @($items) -Compress
    return
}
if ($AtLogon -and !$Schedule) { throw 'Usa -AtLogon con -Schedule.' }
if ($FixedInterval -and (!$IsLinux -or !$DueFrom)) { throw 'Usa -FixedInterval solo con -DueFrom su Linux.' }
if ($DueFrom) {
    if (!$Install -or !$Udid -or $Schedule -or ![IO.Path]::IsPathFullyQualified($Ipa)) {
        throw 'Il controllo richiede -Install, un percorso assoluto e -Udid.'
    }
    $taskName = Get-RenewalName $Ipa $Udid
    if ($FixedInterval) {
        $first = [datetime]::ParseExact($DueFrom, 'yyyyMMdd', [cultureinfo]::InvariantCulture)
        if ((Get-IntervalDate $first ([datetime]::Today)).Date -ne [datetime]::Today) { return }
    } elseif ([datetime]::Today -lt (Get-RenewalDate $taskName $DueFrom)) { return }
}
if ($IsLinux) {
    if ($PSScriptRoot.EndsWith('/share/xapp-signer', [StringComparison]::Ordinal)) {
        $signer = [IO.Path]::GetFullPath('../../bin/xapp-signer', $PSScriptRoot)
    } else {
        $arch = switch ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
            'X64' { 'x86_64' }
            'Arm64' { 'aarch64' }
            default { throw 'Architettura Linux non supportata.' }
        }
        $signer = Join-Path $PSScriptRoot "dist/xapp-signer-linux-$arch"
    }
    if (![IO.File]::Exists($signer)) { throw 'Esegui make linux o installa la CLI insieme alla GUI.' }
} else {
    $signer = Join-Path $PSScriptRoot 'dist/xapp-signer.exe'
    if (!(Test-Path -LiteralPath $signer -PathType Leaf)) { throw 'Eseguire prima .\build.ps1' }
}
if (!(Test-Path -LiteralPath $Ipa -PathType Leaf) -or [IO.Path]::GetExtension($Ipa) -ne '.ipa') {
    throw 'Indica un file IPA esistente.'
}
$path = (Get-Item -LiteralPath $Ipa).FullName
if ($Schedule) {
    if (!$Udid) { throw 'Per il rinnovo specificare -Udid del dispositivo USB.' }
    $taskName = Get-RenewalName $path $Udid
    if (!$PSCmdlet.ShouldProcess($taskName, 'Firma e installa ogni 6 giorni alle 19')) { return }
    $first = [datetime]::Today.AddDays(6)
    if ($IsLinux) {
        $job = [ordered]@{
            ipa=$path; device=$Udid; multicast=[bool]$AllowMissingMulticast
            logon=[bool]$AtLogon; due=$first.ToString('yyyyMMdd', [cultureinfo]::InvariantCulture)
        }
        Register-UserRenewal $job $launcher $units
        return
    }
    $arguments = '-NoProfile'
    if ($AtLogon) { $arguments += ' -NonInteractive -WindowStyle Hidden' }
    $arguments += ' -File "{0}" -Ipa "{1}" -Install -Udid {2}' -f $PSCommandPath,$path,$Udid
    if ($AllowMissingMulticast) { $arguments += ' -AllowMissingMulticast' }
    $options = @{}
    if ($AtLogon) {
        $arguments += ' -DueFrom ' + $first.ToString('yyyyMMdd', [cultureinfo]::InvariantCulture)
        $trigger = @(
            New-ScheduledTaskTrigger -Daily -At $first.AddHours(19)
            New-ScheduledTaskTrigger -AtLogOn -User ([Security.Principal.WindowsIdentity]::GetCurrent().Name)
        )
        $options.Settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 30)
    } else {
        $trigger = New-ScheduledTaskTrigger -Daily -DaysInterval 6 -At $first.AddHours(19)
    }
    $action = New-ScheduledTaskAction -Execute (Join-Path $PSHOME 'pwsh.exe') -Argument $arguments
    Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger @options
    return
}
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
if ($DueFrom -and !$FixedInterval) {
    $dir = [IO.Directory]::CreateDirectory($renewals)
    [IO.File]::WriteAllText((Join-Path $dir.FullName "$taskName.last"), '')
}
