# XAppStudio for Windows and Linux

Build, inspect, sign, and install iOS apps from your PC. Start with an existing
IPA file or build an app from source. Review the permissions the app requests,
then export a signed copy or install it on your iPhone over USB.

Build native macOS applications for Apple silicon, Intel or both architectures
from an authorized MacOSX SDK. Export a desktop app bundle or ZIP archive.
Choose unsigned output, ad hoc signing or a local PKCS#12 identity.
See the [macOS build guide](docs/projects.md#build-native-macos-applications)
for supported products and current compatibility limits.

You can sign an IPA with your own certificate and provisioning profiles
without a Mac, WSL, or Swift. Build requirements depend on the project.

## Build from source

Clone into a parent folder where you can create the seven sibling repositories. Use PowerShell 7.2 or later. See the [development guide](docs/development.md) for prerequisites and updates.

```sh
git clone https://github.com/XAppTools/XAppStudio.git
cd XAppStudio
pwsh -File ./components.ps1
cargo fetch --locked
cargo build --locked --offline --profile windows --bins
```

## Download XAppStudio

**[Download from GitHub Releases](https://github.com/XAppTools/XAppStudio/releases)** · [Install an IPA](#install-an-ipa) · [Build an iOS app](#build-an-ios-app) · [Guides](#guides)

![XAppStudio on Windows showing how to open an IPA and configure a build for the Daily sample project](docs/images/xapp-signer.png)

Choose the download for your **computer’s** operating system and processor.

| Operating system | Intel or AMD (64-bit) | ARM64 |
| --- | --- | --- |
| Windows | `XApp-Signer-windows-x64-setup.exe` | `XApp-Signer-windows-arm64-setup.exe` |
| Linux | `XApp-Signer-linux-x86_64.AppImage` | `XApp-Signer-linux-aarch64.AppImage` |

Compare the file’s SHA-256 checksum with its entry in `SHA256SUMS` from the
same release. XAppStudio downloads the `XApp-Tools-*` archives when a build
needs them.

**Windows** — Run the installer and open **XAppStudio** from the Start menu.
If Windows doesn’t detect your iPhone, check that Apple Devices is installed.

**Linux** — Install and start `usbmuxd` for USB access. Make the AppImage
executable and run it. On ARM64, replace `x86_64` with `aarch64`.

```sh
chmod +x XApp-Signer-linux-x86_64.AppImage
./XApp-Signer-linux-x86_64.AppImage
```

Open **Settings** using the gear in the upper-right corner to check for
updates. To switch to English, choose **Settings → Language → English**.

## Install an IPA

1. **Open the IPA.** Drag the `.ipa` file onto the Home screen or press **Ctrl+O**. Check the app name, version, bundle ID, and permissions requested by the app and its extensions.
2. **Choose a signing method.** Open **Signing method…**. For **Apple ID**, select **Sign in** and enter the verification code when prompted. If you have your own certificate, choose **PEM** or **P12** and load your profiles.
3. **Connect your iPhone over USB.** Unlock it, trust the computer, and press **F5** in XAppStudio. If you have multiple devices connected, select the one you want to use.
4. **Install the app.** Select **Sign and install**, review the details, and confirm. If Apple lists multiple teams, choose one. The progress bar reaches 100% when your iPhone confirms installation.

To save a copy instead, select **Export signed IPA**. You can export without
connecting your iPhone. The original IPA stays intact, and exporting does
not register new devices.

### Choose a signing method

| What you want to do | Method | Requirements and limits |
| --- | --- | --- |
| Let XAppStudio manage certificates and profiles through Apple | **Apple ID** | Sign in with an Apple account that belongs to a development team. A free Personal Team works too. You need an internet connection. |
| Use your own certificate | **PEM** or **P12** | Provide the certificate, private key, and a separate `.mobileprovision` profile for the app and each extension. To install, every profile must include your iPhone. |
| Copy or install an IPA without re-signing it | **No Modify** | **Install IPA** requires a signature that is already valid for your device. |
| Sign without an Apple certificate | **Adhoc** | You can’t install an app signed this way on a standard iPhone. |

Profiles for a **free Personal Team** expire after seven days. Open
**Personal Team → Read iPhone** to check expiration dates. You can
[renew an app manually](docs/signing.md#personal-team-in-the-gui) or
[schedule USB renewals](docs/signing.md#optional-usb-renewal).

## Build an iOS app

[Tutorial · Build your first SwiftUI app and install it on your iPhone](docs/first-app.md)

Select **Build project** or drag the project onto the Home screen. For
**Xcode** and **xtool** projects, select **Analyze** to review targets,
dependencies, and resources. If you haven’t set up an SDK yet, choose
**Continue without SDK** to review the build plan.

- **Xcode and Swift** — Open an `.xcodeproj` project, an `.xcworkspace` workspace, or an xtool project with `Package.swift` and `xtool.yml`.
- **.NET 11 for iOS** — Open a `.csproj` file and select **Generate local IPA (.NET 11 iOS, ARM64)**. This feature is experimental.
- **Custom build tools** — Specify the build command and expected output in `xapp.json`.

Only build projects you trust. Scripts and plugins can run code on your PC.
Projects that use Apple frameworks require a compatible iPhoneOS SDK, which
you must obtain separately. After the build produces an IPA, review the
preview and choose a signing method.

[Try Daily with a widget and HealthKit](docs/projects.md#ios-27-and-xtool-projects) · [Set up the SDK](docs/projects.md#set-up-iphoneos-27-on-windows) · [Supported formats and limitations](docs/projects.md)

## iPhone tools

Connect your iPhone over USB and choose a tool from the Home toolbar.

| Tool | What you can do |
| --- | --- |
| [Pairing](docs/iphone.md#device-status) | Pair your iPhone with your computer and check the status of Developer Mode and the developer disk image. |
| [Diagnostics](docs/iphone.md#syslog-and-ios-diagnostics) | Read and export logs, find a process, or monitor an app as it launches. |
| [Screen](docs/iphone.md#mirror-your-iphone-screen-on-windows-and-linux) | Mirror your iPhone screen, capture PNG screenshots, and record silent MOV videos. Requires iOS 27 or later, Developer Mode, and an Apple developer disk image. |
| [Files](docs/iphone.md#browse-iphone-files) | Browse photos and transfer files and folders. Standard iOS devices provide access to the media area only. |

## Developer tools

Open **Settings → Developer tools** to [manage SDKs and team profiles, configure SourceKit-LSP, generate Xcode projects or build unsigned macOS apps](docs/developer-tools.md). Select Wi-Fi on Home to install on a [paired network device](docs/iphone.md#wi-fi-installation).

## Swift libraries

Use [XAppKit and XAppBuild](docs/swift.md) in SwiftPM projects on Windows and Linux.
Inspect and sign IPAs, control USB and paired Wi-Fi devices, query Apple developer services and build projects in process.

## Command line

Inspect an IPA without signing it. Replace `App.ipa` with the path to your file.

**Windows** — Open PowerShell in the `dist` folder of your installation.

```powershell
.\xapp-signer.exe inspect .\App.ipa
```

**Linux** — Run the AppImage with `--cli`.

```sh
./XApp-Signer-linux-x86_64.AppImage --cli inspect ./App.ipa
```

For scripts, see the examples for [build plans and JSON output](docs/projects.md#cli-for-integrations)
and [signing and verification](docs/signing.md#sign-from-the-command-line).

## Accounts and privacy

XAppStudio signs apps on your computer. Your IPA and private key stay on
your PC. When you use **Apple ID**, XAppStudio contacts Apple and may
register your device, App IDs, and App Groups. It may download required
libraries from Apple the first time you sign in. Before enabling the optional
remote Mac service, check [what data it receives](docs/signing.md#sign-in-and-installation).

XAppStudio does not save your account password. On Windows, it uses DPAPI
to protect your session and private key. Linux does not provide this
protection. Restrict access to the [data folder](docs/installation.md#linux)
and its backups. Keep private keys, profiles, device identifiers, and personal
logs private.

## Guides

If you’re reading the copy included with the installer,
[open the guides on GitHub](https://github.com/XAppTools/XAppStudio#guides).

- [Installation, updates, and language settings](docs/installation.md)
- [Signing, certificates, and renewals](docs/signing.md)
- [Building iOS apps](docs/projects.md)
- [USB connections, debugging, screen mirroring, and file transfers](docs/iphone.md)

If installation fails, look up the [error message from iOS](docs/iphone.md#if-ios-rejects-the-installation).
For sign-in problems, see [Apple account diagnostics](docs/signing.md#diagnostics).
When you [report an issue](https://github.com/XAppTools/XAppStudio/issues),
include your XAppStudio version, operating system, and steps to reproduce
the problem. Remove personal information before posting.

## Build and test XAppStudio

The [Windows and Linux build guide](docs/development.md) covers prerequisites,
build commands, and tests for each platform. Read the
[contribution guidelines](.github/CONTRIBUTING.md) before proposing changes.

## License

[Apache License 2.0](LICENSE)

<details>
<summary>MIT license for the Omnisette provisioning code</summary>

The following license applies to the sideload code in `../xsigner/toolchain/vendor/omnisette`.

```text
MIT License

Copyright (c) 2026 kt3k

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

</details>
