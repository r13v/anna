import Foundation
import Network

enum SafariExchange {
    static let extensionID = "com.r13v.anna.Safari"
    private static let maxReplyBytes = BrowserCapture.maxImageBytes + 1024 * 1024

    struct Reply: Codable {
        let id: UUID
        let capture: Capture?
        let error: String?
        var ready = false
        var anchor: CGPoint?
    }

    static func listener() throws -> NWListener {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        return try NWListener(using: parameters)
    }

    static func send(_ reply: Reply, port: NWEndpoint.Port, completion: @escaping (Error?) -> Void) throws {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let payload = try encoder.encode(reply)
        guard payload.count <= maxReplyBytes else { throw AnnaError.message("Safari capture is too large.") }
        var count = UInt32(payload.count).bigEndian
        var message = withUnsafeBytes(of: &count) { Data($0) }
        message.append(payload)

        let queue = DispatchQueue(label: "Anna.Safari.send")
        let connection = NWConnection(host: "127.0.0.1", port: port, using: .tcp)
        var finished = false
        func finish(_ error: Error?) {
            guard !finished else { return }
            finished = true
            connection.stateUpdateHandler = nil
            connection.cancel()
            completion(error)
        }
        connection.stateUpdateHandler = { state in
            switch state {
            case .ready:
                connection.send(content: message, completion: .contentProcessed { error in
                    if let error { finish(error); return }
                    connection.receive(minimumIncompleteLength: 1, maximumLength: 1) { data, _, _, error in
                        let rejection = data == Data([1]) ? nil : AnnaError.message("Anna rejected the Safari capture.")
                        finish(error ?? rejection)
                    }
                })
            case .failed(let error):
                finish(error)
            default:
                break
            }
        }
        connection.start(queue: queue)
        queue.asyncAfter(deadline: .now() + 5) {
            finish(AnnaError.message("Anna did not accept the Safari capture."))
        }
    }

    static func receive(_ connection: NWConnection, expected: UUID, accepted: @escaping (Reply) -> Void) {
        connection.receive(minimumIncompleteLength: 4, maximumLength: 4) { data, _, _, _ in
            guard let data, data.count == 4 else { connection.cancel(); return }
            let count = data.reduce(0) { ($0 << 8) | Int($1) }
            guard count > 0, count <= maxReplyBytes else { connection.cancel(); return }
            connection.receive(minimumIncompleteLength: count, maximumLength: count) { data, _, _, _ in
                guard let data, data.count == count,
                      let reply = try? PropertyListDecoder().decode(Reply.self, from: data),
                      reply.id == expected else { connection.cancel(); return }
                connection.send(content: Data([1]), completion: .contentProcessed { _ in
                    connection.cancel()
                    accepted(reply)
                })
            }
        }
    }
}
