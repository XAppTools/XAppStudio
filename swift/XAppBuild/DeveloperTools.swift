import Foundation
import XAppKit

public extension XAppProject {
    /// Generate a new sibling Xcode project. Only use trusted Swift packages.
    func generateXcodeProject(at output: URL) async throws {
        try await Bridge.perform("tools", ["request": [
            "kind": "xcode", "project": try Bridge.path(url), "output": try Bridge.path(output)
        ]])
    }

    /// Install a workspace-local build server descriptor for SourceKit-LSP.
    func configureEditor(cli: URL, sdk: URL) async throws {
        var request = ["kind": "editor", "project": try Bridge.path(url),
                       "sdk": try Bridge.path(sdk), "cli": try Bridge.path(cli)]
        request["target"] = target
        request["scheme"] = scheme
        request["triple"] = triple
        try await Bridge.perform("tools", ["request": request])
    }
}

public enum DeveloperTools {
    public enum Architecture: String, Sendable { case arm64, x86_64 }
    public enum SDKArchitecture: String, Sendable { case arm64, x86_64, universal }

    public static func buildMacOS(source: URL, sdk: URL, output: URL, bundleID: String,
                                  architecture: Architecture = .arm64, minimum: String = "13.0") async throws {
        try await Bridge.perform("tools", ["request": [
            "kind": "macos", "source": try Bridge.path(source), "sdk": try Bridge.path(sdk),
            "output": try Bridge.path(output), "bundle": bundleID,
            "arch": architecture.rawValue, "minimum": minimum
        ]])
    }

    public enum Operation: Sendable {
        case status, select(URL), install(URL), update, prepare(URL), reset
        case selectMacOS(URL, SDKArchitecture), resetMacOS
        case verifyMacOS(URL)
        case remove(String, confirmation: String)
        case installTools, toolchain(URL), defaultToolchain
        case swiftList, swiftInstall(URL), swiftRemove(String, confirmation: String)
    }

    /// Return the native JSON report, including installation paths or SwiftPM messages.
    public static func manage(_ operation: Operation) async throws -> Data {
        let request: [String: String]
        switch operation {
        case .status: request = ["kind": "status"]
        case .select(let url): request = ["kind": "select", "path": try Bridge.path(url)]
        case .selectMacOS(let url, let arch): request = ["kind": "select-macos", "path": try Bridge.path(url), "arch": arch.rawValue]
        case .install(let url): request = ["kind": "install", "path": try Bridge.path(url)]
        case .update: request = ["kind": "update"]
        case .prepare(let url): request = ["kind": "prepare", "path": try Bridge.path(url)]
        case .reset: request = ["kind": "reset"]
        case .resetMacOS: request = ["kind": "reset-macos"]
        case .verifyMacOS(let url): request = ["kind": "verify-macos", "app": try Bridge.path(url)]
        case .remove(let id, let confirm): request = ["kind": "remove", "name": id, "confirm": confirm]
        case .installTools: request = ["kind": "tools"]
        case .toolchain(let url): request = ["kind": "toolchain", "path": try Bridge.path(url)]
        case .defaultToolchain: request = ["kind": "default-toolchain"]
        case .swiftList: request = ["kind": "swift-list"]
        case .swiftInstall(let url): request = ["kind": "swift-install", "path": try Bridge.path(url)]
        case .swiftRemove(let id, let confirm): request = ["kind": "swift-remove", "name": id, "confirm": confirm]
        }
        return try await Bridge.perform("tools", ["request": request])
    }
}
