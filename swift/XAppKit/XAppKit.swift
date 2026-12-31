import Foundation

public struct IPAInfo: Decodable, Sendable {
    public let bundleID: String
    public let name: String?
    public let version: String?
    public let bundleIDs: [String]
    public let healthKit: Bool
    public let multicast: Bool
    public let appGroups: [String]
    public let additionalEntitlements: [String]
}

public enum SigningIdentity: Sendable {
    case adHoc
    case pem(files: [URL], profiles: [URL])
    case apple(account: DeveloperAccount, teamID: String)
}

public struct IPA: Sendable {
    public let url: URL
    public init(_ url: URL) { self.url = url }

    /// Check embedded provisioning profiles as well when verifyProfiles is true.
    public func inspect(verifyProfiles: Bool = false) async throws -> IPAInfo {
        try await Bridge.read("inspect", ["package": try Bridge.path(url), "verify": verifyProfiles])
    }

    /// Write a new archive. When requested, installation precedes the final export.
    @discardableResult
    public func sign(to output: URL, with identity: SigningIdentity,
                     preserveCapabilities: Bool = false, installOn device: USBDevice? = nil) async throws -> IPA {
        let credentials: [String: Any]
        switch identity {
        case .adHoc:
            credentials = ["method": "adHoc"]
        case let .pem(files, profiles):
            credentials = ["method": "pem", "files": try files.map(Bridge.path),
                           "profiles": try profiles.map(Bridge.path)]
        case let .apple(account, teamID):
            credentials = ["method": "apple", "email": account.email, "team": teamID]
        }
        var fields: [String: Any] = ["package": try Bridge.path(url), "output": try Bridge.path(output),
                                     "identity": credentials, "preserve": preserveCapabilities]
        fields["install"] = device?.udid
        fields["wifi"] = device?.wifi
        try await Bridge.perform("sign", fields)
        return IPA(output)
    }
}

public struct MacOSSignatureReport: Decodable, Sendable {
    public let app: String
    public let platform: String
    public let verified: Bool
    public let verification: String
}

public struct MacOSApplication: Sendable {
    public let url: URL
    public init(_ url: URL) { self.url = url }

    /// Verify local Mach-O signatures and resource seals, including nested code.
    public func verifySignature() async throws -> MacOSSignatureReport {
        try await Bridge.read("tools", ["request": ["kind": "verify-macos", "app": try Bridge.path(url)]])
    }
}

public struct USBDevice: Sendable, Hashable {
    public let udid: String
    public let wifi: Bool
    public init(udid: String, wifi: Bool = false) { self.udid = udid; self.wifi = wifi }

    public static func connected(wifi: Bool = false) async throws -> [USBDevice] {
        let ids: [String] = try await Bridge.read("devices", ["wifi": wifi])
        return ids.map { USBDevice(udid: $0, wifi: wifi) }
    }

    public func install(_ ipa: IPA) async throws {
        try await Bridge.perform("install", ["wifi": wifi, "udid": udid, "package": try Bridge.path(ipa.url)])
    }

    /// Returns the existing PID if the app is running.
    public func launch(bundleID: String) async throws -> UInt32 {
        try await Bridge.read("launch", ["wifi": wifi, "udid": udid, "bundle": bundleID])
    }

    /// Permanently removes the user app and its local data.
    public func uninstall(bundleID: String) async throws {
        try await Bridge.perform("uninstall", ["wifi": wifi, "udid": udid, "bundle": bundleID])
    }
}

/// Uses the session already selected in XAppStudio. No credentials are exported.
public struct DeveloperAccount: Sendable {
    public let email: String
    public init(email: String) { self.email = email }

    public struct Team: Decodable, Sendable {
        public let id: String
        public let name: String
        public let personal: Bool
        public let kind, status: String?
    }

    public struct AppID: Decodable, Sendable {
        public let id: String
        public let name: String
        public let bundleID: String
        public let wildcard: Bool
    }

    public struct Certificate: Decodable, Sendable {
        public let id: String
        public let serial: String
        public let name: String
        public let expires: String
    }

    public func teams() async throws -> [Team] {
        try await Bridge.read("teams", ["email": email])
    }

    public func appIDs(teamID: String) async throws -> [AppID] {
        try await Bridge.read("appIds", ["email": email, "team": teamID])
    }

    public func activeCertificates(teamID: String) async throws -> [Certificate] {
        try await Bridge.read("certificates", ["email": email, "team": teamID])
    }
}
