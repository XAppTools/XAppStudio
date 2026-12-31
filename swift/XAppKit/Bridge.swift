import Foundation
import Dispatch
import CXAppStudio

public struct XAppError: Error, Sendable, CustomStringConvertible, LocalizedError {
    public let operation: String
    public let message: String
    public var description: String { "\(operation): \(message)" }
    public var errorDescription: String? { description }
}

package enum Bridge {
    package static func path(_ url: URL) throws -> String {
        guard url.isFileURL else { throw CocoaError(.fileReadUnsupportedScheme) }
        return try url.withUnsafeFileSystemRepresentation { pointer in
            guard let pointer else { throw CocoaError(.fileReadInvalidFileName) }
            return String(cString: pointer)
        }
    }

    // Keep blocking compiler, USB and signing work off the cooperative executor.
    // Serialize mutations of the local account and signing state.
    private static let queue = DispatchQueue(label: "XAppStudio.native", qos: .userInitiated)

    private final class Reply {
        var success = false
        var data = Data()
    }

    @discardableResult
    package static func perform(_ operation: String, _ fields: [String: Any] = [:]) async throws -> Data {
        var request = fields
        request["operation"] = operation
        let input = try JSONSerialization.data(withJSONObject: request)
        try Task.checkCancellation()
        return try await withCheckedThrowingContinuation { continuation in
            queue.async {
                let response = Reply()
                input.withUnsafeBytes { bytes in
                    let context = Unmanaged.passUnretained(response).toOpaque()
                    xapp_call_v1(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, context) {
                        context, success, result, length in
                        guard let context, let result else { return }
                        let reply = Unmanaged<Reply>.fromOpaque(context).takeUnretainedValue()
                        reply.success = success
                        reply.data = Data(bytes: result, count: length)
                    }
                }
                if response.success {
                    continuation.resume(returning: response.data)
                } else {
                    continuation.resume(throwing: XAppError(operation: operation,
                        message: String(decoding: response.data, as: UTF8.self)))
                }
            }
        }
    }

    package static func read<T: Decodable & Sendable>(
        _ operation: String, _ fields: [String: Any] = [:]
    ) async throws -> T {
        let data = try await perform(operation, fields)
        return try JSONDecoder().decode(T.self, from: data)
    }
}
