#requires -Version 7.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    # Installed tools include a standalone source package. Development uses the sibling checkout.
    $manifest = if (Test-Path -LiteralPath Cargo.toml) { "../xibtool/Cargo.toml" } else { "crates/xibtool/Cargo.toml" }
    $bins = @(cargo build --locked --release --manifest-path $manifest --bin xapp-ibtool --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'xapp-ibtool' })
    if ($LASTEXITCODE -or $bins.Count -ne 1) { throw 'Compilazione xapp-ibtool non riuscita. Verifica Rust stabile e Cargo.lock.' }
    $dest = [IO.Directory]::CreateDirectory("$PSScriptRoot/toolchain/ibtool").FullName
    Copy-Item -LiteralPath $bins[0].executable -Destination $dest
} finally { Pop-Location }
