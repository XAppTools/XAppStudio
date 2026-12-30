param([Parameter(Mandatory)][string]$Cache)
$ErrorActionPreference = 'Stop'
$env:CC_aarch64_apple_ios = (Get-Command clang -CommandType Application | Select-Object -First 1).Source
$env:CXX_aarch64_apple_ios = (Get-Command clang++ -CommandType Application | Select-Object -First 1).Source
$env:AR_aarch64_apple_ios = (Get-Command llvm-ar -CommandType Application | Select-Object -First 1).Source
$env:CARGO_TARGET_DIR = "$Cache/rust"
$suffix = if ($IsWindows) { '.exe' } else { '' }
$env:XAPP_RUST_LLD = (Get-Item "$(Split-Path (Split-Path $env:XAPP_LD))/rust-lld$suffix").FullName
$env:CARGO_TARGET_AARCH64_APPLE_IOS_LINKER = "$Cache/darwin-link$suffix"
$env:CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS = '-Clinker-flavor=ld64.lld'
$source = "$PSScriptRoot/darwin-link.rs"
$signature = (Get-FileHash $source).Hash + (rustc -Vv | Out-String)
if ($LASTEXITCODE) { throw 'Check the Rust toolchain.' }
$stamp = "$Cache/darwin-link.version"
if (!(Test-Path $stamp) -or (Get-Content $stamp -Raw) -cne $signature -or !(Test-Path $env:CARGO_TARGET_AARCH64_APPLE_IOS_LINKER)) {
    rustc --edition 2024 $source -o $env:CARGO_TARGET_AARCH64_APPLE_IOS_LINKER
    if ($LASTEXITCODE) { throw 'Failed to build Darwin response file support.' }
    Set-Content $stamp $signature -NoNewline
}
