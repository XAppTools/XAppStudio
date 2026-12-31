// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DirectPackage",
    defaultLocalization: "en",
    platforms: [.macOS(.v13)],
    products: [.library(name: "DirectPackageApp", type: .static, targets: ["DirectPackage"])],
    targets: [
        .target(name: "DirectPackage", dependencies: ["PlatformCheck"], resources: [.process("Resources")]),
        .target(name: "PlatformCheck"),
    ]
)
