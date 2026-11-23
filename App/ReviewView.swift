import AppKit
import ImageIO
import SwiftUI

struct ReviewView: View {
    @ObservedObject var review: Review
    let newSession: () -> Void
    @State private var excludedFromExport: Set<UUID> = []

    var body: some View {
        let selected = Set(review.notes.map(\.id)).subtracting(excludedFromExport)
        let allSelected = selected.count == review.notes.count
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("Review").font(.title3.weight(.semibold))
                Text(review.notes.count.formatted())
                    .font(.subheadline.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("\(review.notes.count) notes")
                Spacer()
                Button("New Session…", action: newSession)
                    .disabled(review.notes.isEmpty || review.mode != nil || review.isCapturing)
                Button(allSelected ? "Copy for Agent" : "Copy Selected for Agent",
                       systemImage: "document.on.document") {
                    review.copyForAgent(selected: allSelected ? nil : selected)
                }
                .buttonStyle(.borderedProminent)
                .disabled(selected.isEmpty)
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            .background(.bar)

            Divider()
            HStack(spacing: 0) {
                List {
                    ForEach(Array(review.notes.enumerated()), id: \.element.id) { index, note in
                        HStack(spacing: 6) {
                            Toggle("Include note \(index + 1) in export", isOn: Binding(
                                get: { !excludedFromExport.contains(note.id) },
                                set: { included in
                                    if included {
                                        excludedFromExport.remove(note.id)
                                    } else {
                                        excludedFromExport.insert(note.id)
                                    }
                                }
                            ))
                            .toggleStyle(.checkbox)
                            .labelsHidden()
                            .help("Select for export")
                            Button {
                                review.selected = note.id
                            } label: {
                                ReviewRow(note: note, number: index + 1)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(review.selected == note.id ? .isSelected : [])
                        }
                        .listRowBackground(
                            RoundedRectangle(cornerRadius: 8)
                                .fill(review.selected == note.id ? Color.primary.opacity(0.10) : .clear)
                                .padding(.horizontal, 8)
                        )
                    }
                }
                .listStyle(.sidebar)
                .scrollContentBackground(.hidden)
                .background(.bar)
                .frame(width: 216)
                .onMoveCommand(perform: moveSelection)

                Divider()
                if let id = review.selected, let index = review.notes.firstIndex(where: { $0.id == id }) {
                    ReviewDetail(
                        note: review.notes[index],
                        number: index + 1,
                        comment: Binding(
                            get: { review.notes.first(where: { $0.id == id })?.text ?? "" },
                            set: { review.edit(id, text: $0) }
                        ),
                        delete: { review.delete(id) }
                    )
                    .id(id)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ContentUnavailableView(
                        review.notes.isEmpty ? "No notes yet" : "Select a note",
                        systemImage: "scope",
                        description: review.notes.isEmpty
                            ? Text("Use the Anna menu or press ⌃⇧A to capture an element.")
                            : nil
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }

            if !review.status.isEmpty {
                Divider()
                Text(review.status)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 8)
                    .background(.bar)
            }
        }
        .onChange(of: review.notes.map(\.id)) { _, ids in
            excludedFromExport.formIntersection(ids)
        }
    }

    private func moveSelection(_ direction: MoveCommandDirection) {
        guard direction == .up || direction == .down, !review.notes.isEmpty else { return }
        let index = review.notes.firstIndex { $0.id == review.selected } ?? 0
        let next = min(max(index + (direction == .up ? -1 : 1), 0), review.notes.count - 1)
        review.selected = review.notes[next].id
    }
}

@MainActor
final class NoteUndoPanel: NSPanel {
    private let undo: () -> Void

    init(number: Int, undo: @escaping () -> Void) {
        self.undo = undo
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                   backing: .buffered, defer: false)
        isFloatingPanel = true
        hidesOnDeactivate = false
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]

        let background = NSVisualEffectView()
        background.material = .popover
        background.blendingMode = .behindWindow
        background.state = .active
        background.wantsLayer = true
        background.layer?.cornerRadius = 10
        background.layer?.masksToBounds = true
        let text = NSTextField(labelWithString: "Note \(number) added")
        let button = UndoButton(title: "Undo", target: self, action: #selector(undoNote))
        button.bezelStyle = .rounded
        let stack = NSStackView(views: [text, button])
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
        stack.translatesAutoresizingMaskIntoConstraints = false
        background.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: background.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: background.trailingAnchor),
            stack.topAnchor.constraint(equalTo: background.topAnchor),
            stack.bottomAnchor.constraint(equalTo: background.bottomAnchor)
        ])
        contentView = background
        setContentSize(stack.fittingSize)
    }

    func show(near frame: CGRect) {
        setFrameTopLeftPoint(CGPoint(x: frame.minX, y: frame.maxY))
        orderFrontRegardless()
    }

    @objc private func undoNote() { undo() }
}

