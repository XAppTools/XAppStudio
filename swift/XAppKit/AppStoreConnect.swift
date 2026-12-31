import Foundation

/// A team key from App Store Connect. Keep the .p8 file outside the project.
public struct AppStoreConnect: Sendable {
    public let key: URL
    public let keyID: String
    public let issuer: UUID

    public init(key: URL, keyID: String, issuer: UUID) {
        self.key = key
        self.keyID = keyID
        self.issuer = issuer
    }

    public struct Resource: Decodable, Sendable {
        public let id: String
        public let name, type, state, expires, uuid, identifier, serial, udid: String?
    }

    private func fields(_ action: [String: Any]) throws -> [String: Any] {
        ["request": ["key": try Bridge.path(key), "key_id": keyID,
                     "issuer": issuer.uuidString, "action": action] as [String: Any]]
    }

    public enum Collection: String, Sendable {
        case profiles, bundles, certificates, devices
    }

    public func authenticate() async throws {
        try await Bridge.perform("connect", fields(["kind": "auth"]))
    }

    public func list(_ collection: Collection = .profiles) async throws -> [Resource] {
        try await Bridge.read("connect", fields(["kind": collection.rawValue]))
    }

    public func download(profileID: String, to destination: URL) async throws {
        try await Bridge.perform("connect", fields(["kind": "download", "id": profileID,
                                                    "output": try Bridge.path(destination)]))
    }

    public func createProfile(name: String, type: String, bundleResourceID: String,
                              certificates: [String], devices: [String] = []) async throws -> Resource {
        let rows: [Resource] = try await Bridge.read("connect", fields([
            "kind": "create", "name": name, "profile_type": type, "bundle": bundleResourceID,
            "certificates": certificates, "devices": devices
        ]))
        guard let profile = rows.first else { throw CocoaError(.fileReadCorruptFile) }
        return profile
    }

    /// Permanently delete a profile. Obtain confirmation from the user first.
    public func delete(profileID: String, confirmation: String) async throws {
        try await Bridge.perform("connect", fields(["kind": "delete", "id": profileID,
                                                    "confirm": confirmation]))
    }
}
