# Build an iOS app

[← XAppStudio](../README.md)

Open **XAppStudio** and select **Build project**. If the SDK is missing, [set up iPhoneOS](#set-up-iphoneos-27-on-windows) or select **Continue without SDK**. Choose a trusted file and select **Build**. XAppStudio runs the compiler on your PC. Project code runs with the current user’s permissions. Review commands and dependencies first.

[Daily example](#ios-27-and-xtool-projects) · [Xcode](#classic-xcode-and-xcode-27) · [SDK](#set-up-iphoneos-27-on-windows) · [.NET](#create-a-net-ipa-on-windows-and-linux) · [CLI](#cli-for-integrations)

| Input | Output | Requirements |
| --- | --- | --- |
| .xcodeproj, .xcworkspace | Plan or IPA | Projects with supported targets and phases. |
| Package.swift and xtool.yml | Plan or IPA | Compilation requires SwiftPM and an iOS SDK. |
| xapp.json | iPhone IPA | A working project build command for your system. |
| .csproj with Generate local IPA | ARM64 IPA | .NET 11 iOS app with CoreCLR. Use --component ios or specify a new file with --output. |
| .csproj, .sln, .slnx | .NET output in artifacts\bin | The project’s .NET SDK. For the ios-arm64 runtime, check the box in the GUI or use --component managed. |
| Cargo.toml | ARM64 static library | Rust package with a library target and aarch64-apple-ios installed. C dependencies may require Clang and the iPhoneOS SDK. |
| .swift | Experimental ARM64 dynamic library | A standalone Swift source file, iOS-compatible swiftc and linker, iPhoneOS.sdk and a minimum iOS version. |

Builds start from source without a base IPA. For Xcode and xtool projects, select **Analyze** before building. Drag in an .xcodeproj or .xcworkspace container or select project.pbxproj, project.xcproj, contents.xcworkspacedata, Package.swift or xtool.yml. Specify a target if there are multiple apps. The GUI and CLI use the same Rust engine.

See [Run the CLI examples](installation.md#run-the-cli-examples) for Windows and Linux paths.

## iOS 27 and xtool projects

The first command creates a new directory. The template requires iOS 27.0. It includes a view that reads step counts on request and a widget that displays the date. The widget reads no health data. The --app-group option requests the same group for both products.

~~~console
xapp-signer.exe new Daily --bundle-id com.example.daily --widget --healthkit --app-group group.com.example.daily
xapp-signer.exe build .\Daily\xtool.yml --plan --json
xapp-signer.exe build .\Daily\Package.swift --sdk D:\SDK\iPhoneOS27.2.sdk --output .\Daily.ipa --json
xapp-signer.exe inspect .\Daily.ipa
~~~

Replace the sample paths and identifiers. You can omit --widget, --app-group and --healthkit. The project uses the [xtool v1 schema](https://github.com/xtool-org/xtool/blob/main/Sources/PackLib/PackSchema.swift). The engine reads bundleID or orgID, product, infoPath, entitlementsPath, resources and extensions. List local files or directories under resources. If the plist specifies UILaunchStoryboardName, the engine keeps the storyboard and omits the automatic launch screen. For iconPath, use a 1024 × 1024 PNG. XAppStudio prepares a temporary catalog and uses xactool for xtool too.

Analyzing xtool.yml does not run Package.swift. Analysis requires product or --target and leaves minimum set to null if you omit --ios-version. The build runs SwiftPM, resolves automatic or static library products and reads the iOS version from Package.swift. It can infer the name of a single product. Each product builds in isolation. Manifests, plugins and dependencies can run code and access the network. Open only trusted projects.

## Classic Xcode and Xcode 27

~~~console
xapp-signer.exe build .\Demo.xcworkspace --target Demo --configuration Release --plan --json
xapp-signer.exe build .\Demo.xcodeproj --target Demo --ios-version 27.0 --sdk D:\SDK\iPhoneOS27.2.sdk --output .\Demo.ipa --json
~~~

Without --ios-version, the engine keeps each target’s minimum version. The option changes the minimum for all products without installing an SDK. To support iOS 27.0 too, set the minimum to 27.0 or lower and check the availability of newer APIs in your code.

The GUI and CLI read OpenStep `project.pbxproj` and the [Xcode 27 JSON format](https://github.com/apple/xcode-project-format) in project.xcproj. The reader accepts JSON5 syntax, including comments and trailing commas. Keep only one format in an .xcodeproj container. A workspace can contain multiple projects. Select an app with --target. Without --configuration, the engine uses the project’s default configuration or Release if none is set.

- The plan resolves groups, synchronized folders, membership exceptions, iOS filters, localized files and references by path or ID. It reads project and target settings, local .xcconfig files, #include, #include? and $(inherited). It accepts config, sdk, arch, variant and platform conditions. Keep paths under the project root.
- The build compiles required static library targets before extensions and the app. It uses supported headers, per-source options and linker options. For local .xcframework bundles, it selects the ARM64 iOS device library. Use the Frameworks phase to link it. To embed a dynamic framework or single-architecture iOS .dylib, use the copy phase with Frameworks as the destination. For extensions, use PlugIns.
- The engine converts .xcstrings 1.0 and 1.1 tables with simple translations to binary .strings files per language. It reports unsupported variants and substitutions.
- The `.xcassets` compiler [xactool](../crates/xactool/README.md) generates Assets.car, PNG icons, metadata and symbols. It supports colors, PNG, TIFF, JPEG, HEIF, SVG, single-page PDFs, simple data sets, Metal textures, cube maps and ARKit reference groups. For alternate icons, use `ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES` or `ASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS`.
- The Rust compiler processes `.icon` packages and SVG symbol sets on Windows too. It generates layered icons, standalone PNGs and vector glyphs for SF Symbols templates. Set `ENABLE_ON_DEMAND_RESOURCES = YES` to embed tagged catalog assets in the app. Use `ON_DEMAND_RESOURCES_INITIAL_INSTALL_TAGS` and `ON_DEMAND_RESOURCES_PREFETCH_ORDER` to set priorities. Set `ASSET_PACK_MANIFEST_URL_PREFIX` only if you host the packs. For Messages, include `.xcstickers` in the resources of a supported executable target. A sticker-only extension without an executable needs a separate build procedure. Use `ASSETCATALOG_COMPILER_LAUNCHIMAGE_NAME` for a legacy launch image set. SpriteKit atlases ship as `.atlasc` directories by default. Set `ASSETCATALOG_COMPILER_OPTIMIZATION = space` to pack the sheets in the CAR. Set both `ENABLE_ONLY_ACTIVE_RESOURCES` and `BUILD_ACTIVE_RESOURCES_ONLY` to `YES` to pass active device filters to the compiler. See [asset selection](../crates/xactool/README.md#asset-selection) for supported profiles. Use `ASSETCATALOG_COMPILER_INCLUDED_LANGUAGES` to select locales and `ASSETCATALOG_COMPILER_STICKER_PACK_STRINGS` for `Pack:it:Labels.strings` entries. Check the [supported effects and resource types](../crates/xactool/README.md#limitations).
- For OpenStep and Xcode 27, you can link static libraries and dynamic frameworks from another .xcodeproj under the project root. Use PBX target and product proxies. For JSON, use `remoteTarget` and `imported-products`. Map `target-id` to the target and `product-id` to the product reference in the external project. Library names must be unique. For a framework built from source, also add a copy phase targeting the app’s Frameworks directory. The plan lists these products in dynamic_frameworks. The engine uses @rpath and checks the Mach-O type. It does not automatically generate public headers or module maps.
- For OpenStep and JSON scripts, set `XAPP_BUILD_SHELL` to the absolute path of a shell compatible with `sh -c`. Open only trusted projects. Scripts run with your permissions. Planning never runs them. Use initial or final phases for apps, extensions and frameworks. The plan blocks intermediate phases, static library scripts, dependency files and deployment-only phases.
- Scripts receive expanded paths in `SCRIPT_INPUT_FILE_0`, `SCRIPT_OUTPUT_FILE_0`, `SCRIPT_INPUT_FILE_LIST_0` and `SCRIPT_OUTPUT_FILE_LIST_0`. Indices start at zero. Replace zero with `COUNT` to get the item count. The script reads list contents. The build checks inputs and the presence of direct outputs. An error stops compilation.

- The engine prepares Info.plist and entitlements for each executable. It reads the WidgetKit extension point from NSExtension. It checks extension identifiers and versions. For HealthKit, it requires at least one usage description. Define descriptions for the actual read and write operations. Ad hoc signing preserves requests for re-signing. Before publishing the IPA, the engine verifies the iPhone platform and minimum version of generated Mach-O files.

## Resources that require a compiler

For Xcode and xtool, you can supply .storyboardc, .nib, .mom, .momd, .metallib and .mlmodelc resources precompiled for iPhone. The engine preserves directories and localizations. For source files, install optional compilers or specify absolute paths to compatible executables for your system. Explicit variables take precedence even when the path is invalid. Start the CLI or GUI in the same environment. The XIP archive provides no Windows versions of macOS tools. If a tool is missing, the plan identifies the file and required variable.

| Source | Variable | Product |
| --- | --- | --- |
| Asset catalogs | XAPP_ACTOOL | Assets.car, icons and metadata |
| Storyboard and XIB | XAPP_IBTOOL | .storyboardc and .nib |
| Core Data | XAPP_MOMC | .mom and .momd |
| Metal | XAPP_METAL and XAPP_METALLIB | default.metallib per target |
| Core ML | XAPP_COREMLC (optional) | .mlmodelc |

For release packages, see [Build tools](installation.md#build-tools). For source builds, follow the [xactool and xibtool setup instructions](development.md#interface-builder).

- [xibtool](../crates/xibtool/README.md) compiles UIKit XIB files, multi-scene storyboards, launch screens and Flutter Main.storyboard. See [iOS resource compiler coverage](ios-resource-compilers.md) for tested features and limitations.
- The CLI and GUI include the [xcoreml](../crates/xcoreml) Rust compiler. Use `XAPP_COREMLC` only to select an external compiler. The built-in compiler accepts ML Program in `.mlmodel` and `.mlpackage` files. Include external weights in the package. For older NeuralNetwork models, supply `.mlmodelc`.
- For Metal, install [Metal Developer Tools for Windows](https://developer.apple.com/metal/tools/). The engine searches for `metal.exe` and `metallib.exe` in the `bin` and `ios\bin` directories under `%ProgramFiles%\Metal Developer Tools`. For other installations, set both variables. The build checks the output library’s MTLB signature.
- Core Data requires a compiler compatible with `momc INPUT OUTPUT`. XAppStudio includes no Core Data compiler for Windows. Alternatively, export `.mom` or `.momd` from Xcode and include the product in resources.

Resource compilation is experimental. Supply generated model classes separately. Verify loading and behavior on an iPhone before distributing the app.

## SwiftPM dependencies in Xcode projects

Select **Analyze** to see packages, plugins, scripts and resources for each target. For the CLI, use the [Xcode plan and build commands](#classic-xcode-and-xcode-27). To plan a project directly, replace `.\Demo.xcworkspace` with `.\Demo.xcodeproj`. Omit `--configuration` and `--ios-version` to keep the project defaults.

The plan reads project.pbxproj or project.xcproj references without downloading dependencies or running Package.swift. For each target, the packages field lists identity, product and origin. The project.package_lock field identifies the selected Package.resolved file, if present. Requirements of code inside packages become known only during the build.

- Select **Build** only for trusted projects and dependencies. SwiftPM can run manifest and plugin code and use the network. Resolving packages requires neither xtool.yml nor an Apple account.
- Use local packages under the project root or HTTPS Git repositories without credentials in the URL. Specify a revision, branch, exact version, range or update up to the next major or minor version. For multiple sources, identify the package for each product.
- XAppStudio looks for xcshareddata/swiftpm/Package.resolved first in the selected workspace, then in the project’s project.xcworkspace. It uses a temporary copy with --only-use-versions-from-resolved-file. If the file is missing, SwiftPM resolves constraints during the build and leaves the original project intact.
- The engine generates a temporary package for products required by apps, libraries and extensions. SwiftPM resolves transitive dependencies, compiles for iPhone ARM64 and produces a static library. The engine passes headers, module maps and Swift modules to compilers, links the archive and copies .bundle resources. It reuses the build for identical products with the same minimum version and extension constraints.
- The Debug configuration uses debug. Other configurations use release. The toolchain verified on Windows uses Swift 6.4.4, Git and llvm-ar. SwiftPM requires the --build-system native backend. Swift 6.4.4 reports it as deprecated. The default swiftbuild backend failed to recognize iphoneos in local tests.
- The temporary Swift 6.1 manifest preserves explicit traits, including an empty list. SwiftPM handles Windows-compatible package plugins.
- To attach a plugin to an Xcode target, use the `plugin:Name` product in OpenStep or a `build-tool-plugin` dependency in JSON. Use Swift apps or extensions with `@main`. SwiftPM receives a copy of the module sources and asset symbols. The plugin must implement `BuildToolPlugin` for Windows. Plugins that depend on XcodeProjectPlugin, original project files or macOS tools require Xcode. This workflow does not support mixed sources, bridging headers, per-file options, linked Xcode modules or custom search paths.
- Use automatic or static library products. XAppStudio links SwiftPM framework libraries and embeds dynamic frameworks and ARM64 iPhone .dylib files in the products directory. Specify any required system frameworks and libraries in the Xcode target. Swift sources and Apple APIs require an iPhoneOS SDK and compatible modules.

## Set up iPhoneOS 27 on Windows

The [standard license for Xcode and Apple SDKs](https://www.apple.com/legal/sla/docs/xcode.pdf) requires Apple hardware running macOS. Proceed on Windows only with specific authorization. XAppStudio does not distribute Apple files.

Select **Build project**. The GUI checks the path saved in `%USERPROFILE%\.xcode\xapp-sdk.json`. If you have no saved selection, it checks `SDKROOT`. The setup dialog opens if the SDK is missing, moved or invalid. To change the selection, use **Choose SDK** on the project page.

Select **Start**. Builds and DDI preparation share the catalog and the `%USERPROFILE%\.xcode` directory. The GUI catalog lists final releases only. It excludes betas and release candidates even if they share the final build number.

1. XAppStudio searches this directory and Downloads for XIP archives, including renamed files. For builds, it selects the latest stable Xcode 26 or 27 release available on the PC. For the DDI, it limits the search to the iPhone’s series. For identical versions and variants, it prefers the copy in `.xcode`.
2. If no compatible archive is available, XAppStudio opens the Apple download for the catalog’s latest stable release. Sign in through the browser if needed and save the XIP in Downloads or `.xcode`. Leave the window open. XAppStudio waits up to an hour.
3. XAppStudio checks the archive and saves a copy of recognized XIPs in `.xcode` if missing. It keeps the original in Downloads. Use only Apple files. Checksums do not authenticate the XIP digital signature.
4. After extraction and Swift verification, **Start** saves the path and resumes project selection or compilation.

To change the SDK manually, open **Choose SDK**. **Choose folder** accepts `iPhoneOS.sdk`, `Developer` or `Xcode.app` and uses the path in place. **Import XIP** extracts the SDK and Swift and Clang resources. For archives outside the catalog, manual import verifies internal XAR checksums. Keep the original directory structure.

Extraction runs natively on Windows. The browser keeps the original archive. Allow space for the decompressed temporary file and extracted components. Their respective limits are 32 GiB and 16 GiB. XAppStudio installs files in `%USERPROFILE%\.xcode\iPhoneOS-<version>\Developer`. If the directory exists, it adds a suffix and preserves the previous files. Canceling the wait leaves the browser download running.

The GUI checks the Swift standard library for ARM64 iOS. It runs `swiftc -typecheck` with Swift, UIKit, SwiftUI, WidgetKit and HealthKit. A warning indicates verification failure. You can save a valid C SDK even if Swift modules are missing. In this case or after manual selection, select **Save and continue** to reuse the path. **Continue without SDK** lets you analyze a project or compile standalone sources. For native builds, the CLI uses `--sdk` or `SDKROOT`. For .NET IPAs, it can also use the saved GUI selection.

## Local tools for ARM64 iPhones

Standalone C and Objective-C builds use Clang and Rust’s Mach-O linker. Without an SDK, you can compile sources that have no dependencies on Apple headers, libraries or frameworks. This check does not demonstrate that an app launches on the phone.

SwiftUI, WidgetKit and HealthKit require an iPhoneOS device SDK and compatible Swift modules for iOS. [Xcode 27.3](https://developer.apple.com/documentation/xcode-release-notes/xcode-27_3-release-notes) includes iOS 27.3 and Swift 6.4. When XAppStudio detects the Xcode resource directory next to the SDK, it passes it to swiftc with `-resource-dir` and to SwiftPM through `-Xswiftc`. Swift for Windows alone can read the manifest and check syntax. On Windows x64, the linker receives the platform, minimum version, SDK version and SDK path directly. It also uses Xcode’s libclang_rt.ios.a when available. Builds with Swift 6.4.4 and SDK 27.3 produced UIKit and SwiftUI IPAs, including the xtool template with HealthKit, widget and icon. Checks covered Mach-O files and entitlements. Launching on an iPhone requires a valid signature and profiles and remains unverified.

For compiler plugins, set XAPP_SWIFT_PLUGINS to one or more trusted absolute directory paths, separated by semicolons on Windows. The build passes each directory to swiftc with -plugin-path. Planning loads no plugins. A macro may require a macOS-only plugin. For example, with this toolchain, the HealthKit template uses State(initialValue:) directly because the @State macro requires SwiftUIMacros. The module import test does not run app macros.

| Setting | Purpose |
| --- | --- |
| --sdk or SDKROOT | iPhoneOS.sdk directory containing SDKSettings.json, UIKit and libSystem.tbd. The explicit path takes precedence. |
| XAPP_SWIFT_SDK | Identifier of an iOS Swift SDK already configured in SwiftPM. Used when neither an explicit SDK path nor SDKROOT is set. |
| XAPP_SWIFT, XAPP_SWIFTC | Paths to swift.exe and swiftc.exe. |
| XAPP_CC | Path to Clang for ARM64 Darwin. |
| XAPP_AR | Path to llvm-ar.exe for Darwin static libraries. |
| XAPP_ACTOOL | Path to the iOS catalog compiler. Takes precedence over the local binary and PATH. |
| XAPP_LD | Path to ld64.lld.exe with Darwin and iOS support. The default path uses Rust. The Swift for Windows 6.4.4 linker rejected the iOS target in local tests. |

Use [Swift for Windows](https://www.swift.org/install/windows/) and stable Rust MSVC or the prepared local copy in toolchain next to dist. The local copy contains Swift 6.4.4, SwiftPM and Clang.

## Create a .NET IPA on Windows and Linux

Select the `.csproj` file in **Build project**. Enable **Generate local IPA**. Check the SDK path. To change it, select **Choose SDK**. Select **Build**. If the SDK is missing, the GUI prompts you to configure it before continuing. For a custom build, select `xapp.json`. Review the preview and sign the package for the device before installation.

For a .NET IPA, you can specify `iPhoneOS.sdk`, `Developer` or `Xcode.app` with `--sdk`. Use a `.csproj` file with `--component ios` or with `--output` and no component. In `xapp.json`, only the internal `xapp-dotnet-ios` program accepts `--sdk`. If you omit the option, the compiler first checks the SDK saved in the GUI, then `SDKROOT`. Set the project’s minimum iOS version with `SupportedOSPlatformVersion`.

For source builds, prepare PowerShell 7.2 or later, .NET 11 with the iOS workload, stable Rust with the Darwin linker, Swift with Clang and the iPhoneOS SDK with Xcode Swift resources. Prepare xactool for image catalogs. Use the local NuGet cache. Install project dependencies first. Project commands are executable code. Use only trusted sources.

In release builds, XAppStudio attempts to install a missing iOS workload in its private .NET copy. IPA compilation uses configured NuGet sources. On Linux, check the availability of the iOS workload and `ios-arm64` packages before building. XAppStudio sets `IsMacEnabled=false` for the managed phase. Local linking still requires the iPhoneOS SDK, Swift resources and native workload files. Use `xapp-signer build ./App.csproj --component ios --sdk /path/to/Xcode.app --json`.

For storyboards and XIB files, use the MSBuild `InterfaceDefinition` item. The .NET 11 iOS template already includes `LaunchScreen.storyboard`. For Windows setup and `XAPP_IBTOOL`, see [Resources that require a compiler](#resources-that-require-a-compiler). The GUI and CLI preserve `.lproj` localizations. If the plist specifies `UILaunchStoryboardName`, the bundle must contain the compiled storyboard with the initial controller’s NIB. If you supply a compiled storyboard, include the `.storyboardc` files as bundle resources and remove the corresponding source from `InterfaceDefinition`.

The compiler selects a single net11.0-ios target, uses Release and the dynamic registrar and links the CoreCLR runtime for ios-arm64. Startup code initializes the registrar before UIKit registers the app delegate. The linker includes native Xamarin bindings that .NET looks up by name in `__Internal`, such as `xamarin_UIApplicationMain`. The compiler reads Info.plist, BundleResource, Content, NativeReference and bindings with a manifest in .resources.zip. It selects device libraries from XCFrameworks and uses the project-generated catalog or ImageAsset items.

If CoreLib contains ReadyToRun code, the compiler compares it with CoreLib in the matching runtime package version. It copies `Microsoft.NETCore.App.r2r.dylib` into `Frameworks`, links the library and registers the module at startup. If the library is missing, restore the specified version of the `Microsoft.NETCore.App.Runtime.ios-arm64` NuGet package. Keep the cache in artifacts/dotnet-ios. Use XAPP_DOTNET_CACHE to choose a project-specific directory.

The local workflow is experimental. It requires an executable app with Info.plist, an identifier and defined versions. Projects requiring NativeAOT, a static registrar, custom Xcode phases or specific extension build procedures need additional work. Verify startup and native functionality on the device.

To customize the build, use the internal program in the manifest.

~~~json
{
  "program": "xapp-dotnet-ios",
  "args": ["-Project", "App.csproj", "-App", "{app}"]
}
~~~

Use `-Properties` to pass semicolon-separated MSBuild properties. Specify a local PowerShell script with `-Prepare`. The script receives `-App`, `-Output`, `-Work`, `-Cache` and `-Toolchain`. Copy native products into the bundle and write one linker argument at a time to stdout. Send diagnostics to Write-Host. For each extension, put the requested entitlements in XApp.entitlements inside the .appex directory. XApp embeds the values in the ad hoc signature and removes the file.

## Connect a local compiler

Save xapp.json in the project root. Specify an executable in program and pass each argument as an element of args. The command starts in the manifest directory. Use a path relative to that directory, an absolute path or an executable on PATH. Avoid shell operators. For scripts, specify the interpreter explicitly.

This example assumes a .NET project with a publishing environment that supports IPA generation. Replace App.csproj with your project path. The standard Windows .NET SDK alone may finish publishing without producing an IPA. XAppStudio reports an error in that case.

~~~json
{
  "program": "dotnet",
  "args": [
    "publish", "App.csproj", "-c", "Release", "-r", "ios-arm64",
    "-p:EnableCodeSigning=false", "-p:BuildIpa=true", "-p:IpaPackagePath={ipa}"
  ]
}
~~~

Use only one of the two placeholders in the manifest.

- **{ipa}** specifies a new IPA file. The compiler must write the package to this path.
- **{app}** specifies a new Payload\App.app directory. The compiler must create the complete bundle with Info.plist, executable and resources. XAppStudio creates the ZIP archive in IPA format.

Each build uses a new temporary destination. Before delivery, XAppStudio checks package structure, identifiers and ARM64 iOS Mach-O executables for the app and extensions. The check excludes simulator executables. It does not test startup on the phone. The GUI opens a preview of the result. Signing requires a separate action.

## CLI for integrations

~~~console
xapp-signer.exe build --help
xapp-signer.exe build .\Progetto\xapp.json --output .\App.ipa --json
xapp-signer.exe build .\Progetto --json
xapp-signer.exe build .\App.csproj --component managed --json
xapp-signer.exe build .\App.csproj --component ios --sdk .\Xcode.app --output .\App.ipa --json
xapp-signer.exe build .\Libreria\Cargo.toml --json
xapp-signer.exe build .\Libreria.swift --ios-version 16.0 --sdk .\iPhoneOS.sdk --json
~~~

Given a directory, the command looks for xapp.json. Without --output, the IPA goes into the project’s artifacts directory with a unique name. An explicit destination must be a new .ipa file in an existing directory. For Rust and Swift, --sdk and --ios-version take precedence over SDKROOT and IPHONEOS_DEPLOYMENT_TARGET. .NET builds without an IPA use Debug and --no-incremental to avoid stale outputs on FAT32 drives.

With `--json`, read the result from stdout and compiler messages from stderr.

| Operation | How to interpret the result |
| --- | --- |
| Analysis with `--plan` | `kind` is `xcode-plan` or `xtool-plan`. Even with `ok=true`, check `project.blockers`. Resolve every blocker before building. The plan returns `ipa=false` and `manifestEvaluated=false`. |
| Build | `kind` is `ipa`, `dotnet`, `rust` or `swift`. Before passing `output` to signing, verify exit code 0, `ok=true` and `ipa=true`. The `output` field contains the absolute product path. |

Read `needsSwiftPM`, `needsSwift` and `needsSdk` in the plan to prepare tools. The `needsSdk` field indicates requirements visible before package evaluation. Analysis does not examine `include` directives in individual source files.

| Code | Meaning |
| --- | --- |
| 0 | Plan generated, build successful or help requested |
| 1 | Invalid project, tools, build or package. With --json, read ok=false and error. |
| 2 | CLI syntax error. Read stderr. |
