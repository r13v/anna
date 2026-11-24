import CoreGraphics
import CoreText
import CryptoKit
import Darwin
import Foundation
import ImageIO
import UniformTypeIdentifiers

struct Frame: Codable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double

    var isNormalized: Bool {
        [x, y, width, height].allSatisfy(\.isFinite)
            && x >= 0 && y >= 0 && width > 0 && height > 0
            && x + width <= 1.001 && y + height <= 1.001
    }
}

struct Capture: Codable {
    let app: String
    let title: String?
    let url: String?
    let role: String?
    let label: String?
    let selector: String?
    var selectedText: String?
    var contextNote: String?
    let frame: Frame
    var click: CGPoint?
    let png: Data
    let capturedAt: Date

    var metadata: [(name: String, value: String)] {
        let entries = [("Title", title), ("URL", url), ("Role", role), ("Element", label),
                       ("Selector", selector), ("Selected text", selectedText), ("Context", contextNote)]
        let fields = entries.compactMap { name, value -> (String, String)? in
            guard let value, !value.isEmpty else { return nil }

            return (name, value)
        }

        return fields
    }

    var exportedContext: [(name: String, value: String)] {
        [("Application", app), ("Captured", capturedAt.ISO8601Format())] + metadata
            + [("Target", "\(targetPercentages) (x / y / width / height, %)")]
    }

    fileprivate var targetPercentages: String {
        [frame.x, frame.y, frame.width, frame.height]
            .map { String(format: "%.2f", locale: Locale(identifier: "en_US_POSIX"), $0 * 100) }
            .joined(separator: " / ")
    }
}

private extension Capture {
    func annotatedPNG(number: Int) throws -> Data {
        guard let source = CGImageSourceCreateWithData(png as CFData, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
              let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
              let canvas = CGContext(data: nil, width: image.width, height: image.height,
                                     bitsPerComponent: 8, bytesPerRow: 0, space: colorSpace,
                                     bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw AnnaError.message("Could not open the screenshot for note \(number).") }

        let bounds = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        canvas.draw(image, in: bounds)
        let scale = min(2.5, max(0.5, min(bounds.width, bounds.height) / 600))
        let target = CGRect(x: frame.x * bounds.width, y: (1 - frame.y - frame.height) * bounds.height,
                            width: frame.width * bounds.width, height: frame.height * bounds.height)
            .intersection(bounds)
        let point = click.map { CGPoint(x: $0.x * bounds.width, y: (1 - $0.y) * bounds.height) }
        CaptureAnnotation.draw(in: canvas, bounds: bounds, target: target, point: point, number: number, scale: scale)

        let annotatedPNG = NSMutableData()
        guard let rendered = canvas.makeImage(),
              let destination = CGImageDestinationCreateWithData(
                annotatedPNG, UTType.png.identifier as CFString, 1, nil
              )
        else { throw AnnaError.message("Could not render the screenshot for note \(number).") }
        CGImageDestinationAddImage(destination, rendered, nil)
        guard CGImageDestinationFinalize(destination) else {
            throw AnnaError.message("Could not encode the screenshot for note \(number).")
        }

        return annotatedPNG as Data
    }
}

enum CaptureAnnotation {
    static func draw(
        in canvas: CGContext, bounds: CGRect, target: CGRect, point: CGPoint?, number: Int, scale: CGFloat
    ) {
        let blue = CGColor(red: 0.12, green: 0.48, blue: 0.92, alpha: 1)
        let white = CGColor(gray: 1, alpha: 1)
        canvas.setStrokeColor(blue)
        canvas.setLineWidth(3 * scale)
        canvas.stroke(target.insetBy(dx: min(1.5 * scale, target.width / 4),
                                     dy: min(1.5 * scale, target.height / 4)))

        let line = CTLineCreateWithAttributedString(NSAttributedString(string: String(number), attributes: [
            NSAttributedString.Key(kCTFontAttributeName as String):
                CTFontCreateWithName("Helvetica-Bold" as CFString, 15 * scale, nil),
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): white
        ]))
        var ascent: CGFloat = 0
        var descent: CGFloat = 0
        let textWidth = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, nil))
        let height = min(24 * scale, bounds.height)
        let width = min(max(textWidth + 12 * scale, height), bounds.width)
        let gap = 3 * scale
        let x = min(max((point?.x ?? target.midX) - width / 2, 0), bounds.width - width)
        let above = target.maxY + gap
        let below = target.minY - height - gap
        let y: CGFloat
        if above + height <= bounds.height {
            y = above
        } else if below >= 0 {
            y = below
        } else {
            y = min(max(target.maxY - height - gap, 0), bounds.height - height)
        }
        let badge = CGRect(x: x, y: y, width: width, height: height)
        let shape = CGPath(roundedRect: badge, cornerWidth: height / 2, cornerHeight: height / 2, transform: nil)
        canvas.setFillColor(blue)
        canvas.addPath(shape)
        canvas.fillPath()
        canvas.textPosition = CGPoint(x: badge.midX - textWidth / 2, y: badge.midY - (ascent - descent) / 2)
        CTLineDraw(line, canvas)

        if let point {
            let radius = 4 * scale
            let dot = CGRect(x: point.x - radius, y: point.y - radius, width: radius * 2, height: radius * 2)
            canvas.setFillColor(blue)
            canvas.setStrokeColor(white)
            canvas.setLineWidth(1.5 * scale)
            canvas.addEllipse(in: dot)
            canvas.drawPath(using: .fillStroke)
        }

    }
}

