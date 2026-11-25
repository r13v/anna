import Foundation
import Network
import SafariServices

@main
struct SafariExchangeChecks {
    static func main() throws {
        let queue = DispatchQueue(label: "Anna.Safari.check")
        let listener = try SafariExchange.listener()
        let id = UUID()
        let answer = DispatchSemaphore(value: 0)
        let rejected = DispatchSemaphore(value: 0)
        let sent = DispatchSemaphore(value: 0)
        var replies: [SafariExchange.Reply] = []
        listener.newConnectionHandler = { connection in
            connection.start(queue: queue)
            SafariExchange.receive(connection, expected: id) { reply in
                guard let reply else {
                    rejected.signal()
                    return
                }

                replies.append(reply)
                answer.signal()
            }
        }
        listener.stateUpdateHandler = { state in
            switch state {
            case .ready:
                guard let port = listener.port else { fatalError("No local port") }
                do {
                    try SafariExchange.send(.init(id: UUID(), snapshot: nil, error: "wrong ID"), port: port) { error in
                        precondition(error != nil)
                        for image in ["invalid", validImage] {
                            let context = RequestContext(id: id, port: port, image: image) { sent.signal() }
                            SafariWebExtensionHandler().beginRequest(with: context)
                        }
                    }
                } catch { fatalError(error.localizedDescription) }
            case .failed(let error): fatalError(error.localizedDescription)
            default: break
            }
        }
        listener.start(queue: queue)
        defer { listener.cancel() }
        // The receiver must report the rejected peer at once, so the app frees its slot before the peer timeout.
        precondition(rejected.wait(timeout: .now() + 1) == .success)
        for _ in 0..<2 {
            precondition(answer.wait(timeout: .now() + 8) == .success)
            precondition(sent.wait(timeout: .now() + 8) == .success)
        }
        let failure = replies.first { $0.snapshot == nil }
        let success = replies.first { $0.snapshot != nil }
        precondition(failure?.error == "Safari returned an invalid capture.")
        precondition(success?.snapshot?.png == Data(base64Encoded: validPNG))
        precondition(success?.snapshot?.capture.url == "https://example.com/")
        precondition(success?.anchor == CGPoint(x: 100, y: 200))
        print("Loopback rejected the wrong ID at once and delivered the handler’s validation error and capture.")
    }
}

private let validPNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jR1sAAAAASUVORK5CYII="
private let validImage = "data:image/png;base64," + validPNG

private final class RequestContext: NSExtensionContext, @unchecked Sendable {
    private let request = NSExtensionItem()
    private let completed: () -> Void

    init(id: UUID, port: NWEndpoint.Port, image: String, completed: @escaping () -> Void) {
        self.completed = completed
        request.userInfo = [SFExtensionMessageKey: [
            "id": id.uuidString, "port": Int(port.rawValue), "image": image, "anchor": ["x": 100, "y": 200],
            "url": "https://example.com/", "frame": ["x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4]
        ]]
        super.init()
    }

    override var inputItems: [Any] { [request] }

    override func completeRequest(returningItems items: [Any]?, completionHandler: ((Bool) -> Void)? = nil) {
        let item = items?.first as? NSExtensionItem
        let response = item?.userInfo?[SFExtensionMessageKey] as? [String: Bool]
        precondition(response?["ok"] == true)
        completed()
    }
}
