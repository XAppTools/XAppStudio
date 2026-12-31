# Build XAppStudio from source

[← XAppStudio](../README.md)

To create an IPA from an iOS project, see the [project guide](projects.md). This guide covers the prerequisites for building XAppStudio and verifying packages.

## Build the macro server

Use PowerShell 7.2 or later, Git and Swift 6.4.4. On Windows, use a Visual Studio developer shell. Put the Swift runtime on PATH and set SDKROOT to the Windows SDK supplied with Swift. Run `./setup-macros.ps1 -SwiftBin (Split-Path (Get-Command swift).Source)` with a writable Swift bin directory. The script downloads the pinned OpenAppleMacros source into `../helpers/OpenAppleMacros` and builds it with its locked SwiftSyntax dependency. It installs the host executable and licenses beside Swift. Use a short temporary directory on Windows.

## Developer tool tests

Run `cargo test --locked --offline --profile windows -p xapp-signer --features swift --lib --bin xapp-gui -- developer connect:: trusted_macro_options catalog_rules_round_trip transport_is_explicit desktop_sdk_is_opt_in framed_messages`. For the compiler and editor tests, run `cargo test --locked --offline --profile windows -p xapp-signer --test ios -- unsigned_desktop_binaries generated_package_project editor_serves_xcode_build_settings build_device_binaries_and_check_separate_entitlements`. Use the default profile on Linux. These tests use local fixtures.

## Native macOS validation

Run the component checks before the Studio tests. Install the current local asset and interface compilers using their existing setup scripts. Keep the tests offline.

```powershell
cargo test --locked --offline --manifest-path ../xactool/Cargo.toml
cargo test --locked --offline --manifest-path ../xibtool/Cargo.toml
cargo test --locked --offline --manifest-path ../xsigner/Cargo.toml --lib
cargo test --locked --offline --manifest-path ../xcoreml/Cargo.toml
cargo check --locked --offline --profile windows -p xapp-signer --all-targets --features swift
cargo test --locked --offline --profile windows -p xapp-signer --test ios -- macos_ unsigned_desktop_binaries triples_select_macho_platform_architecture_and_output
cargo test --locked --offline --profile windows -p xapp-signer --lib --bin xapp-gui -- resource_and_runtime_destinations project_triple commands::build::sdk::tests
```

Omit `--profile windows` on Linux. On Windows, use short writable TEMP and TMP paths. If SwiftPM manifest compilation cannot write its module cache, set `SWIFTPM_MODULECACHE_OVERRIDE` and `CLANG_MODULE_CACHE_PATH` to short writable cache directories. The desktop C link tests use a synthetic SDK to inspect thin and universal Mach-O binaries, bundle resources, signature mutation detection and ZIP executable modes. An SDK selection test chooses the newest SDK compatible with both desktop architectures. No Apple framework loading occurs in these tests.

Use the [macOS integration fixtures](../crates/studio/tests/fixtures/macos/README.md) with an authorized SDK to test SwiftUI, AppKit, named assets, local packages and frameworks. Run the Apple validation scripts on macOS with Xcode selected. Save Apple's compiled NIB and CAR references outside the working tree. Record comparison of archive structures, bytes and rendered resources separately from application launch. Use the storyboard reference capture script to compare scene and index formats.

On Windows x64, Swift 6.4.4 and an authorized macOS 27.3 SDK compiled and linked the SwiftUI, AssetsApp, AppKit and MainMenu fixtures for ARM64 and Intel with deployment target 13.0. Local verification of signed universal applications checks Mach-O signatures and resource seals. Windows symbolic-link creation failed with OS error 1314 during versioned framework staging. The full Studio regression suite passed with native Windows process access. Sandbox restrictions initially prevented SwiftPM test builds. With native process access and writable module caches, the real LocalizedPackage fixture also compiled and linked for ARM64, Intel and universal output and retained both localized string files. The universal app passed local ad hoc verification. Private macOS validation ran the seven cross-built app fixtures and the Linux-signed versioned-framework fixture on Apple silicon and Intel. The native probes verified original signatures and runtime results. The standalone Swift library fixture also compiled both slices and module interfaces with the authorized SDK. Repeat the runtime scripts on selected macOS runners to validate new changes.

## Swift integration tests

Follow [the Swift package guide](swift.md) to build the optional dynamic library. Use Clang with ARM64 Darwin support and the Rust toolchain linker for the offline IPA test. Run the tests from the XAppStudio root. No account, device or Apple SDK is required.

```powershell
cargo test --locked --offline --profile windows -p xapp-signer --features swift --lib swift::tests
$out = (Resolve-Path dist/target/windows).Path
$env:Path = "$out;$env:Path"
swift test --build-system native -j 1 --scratch-path dist/swift -Xlinker "-libpath:$out"
```