struct Note: Codable, Identifiable {
    let id: UUID
    var text: String
    let capture: Capture

    init(text: String = "", capture: Capture) {
        id = UUID()
        self.text = text
        self.capture = capture
    }
}

enum AnnaError: LocalizedError {
    case message(String)
    var errorDescription: String? {
        switch self {
        case .message(let text): text
        }
    }
}

struct ExportID {
    let value: String

    init?(argument: String) {
        if let number = UInt64(argument), number > 0, String(number) == argument {
            value = argument
        } else if let uuid = UUID(uuidString: argument) {
            value = uuid.uuidString.lowercased()
        } else {
            return nil
        }
    }
}

struct ReviewStore {
    private struct ExportEntry: Encodable {
        let id: UUID
        let text: String
    }

    let root: URL
    private var exports: URL { root.appending(path: "Exports", directoryHint: .isDirectory) }
    private var sequence: URL { root.appending(path: "ExportSequence") }
    private static let retention: TimeInterval = 7 * 24 * 60 * 60
    private var draft: URL { root.appending(path: "Draft.plist") }

    static let standard = ReviewStore(root: URL.applicationSupportDirectory.appending(path: "Anna"))

    func readDraft() throws -> [Note] {
        do {
            return try PropertyListDecoder().decode([Note].self, from: Data(contentsOf: draft))
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return []
        }
    }

    func saveDraft(_ notes: [Note]) throws {
        try makePrivateDirectory(root)
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        try encoder.encode(notes).write(to: draft, options: .atomic)
    }

