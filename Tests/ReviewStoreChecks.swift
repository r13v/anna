import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

@main
struct ReviewStoreChecks {
    static func main() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let store = ReviewStore(root: root)
        let capture = Capture(app: "Safari", title: "Test page", url: "https://example.com/",
                              role: "button", label: "Submit", selector: "#submit",
                              contextNote: "Limited context",
                              frame: Frame(x: 0.25, y: 0.5, width: 0.25, height: 0.2),
                              click: CGPoint(x: 0.375, y: 0.58), png: samplePNG(),
                              capturedAt: Date())
        let empty = try store.readDraft()
        precondition(empty.isEmpty)
        var first = Note(text: "First note", capture: capture)
        let chromeCapture = Capture(app: "Google Chrome", title: "Another page", url: "https://example.org/",
                                    role: "button", label: "Save", selector: "#save", frame: capture.frame,
                                    png: capture.png, capturedAt: capture.capturedAt)
        let second = Note(text: "Second note", capture: chromeCapture)
        try store.saveDraft([first, second])
        let draft = try store.readDraft()
        precondition(draft.map(\.id) == [first.id, second.id])
        let original = try store.export(draft)
        precondition(original == "1")
        let before = try store.get(ExportID(argument: original)!)
        precondition(before.contains("## Note 1\n\nFirst note"))
        precondition(before.contains("## Note 2\n\nSecond note"))
        precondition(before.contains("- Application: Safari") && before.contains("- Application: Google Chrome"))
        precondition(before.contains("Selector: #submit"))
        precondition(before.contains("Context: Limited context"))
        precondition(before.contains("25.00 / 50.00 / 25.00 / 20.00"))
        let image = try Data(contentsOf: root.appending(path: "Exports/\(original)/1.png"))
        precondition(draft[0].capture.png == capture.png && draft[0].capture.click == capture.click)
        precondition(draft[1].capture.click == nil)
        let annotated = CGImageSourceCreateImageAtIndex(CGImageSourceCreateWithData(image as CFData, nil)!, 0, nil)!
        precondition(annotated.width == 400 && annotated.height == 300)
        let clickPixel = pixel(annotated, x: 150, y: 174)
        let framePixel = pixel(annotated, x: 100, y: 168)
        precondition(clickPixel[2] > 180 && clickPixel[0] < 80)
        precondition(framePixel[2] > 180 && framePixel[0] < 100)
        precondition(pixel(annotated, x: 150, y: 126)[2] < 20)
        let secondImage = try Data(contentsOf: root.appending(path: "Exports/\(original)/2.png"))
        first.text = "Revised note"
        try store.saveDraft([first])
        let edited = try store.export([first])
        precondition(edited == "2")
        let after = try store.get(ExportID(argument: edited)!)
        let unchanged = try store.get(ExportID(argument: original)!)
        precondition(after.contains("Revised note") && before == unchanged)
        do {
            _ = try store.get(ExportID(argument: "999")!)
            fatalError("Unknown ID was accepted")
        } catch AnnaError.message(let message) {
            precondition(message.hasPrefix("Export not found"))
        }
        do {
            _ = try store.export([Note(capture: capture)])
            fatalError("Empty note was exported")
        } catch AnnaError.message(let message) {
            precondition(message.contains("Write a comment"))
        }
        try store.saveDraft([])
        let reset = try store.readDraft()
        precondition(reset.isEmpty)
        let retained = try store.get(ExportID(argument: edited)!)
        precondition(retained == after)
        let repeatedOriginal = try ReviewStore(root: root).export(draft)
        precondition(repeatedOriginal == original)

        let exports = root.appending(path: "Exports")
        let legacy = UUID()
        let legacyFolder = exports.appending(path: legacy.uuidString.lowercased())
        try FileManager.default.copyItem(at: exports.appending(path: edited), to: legacyFolder)
        let legacyMarkdown = try store.get(ExportID(argument: legacy.uuidString)!)
        precondition(legacyMarkdown == after)
        precondition(ExportID(argument: "../2") == nil && ExportID(argument: "0") == nil)

        let oldFolder = exports.appending(path: original)
        try FileManager.default.setAttributes([.creationDate: Date(timeIntervalSinceNow: -8 * 86_400)],
                                              ofItemAtPath: oldFolder.path)
        do {
            _ = try store.get(ExportID(argument: original)!)
            fatalError("Expired export was returned")
        } catch AnnaError.message(let message) {
            precondition(message.hasPrefix("Export expired"))
        }
        precondition(FileManager.default.fileExists(atPath: oldFolder.path))
        try store.pruneExports()
        precondition(!FileManager.default.fileExists(atPath: oldFolder.path))
        precondition(FileManager.default.fileExists(atPath: legacyFolder.path))
        precondition(FileManager.default.fileExists(atPath: exports.appending(path: edited).path))
        let renewed = try store.export(draft)
        precondition(renewed == "3")

        let subset = try store.export([second])
        let renumbered = try Data(contentsOf: root.appending(path: "Exports/\(subset)/1.png"))
        precondition(renumbered != secondImage)
        print("Draft reset, ordered and repeated exports, PNG markup, numeric IDs, legacy UUIDs and expiry passed.")
    }

    static func samplePNG() -> Data {
        let context = CGContext(data: nil, width: 400, height: 300, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.setFillColor(CGColor(red: 0.1, green: 0.15, blue: 0.03, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 400, height: 300))
        let data = NSMutableData()
        let destination = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(destination, context.makeImage()!, nil)
        precondition(CGImageDestinationFinalize(destination))
        return data as Data
    }

    static func pixel(_ image: CGImage, x: Int, y: Int) -> [UInt8] {
        let sample = image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1))!
        var rgba = [UInt8](repeating: 0, count: 4)
        rgba.withUnsafeMutableBytes { bytes in
            let context = CGContext(data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
                                    bytesPerRow: 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            context.draw(sample, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        return rgba
    }

}
