import Foundation
import ImageIO
import UniformTypeIdentifiers

enum BrowserCapture {
    static let maxImageBytes = 32 * 1024 * 1024
    private static let metadataLimit = 500

    static func decode(_ payload: [String: Any], app: String) throws -> (Snapshot, CGPoint) {
        guard let anchor = payload["anchor"] as? [String: NSNumber],
              let x = anchor["x"]?.doubleValue, let y = anchor["y"]?.doubleValue,
              x.isFinite, y.isFinite else {
            throw AnnaError.message("\(app) returned no selection position.")
        }
        let position = CGPoint(x: x, y: y)
        let prefix = "data:image/png;base64,"
        let maxEncodedLength = (maxImageBytes / 3 + 1) * 4 + prefix.count
        guard let raw = payload["image"] as? String, raw.hasPrefix(prefix),
              raw.utf8.count <= maxEncodedLength,
              let png = Data(base64Encoded: String(raw.dropFirst(prefix.count))),
              png.count <= maxImageBytes,
              let source = CGImageSourceCreateWithData(png as CFData, nil),
              CGImageSourceGetType(source) == UTType.png.identifier as CFString,
              let rawURL = payload["url"] as? String, let url = URL(string: rawURL),
              ["https", "http"].contains(url.scheme),
              let values = payload["frame"] as? [String: Double],
              let x = values["x"], let y = values["y"], let width = values["width"], let height = values["height"]
        else { throw AnnaError.message("\(app) returned an invalid capture.") }

        let frame = Frame(x: x, y: y, width: width, height: height)
        guard frame.isNormalized else { throw AnnaError.message("\(app) returned invalid element bounds.") }
        let click: CGPoint?
        if let rawClick = payload["click"] {
            guard let values = rawClick as? [String: Double],
                  let x = values["x"], let y = values["y"],
                  (0...1).contains(x), (0...1).contains(y)
            else { throw AnnaError.message("\(app) returned an invalid click position.") }
            click = CGPoint(x: x, y: y)
        } else {
            click = nil
        }
        func field(_ name: String) -> String? {
            (payload[name] as? String).map { String($0.prefix(metadataLimit)) }
        }
        let capture = Capture(app: app, title: field("title"), url: url.absoluteString,
                       role: field("role"), label: field("label"), selector: field("selector"),
                       selectedText: field("selectedText"),
                       contextNote: field("contextNote"),
                       frame: frame, click: click, capturedAt: Date())

        return (Snapshot(capture: capture, png: png), position)
    }
}