    func export(_ notes: [Note]) throws -> String {
        guard !notes.isEmpty,
              notes.allSatisfy({ !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) else {
            throw AnnaError.message("Write a comment for each capture before exporting.")
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let entries = notes.map { ExportEntry(id: $0.id, text: $0.text) }
        var digest = SHA256()
        digest.update(data: Data("annotated-png-v1".utf8))
        digest.update(data: try encoder.encode(entries))
        let fingerprint = Data(digest.finalize())
        let exportID = try withExportLock {
            let active = try removeExports(olderThan: Date().addingTimeInterval(-Self.retention))
            for folder in active where try matchesExport(folder, fingerprint: fingerprint) {
                return folder.lastPathComponent
            }
            let id = try nextExportNumber()
            let staging = exports.appending(path: ".\(id)")
            let destination = exports.appending(path: id)
            try makePrivateDirectory(staging)
            defer { try? FileManager.default.removeItem(at: staging) }

            var markdown = "# Anna review \(id)\n"
            for (index, note) in notes.enumerated() {
                let number = index + 1
                let filename = "\(number).png"
                try note.capture.annotatedPNG(number: number).write(to: staging.appending(path: filename))
                markdown += entry(note, number: number, image: destination.appending(path: filename))
            }
            try markdown.write(to: staging.appending(path: "Review.md"), atomically: true, encoding: .utf8)
            try fingerprint.write(to: staging.appending(path: "Fingerprint"))
            try FileManager.default.moveItem(at: staging, to: destination)

            return id
        }

        return exportID
    }

    func get(_ id: ExportID) throws -> String {
        let cutoff = Date().addingTimeInterval(-Self.retention)
        let folder = exports.appending(path: id.value)
        do {
            if try exportDate(folder) <= cutoff {
                throw AnnaError.message("Export expired: \(id.value)")
            }
            return try String(contentsOf: folder.appending(path: "Review.md"), encoding: .utf8)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            throw AnnaError.message("Export not found: \(id.value)")
        }
    }

    func pruneExports() throws {
        let cutoff = Date().addingTimeInterval(-Self.retention)
        _ = try withExportLock { try removeExports(olderThan: cutoff) }
    }

    private func matchesExport(_ folder: URL, fingerprint: Data) throws -> Bool {
        guard UInt64(folder.lastPathComponent) != nil else { return false }

        do {
            return try Data(contentsOf: folder.appending(path: "Fingerprint")) == fingerprint
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return false
        }
    }

    private func removeExports(olderThan cutoff: Date) throws -> [URL] {
        let keys: Set<URLResourceKey> = [.isDirectoryKey, .isSymbolicLinkKey]
        let folders = try FileManager.default.contentsOfDirectory(at: exports, includingPropertiesForKeys: Array(keys))
        var active: [URL] = []
        for folder in folders {
            let name = folder.lastPathComponent
            let staging = name.first == "." && UInt64(name.dropFirst()).map { ".\($0)" == name } == true
            guard staging || ExportID(argument: name)?.value == name else { continue }
            let values = try folder.resourceValues(forKeys: keys)
            guard values.isDirectory == true, values.isSymbolicLink != true else { continue }
            if !staging, try exportDate(folder) > cutoff {
                active.append(folder)
            } else {
                try FileManager.default.removeItem(at: folder)
            }
        }

        return active
    }

    private func exportDate(_ folder: URL) throws -> Date {
        guard let date = try folder.resourceValues(forKeys: [.creationDateKey]).creationDate else {
            throw AnnaError.message("Could not read the export date.")
        }

        return date
    }

    private func nextExportNumber() throws -> String {
        let previous: UInt64
        do {
            let raw = try String(contentsOf: sequence, encoding: .utf8)
            guard let number = UInt64(raw), String(number) == raw else {
                throw AnnaError.message("The export sequence is invalid.")
            }
            previous = number
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            previous = 0
        }
        guard previous < UInt64.max else { throw AnnaError.message("The export sequence is exhausted.") }
        let next = String(previous + 1)
        try next.write(to: sequence, atomically: true, encoding: .utf8)

        return next
    }

    private func withExportLock<T>(_ body: () throws -> T) throws -> T {
        try makePrivateDirectory(exports)
        let path = root.appending(path: "ExportLock").path(percentEncoded: false)
        let lockDescriptor = open(path, O_CREAT | O_RDWR | O_CLOEXEC, 0o600)
        guard lockDescriptor >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        defer { close(lockDescriptor) }
        guard flock(lockDescriptor, LOCK_EX) == 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
        return try body()
    }

    private func makePrivateDirectory(_ url: URL) throws {
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
    }

    private func entry(_ note: Note, number: Int, image: URL) -> String {
        let capture = note.capture
        var lines = ["", "## Note \(number)", "", note.text, "", "- PNG: \(image.path(percentEncoded: false))",
                     "- Application: \(capture.app)", "- Captured: \(capture.capturedAt.ISO8601Format())"]
        for (name, value) in capture.metadata {
            lines.append("- \(name): \(value.split(whereSeparator: \.isNewline).joined(separator: " "))")
        }
        lines.append("- Target (percent of image from top left, x/y/width/height): " + capture.targetPercentages)
        let markdown = lines.joined(separator: "\n") + "\n"

        return markdown
    }
}
