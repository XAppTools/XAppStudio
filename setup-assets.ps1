#requires -Version 7.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    # Installed tools include a standalone source package. Development uses the sibling checkout.
    $manifest = if (Test-Path -LiteralPath Cargo.toml) { "../xactool/Cargo.toml" } else { "crates/xactool/Cargo.toml" }
    $bins = @(cargo build --locked --release --manifest-path $manifest --bin xactool --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'xactool' })
    if ($LASTEXITCODE -or $bins.Count -ne 1) { throw 'Compilazione xactool non riuscita. Verifica Rust stabile e Cargo.lock.' }
    $dest = [IO.Directory]::CreateDirectory("$PSScriptRoot/toolchain/assetkit").FullName
    & $bins[0].executable --version --output-format human-readable-text
    if ($LASTEXITCODE) { throw 'Verifica xactool non riuscita.' }
    Copy-Item -LiteralPath $bins[0].executable -Destination $dest
} finally { Pop-Location }
