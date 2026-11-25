import Foundation

enum ChromeWire {
    static let maxMessageSize = 48 * 1024 * 1024
    static let headerBytes = MemoryLayout<UInt32>.size
    /// `ANNA_CHROME_DIRECTORY` lets the bridge check run beside a running Anna, whose socket lives at the default path.
    static let directory = ProcessInfo.processInfo.environment["ANNA_CHROME_DIRECTORY"]
        .map { URL(filePath: $0, directoryHint: .isDirectory) }
        ?? URL.temporaryDirectory.appending(path: "AnnaChrome", directoryHint: .isDirectory)
    static let socket = directory.appending(path: "host.sock").path(percentEncoded: false)

    struct Command: Codable {
        let type: String
        let id: UUID
    }

    static func length(of header: Data) -> Int? {
        guard header.count == headerBytes else { return nil }

        let size = header.enumerated().reduce(0) { $0 | (Int($1.element) << (8 * $1.offset)) }
        guard (1...maxMessageSize).contains(size) else { return nil }

        return size
    }

    static func frame(_ payload: Data) -> Data {
        var length = UInt32(payload.count).littleEndian
        var result = withUnsafeBytes(of: &length) { Data($0) }
        result.append(payload)
        return result
    }
}
