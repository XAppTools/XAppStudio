import Foundation
import XAppKit

public struct BuildPlan: Decodable, Sendable {
    public let kind: String
    public let needsSwift: Bool
    public let needsSwiftPM: Bool
    public let needsSdk: Bool
    public let manifestEvaluated: Bool
    public let platform: String?
    public let architectures: [String]?
    public let signing: String?
    public let sdk: String?
    public let architecturePlans: [BuildPlan]?
    public let project: Project

    public struct Project: Decodable, Sendable {
        public let configuration: String
        public let app: Target
        public let extensions: [Target]
        public let blockers: [String]
        public let staticLibraries: [Target]?
        public let dynamicFrameworks: [Target]?
        public let dynamicLibraries: [Target]?
        public let resourceBundles: [Target]?
        public let xpcServices: [Target]?
        public let helperApps: [Target]?

        private enum CodingKeys: String, CodingKey {
            case configuration, app, extensions, blockers
            case staticLibraries = "static_libraries"
            case dynamicFrameworks = "dynamic_frameworks"
            case dynamicLibraries = "dynamic_libraries"
            case resourceBundles = "resource_bundles"
            case xpcServices = "xpc_services"
            case helperApps = "helper_apps"
        }
    }

    public struct Target: Decodable, Sendable {
        public let name: String
        public let product: String
        public let bundleID: String
        public let minimum: String?
        public let sources: [String]
        public let resources: [String]
        public let embeddedParent: String?

        private enum CodingKeys: String, CodingKey {
            case name, product, minimum, sources, resources
            case bundleID = "bundle_id"
            case embeddedParent = "embedded_parent"
        }
    }
}

public struct BuildProduct: Decodable, Sendable {
    public let kind: String
    public let path: String
    public let platform: String?
    public let architectures: [String]?
    public let deploymentTarget: String?
    public let sdk: String?
    public let signing: String?
    public let signed: Bool?
    public let swiftModuleDirectory: String?
    public var url: URL { URL(fileURLWithPath: path) }
    public var ipa: IPA? { kind == "ipa" ? IPA(url) : nil }
    public var macOSApplication: MacOSApplication? {
        kind == "app" && platform == "macosx" ? MacOSApplication(url) : nil
    }
}

public enum MacSigningMode: String, Sendable {
    case unsigned
    case adHoc = "ad-hoc"
    case identity
}

public struct XAppProject: Sendable {
    public let url: URL
    public var target: String?
    public var scheme: String?
    public var triple: String?
    public var configuration: String?
    public var minimumIOS: String?
    public var minimumMacOS: String?
    public var sdk: URL?
    public var macSigning: MacSigningMode = .unsigned
    public var macIdentity: URL?
    public var macEntitlements: URL?
    public var macProvision: URL?
    public var macHardenedRuntime = false
    public var macTimestamp = false

    public init(_ url: URL, target: String? = nil, configuration: String? = nil,
                minimumIOS: String? = nil, sdk: URL? = nil,
                scheme: String? = nil, triple: String? = nil) {
        self.url = url
        self.target = target
        self.scheme = scheme
        self.triple = triple
        self.configuration = configuration
        self.minimumIOS = minimumIOS
        self.sdk = sdk
    }

    private func fields(plan: Bool, output: URL?) throws -> [String: Any] {
        var fields: [String: Any] = ["project": try Bridge.path(url), "plan": plan]
        fields["target"] = target
        fields["scheme"] = scheme
        fields["triple"] = triple
        fields["configuration"] = configuration
        fields["minimum"] = minimumIOS
        fields["minimumMacOS"] = minimumMacOS
        fields["macSigning"] = macSigning.rawValue
        fields["macIdentity"] = try macIdentity.map(Bridge.path)
        fields["macEntitlements"] = try macEntitlements.map(Bridge.path)
        fields["macProvision"] = try macProvision.map(Bridge.path)
        fields["macHardenedRuntime"] = macHardenedRuntime
        fields["macTimestamp"] = macTimestamp
        fields["sdk"] = try sdk.map(Bridge.path)
        fields["output"] = try output.map(Bridge.path)
        return fields
    }

    /// Read Xcode or xtool metadata without running project code.
    public func plan() async throws -> BuildPlan {
        try await Bridge.read("project", fields(plan: true, output: nil))
    }

    /// Build trusted projects only. Manifests, scripts and plugins can run code.
    public func build(output: URL? = nil) async throws -> BuildProduct {
        try await Bridge.read("project", fields(plan: false, output: output))
    }
}
