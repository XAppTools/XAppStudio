# Install and update XAppStudio

[← XAppStudio](../README.md)

Choose the package for your system from [XAppStudio releases](https://github.com/XAppTools/XAppStudio/releases). If you sign an IPA with your own certificates, you can skip the build tools section.

## Windows x64 and ARM64

Choose `x64` for 64-bit Intel or AMD processors and `arm64` for Windows on ARM64. The examples use x64. Substitute your architecture as needed.

Download `SHA256SUMS` and the package from the same release. Run `Get-FileHash .\XApp-Signer-windows-x64-setup.exe` with your package name. Compare the SHA-256 checksums before opening the file.

**XApp-Signer-windows-x64-setup.exe** installs the app for the current user. The default location is `%LOCALAPPDATA%\Programs\XAppStudio`. Start the GUI from the Start menu. Close the app before updating or uninstalling it. To change the installation path, uninstall the previous copy first. The uninstaller removes the distributed files, shortcuts, installed apps entry and renewals scheduled with this copy of XAppStudio. It keeps accounts, SDKs, optional tools and personal files.

XAppStudio stores user data in `%LOCALAPPDATA%\XAppSigner`. The package includes the GUI, CLI, MSVC runtime `vcruntime140.dll` for your architecture, licenses, IPA installation script, xactool, xibtool and source code for both compilers. Install Apple USB drivers and system prerequisites separately.

## Linux

The x86_64 and aarch64 AppImages include the GUI, CLI, xactool and xibtool. The GUI and CLI include USB renewal. For the standalone CLI, use `xapp-signer-linux-x86_64` or `xapp-signer-linux-aarch64`. The GUI on X11 requires `libxkbcommon-x11.so.0`. On Ubuntu, run `sudo apt install libxkbcommon-x11-0`. Install and start `usbmuxd` for USB access.

Run these commands from the download directory. On ARM64, replace `x86_64` with `aarch64`.

~~~sh
chmod +x XApp-Signer-linux-x86_64.AppImage
./XApp-Signer-linux-x86_64.AppImage --cli --version
./XApp-Signer-linux-x86_64.AppImage --cli devices
./XApp-Signer-linux-x86_64.AppImage
~~~

To install the binaries and scripts after [building from source](development.md#linux), run `make install PROFILE=release PREFIX="$HOME/.local"`. Add `$HOME/.local/bin` to PATH.

XAppStudio uses `$XDG_CONFIG_HOME/XAppSigner` if the variable contains an absolute path. Otherwise it uses `~/.config/XAppSigner`. The directory is private (0700). On Linux, DPAPI does not encrypt the session in `accounts.dpapi`, the PEM key or Anisette data. Protect your backups too. The selected SDK uses `~/.xcode`.

## Run the CLI examples

The guides use Windows paths. Replace sample paths with your own.

- **Windows** — Run `.\dist\xapp-signer.exe` from the installation directory. For examples starting with `xapp-signer.exe`, open PowerShell in `dist` and prefix the command with `./`.
- **Linux** — Replace the Windows executable path with `xapp-signer` on PATH or [run the AppImage with `--cli`](#linux). Adjust path separators.

## Automatic updates

Open **Settings → XAppStudio updates** to view the version or select **Check now**. The GUI waits 30 seconds after startup and checks GitHub Releases once every 24 hours. It records failed attempts too. Manual checks remain available. The CLI and background renewals never trigger this check.

When Home reports a new stable version, open **Settings** and select **Download update**. XAppStudio selects the package for your system and architecture. It checks the size and SHA-256 digest against GitHub’s values before accepting the download and again before installation.

- On Windows, select **Install and restart**. Complete setup to reopen XAppStudio.
- On Linux, select **Update AppImage** and reopen the file after confirmation. You need write access to the directory. If you started the standalone binary, select **Prepare AppImage** and open the file at the indicated path.

## Language

On Home, select the gear in the upper-right corner. Under **Settings → Language**, choose **Italiano**, **English**, **Español**, **Français**, **简体中文** (Simplified Chinese) or **日本語** (Japanese). The change takes effect immediately. Select the arrow to return to Home. The CLI uses this language the next time it starts. Command and option names stay the same.

The Windows installer offers the same six languages. The first installation saves your choice if no preference exists. Updates preserve the app language. XAppStudio defaults to Italian. To read Chinese and Japanese, install system fonts that support those scripts.

The preference is independent of your Apple account. The `language.txt` file in the [Windows](#windows-x64-and-arm64) or [Linux](#linux) data directory contains one UTF-8 code (`it`, `en`, `es`, `fr`, `zh` or `ja`).

## Build tools

The Windows installer and Linux AppImage include both resource compilers. Use xactool for asset catalogs and xibtool for XIB files and storyboards. Both work offline. To prepare the compilers and iOS SDK during interactive setup, leave the build tools option selected. This can download several GB. Setup reuses the configured SDK or follows the [XIP search, download and verification procedure](projects.md#set-up-iphoneos-27-on-windows).

Run `xapp-signer setup-ios` to repeat setup or complete a silent installation. Use `xapp-signer setup-ios --tools-only` to install build tools without setting up an SDK. Setup uses the bundled xibtool when available. Standalone binaries download the xibtool archive if the compiler is missing.

For native macOS compilation, the same release tool archives contain Clang and the Darwin linker for ARM64 and Intel targets. Prepare them with `xapp-signer setup-ios --tools-only`. Supply an authorized MacOSX.sdk, Xcode.app or Developer directory, or extract an authorized local XIP with `xapp-signer tools prepare Xcode.xip`. Select the desktop SDK with `xapp-signer tools select-macos SDK_PATH --arch universal`. The selection uses its own preference. The Swift verification requires compatible SDK modules for the requested architecture. See [SDK and toolchain management](developer-tools.md#sdks-and-toolchains).

Release builds locate tools on demand. Local signing and analysis with `--plan` do not download compilers. SDK verification may require Swift before the first build. See the [.NET IPA guide](projects.md#create-a-net-ipa-on-windows-and-linux) for iOS workload installation.

GitHub Actions prepares four separate archives for each system and architecture.

| Archive | Contents |
| --- | --- |
| `swift` | Swift 6.4.4, SwiftPM, Clang, llvm-ar and the xactool Rust binary |
| `rust` | Cargo, rustc, aarch64-apple-ios target and Darwin linker for iOS and macOS |
| `dotnet` | .NET 11 SDK and PowerShell |
| `xibtool` | Rust compiler for supported storyboards and XIB files, with license and source code |

The first download requires access to GitHub Releases. XAppStudio checks the size and SHA-256 checksum before extraction. It stores tools in `tools` under the [Windows](#windows-x64-and-arm64) or [Linux](#linux) data directory. To use a CI artifact before publication, copy the archives from the same run into `downloads` under the data directory. To download a damaged local archive again, remove it from `downloads`.

Keep `tar` available, along with `gzip` on Linux. Projects with Git dependencies require Git. Projects that compile code for the host may need C++ tools and the Windows SDK or your Linux distribution’s development tools. Configure USB support separately. Project dependencies may require additional downloads.

For source builds, put the project tools on PATH. The engine looks for `swift`, `swiftc`, `clang`, `llvm-ar` and Rust’s Darwin linker. See [resource compiler setup](development.md#interface-builder) and [custom compiler paths and precompiled resources](projects.md#resources-that-require-a-compiler).
