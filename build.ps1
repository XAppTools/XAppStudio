#requires -Version 7.2
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $bins = cargo build --locked --profile windows -p xapp-signer --bin xapp-gui --bin xapp-signer --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -in 'xapp-gui','xapp-signer' } | Select-Object -ExpandProperty executable
    if ($LASTEXITCODE -or $bins.Count -ne 2) { throw 'Compilazione GUI e CLI non riuscita.' }
    [void][IO.Directory]::CreateDirectory("$PSScriptRoot\dist\windows")
    Copy-Item -LiteralPath $bins -Destination dist/windows
} finally { Pop-Location }