private final class UndoButton: NSButton {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

private extension Capture {
    var sourceLabel: String {
        let appName = app == "Google Chrome" ? "Chrome" : app
        guard let url, let host = URL(string: url)?.host() else { return appName }
        return "\(host) · \(appName)"
    }
}

private struct ReviewRow: View {
    let note: Note
    let number: Int
    @State private var thumbnail: NSImage?

    var body: some View {
        HStack(spacing: 9) {
            ZStack(alignment: .bottomLeading) {
                RoundedRectangle(cornerRadius: 5).fill(.quaternary)
                if let thumbnail {
                    Image(nsImage: thumbnail)
                        .resizable()
                        .scaledToFill()
                        .frame(width: 42, height: 34)
                        .clipped()
                }
                Text(number.formatted())
                    .font(.caption2.monospacedDigit().weight(.semibold))
                    .padding(.horizontal, 3)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 3))
                    .padding(2)
            }
            .frame(width: 42, height: 34)
            .clipShape(RoundedRectangle(cornerRadius: 5))
            .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 3) {
                Text(note.text.isEmpty ? "Add a comment" : note.text)
                    .font(.callout.weight(.medium))
                    .lineLimit(2)
                Text(note.capture.sourceLabel)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Note \(number), \(note.text.isEmpty ? "Add a comment" : note.text), "
            + note.capture.sourceLabel)
        .task {
            thumbnail = await Task.detached(priority: .utility) {
                ReviewPreview(capture: note.capture, maximumPixels: 480)?.image
            }.value
        }
    }
}

private struct ReviewDetail: View {
    let note: Note
    let number: Int
    @Binding var comment: String
    let delete: () -> Void

    @State private var preview: ReviewPreview?
    @State private var confirmDeletion = false

    var body: some View {
        GeometryReader { geometry in
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    HStack(alignment: .top) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(note.capture.title.flatMap { $0.isEmpty ? nil : $0 } ?? note.capture.sourceLabel)
                                .font(.headline)
                                .lineLimit(2)
                            if let title = note.capture.title, !title.isEmpty {
                                Text(note.capture.sourceLabel)
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                        Button("Delete Note", systemImage: "trash") {
                            confirmDeletion = true
                        }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless)
                        .help("Delete Note")
                    }

                    if let preview {
                        PreviewCanvas(preview: preview, number: number)
                            .frame(height: min(max(215, geometry.size.height * 0.53), 620))
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Text("Comment")
                            .font(.subheadline.weight(.semibold))
                        TextField("Comment", text: $comment, axis: .vertical)
                            .textFieldStyle(.plain)
                            .lineLimit(3...8)
                            .padding(9)
                            .background(.background, in: RoundedRectangle(cornerRadius: 8))
                            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.quaternary))
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        Text("Exported context").font(.subheadline.weight(.semibold))
                        Grid(alignment: .topLeading, horizontalSpacing: 12, verticalSpacing: 6) {
                            ForEach(note.capture.exportedContext, id: \.name) { field in
                                GridRow {
                                    Text(field.name).foregroundStyle(.secondary)
                                    Text(field.value)
                                        .textSelection(.enabled)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                        .font(.callout)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(18)
            }
        }
        .alert("Delete this note?", isPresented: $confirmDeletion) {
            Button("Cancel", role: .cancel) {}
            Button("Delete Note", role: .destructive, action: delete)
        }
        .task {
            preview = await Task.detached(priority: .userInitiated) {
                ReviewPreview(capture: note.capture, maximumPixels: 2800)
            }.value
        }
    }
}

private struct ReviewPreview {
    let image: NSImage
    let target: CGRect
    let click: CGPoint?

    init?(capture: Capture, maximumPixels: Int) {
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: maximumPixels
        ]
        guard let source = CGImageSourceCreateWithData(capture.png as CFData, nil),
              let bitmap = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
        else { return nil }

        let bounds = CGRect(x: 0, y: 0, width: bitmap.width, height: bitmap.height)
        let frame = capture.frame
        let target = CGRect(x: frame.x * bounds.width, y: frame.y * bounds.height,
                            width: frame.width * bounds.width, height: frame.height * bounds.height)
            .intersection(bounds)
        guard !target.isNull, !target.isEmpty else { return nil }
        let padding = min(max(max(target.width, target.height) * 0.13, bounds.width * 0.025), bounds.width * 0.15)
        let crop = target.insetBy(dx: -padding, dy: -padding).integral.intersection(bounds)
        guard let cropped = bitmap.cropping(to: crop) else { return nil }

        image = NSImage(cgImage: cropped, size: crop.size)
        self.target = target.offsetBy(dx: -crop.minX, dy: -crop.minY)
        click = capture.click.map {
            CGPoint(x: $0.x * bounds.width - crop.minX, y: $0.y * bounds.height - crop.minY)
        }
    }
}

private struct PreviewCanvas: View {
    let preview: ReviewPreview
    let number: Int

