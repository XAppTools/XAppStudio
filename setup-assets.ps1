#requires -Version 7.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    # The Windows installer contains the standalone crate with its own lockfile.
    $buildProfile = if ($IsWindows -and (Test-Path -LiteralPath Cargo.toml)) { 'windows' } else { 'release' }
    $bins = @(cargo build --locked --profile $buildProfile --manifest-path crates/xactool/Cargo.toml --bin xactool --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'xactool' })
    if ($LASTEXITCODE -or $bins.Count -ne 1) { throw 'Compilazione xactool non riuscita. Verifica Rust stabile e Cargo.lock.' }
    $dest = [IO.Directory]::CreateDirectory("$PSScriptRoot/toolchain/assetkit").FullName
    & $bins[0].executable --version --output-format human-readable-text
    if ($LASTEXITCODE) { throw 'Verifica xactool non riuscita.' }
    Copy-Item -LiteralPath $bins[0].executable -Destination $dest
} finally { Pop-Location }
