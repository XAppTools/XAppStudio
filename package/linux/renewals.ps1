# User timers run the same installation command as an interactive renewal.
function Invoke-UserSystemctl {
    $out = & systemctl --user @args
    if ($LASTEXITCODE) { throw "systemctl --user $args non riuscito. Verifica la sessione systemd." }
    $out
}

function Get-IntervalDate([datetime]$First, [datetime]$Now) {
    $next = $First.Date.AddHours(19)
    if ($Now -gt $next) {
        $next = $next.AddDays(6 * [Math]::Ceiling(($Now - $next).TotalDays / 6))
    }
    $next
}

function New-RenewalUnits($Job, [string[]]$Launcher) {
    $arguments = $Launcher + @('-Ipa', $Job.ipa, '-Install', '-Udid', $Job.device, '-DueFrom', $Job.due)
    if ($Job.multicast) { $arguments += '-AllowMissingMulticast' }
    if (!$Job.logon) { $arguments += '-FixedInterval' }
    # ExecStart is a systemd command line. Quote each argument and escape specifiers.
    $command = foreach ($arg in $arguments) {
        if ($arg -match '[\x00-\x1f\x7f]') { throw 'Percorso con caratteri di controllo.' }
        '"' + $arg.Replace('\','\\').Replace('"','\"').Replace('%','%%').Replace('$','$$') + '"'
    }
    $metadata = ConvertTo-Json -InputObject $Job -Compress
    $startup = if ($Job.logon) { "OnStartupSec=30s`n" } else { '' }
    @{
        service = @"
# XApp Signer $metadata
[Service]
Type=oneshot
TimeoutStartSec=30min
UMask=0077
ExecStart=$($command -join ' ')
"@
        timer = @"
[Timer]
OnCalendar=*-*-* 19:00:00
${startup}AccuracySec=1s
[Install]
WantedBy=timers.target
"@
    }
}

function Register-UserRenewal($Job, [string[]]$Launcher, [string]$Directory) {
    $name = Get-RenewalName $Job.ipa $Job.device
    $unit = 'xapp-signer-' + $name.Substring($name.Length - 12)
    $files = New-RenewalUnits $Job $Launcher
    [void][IO.Directory]::CreateDirectory($Directory)
    $created = @()
    try {
        foreach ($kind in 'service','timer') {
            $file = Join-Path $Directory "$unit.$kind"
            if ([IO.File]::Exists($file)) { throw "Rinnovo già presente. Rimuovi $name prima di riprovare." }
            $stream = [IO.File]::Open($file, 'CreateNew', 'Write', 'None')
            $created += $file
            try {
                if ($IsLinux) {
                    & chmod 600 -- $file
                    if ($LASTEXITCODE) { throw "Controlla i permessi di $Directory." }
                }
                $stream.Write([Text.Encoding]::UTF8.GetBytes($files[$kind]))
            } finally { $stream.Dispose() }
        }
        Invoke-UserSystemctl daemon-reload
        Invoke-UserSystemctl enable --now "$unit.timer"
    } catch {
        if ($created.Count -eq 2) {
            try { Invoke-UserSystemctl disable --now "$unit.timer" }
            catch { Write-Warning $_.Exception.Message }
        }
        foreach ($file in $created) { [IO.File]::Delete($file) }
        throw
    }
}

function Get-UserRenewals {
    [CmdletBinding(SupportsShouldProcess)]
    param([string[]]$Launcher, [string]$Directory, [string]$Remove)
    if ([IO.Directory]::Exists($Directory)) {
        foreach ($file in [IO.Directory]::EnumerateFiles($Directory,'xapp-signer-*.service')) {
            $unit = [IO.Path]::GetFileNameWithoutExtension($file)
            if ($unit -cnotmatch '^xapp-signer-([A-F0-9]{12})$') { continue }
            $name = 'XApp Signer - ' + $Matches[1]
            if ($Remove -and $Remove -cne $name) { continue }
            $timer = Join-Path $Directory "$unit.timer"
            if (![IO.File]::Exists($timer) -or [IO.FileInfo]::new($file).LinkTarget -or [IO.FileInfo]::new($timer).LinkTarget) { continue }
            $content = [IO.File]::ReadAllText($file)
            if ($content -cnotmatch '^# XApp Signer (\{[^\r\n]+\})\r?\n') { continue }
            $job = ConvertFrom-Json -InputObject $Matches[1]
            if ($name -cne (Get-RenewalName $job.ipa $job.device)) { continue }
            $expected = New-RenewalUnits $job $Launcher
            if ($content -cne $expected.service -or [IO.File]::ReadAllText($timer) -cne $expected.timer) { continue }
            if ($Remove) {
                if ($PSCmdlet.ShouldProcess($name, 'Elimina rinnovo automatico')) {
                    Invoke-UserSystemctl disable --now "$unit.timer"
                    [IO.File]::Delete($timer)
                    [IO.File]::Delete($file)
                    Invoke-UserSystemctl daemon-reload
                }
                return
            }
            $state = Invoke-UserSystemctl show "$unit.timer" --property=UnitFileState --value
            $result = Invoke-UserSystemctl show "$unit.service" --property=ExecMainStatus --value
            $next = if ($job.logon) { (Get-RenewalDate $name $job.due).ToString('dd/MM/yyyy') }
            else {
                $first = [datetime]::ParseExact($job.due, 'yyyyMMdd', [cultureinfo]::InvariantCulture)
                (Get-IntervalDate $first ([datetime]::Now)).ToString('dd/MM/yyyy HH:mm')
            }
            [pscustomobject]@{
                name=$name; ipa=$job.ipa; device=$job.device; next=$next
                logon=$job.logon; enabled=($state -eq 'enabled'); result=[int]$result
            }
        }
    }
    if ($Remove) { throw 'Rinnovo non trovato per questa copia. Aggiorna la lista.' }
}
