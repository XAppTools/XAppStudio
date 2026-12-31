# Developer tools on Windows and Linux

Open **Settings → Developer tools**. Choose an operation, fill in the fields and select **Run**. Use absolute paths in the desktop app. The CLI examples use paths relative to the current directory. Use **xapp-signer.exe** on Windows. The [Swift package](swift.md) provides the same host integrations.

## App Store Connect

Use an App Store Connect **team key** with access to Certificates, Identifiers & Profiles. Keep the private key outside source control. Enter its file path, key ID and issuer UUID. XAppStudio signs a short-lived request token locally. It does not store the key in account preferences. See [Apple's token format](https://developer.apple.com/documentation/appstoreconnectapi/generating-tokens-for-api-requests) and [profile operations](https://developer.apple.com/documentation/appstoreconnectapi/profiles).

```sh
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID auth
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID profiles
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID bundles
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID certificates
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID devices
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID create --name Development --profile-type IOS_APP_DEVELOPMENT --bundle BUNDLE_RESOURCE_ID --certificates CERT_ID --devices DEVICE_ID
xapp-signer connect --key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID download PROFILE_ID App.mobileprovision
```

Use the resource IDs from the lists. Separate multiple certificate IDs or device IDs with commas. The profile type determines whether device IDs are required. To delete a profile permanently, use the same credentials followed by `delete PROFILE_ID --confirm PROFILE_ID`. Check the ID first.

Use `auth` or **Verify team key** to check bundle ID access. A successful check does not guarantee permission to create profiles.

### Automatic iOS development signing

Use a team key with permission to create certificates, devices, bundle IDs and profiles. Check the UDID and use a trusted project. Both commands can change the developer account, including when you only export an IPA.

```sh
xapp-signer sign --package App.ipa --output Signed.ipa --udid DEVICE_UDID --api-key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID
xapp-signer dev xtool.yml --udid DEVICE_UDID --api-key KEY.p8 --key-id KEY_ID --issuer ISSUER_UUID
```

XAppStudio creates a signing key locally for the issuer. It reuses a valid matching development certificate or submits a certificate signing request. It registers a missing device and the original bundle IDs of the app and each extension. It reuses matching active profiles or creates development profiles. It checks capabilities before installation. Enable any required capabilities in the developer account.

To use your own identity, append `--pem cert.pem private.pem`. The certificate must already belong to the team. This option skips automatic certificate issuance. Device, bundle ID and profile registration still run.

The generated key stays in `XAppSigner/connect/<issuer UUID>` in the user data directory. Windows uses DPAPI. Linux uses a private PEM file. Keep this key to reuse the certificate. The .p8 file authenticates API requests. Keep it separate from the signing key.

If a request fails, check the team permissions, device status and available certificates. The CLI does not revoke certificates, enable disabled devices or undo registrations. On retry it checks the team resources again.

For manual signing, download the profiles and use [PEM or P12 mode](signing.md). To list teams for the selected Apple ID, run `xapp-signer account teams` or choose **List developer teams**. Add `--json` to read the ID, name, personal flag, kind and status. This operation uses the Apple ID session. It does not select a team.

## VS Code and SourceKit-LSP

Install a Swift toolchain with SourceKit-LSP and the Swift extension for VS Code. Use the absolute path of a persistent CLI executable. Only configure trusted projects. SwiftPM can execute the package manifest when the server starts or reloads.

```sh
xapp-signer tools editor Daily/xtool.yml /path/to/iPhoneOS.sdk /path/to/xapp-signer
xapp-signer tools editor Sample.xcodeproj /path/to/iPhoneOS.sdk /path/to/xapp-signer --target Example
```

The `tools editor` and `tools app` commands accept [scheme and triple options](projects.md#schemes-and-target-triples). The editor saves both options in the server command. Open the directory containing the generated `.bsp/xapp.json` in VS Code. Restart the language server if the directory was already open. Move the descriptor before changing the SDK, CLI or target. Keep the descriptor local because it contains absolute paths.

The editor launches `build-server` over standard input and output. It reads target metadata, sources and compiler arguments including the selected triple and SDK. It reports file changes to SourceKit-LSP. This integration provides build settings. Use the CLI or desktop app to build, install or debug. It does not advertise background target preparation or a global index. See the [SourceKit-LSP protocol guide](https://github.com/swiftlang/sourcekit-lsp/blob/main/Contributor%20Documentation/Implementing%20a%20BSP%20server.md).

## Export a project or app

```sh
xapp-signer tools xcode Daily/xtool.yml Daily/Daily.xcodeproj
xapp-signer build Daily/xtool.yml --sdk /path/to/iPhoneOS.sdk --output Daily.app
xapp-signer tools app Sample.xcodeproj Sample.app --target Example --sdk /path/to/iPhoneOS.sdk
```

Choose new output paths. The project generator reads the original SwiftPM package and xtool manifest. It writes the Xcode project next to the manifest. It references the existing sources and resources. Keep those files with the project. It includes extension targets and converts an xtool PNG icon into a catalog. The generator writes a shared scheme named after the app product. It references simple module sources directly. For multiple modules, package dependencies, plugins or SwiftPM resources, it links the original local package product. Keep Package.swift and its dependencies with the project. Generation evaluates package metadata. The build runs the plugins.

An iOS app export uses the same executable and entitlement checks as IPA publication. The JSON result has `kind: "app"`. Sign an IPA before using an installation workflow that requires a distribution or development identity.

## SDKs and toolchains

| CLI operation after `xapp-signer tools` | Effect |
| --- | --- |
| `status` | Show local installations, the independent iPhoneOS and macOS SDK selections, the Swift compiler selection and release tool availability. |
| `select SDK_PATH` | Locate an iPhoneOS SDK in the directory, test Swift imports and save the selection. |
| `select-macos SDK_PATH --arch arm64` | Locate a macOS SDK, verify Swift, AppKit, Foundation and SwiftUI imports for the requested architecture, and save the independent desktop selection. Use `x86_64` or `universal` to check Intel or both architectures. |
| `install Xcode.xip` | Extract a device SDK, test it and select it. |
| `update` | Use the stable Xcode archive workflow, then test and select the SDK. |
| `prepare Xcode.xip` | Extract device and macOS SDKs. Return the Developer directory and each SDK path. Keep the current selections. |
| `reset` | Clear the saved iPhoneOS selection. |
| `reset-macos` | Clear the saved desktop SDK selection. |
| `remove NAME --confirm NAME` | Permanently delete an inactive managed installation under .xcode. Use its directory name. |
| `tools` | Install the release tool archives for a packaged build. |
| `toolchain ROOT` | Select a Swift root containing swift, swiftc, clang and llvm-ar in the supported layout. |
| `default-toolchain` | Clear the host toolchain preference. |
| `swift-list` | List SwiftPM SDKs. |
| `swift-install BUNDLE` | Install a local Swift SDK bundle with SwiftPM. |
| `swift-remove ID --confirm ID` | Remove a Swift SDK with SwiftPM. |

Use the [supported toolchain layout](development.md). On Linux the Swift root contains usr/bin. On Windows use the Swift 6.4.4 directory containing swiftCore.dll and LocalApp. Explicit tool environment variables override the selection. Native builds accept `--sdk` or `SDKROOT`. Use `tools select-macos` to save a separate macOS SDK under `.xcode/xapp-macos-sdk.json`; the iPhoneOS selection continues to use `.xcode/xapp-sdk.json`. Select a direct SDK, Developer directory or Xcode.app. The manager finds the newest compatible SDK for the requested architecture. It checks SDK metadata and imports before it saves a desktop selection. For projects that supply their own SDK, use `--sdk`. Keep SDKs in use until all builds finish. Removal deletes an inactive managed installation, including its SDKs. It keeps the original XIP and externally selected directories.

## Standalone macOS source builds

Use an authorized MacOSX.sdk or the Developer directory from `tools prepare`. The app uses the host compiler and Darwin linker. It does not start a Mac or WSL.

```sh
xapp-signer tools macos Sources/Desktop /path/to/MacOSX.sdk Desktop.app org.example.desktop --arch arm64 --minimum 13.0
xapp-signer tools select-macos /path/to/Developer --arch universal
xapp-signer tools verify-macos /path/to/Signed.app
```

Use `arm64` or `x86_64`. Select one source file or a directory of top-level Swift, C, C++ or Objective-C sources. Include one entry point. Supply compatible macOS Swift modules for Swift code. This command builds a standalone executable and an Info.plist in a new app bundle. It does not convert an iOS UI, resolve SwiftPM dependencies, copy arbitrary resources or sign the result. The host checks the Mach-O platform, architecture and absence of a code signature. Test execution separately on the destination system.

Use `tools verify-macos` to check a signed macOS application, including code signatures and sealed resources. The JSON result reports local signature integrity. Validate Apple's trust policy and runtime compatibility on macOS.

For SwiftPM builds on Windows, keep `TEMP` and `TMP` short and use an NTFS scratch directory. The cross-build uses SwiftPM's native build system. In sandboxed Windows x64 validation with Swift 6.4.4, the native build system exited during both host and desktop package compilation. The iOS SwiftPM integration tests and real LocalizedPackage macOS ARM64 and Intel builds passed with native process access, default tool discovery and writable module caches. Set `SWIFTPM_MODULECACHE_OVERRIDE` and `CLANG_MODULE_CACHE_PATH` to short writable directories when needed. Swift Build reported an unresolved `macosx` run destination during separate testing. The desktop cross-build uses the native backend.
