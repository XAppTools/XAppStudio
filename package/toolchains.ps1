#requires -Version 7.2
# Run only on a fresh native GitHub Actions runner, before the final Cargo build.
param([Parameter(Mandatory)][ValidateSet('x64','arm64','x86_64','aarch64')][string]$Arch)
$ErrorActionPreference = 'Stop'
if (!$env:GITHUB_ACTIONS -or !$env:RUNNER_TEMP -or !$env:GITHUB_ENV) { throw 'Use GitHub Actions.' }
$os = if ($IsWindows) { 'windows' } else { 'linux' }
$arm = [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -eq 'Arm64'
if ($arm -ne ($Arch -in 'arm64','aarch64')) { throw "Expected a native $Arch runner" }
$ext = if ($IsWindows) { '.exe' } else { '' }
$work = Join-Path $env:RUNNER_TEMP 'xapp-tools'
$dist = Join-Path $PWD 'dist'
New-Item -ItemType Directory -Path $work | Out-Null
[void][IO.Directory]::CreateDirectory($dist)
$packs = @{}
function Publish-ToolPack([string]$Name,[string]$Directory,[string[]]$Required) {
    foreach ($file in $Required) {
        if (!(Test-Path -LiteralPath "$Directory/$file" -PathType Leaf)) { throw "Missing $Name/$file" }
    }
    $asset = "XApp-Tools-$os-$Arch-$Name.tar.gz"
    tar -czf "$dist/$asset" -C $Directory .
    if ($LASTEXITCODE) { throw "Cannot archive $Name" }
    $size = (Get-Item "$dist/$asset").Length
    if ($size -ge 2GB) { throw "Release asset too large: $asset" }
    $sha = (Get-FileHash "$dist/$asset" -Algorithm SHA256).Hash.ToLowerInvariant()
    $packs[$Name] = @{name=$asset;sha256=$sha;size=$size}
    "$sha  $asset" | Add-Content "$dist/SHA256SUMS-$os-$Arch" -Encoding ascii
}

$swift = "$work/native/swift"
New-Item -ItemType Directory -Path $swift | Out-Null
if ($IsWindows) {
    $platform = if ($arm) { 'windows10-arm64' } else { 'windows10' }
    $hash = if ($arm) { 'C7865122918FB87849F0D941945552AEF6EDE12290D45C7D3DFE5256011C52C6' } else { 'EAD2FD8269437D2FBB993F076F05D04824A93B685F0D290D0CEDF4C35A51A525' }
    $url = "https://download.swift.org/swift-6.4.4-release/$platform/swift-6.4.4-RELEASE/swift-6.4.4-RELEASE-$platform.exe"
    Invoke-WebRequest $url -OutFile "$work/swift.exe"
    if ((Get-FileHash "$work/swift.exe").Hash -ne $hash) { throw 'Invalid Swift installer' }
    # The installer defaults to Asserts. The portable tool pack uses NoAsserts.
    $options = '/quiet /norestart OptionsInstallAssertsToolchain=0 OptionsInstallNoAssertsToolchain=1'
    $proc = Start-Process "$work/swift.exe" -ArgumentList $options -PassThru -Wait -WindowStyle Hidden
    if ($proc.ExitCode -notin 0,3010) { throw "Swift setup failed: $($proc.ExitCode)" }
    $installed = @("$env:LOCALAPPDATA/Programs/Swift","$env:ProgramFiles/Swift") |
        Where-Object { Test-Path "$_/Toolchains/6.4.4+NoAsserts/usr/bin/swift.exe" } | Select-Object -First 1
    if (!$installed) { throw 'Swift 6.4.4+NoAsserts missing after setup' }
    $base = "$swift/LocalApp/Programs/Swift"
    New-Item -ItemType Directory -Path $base | Out-Null
    foreach ($part in 'Toolchains/6.4.4+NoAsserts','Platforms/6.4.4','Resources') {
        [void][IO.Directory]::CreateDirectory((Split-Path "$base/$part"))
        Copy-Item -LiteralPath "$installed/$part" -Destination "$base/$part" -Recurse
    }
    $bin = 'LocalApp/Programs/Swift/Toolchains/6.4.4+NoAsserts/usr/bin'
    $env:PATH = "$swift/$bin;$env:PATH;" + [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')
    $runtime = $env:PATH.Split(';') | Where-Object {
        $_ -and $_ -match 'Swift' -and (Test-Path -LiteralPath "$_/swiftCore.dll")
    } | Select-Object -First 1
    if (!$runtime) { throw 'Swift runtime missing' }
    Copy-Item "$runtime/*.dll" $swift
    $version = & "$swift/$bin/swift.exe" --version
    if ($LASTEXITCODE -or !($version -match '^Swift version 6\.4\.4\b')) {
        throw "Expected Swift 6.4.4 in the Windows tool pack. Got: $version"
    }
    $env:SDKROOT = "$base/Platforms/6.4.4/Windows.platform/Developer/SDKs/Windows.sdk"
} else {
    $bin = 'usr/bin'
    $suffix = if ($arm) { '-aarch64' } else { '' }
    $url = "https://download.swift.org/swift-6.4.4-release/ubuntu2404$suffix/swift-6.4.4-RELEASE/swift-6.4.4-RELEASE-ubuntu24.04$suffix.tar.gz"
    Invoke-WebRequest $url -OutFile "$work/swift.tar.gz"
    Invoke-WebRequest "$url.sig" -OutFile "$work/swift.sig"
    Invoke-WebRequest https://www.swift.org/keys/all-keys.asc -OutFile "$work/keys.asc"
    $env:GNUPGHOME = "$work/gnupg"
    New-Item -ItemType Directory -Path $env:GNUPGHOME | Out-Null
    gpg --batch --import "$work/keys.asc"
    if ($LASTEXITCODE) { throw 'Swift signing keys missing' }
    gpg --batch --verify "$work/swift.sig" "$work/swift.tar.gz"
    if ($LASTEXITCODE) { throw 'Invalid Swift signature' }
    tar -xzf "$work/swift.tar.gz" --strip-components=1 -C $swift
    if ($LASTEXITCODE) { throw 'Cannot unpack Swift' }
    $env:PATH = "$swift/$bin" + ':' + $env:PATH
}
if ($IsWindows) {
    $env:SDKROOT = "$base/Platforms/6.4.4/Windows.platform/Developer/SDKs/Windows.sdk"
    $env:PATH = "$swift;$env:PATH"
    if (!$env:VCToolsInstallDir) {
        $vs = & "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products '*' -property installationPath
        & "$vs/Common7/Tools/Launch-VsDevShell.ps1" -Arch $Arch -HostArch $Arch -SkipAutomaticLocation
    }
}
& "$PSScriptRoot/../setup-macros.ps1" -SwiftBin "$swift/$bin"
Set-Content "$work/test.c" 'int main(void) { return 0; }' -Encoding ascii
& "$swift/$bin/clang$ext" -target arm64-apple-ios16.0 -x c -c -o "$work/test.o" -- "$work/test.c"
if ($LASTEXITCODE) { throw 'ARM64 Darwin unavailable' }
& "$PSScriptRoot/../setup-assets.ps1"
[void][IO.Directory]::CreateDirectory("$work/native/assetkit")
Copy-Item -LiteralPath "dist/$os/toolchain/assetkit/xactool$ext",'LICENSE','../xactool/README.md','../xactool/THIRD-PARTY.txt' -Destination "$work/native/assetkit"
Publish-ToolPack swift "$work/native" @("swift/$bin/clang$ext","swift/$bin/llvm-ar$ext","swift/$bin/swift$ext","swift/$bin/swiftc$ext","swift/$bin/OpenAppleMacrosServer$ext","assetkit/xactool$ext")
& "$PSScriptRoot/../setup-xibtool.ps1"
# Package each compiler with a standalone manifest and lockfile.
foreach ($crate in 'xactool','xibtool') {
    cargo package --locked --offline --no-verify --manifest-path "../$crate/Cargo.toml" --target-dir "$work/source-package"
    if ($LASTEXITCODE) { throw "Cannot package $crate sources" }
    $archive = Get-ChildItem "$work/source-package/package/$crate-*.crate" -File
    if ($archive.Count -ne 1) { throw "Expected one $crate source package" }
    $source = "$work/$crate"
    [void][IO.Directory]::CreateDirectory($source)
    tar -xf $archive.FullName -C $source --strip-components 1 --exclude '*/.cargo_vcs_info.json' --exclude '*/Cargo.toml.orig' --exclude '*/.github/*' --exclude '*/.gitignore' --exclude '*/.gitattributes'
    if ($LASTEXITCODE) { throw "Cannot extract $crate sources" }
}
$source = "$work/xibtool"
$tools = "$work/interfaces/xibtool"
[void][IO.Directory]::CreateDirectory($tools)
Copy-Item -LiteralPath "dist/$os/toolchain/xibtool/xibtool$ext",'LICENSE',"$source/LICENSE-Paron" -Destination $tools
tar -cf "$tools/source.tar" -C $source .
if ($LASTEXITCODE) { throw 'Cannot archive xibtool sources' }
Publish-ToolPack xibtool (Join-Path $work 'interfaces') @("xibtool/xibtool$ext",'xibtool/LICENSE','xibtool/LICENSE-Paron','xibtool/source.tar')

rustup target add aarch64-apple-ios
if ($LASTEXITCODE) { throw 'Missing Rust iOS target' }
$sysroot = rustc --print sysroot
$hostTriple = ((rustc -vV) -match '^host: ') -replace '^host: ',''
# Check both desktop targets against the same portable Clang and Darwin linker
# distributed in these archives. The probe has no SDK or system library dependency.
$darwinLinker = "$sysroot/lib/rustlib/$hostTriple/bin/gcc-ld/ld64.lld$ext"
foreach ($desktopArch in 'arm64','x86_64') {
    & "$swift/$bin/clang$ext" -target "$desktopArch-apple-macosx13.0" -c "$work/test.c" -o "$work/$desktopArch-mac.o"
    if ($LASTEXITCODE) { throw "macOS $desktopArch Clang target unavailable" }
    & $darwinLinker -arch $desktopArch -platform_version macos 13.0 13.0 -no_adhoc_codesign -e _main -o "$work/$desktopArch-mac" "$work/$desktopArch-mac.o"
    if ($LASTEXITCODE) { throw "macOS $desktopArch Darwin linker unavailable" }
}
$rust = "$work/compiler/rust"
New-Item -ItemType Directory -Path $rust | Out-Null
foreach ($part in 'bin','lib','share/doc/rust') {
    $to = Join-Path $rust $part
    [void][IO.Directory]::CreateDirectory($to)
    if ($part -eq 'share/doc/rust') {
        Get-ChildItem "$sysroot/$part" -File | Copy-Item -Destination $to
        if (Test-Path "$sysroot/$part/licenses") { Copy-Item "$sysroot/$part/licenses" $to -Recurse }
    } else { Copy-Item "$sysroot/$part/*" $to -Recurse }
}
Publish-ToolPack rust "$work/compiler" @("rust/bin/rustc$ext","rust/bin/cargo$ext","rust/lib/rustlib/$hostTriple/bin/gcc-ld/ld64.lld$ext")
$managed = "$work/managed"
New-Item -ItemType Directory -Path $managed | Out-Null
Copy-Item -Recurse -LiteralPath $env:DOTNET_INSTALL_DIR -Destination "$managed/dotnet"
if ($IsLinux) {
    # Preserve executable bits and compatibility symlinks even when their targets are absent.
    /usr/bin/cp -a -- "$PSHOME/." "$managed/pwsh"
    if ($LASTEXITCODE) { throw 'Cannot copy PowerShell into the .NET tool pack' }
} else {
    Copy-Item -Recurse -LiteralPath $PSHOME -Destination "$managed/pwsh"
}
Publish-ToolPack dotnet $managed @("dotnet/dotnet$ext","pwsh/pwsh$ext")
"XAPP_PACKS=$($packs | ConvertTo-Json -Compress)" >> $env:GITHUB_ENV
