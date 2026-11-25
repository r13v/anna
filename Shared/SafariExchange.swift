import Foundation
import Network

enum SafariExchange {
    static let extensionID = "com.r13v.anna.Safari"
    private static let maxReplyBytes = BrowserCapture.maxImageBytes + 1024 * 1024
    private static let headerBytes = MemoryLayout<UInt32>.size
    private static let acceptedReply = Data([1])
    private static let replyTimeout: TimeInterval = 5

    struct Reply: Codable {
        let id: UUID
        let snapshot: Snapshot?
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

        func receiveAcknowledgement(after sendError: NWError?) {
            if let sendError {
                finish(sendError)
                return
            }

            connection.receive(
                minimumIncompleteLength: acceptedReply.count,
                maximumLength: acceptedReply.count
            ) { data, _, _, error in
                let rejection = data == acceptedReply ? nil : AnnaError.message("Anna rejected the Safari capture.")
                finish(error ?? rejection)
            }
        }

        connection.stateUpdateHandler = { state in
            switch state {
            case .ready:
                connection.send(content: message, completion: .contentProcessed { error in
                    receiveAcknowledgement(after: error)
                })
            case .failed(let error):
                finish(error)
            default:
                break
            }
        }
        connection.start(queue: queue)
        queue.asyncAfter(deadline: .now() + replyTimeout) {
            finish(AnnaError.message("Anna did not accept the Safari capture."))
        }
    }

    /// Calls `completion` once: with the reply after the acknowledgement, or with nil after a rejected connection.
    static func receive(_ connection: NWConnection, expected: UUID, completion: @escaping (Reply?) -> Void) {
        func reject() {
            connection.cancel()
            completion(nil)
        }

        func acknowledge(_ reply: Reply) {
            connection.send(content: acceptedReply, completion: .contentProcessed { _ in
                connection.cancel()
                completion(reply)
            })
        }

        func readPayload(count: Int) {
            connection.receive(minimumIncompleteLength: count, maximumLength: count) { data, _, _, _ in
                guard let data, data.count == count,
                      let reply = try? PropertyListDecoder().decode(Reply.self, from: data),
                      reply.id == expected else {
                    reject()
                    return
                }

                acknowledge(reply)
            }
        }

        connection.receive(minimumIncompleteLength: headerBytes, maximumLength: headerBytes) { data, _, _, _ in
            guard let data, data.count == headerBytes else {
                reject()
                return
            }

            let count = data.reduce(0) { ($0 << 8) | Int($1) }
            guard (1...maxReplyBytes).contains(count) else {
                reject()
                return
            }

            readPayload(count: count)
        }
    }
}
