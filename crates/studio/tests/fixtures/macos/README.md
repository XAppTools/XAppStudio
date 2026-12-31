# macOS build fixtures

Open `MacOSFixtures.xcodeproj`. Select one of the shared Release schemes.
The seven applications use macOS 13.0 or later and contain no external
dependencies. The SwiftPM package lives in this directory.

| Scheme | Runtime check |
| --- | --- |
| SwiftUIApp | A SwiftUI window renders. |
| AssetsApp | The named image and color load. The bundle contains a desktop icon. |
| AppKitApp | The Objective-C AppKit delegate creates a window. C, C++17 with exceptions, and Objective-C++ code link and execute in the same process. |
| MainMenu | NSApplicationMain loads the XIB and connects the delegate and Quit action. |
| LocalizedPackage | The SwiftPM product links. English and Italian app resources and package resources load through `Bundle.module`. |
| FrameworkApp | The embedded Swift framework loads. |
| StoryboardApp | The compiled storyboard opens its window and connects its view controller and application delegate. |

The same fixtures can exercise ARM64, Intel and universal builds. Use a
compatible authorized MacOSX.sdk and the host Swift, Clang and LLVM tools.
Run the PowerShell helper with a new output directory.

```powershell
pwsh -File crates/studio/tests/fixtures/macos/build-fixtures.ps1 -Cli .\dist\windows\xapp-signer.exe -Sdk D:\SDK\MacOSX.sdk -Output .\artifacts\mac-arm64 -Architecture arm64
```

On Linux, use the same script with absolute Linux paths or run each build
in a native shell. For example, from the XAppStudio root:

```sh
xapp-signer build crates/studio/tests/fixtures/macos/MacOSFixtures.xcodeproj --scheme SwiftUIApp --configuration Release --triple arm64-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --output SwiftUIApp.app --json
```

Use `-Architecture x86_64` or `-Architecture universal` to build the
seven cross-build fixtures for another destination. Use `-Signing ad-hoc`
for the signed build set. FrameworkApp exercises nested code signing with
its embedded SupportKit.framework. The helper stops on the first failure.
Retain the JSON reports for each architecture.

For a signed universal application with an embedded framework:

```sh
xapp-signer build crates/studio/tests/fixtures/macos/MacOSFixtures.xcodeproj --scheme FrameworkApp --configuration Release --triple universal-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --mac-signing ad-hoc --output FrameworkApp.app --json
```

## Nested applications and XPC services

Open the separate `NestedCode/NestedCode.xcodeproj` and select the shared
`NestedCodeApp` scheme. The host calls its embedded GreetingService XPC
service and checks the reply. A separate FixtureHelper application is
embedded in the login-item bundle directory.

Build and verify a signed universal product using the same authorized SDK.

```sh
xapp-signer build crates/studio/tests/fixtures/macos/NestedCode/NestedCode.xcodeproj --scheme NestedCodeApp --configuration Release --triple universal-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --mac-signing ad-hoc --output NestedCodeApp.app --json
xapp-signer tools verify-macos NestedCodeApp.app
```

On macOS, use Xcode and an active desktop session. Run the separate
validation script for the XPC connection, helper launch, nested signatures
and matching Apple build. Select `universal`, `arm64` or `x86_64` to match
the supplied application.

```sh
sh crates/studio/tests/fixtures/macos/NestedCode/validate-on-macos.sh /path/to/NestedCodeApp.app universal
```

This fixture launches the helper directly. Login-item registration and
system-managed launching require separate tests.

## Precompiled Metal resource fixture

`MetalResource/MetalResourceApp.xcodeproj` loads `default.metallib` from its
application bundle and executes a compute kernel. Create the library from
`Reference.metal` with an authorized destination-compatible Metal toolchain.
On macOS, run these commands from a disposable copy of `MetalResource`.

```sh
xcrun --sdk macosx metal -target air64-apple-macosx13.0 -c Reference.metal -o Reference.air
xcrun --sdk macosx metallib Reference.air -o default.metallib
```

Build the project with Xcode or use the resulting source-derived library in
the copied project on a supported build host. The generated library is an
integration-test input and must remain outside source control. The application
exits successfully only when Metal executes the bundled kernel correctly.

## Apple reference and launch validation

On a Mac with Xcode selected, copy the cross-built directory without
losing executable modes or symbolic links. Use a desktop session.
Select Intel only if your Mac can execute Intel code.

```sh
sh crates/studio/tests/fixtures/macos/validate-on-macos.sh /path/to/mac-arm64 arm64
sh crates/studio/tests/fixtures/macos/validate-on-macos.sh /path/to/mac-universal universal --signed
```

The script verifies the local bundle layout, all requested executable
slices and deployment metadata. It builds an Apple reference for each
scheme with Xcode. For AssetsApp, it checks the asset inventory and desktop
icon dimensions. For MainMenu, it loads the compiled NIB. For FrameworkApp,
it verifies the versioned framework and launches the app. It verifies
original signatures separately. Use `--signed` to require verification.
For unsigned input, the script signs a disposable copy ad hoc before the
launch test. It never writes to the original build directory.

Each application runs normally unless the script supplies
`XAPP_FIXTURE_PROBE=1`. In that mode, the application checks its runtime
resources, emits one result and quits. The script compares the result from
the local and Apple builds. It does not assert binary byte equality.

## Capture an Apple AppKit storyboard

The separate StoryboardApp scheme uses three AppKit scenes. It loads the
application, window controller and view controller through NSApplicationMain.
The local AppKit compiler writes the scene NIBs and index.
The default cross-build helper includes this scheme.

Run the following command on a Mac to capture the compiled resources from
Xcode and launch the Apple-built app. Use a new reference directory.

```sh
sh crates/studio/tests/fixtures/macos/capture-storyboard-on-macos.sh /path/to/storyboard-reference
```

The script saves the compiled storyboard, decoded index, source and file
hashes, Xcode and SDK versions, build log and runtime result. It retains
the reference and exits with an error if runtime validation fails.
Keep the captured files separate from the offline regression tests.
Additional widgets and application extensions require separate
integration fixtures.

## Standalone Swift library

The `SwiftLibrary/Library.xcodeproj` fixture exports a native static library
and two architecture-specific Swift modules. Build it with an authorized SDK.

```sh
xapp-signer build crates/studio/tests/fixtures/macos/SwiftLibrary/Library.xcodeproj --target FixtureLibrary --configuration Release --triple universal-apple-macosx13.0 --sdk /path/to/MacOSX.sdk --output libFixtureLibrary.a --json
```

Keep `FixtureLibrary.swiftmodule` beside the archive. This directory also
contains public and private module interfaces for the two architectures
because the fixture enables `BUILD_LIBRARY_FOR_DISTRIBUTION`.
On macOS, compile the authored consumer with a compatible Swift compiler.

```sh
xcrun swiftc -I . -L . -lFixtureLibrary crates/studio/tests/fixtures/macos/SwiftLibrary/Consumer.swift -o LibraryProbe
./LibraryProbe
```
