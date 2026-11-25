import Foundation
import Network
import SafariServices

final class SafariWebExtensionHandler: NSObject, NSExtensionRequestHandling {
    func beginRequest(with context: NSExtensionContext) {
        let message = (context.inputItems.first as? NSExtensionItem)?.userInfo?[SFExtensionMessageKey]
            as? [String: Any]
        do {
            guard let message, let rawID = message["id"] as? String, let id = UUID(uuidString: rawID),
                  let number = message["port"] as? Int, let rawPort = UInt16(exactly: number), rawPort > 0,
                  let port = NWEndpoint.Port(rawValue: rawPort) else {
                throw AnnaError.message("Invalid selection request.")
            }
            let reply: SafariExchange.Reply
            if message["ready"] as? Bool == true {
                reply = SafariExchange.Reply(id: id, snapshot: nil, error: nil, ready: true)
            } else if let error = message["error"] as? String {
                reply = SafariExchange.Reply(id: id, snapshot: nil, error: String(error.prefix(350)))
            } else {
                do {
                    let (snapshot, anchor) = try BrowserCapture.decode(message, app: "Safari")
                    reply = SafariExchange.Reply(id: id, snapshot: snapshot, error: nil, anchor: anchor)
                } catch {
                    reply = SafariExchange.Reply(id: id, snapshot: nil, error: error.localizedDescription)
                }
            }
            try SafariExchange.send(reply, port: port) { error in
                self.complete(context, error: error)
            }
        } catch {
            complete(context, error: error)
        }
    }

    private func complete(_ context: NSExtensionContext, error: Error?) {
        let item = NSExtensionItem()
        let response: [String: Any] = error.map { ["error": $0.localizedDescription] } ?? ["ok": true]
        item.userInfo = [SFExtensionMessageKey: response]
        context.completeRequest(returningItems: [item])
    }
}
