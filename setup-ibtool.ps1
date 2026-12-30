#requires -Version 7.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    # The Windows installer contains the standalone crate with its own lockfile.
    $buildProfile = if ($IsWindows -and (Test-Path -LiteralPath Cargo.toml)) { 'windows' } else { 'release' }
    $bins = @(cargo build --locked --profile $buildProfile --manifest-path crates/xibtool/Cargo.toml --bin xapp-ibtool --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'xapp-ibtool' })
    if ($LASTEXITCODE -or $bins.Count -ne 1) { throw 'Compilazione xapp-ibtool non riuscita. Verifica Rust stabile e Cargo.lock.' }
    $dest = [IO.Directory]::CreateDirectory("$PSScriptRoot/toolchain/ibtool").FullName
    Copy-Item -LiteralPath $bins[0].executable -Destination $dest
} finally { Pop-Location }
