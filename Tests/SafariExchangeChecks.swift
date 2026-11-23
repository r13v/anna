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
        let sent = DispatchSemaphore(value: 0)
        listener.newConnectionHandler = { connection in
            connection.start(queue: queue)
            SafariExchange.receive(connection, expected: id) { reply in
                precondition(reply.id == id && reply.error == "Safari returned an invalid capture.")
                answer.signal()
            }
        }
        listener.stateUpdateHandler = { state in
            switch state {
            case .ready:
                guard let port = listener.port else { fatalError("No local port") }
                do {
                    try SafariExchange.send(.init(id: UUID(), capture: nil, error: "wrong ID"), port: port) { error in
                        precondition(error != nil)
                        let context = RequestContext(id: id, port: port) { sent.signal() }
                        SafariWebExtensionHandler().beginRequest(with: context)
                    }
                } catch { fatalError(error.localizedDescription) }
            case .failed(let error): fatalError(error.localizedDescription)
            default: break
            }
        }
        listener.start(queue: queue)
        defer { listener.cancel() }
        precondition(answer.wait(timeout: .now() + 8) == .success)
        precondition(sent.wait(timeout: .now() + 8) == .success)
        print("Loopback rejected the wrong ID and delivered the handler’s validation error.")
    }
}

private final class RequestContext: NSExtensionContext, @unchecked Sendable {
    private let request = NSExtensionItem()
    private let completed: () -> Void

    init(id: UUID, port: NWEndpoint.Port, completed: @escaping () -> Void) {
        self.completed = completed
        request.userInfo = [SFExtensionMessageKey: [
            "id": id.uuidString, "port": Int(port.rawValue), "image": "invalid", "anchor": ["x": 100, "y": 200]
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
