import CoreGraphics
import CryptoKit
import Darwin
import Foundation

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
    let capturedAt: Date

    /// Fields read from the target page or application. Anna writes the context note itself.
    var targetMetadata: [(name: String, value: String)] {
        Self.present([("Title", title), ("URL", url), ("Role", role), ("Element", label),
                      ("Selector", selector), ("Selected text", selectedText)])
    }

    private static func present(_ entries: [(String, String?)]) -> [(name: String, value: String)] {
        entries.compactMap { name, value -> (String, String)? in
            guard let value, !value.isEmpty else { return nil }

            return (name, value)
        }
    }

    var displayedContext: [(name: String, value: String)] {
        [("Application", app), ("Captured", capturedAt.ISO8601Format())] + targetMetadata
            + Self.present([("Context", contextNote)])
            + [("Target", "\(targetPercentages) (x / y / width / height, %)")]
    }

    var targetPercentages: String {
        [frame.x, frame.y, frame.width, frame.height]
            .map { String(format: "%.2f", locale: Locale(identifier: "en_US_POSIX"), $0 * 100) }
            .joined(separator: " / ")
    }
}

/// A capture together with its screenshot, before the draft stores the screenshot as a file.
struct Snapshot: Codable {
    let capture: Capture
    let png: Data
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
    private var draft: URL { root.appending(path: "Draft", directoryHint: .isDirectory) }
    private var draftNotes: URL { draft.appending(path: "Notes.plist") }

    static let standard = ReviewStore(root: URL.applicationSupportDirectory.appending(path: "Anna"))

    struct DraftContents {
        let notes: [Note]
        /// Where an unreadable draft was moved, so the user can recover it by hand.
        let setAside: URL?
    }

    typealias ExportItem = (note: Note, png: Data)

    func readDraft() throws -> DraftContents {
        // An existing store directory can have a wider mode than new ones get.
        try makePrivateDirectory(root)
        try FileManager.default.setAttributes(Self.privateAccess, ofItemAtPath: root.path(percentEncoded: false))
        guard FileManager.default.fileExists(atPath: draftNotes.path(percentEncoded: false)) else {
            return DraftContents(notes: [], setAside: nil)
        }

        let data = try? Data(contentsOf: draftNotes)
        let notes = data.flatMap { try? PropertyListDecoder().decode([Note].self, from: $0) }
        if let notes, notes.allSatisfy(hasImage) {
            return DraftContents(notes: notes, setAside: nil)
        }

        // A unique name keeps every earlier unreadable draft available for recovery.
        let setAside = root.appending(path: "Draft-unreadable-\(UUID().uuidString)")
        try FileManager.default.moveItem(at: draft, to: setAside)

        return DraftContents(notes: [], setAside: setAside)
    }

    private func hasImage(_ note: Note) -> Bool {
        FileManager.default.fileExists(atPath: imageURL(for: note.id).path(percentEncoded: false))
    }

    func imageURL(for id: UUID) -> URL {
        draft.appending(path: "\(id.uuidString).png")
    }

    /// Writes the screenshot before the note list refers to it, so every listed note has its image.
    func add(_ note: Note, png: Data, to notes: [Note]) throws -> [Note] {
        try makePrivateDirectory(draft)
        try png.write(to: imageURL(for: note.id), options: .atomic)
        let updated = notes + [note]
        try saveDraft(updated)

        return updated
    }

    /// Removes the note from the list before its screenshot, so every listed note keeps its image.
    func remove(_ id: UUID, from notes: [Note]) throws -> [Note] {
        let updated = notes.filter { $0.id != id }
        try saveDraft(updated)
        // A leftover screenshot is harmless: no note refers to it, and New Session removes it.
        try? FileManager.default.removeItem(at: imageURL(for: id))

        return updated
    }

    func saveDraft(_ notes: [Note]) throws {
        try makePrivateDirectory(draft)
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        try encoder.encode(notes).write(to: draftNotes, options: .atomic)
    }

    func clearDraft() throws {
        do {
            try FileManager.default.removeItem(at: draft)
        } catch let error as CocoaError where error.code == .fileNoSuchFile {
            return
        }
    }

    func export(_ items: [ExportItem]) throws -> String {
        let notes = items.map(\.note)
        guard !notes.isEmpty,
              notes.allSatisfy({ !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) else {
            throw AnnaError.message("Write a comment for each capture before exporting.")
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let entries = notes.map { ExportEntry(id: $0.id, text: $0.text) }
        var digest = SHA256()
        digest.update(data: Data("annotated-png-v2".utf8))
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

            var markdown = ExportMarkdown.header(id: id)
            for (index, (note, png)) in items.enumerated() {
                let number = index + 1
                let filename = "\(number).png"
                try note.capture.annotatedPNG(png, number: number).write(to: staging.appending(path: filename))
                markdown += ExportMarkdown.entry(note, number: number, image: destination.appending(path: filename))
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

    private static let privateAccess: [FileAttributeKey: Any] = [.posixPermissions: 0o700]

    private func makePrivateDirectory(_ url: URL) throws {
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true,
                                                attributes: Self.privateAccess)
    }
}
