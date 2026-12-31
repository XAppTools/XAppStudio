// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "FixtureGreeting",
    defaultLocalization: "en",
    platforms: [.macOS(.v13)],
    products: [.library(name: "FixtureGreeting", type: .static, targets: ["FixtureGreeting"])],
    targets: [.target(name: "FixtureGreeting", resources: [.process("Resources")])]
)
