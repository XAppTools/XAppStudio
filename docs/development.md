# Build XAppStudio from source

[← XAppStudio](../README.md)

To create an IPA from an iOS project, see the [project guide](projects.md). This guide covers the prerequisites for building XAppStudio and verifying packages.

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

Install stable Rust and the dependencies listed in [CI](../.github/workflows/ci.yml), then run `make linux PROFILE=release`. Add `APPIMAGE=1` to create the AppImage too. This downloads linuxdeploy.

Linux CI uses Ubuntu 24.04 for x86_64 and aarch64. After `cargo fetch --locked`, run `cargo test --locked --offline -p xapp-signer --lib --bins`. For the .NET CLI, run `cargo test --locked --offline -p xapp-signer --test build_cli`. CI also checks planning, building and signing an app and extension with local data. After building, run `pwsh -File ./package/linux/renewals.tests.ps1` to simulate timers and `xvfb-run -a bash package/linux/verify.sh dist/XApp-Signer-linux-x86_64.AppImage` to check the package and verify that the window opens. Adjust the filename for aarch64.

## Windows

Use stable Rust MSVC with the Visual Studio C++ tools and redistributable for your target, the Windows SDK and NASM for Intel targets. CI uses `windows-latest` for x64 and `windows-11-arm` for ARM64.

To build the portable version, close any running copies and run `.\build.ps1` in PowerShell 7.2 or later. Launch `.\dist\xapp-gui.exe` directly. For the CLI, use `.\dist\xapp-signer.exe --help`. If you copy an executable to another PC, check that the MSVC runtime `vcruntime140.dll` is available for the same architecture.

## Interface Builder

To build the asset catalog and Interface Builder compilers, use stable Rust and PowerShell 7.2 or later. Run the scripts from the repository root. Keep `toolchain` next to `dist` so the GUI and CLI can find both executables. Local Rust dependencies are in `../xsigner/toolchain/vendor/`. The first build needs network access for dependencies in `Cargo.lock`.

| Compiler | Build and install | Destination | Offline test |
| --- | --- | --- | --- |
| [xactool](../../xactool/README.md) | `pwsh -File ./setup-assets.ps1` | `toolchain/assetkit` | `cargo test --locked --offline --manifest-path ../xactool/Cargo.toml` |
| [xibtool](../../xibtool/README.md) | `pwsh -File ./setup-ibtool.ps1` | `toolchain/ibtool` | `cargo test --locked --offline --manifest-path ../xibtool/Cargo.toml` |

The xibtool tests use only local files. Run both setup scripts before offline iOS tests and after compiler changes. The navigation test reads the storyboard index and the linked NIBs from an IPA.

## Integration tests

The catalog integration test checks the launch image metadata, SpriteKit atlas and embedded on-demand packs in the IPA. The `localized_sticker_labels_in_extension_bundle` test checks the extension resources and localizations. The Icon Composer test creates a synthetic package, builds the IPA and checks the icon pixels. Integration tests require the .NET 11 SDK, Clang with ARM64 Darwin support, llvm-ar, the Rust linker, SwiftPM 6.4.4 and xactool. The parity test builds the same project in both formats. The file `crates/studio/tests/fixtures/project.xcproj` follows Apple’s xcprojformatter format at revision 0a7242a207038472e4a36b29bffb135b94792410. The tests use temporary projects without NuGet feeds.

The json5 crate reads the modern format, glob evaluates filters and shlex splits arguments without running a shell. The quick-xml crate reads workspaces and the XAR index. The flate2 and xz2 crates decompress the index and XZ blocks. The dirs crate locates Downloads and open launches the browser. The sha1 and hex crates check download integrity. Importer tests use local synthetic archives. The serde_yaml_ng crate reads the native SwiftPM plan and handles xtool manifests. The windows-sys crate exposes DPAPI functions.

To save space, use the `windows` profile for both builds and tests. Tests can reuse compatible dependencies. If you omit the profile, Cargo creates a second cache in `target\debug`. The `dev` and `test` profiles retain source line information and disable incremental compilation. Cargo rebuilds modified packages in full.

To free up space after builds, choose the appropriate command.

- `cargo clean --profile dev` clears the default development and test cache.
- `cargo clean --profile windows -p xapp-signer` removes only this package’s Windows artifacts, including tests. It keeps compiled dependencies and files in `dist`.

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
