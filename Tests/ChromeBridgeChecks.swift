import Foundation

@main
struct ChromeBridgeChecks {
    @MainActor
    static func main() async throws {
        let bridge = ChromeBridge()
        try bridge.start()
        defer { bridge.stop() }
        for _ in 0..<100 {
            if FileManager.default.fileExists(atPath: ChromeWire.socket) { break }
            try await Task.sleep(for: .milliseconds(15))
        }
        precondition(FileManager.default.fileExists(atPath: ChromeWire.socket))

        let helper = Process()
        let input = Pipe()
        let output = Pipe()
        helper.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
        helper.standardInput = input
        helper.standardOutput = output
        try helper.run()
        defer {
            try? input.fileHandleForWriting.close()
            if helper.isRunning { helper.terminate() }
        }

        let id = UUID()
        for attempt in 0..<100 {
            do {
                try bridge.send("start", id: id)
                break
            } catch {
                if attempt == 99 { throw error }
                try await Task.sleep(for: .milliseconds(15))
            }
        }

        let capturePNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jR1sAAAAASUVORK5CYII="
        var received: [String: Any]?
        bridge.receive = { _, payload in received = payload }
        let request = try await Task.detached {
            let reader = output.fileHandleForReading
            guard let header = try reader.read(upToCount: 4), let length = ChromeWire.length(of: header),
                  let data = try reader.read(upToCount: length) else {
                throw AnnaError.message("Missing framed command")
            }
            return try JSONDecoder().decode(ChromeWire.Command.self, from: data)
        }.value
        precondition(request.type == "start" && request.id == id)

        let reply: [String: Any] = [
            "id": id.uuidString, "url": "https://example.com/", "selector": "#target",
            "frame": ["x": 0.1, "y": 0.2, "width": 0.3, "height": 0.4],
            "click": ["x": 0.3, "y": 0.35],
            "anchor": ["x": 70, "y": 90], "image": "data:image/png;base64," + capturePNG
        ]
        let replyData = try JSONSerialization.data(withJSONObject: reply)
        try input.fileHandleForWriting.write(contentsOf: ChromeWire.frame(replyData))
        for _ in 0..<100 {
            if received != nil { break }
            try await Task.sleep(for: .milliseconds(15))
        }
        guard let received else { throw AnnaError.message("No reply from Chrome host") }
        let (snapshot, anchor) = try BrowserCapture.decode(received, app: "Google Chrome")
        let capture = snapshot.capture
        precondition(received["id"] as? String == id.uuidString && capture.selector == "#target"
                     && anchor == CGPoint(x: 70, y: 90) && capture.click == CGPoint(x: 0.3, y: 0.35))
        print("Chrome host relayed the selection command and capture through the Unix socket.")
    }
}
