#requires -Version 7.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    # Installed tools include a standalone source package. Development uses the sibling checkout.
    $sourceBuild = Test-Path -LiteralPath Cargo.toml
    $manifest = if ($sourceBuild) { "../xibtool/Cargo.toml" } else { "crates/xibtool/Cargo.toml" }
    $bins = @(cargo build --locked --release --manifest-path $manifest --bin xibtool --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.executable -and $_.target.name -eq 'xibtool' })
    if ($LASTEXITCODE -or $bins.Count -ne 1) { throw 'Compilazione xibtool non riuscita. Verifica Rust stabile e Cargo.lock.' }
    $root = $PSScriptRoot
    if ($sourceBuild) {
        $platform = if ($IsWindows) { 'windows' } else { 'linux' }
        $root = "$PSScriptRoot/dist/$platform"
    }
    $dest = [IO.Directory]::CreateDirectory("$root/toolchain/xibtool").FullName
    Copy-Item -LiteralPath $bins[0].executable -Destination $dest
} finally { Pop-Location }