    var body: some View {
        GeometryReader { geometry in
            let image = preview.image
            let target = preview.target
            let scale = min(geometry.size.width / image.size.width, geometry.size.height / image.size.height)
            let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
            ZStack {
                Image(nsImage: image)
                    .resizable()
                Canvas { context, size in
                    let bounds = CGRect(origin: .zero, size: size)
                    let rect = CGRect(x: target.minX * scale, y: size.height - target.maxY * scale,
                                      width: target.width * scale, height: target.height * scale)
                    let point = preview.click.map { CGPoint(x: $0.x * scale, y: size.height - $0.y * scale) }
                    context.withCGContext { canvas in
                        canvas.translateBy(x: 0, y: size.height)
                        canvas.scaleBy(x: 1, y: -1)
                        CaptureAnnotation.draw(
                            in: canvas, bounds: bounds, target: rect, point: point, number: number, scale: 1
                        )
                    }
                }
            }
            .frame(width: size.width, height: size.height)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .padding(8)
        .background(.quaternary.opacity(0.28), in: RoundedRectangle(cornerRadius: 9))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(.quaternary))
        .accessibilityLabel("Close-up for note \(number)")
    }
}

@MainActor
final class CommentPanel: NSPanel, NSTextViewDelegate {
    private let editor: NSTextView
    private let finish: (String?) -> Bool
    private let saveButton = NSButton(title: "Add", target: nil, action: nil)
    private let feedback = NSTextField(labelWithString: "")

    override var canBecomeKey: Bool { true }

    init(finish: @escaping (String?) -> Bool) {
        self.finish = finish
        let scroll = NSTextView.scrollableTextView()
        // AppKit's text-view factory supplies the document view.
        // swiftlint:disable:next force_cast
        editor = scroll.documentView as! NSTextView
        super.init(contentRect: CGRect(x: 0, y: 0, width: 360, height: 152),
                   styleMask: [.titled, .fullSizeContentView, .nonactivatingPanel],
                   backing: .buffered, defer: false)
        titleVisibility = .hidden
        titlebarAppearsTransparent = true
        isReleasedWhenClosed = false
        level = .floating
        hidesOnDeactivate = false
        collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        scroll.borderType = .bezelBorder
        scroll.autohidesScrollers = true
        scroll.heightAnchor.constraint(equalToConstant: 84).isActive = true
        editor.isRichText = false
        editor.font = .systemFont(ofSize: NSFont.systemFontSize)
        editor.textContainerInset = NSSize(width: 5, height: 7)
        editor.setAccessibilityLabel("Comment")
        editor.delegate = self
        saveButton.target = self
        saveButton.action = #selector(save)
        saveButton.bezelStyle = .rounded
        saveButton.isEnabled = false
        let cancelButton = NSButton(title: "Cancel", target: self, action: #selector(cancel))
        cancelButton.keyEquivalent = "\u{1b}"
        cancelButton.keyEquivalentModifierMask = []
        let hint = NSTextField(labelWithString: "⇧↩ New line")
        hint.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        hint.textColor = .secondaryLabelColor
        feedback.font = hint.font
        feedback.textColor = .systemRed
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let buttons = NSStackView(views: [feedback, hint, spacer, cancelButton, saveButton])
        let stack = NSStackView(views: [scroll, buttons])
        stack.orientation = .vertical
        stack.alignment = .trailing
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        guard let view = contentView else { return }
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 14),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -14),
            stack.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            scroll.widthAnchor.constraint(equalTo: stack.widthAnchor),
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor)
        ])
    }

    func show(near point: CGPoint) {
        let screen = NSScreen.screens.first { $0.frame.contains(point) } ?? NSScreen.main
        if let usable = screen?.visibleFrame {
            let right = point.x + 12
            let x = right + frame.width <= usable.maxX ? right : point.x - 12 - frame.width
            let y = point.y - 12 - frame.height
            setFrameOrigin(CGPoint(x: min(max(x, usable.minX), usable.maxX - frame.width),
                                  y: min(max(y, usable.minY), usable.maxY - frame.height)))
        }
        focus()
    }

    func focus() {
        makeFirstResponder(editor)
        makeKeyAndOrderFront(nil)
    }

    func textDidChange(_ notification: Notification) {
        saveButton.isEnabled = !comment.isEmpty
        feedback.stringValue = ""
    }

    func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(insertNewline(_:)) {
            if NSApp.currentEvent?.modifierFlags.contains(.shift) == true { return false }
            save()
            return true
        }
        if commandSelector == #selector(cancelOperation(_:)) {
            cancel()
            return true
        }
        return false
    }

    private var comment: String { editor.string.trimmingCharacters(in: .whitespacesAndNewlines) }

    @objc private func save() {
        guard !comment.isEmpty else { return }
        if !finish(comment) { feedback.stringValue = "Could not save" }
    }

    @objc private func cancel() { _ = finish(nil) }
}
