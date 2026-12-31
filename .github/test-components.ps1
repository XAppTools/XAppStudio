#requires -Version 7.2
# Run after the sibling checkouts have been prepared on a clean CI runner.
$ErrorActionPreference = 'Stop'
if (!$env:GITHUB_ACTIONS) { throw 'Use this script in GitHub Actions.' }
$env:CARGO_TARGET_DIR = Join-Path $PWD 'dist/target/components'
foreach ($name in 'xsigner','xstore','xdevice','xcoreml','xlocale','xibtool','xactool') {
    $manifest = "../$name/Cargo.toml"
    cargo fetch --locked --manifest-path $manifest
    if ($LASTEXITCODE) { throw "Cannot fetch dependencies for $name" }
    cargo test --locked --offline --manifest-path $manifest
    if ($LASTEXITCODE) { throw "Tests failed for $name" }
}

# The vendored crate has no standalone lockfile. Resolve its test dependencies before offline tests.
$manifest = '../xsigner/toolchain/vendor/omnisette/Cargo.toml'
cargo fetch --manifest-path $manifest
if ($LASTEXITCODE) { throw 'Cannot fetch the provisioning test dependencies' }
cargo test --locked --offline --manifest-path $manifest --no-default-features --features remote-anisette-v3 --lib offline_state
if ($LASTEXITCODE) { throw 'Provisioning tests failed' }
