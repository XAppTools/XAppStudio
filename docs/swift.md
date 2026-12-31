# Use XAppStudio from Swift

Use the [Swift package](../Package.swift) in a Windows or Linux host program. The two products call the same Rust library in process. You do not need to start XAppStudio or run its CLI. The library targets the host computer. Do not embed it in an iOS app.

| Product | Public API |
| --- | --- |
| `XAppKit` | Read IPA metadata and entitlements, check embedded profiles, sign a new IPA, list USB and paired Wi-Fi devices, install, launch and uninstall. Read teams, App IDs and active development certificates for the selected account. |
| `XAppBuild` | Plan Xcode and xtool projects. Build [supported inputs](projects.md) and obtain the product path. For IPA output, use `product.ipa` with XAppKit. |

## Build the native library

Use [the source checkout and its sibling repositories](development.md#component-repositories), stable Rust and Swift 6.4.4. Run this command in XAppStudio after fetching the locked dependencies. Use the same architecture for Swift and Rust. The Cargo profile named `windows` also works on Linux and enables panic unwinding.

```sh
cargo rustc --locked --offline --profile windows -p xapp-signer --lib --features swift --crate-type cdylib
```

On Windows, keep `dist/target/windows/xapp_signer.dll.lib` for linking and `xapp_signer.dll` for execution. On Linux, use `dist/target/windows/libxapp_signer.so` for both. Build the native library from the same revision as the Swift package. The Swift package does not download the binary.

## Add a package dependency

Create a Swift executable package named `Reporter` next to XAppStudio. Use this `Package.swift`. Adjust the local dependency path for your checkout.

```swift
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Reporter",
    dependencies: [.package(path: "../XAppStudio")],
    targets: [
        .executableTarget(name: "Reporter", dependencies: [
            .product(name: "XAppKit", package: "XAppStudio"),
            .product(name: "XAppBuild", package: "XAppStudio")
        ])
    ]
)
```

Save this as `Sources/Reporter/main.swift`. Pass one IPA, Xcode project or xtool manifest as the argument.

```swift
import Foundation
import XAppKit
import XAppBuild

let input = URL(fileURLWithPath: CommandLine.arguments[1])
if input.pathExtension.lowercased() == "ipa" {
    let info = try await IPA(input).inspect()
    print(info.bundleID, info.bundleIDs)
} else {
    let plan = try await XAppProject(input).plan()
    print(plan.kind, plan.project.app.bundleID, plan.project.configuration)
    for blocker in plan.project.blockers { print(blocker) }
}
```

Run the following commands in Reporter. Use an actual input path in place of `Demo/xtool.yml`.

### Windows

Use a Developer PowerShell session with Swift on PATH. Put the scratch directory on NTFS.

```powershell
$out = (Resolve-Path ../XAppStudio/dist/target/windows).Path
$env:Path = "$out;$env:Path"
swift run --build-system native --scratch-path "$env:TEMP/Reporter-build" -Xlinker "-libpath:$out" Reporter Demo/xtool.yml
```

### Linux

```sh
out="$(realpath ../XAppStudio/dist/target/windows)"
LD_LIBRARY_PATH="$out${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" swift run --build-system native -Xlinker -L -Xlinker "$out" Reporter Demo/xtool.yml
```

For distribution, ship the matching native library with the host program and configure its library search path. These examples use SwiftPM's native backend. Swift 6.4.4 reports a deprecation warning.

## Build and sign

Pass file URLs. The Swift integration uses the explicit `sdk` for device builds so a Windows host SDK in `SDKROOT` cannot select the iOS SDK. Use a toolchain accessible to the host application. The [project guide](projects.md) describes the compiler and SDK requirements.

```swift
func export(project: URL, sdk: URL, destination: URL) async throws -> IPA {
    let source = XAppProject(project, configuration: "Release", sdk: sdk)
    let plan = try await source.plan()
    guard plan.project.blockers.isEmpty else {
        throw NSError(domain: "Reporter", code: 1, userInfo: [
            NSLocalizedDescriptionKey: plan.project.blockers.joined(separator: "\n")
        ])
    }
    let product = try await source.build()
    guard let ipa = product.ipa else { throw CocoaError(.fileReadUnsupportedScheme) }
    return try await ipa.sign(to: destination, with: .adHoc)
}
```

Set `XAppProject.scheme` to select a runnable Xcode scheme. Set `triple` to select the destination for planning, compilation and editor configuration. For simulator targets, pass a new `.app` URL to `build(output:)`. Desktop targets also accept a new `.zip` URL. See [supported triples](projects.md#schemes-and-target-triples).

```swift
var desktop = XAppProject(project, configuration: "Release", sdk: macSDK,
                          scheme: "Desktop", triple: "universal-apple-macosx13.0")
desktop.minimumMacOS = "13.0"
desktop.macSigning = .adHoc
desktop.macHardenedRuntime = true
let plan = try await desktop.plan()
print(plan.architectures ?? [], plan.project.blockers)
let application = try await desktop.build(output: destination)
print(application.path, application.signed ?? false)
if let app = application.macOSApplication {
    print(try await app.verifySignature())
}
```

Use `.identity` with `macIdentity` for a local PKCS#12 file. Set `macEntitlements`, `macProvision` and `macTimestamp` when required. Set `XAPP_MAC_P12_PASSWORD` in the host process environment for password-protected identities. Use `.unsigned` to omit signing. The desktop output can be an application, archive, library, framework or resource-bundle URL. For a standalone Swift static or dynamic library, `BuildProduct.swiftModuleDirectory` identifies the module sidecar. `BuildPlan.Target.embeddedParent` identifies the enclosing product when a target is nested more than one level. The Rust library owns project planning, linking, signing and archive creation. The native integration test builds and verifies a signed universal desktop application with a synthetic SDK. Use `swift test --jobs 1 --build-system native` with the same library and link options as the examples above.

Planning reads project metadata without evaluating Package.swift. Build only trusted inputs. Build scripts, dependencies and plugins can run code. Specify new output files. Ad hoc signing is for local inspection. To install on an iPhone, use `.pem(files:profiles:)` or `.apple(account:teamID:)`. Request `preserveCapabilities: true` to check the original requests. Calling `inspect(verifyProfiles: true)` checks the embedded profiles against the executables. It does not validate the CMS trust chain.

## Host integrations

Use the [developer tools guide](developer-tools.md) for SDK requirements, package limits and team key permissions. Pass absolute file URLs. The following calls are independent.

```swift
let client = AppStoreConnect(key: keyFile, keyID: keyID, issuer: issuerUUID)
try await client.authenticate()
let profiles = try await client.list()
let wireless = try await USBDevice.connected(wifi: true)
let project = XAppProject(manifest, sdk: deviceSDK)
let app = try await project.build(output: appDirectory)
try await project.generateXcodeProject(at: xcodeProject)
try await project.configureEditor(cli: signerExecutable, sdk: deviceSDK)
let report = try await DeveloperTools.manage(.status)
try await DeveloperTools.buildMacOS(source: sourceDirectory, sdk: desktopSDK,
                                   output: macApp, bundleID: "org.example.desktop")
```

Use `client.list(.bundles)`, `client.list(.devices)` and `client.list(.certificates)` to find resource IDs. Call `createProfile`, `download` or `delete` with the selected IDs. Get explicit confirmation before deleting a profile or SDK. The Wi-Fi flag stays with the device for subsequent operations. Use a separate output URL for every export.

## Apple services and USB

Sign in through XAppStudio first. Initialize `DeveloperAccount(email:)` with the selected account. Use `teams()`, `appIDs(teamID:)` and `activeCertificates(teamID:)` to read metadata. These calls contact Apple. Account and team selection must match the saved session. The library never prompts for passwords or team choices.

Call `USBDevice.connected()` to list USB identifiers. Pass the selected device to `sign(to:with:installOn:)` to sign and install in one operation. Apple signing can register the device, request certificates and create profiles. Installation precedes the final file copy, so an export failure can occur after installation.

For an already signed archive, call `device.install(ipa)`. Read the installed ID with `try await ipa.inspect().bundleID` from the signed copy. Call `device.launch(bundleID:)` to get its process ID. Follow the [pairing and developer image instructions](iphone.md#usb-pairing-and-debugging). Confirm removal in your UI before calling `device.uninstall(bundleID:)`. This call deletes the app and its local data immediately.

The public operations are asynchronous. They run in order on a serial worker. Cancellation before submission prevents the call. Cancellation after submission cannot undo a native operation. Catch `XAppError` for native failures and read its `operation` and `message`. File URL validation and decoding can also throw Swift errors.
