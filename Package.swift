// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "XAppStudio",
    products: [
        .library(name: "XAppKit", targets: ["XAppKit"]),
        .library(name: "XAppBuild", targets: ["XAppBuild"])
    ],
    targets: [
        .systemLibrary(name: "CXAppStudio", path: "swift/CXAppStudio"),
        .target(name: "XAppKit", dependencies: ["CXAppStudio"], path: "swift/XAppKit",
                linkerSettings: [
                    .linkedLibrary("xapp_signer.dll", .when(platforms: [.windows])),
                    .linkedLibrary("xapp_signer", .when(platforms: [.linux]))
                ]),
        .target(name: "XAppBuild", dependencies: ["XAppKit"], path: "swift/XAppBuild"),
        .testTarget(name: "XAppStudioTests", dependencies: ["XAppKit", "XAppBuild"],
                    path: "swift/Tests")
    ]
)