On Linux use the same Rust command. Then run the Swift tests with the native library on the search path.

```sh
out="$(realpath dist/target/windows)"
LD_LIBRARY_PATH="$out${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" swift test --build-system native --scratch-path dist/swift -Xlinker -L -Xlinker "$out"
```

## Component repositories

Keep all eight repositories side by side. From XAppStudio, run `pwsh -File ./components.ps1`. The script clones missing components at the commits listed in `components.lock`. It leaves existing checkouts untouched and reports differences. New checkouts start at a detached commit. Create a branch before editing one, or switch to its main branch.

Use `pwsh -File ./components.ps1 -Locked` to require clean checkouts at the recorded revisions. For an exact build, use a fresh parent folder. CI uses the same layout and command. Run application commands from XAppStudio.

Cargo reads the five libraries directly from their checkouts, including uncommitted changes. After changing a compiler, run its setup script below. Each standalone project uses its own lockfile. Prepare each cache with `cargo fetch --locked` in that repository.

| Repository | Responsibility |
| --- | --- |
| [xsigner](https://github.com/XAppTools/xsigner) | Authentication, signing and provisioning |
| [xactool](https://github.com/XAppTools/xactool) | Asset catalogs |
| [xibtool](https://github.com/XAppTools/xibtool) | Interface Builder documents |
| [xcoreml](https://github.com/XAppTools/xcoreml) | Core ML resources |
| [xlocale](https://github.com/XAppTools/xlocale) | Translation macros and language selection |
| [xstore](https://github.com/XAppTools/xstore) | Account storage |
| [xdevice](https://github.com/XAppTools/xdevice) | USB device operations |

To coordinate a change, publish the component commit first. Record its full commit ID in `components.lock`, update Cargo.lock if required and include the application changes in the same review. Never copy a sibling source tree into XAppStudio.

The **Sync components** workflow checks main in all seven repositories every six hours.
You can also run it from Actions on main. It resolves the lockfile and tests the exact
candidate revisions through the same CI as a normal push. If a check fails, the
application keeps its previous revisions. If main advances during CI, the push fails
safely. Run the workflow again on the new main. Releases remain tag-driven.

## Extend the application

Keep the CLI and GUI on the same build and signing commands. For a GUI change, follow the message from the control to the operation.

1. Add the control to the relevant [view](../crates/studio/src/bin/xapp-gui/view/). Use the shared controls in [view.rs](../crates/studio/src/bin/xapp-gui/view.rs).
2. Handle the message in [update.rs](../crates/studio/src/bin/xapp-gui/update.rs). Keep project selection separate from compilation. For install and export actions, use the checks in [delivery.rs](../crates/studio/src/bin/xapp-gui/delivery.rs) for both the button and the request.
3. Run long operations through [worker.rs](../crates/studio/src/bin/xapp-gui/worker.rs). Test the state change and cancellation in [tests.rs](../crates/studio/src/bin/xapp-gui/tests.rs).

For an Xcode feature, check whether both project formats need the same behavior. Apply shared product settings in [product.rs](../crates/studio/src/commands/build/xcode/project/product.rs) and resolve build phases in [phases.rs](../crates/studio/src/commands/build/xcode/project/phases.rs). Check the plan before testing the build.

## Linux

Install stable Rust and the dependencies listed in [CI](../.github/workflows/ci.yml), then run `make linux PROFILE=release`. Find the executables in `dist/linux`. Add `APPIMAGE=1` to create the AppImage too. This downloads linuxdeploy. The AppImage and `make install` use PowerShell 7.2 or later to build and install xactool and xibtool under `<prefix>/toolchain`.

Linux CI uses Ubuntu 24.04 for x86_64 and aarch64. After `cargo fetch --locked`, run `cargo test --locked --offline -p xapp-signer --lib --bins`. For the .NET CLI, run `cargo test --locked --offline -p xapp-signer --test build_cli`. CI also checks planning, building and signing an app and extension with local data. Use `cargo test --locked --offline -p xapp-signer --lib -- renewal::` to simulate timers. After building, run `xvfb-run -a bash package/linux/verify.sh dist/linux/XApp-Signer-linux-x86_64.AppImage` to check the package and verify that the window opens. Adjust the filename for aarch64.

## Windows

Use stable Rust MSVC with the Visual Studio C++ tools and redistributable for your target, the Windows SDK and NASM for Intel targets. CI uses `windows-latest` for x64 and `windows-11-arm` for ARM64.

To build the portable version, close any running copies and run `.\build.ps1` in PowerShell 7.2 or later. Launch `.\dist\windows\xapp-gui.exe` directly. For the CLI, use `.\dist\windows\xapp-signer.exe --help`. If you copy an executable to another PC, check that the MSVC runtime `vcruntime140.dll` is available for the same architecture.

## Interface Builder

To build the asset catalog and Interface Builder compilers, use stable Rust and PowerShell 7.2 or later. Run the scripts from the repository root. Keep `toolchain` beside the GUI and CLI in `dist/windows` or `dist/linux`. Cargo stores intermediate files in `dist/target`. Local Rust dependencies are in `../xsigner/toolchain/vendor/`. The first build needs network access for dependencies in `Cargo.lock`.

| Compiler | Build and install | Destination | Offline test |
| --- | --- | --- | --- |
| [xactool](../../xactool/README.md) | `pwsh -File ./setup-assets.ps1` | `dist/<os>/toolchain/assetkit` | `cargo test --locked --offline --manifest-path ../xactool/Cargo.toml` |
| [xibtool](../../xibtool/README.md) | `pwsh -File ./setup-xibtool.ps1` | `dist/<os>/toolchain/xibtool` | `cargo test --locked --offline --manifest-path ../xibtool/Cargo.toml` |

The xibtool tests use only local files. Run both setup scripts before offline iOS tests and after compiler changes. The navigation test reads the storyboard index and the linked NIBs from an IPA.

## Integration tests

The catalog integration test checks the launch image metadata, SpriteKit atlas and embedded on-demand packs in the IPA. The `localized_sticker_labels_in_extension_bundle` test checks the extension resources and localizations. The Icon Composer test creates a synthetic package, builds the IPA and checks the icon pixels. Integration tests require the .NET 11 SDK, Clang with ARM64 Darwin support, llvm-ar, the Rust linker, SwiftPM 6.4.4 and xactool. The parity test builds the same project in both formats. The file `crates/studio/tests/fixtures/project.xcproj` follows Apple’s xcprojformatter format at revision 0a7242a207038472e4a36b29bffb135b94792410. The tests use temporary projects without NuGet feeds.

The json5 crate reads the modern format, glob evaluates filters and shlex splits arguments without running a shell. The quick-xml crate reads workspaces and the XAR index. The flate2 and xz2 crates decompress the index and XZ blocks. The dirs crate locates Downloads and open launches the browser. The sha1 and hex crates check download integrity. Importer tests use local synthetic archives. The serde_yaml_ng crate reads the native SwiftPM plan and handles xtool manifests. The windows-sys crate exposes DPAPI functions.

To save space, use the `windows` profile for both builds and tests. Tests can reuse compatible dependencies. If you omit the profile, Cargo creates a second cache in `dist/target/debug`. The `dev` and `test` profiles retain source line information and disable incremental compilation. Cargo rebuilds modified packages in full.

To free up space after builds, choose the appropriate command.

- `cargo clean --profile dev` clears the default development and test cache.
- `cargo clean --profile windows -p xapp-signer` removes only this package’s Windows artifacts, including tests. It keeps compiled dependencies and the portable binaries in `dist/windows` and `dist/linux`.

```powershell
.\build.ps1
cargo test --locked --offline --profile windows -p xapp-signer
cargo test --locked --offline --manifest-path ../xsigner/Cargo.toml --lib
cargo test --locked --offline --profile windows -p gui --lib
```

## Distribution

GitHub Actions uses Inno Setup to create an installer for each Windows architecture. It checks installed files, shortcuts, registry entries, reinstallation and removal of USB renewals. The architecture in the filename identifies the bundled binaries.

Select main under **Actions → CI → Run workflow**. Download Windows and Linux artifacts from the run page. Pushes and pull requests also trigger CI. For both Windows architectures, CI runs unit tests and checks offline Anisette, packages, installation and uninstallation. On x64 it also checks the .NET CLI and iOS plan. Run the full iOS suite locally with the prerequisites above.

Pushing a `vYY.MM.DD` tag with a valid date, such as `v26.12.29`, triggers **Release**. CI uses the tag date as the GUI, CLI and installer version. Local builds use the Cargo version. After tests and hash verification, the workflow automatically publishes the stable release with Windows packages, AppImages, Linux binaries, `XApp-Tools-*` archives and a shared `SHA256SUMS` file. Manual runs execute CI without publishing.

## Libraries

The manifest and CLI use serde and serde_json. Builds use tempfile to isolate outputs. The GUI uses Iced and tiny-skia for rendering, rfd for native dialogs and single-instance to keep a single instance running. Never publish credentials, profiles or keys in the repository.

The workspace uses the `apple-codesign` library without the `rcodesign` CLI or notarization. On Windows and Linux, `omnisette` uses the asynchronous API with the local and remote v3 providers. For Debian packages, `decompress` reads the AR container and TAR archives, either uncompressed or compressed with gzip, bzip2, XZ or LZMA. IPA handling uses `zip` directly.

Cargo downloads Iced and its renderer from crates.io. The `crates/gui` package manages selection fields and clips text to the visible menu area during scrolling. Tests compare rendering with the standard Iced control and check clipping at both edges.
