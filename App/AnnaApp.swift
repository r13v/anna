import AppKit
import ApplicationServices
import Carbon.HIToolbox
import Network
import SafariServices
import SwiftUI

private extension Review.SelectionPhase {
    var label: String {
        switch self {
        case .idle: "Anna — select element (⌃⇧A)"
        case .starting: "Anna — starting element selection"
        case .selecting: "Anna — ready to annotate"
        }
    }

    @MainActor
    func icon() -> NSImage {
        let image = NSImage(size: NSSize(width: 20, height: 18), flipped: false) { _ in
            NSColor.black.setFill()
            NSColor.black.setStroke()
            let hair = NSBezierPath()
            hair.move(to: CGPoint(x: 2, y: 4))
            hair.curve(to: CGPoint(x: 2, y: 10), controlPoint1: CGPoint(x: 2.8, y: 6),
                       controlPoint2: CGPoint(x: 2, y: 8))
            hair.curve(to: CGPoint(x: 7.7, y: 16.5), controlPoint1: CGPoint(x: 2, y: 14.3),
                       controlPoint2: CGPoint(x: 4.3, y: 16.5))
            hair.curve(to: CGPoint(x: 13.4, y: 10), controlPoint1: CGPoint(x: 11.5, y: 16.5),
                       controlPoint2: CGPoint(x: 13.4, y: 13.5))
            hair.curve(to: CGPoint(x: 13.4, y: 4), controlPoint1: CGPoint(x: 13.4, y: 8),
                       controlPoint2: CGPoint(x: 12.6, y: 6))
            hair.line(to: CGPoint(x: 10.9, y: 5))
            hair.curve(to: CGPoint(x: 10.9, y: 11), controlPoint1: CGPoint(x: 11.8, y: 7.5),
                       controlPoint2: CGPoint(x: 11.8, y: 9.4))
            hair.curve(to: CGPoint(x: 7.4, y: 13.4), controlPoint1: CGPoint(x: 9.5, y: 11.3),
                       controlPoint2: CGPoint(x: 8.3, y: 12.1))
            hair.curve(to: CGPoint(x: 4.5, y: 11), controlPoint1: CGPoint(x: 6.6, y: 12.4),
                       controlPoint2: CGPoint(x: 5.6, y: 11.6))
            hair.curve(to: CGPoint(x: 4.5, y: 5), controlPoint1: CGPoint(x: 3.8, y: 9),
                       controlPoint2: CGPoint(x: 3.6, y: 7.2))
            hair.close()
            hair.fill()

            let face = NSBezierPath()
            face.move(to: CGPoint(x: 4.3, y: 9))
            face.curve(to: CGPoint(x: 7.7, y: 4.1), controlPoint1: CGPoint(x: 4.4, y: 6.4),
                       controlPoint2: CGPoint(x: 5.8, y: 4.1))
            face.curve(to: CGPoint(x: 11.1, y: 9), controlPoint1: CGPoint(x: 9.6, y: 4.1),
                       controlPoint2: CGPoint(x: 11, y: 6.4))
            face.lineWidth = 1.1
            face.lineCapStyle = .round
            face.stroke()
            for x in [5.9, 9.5] {
                NSBezierPath(ovalIn: CGRect(x: x - 0.53, y: 8.9, width: 1.06, height: 1.06)).fill()
            }

            if self == .starting {
                for x in [13.9, 16.3, 18.7] {
                    NSBezierPath(ovalIn: CGRect(x: x - 0.65, y: 3.1, width: 1.3, height: 1.3)).fill()
                }
            } else if self == .selecting {
                let spark = NSBezierPath()
                let points: [CGPoint] = [
                    .init(x: 16.5, y: 12.7), .init(x: 17.4, y: 10.1), .init(x: 20, y: 9.2),
                    .init(x: 17.4, y: 8.3), .init(x: 16.5, y: 5.7), .init(x: 15.6, y: 8.3),
                    .init(x: 13, y: 9.2), .init(x: 15.6, y: 10.1)
                ]
                spark.move(to: points[0])
                for point in points.dropFirst() { spark.line(to: point) }
                spark.close()
                spark.fill()
            }
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = label
        return image
    }
}

@main
@MainActor
final class AnnaApp: NSObject, NSApplicationDelegate, NSMenuDelegate {
    static func main() {
        let app = NSApplication.shared
        let delegate = AnnaApp()
        app.delegate = delegate
        app.setActivationPolicy(.accessory)
        app.mainMenu = editMenu()
        withExtendedLifetime(delegate) { app.run() }
    }

    private static func editMenu() -> NSMenu {
        let main = NSMenu()
        main.addItem(NSMenuItem())
        let edit = NSMenuItem(title: "Edit", action: nil, keyEquivalent: "")
        let commands = NSMenu(title: "Edit")
        commands.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        commands.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        commands.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        commands.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        edit.submenu = commands
        main.addItem(edit)
        return main
    }

    private let review = Review()
    private var statusItem: NSStatusItem?
    private var composer: CommentPanel?
    private var dismissOutline: (() -> Void)?
    private var undoPanel: NoteUndoPanel?
    private var undoTimeout: Task<Void, Never>?
    private var window: NSWindow?
    private var hotkey: EventHotKeyRef?
    private var handler: EventHandlerRef?
    private var exportCleanup: Timer?

    func applicationDidFinishLaunching(_ notification: Notification) {
        review.lastApp = externalApp()
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(activated(_:)),
            name: NSWorkspace.didActivateApplicationNotification, object: nil)
        review.presentComment = { [weak self] capture, point, dismissOutline in
            self?.showComment(capture, near: point, dismissOutline: dismissOutline)
        }
        review.selectionPhaseChanged = { [weak self] phase in self?.updateStatusItem(phase) }
        review.toolbarHit = { [weak self] point in
            guard let button = self?.statusItem?.button, let window = button.window else { return false }
            let frame = window.convertToScreen(button.convert(button.bounds, to: nil))
            return frame.contains(NativePicker.screenPoint(point))
        }
        setUpStatusItem()
        registerHotkey()
        review.startChrome()
        review.pruneExports()
        exportCleanup = Timer.scheduledTimer(withTimeInterval: 3600, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.review.pruneExports() }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showReview()
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        dismissUndo()
        closeComment()
        review.cancelSelection()
        review.stopChrome()
        exportCleanup?.invalidate()
        if let hotkey { UnregisterEventHotKey(hotkey) }
        if let handler { RemoveEventHandler(handler) }
    }

    private func externalApp() -> NSRunningApplication? {
        let app = NSWorkspace.shared.frontmostApplication
        return app?.processIdentifier == ProcessInfo.processInfo.processIdentifier ? nil : app
    }

    @objc private func activated(_: Notification) {
        if let app = externalApp(), app.activationPolicy == .regular { review.lastApp = app }
    }

    @objc private func showReview() {
        if window == nil {
            let screen = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 780, height: 600),
                                  styleMask: [.titled, .closable, .miniaturizable, .resizable],
                                  backing: .buffered, defer: false)
            screen.title = "Anna"
            screen.minSize = CGSize(width: 590, height: 460)
            screen.isReleasedWhenClosed = false
            screen.contentView = NSHostingView(rootView: ReviewView(review: review, newSession: { [weak self] in
                self?.newSession()
            }))
            screen.center()
            window = screen
        }
        if review.selected == nil { review.selected = review.notes.first?.id }
        NSApp.activate()
        window?.makeKeyAndOrderFront(nil)
    }

    private func setUpStatusItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        statusItem = item
        updateStatusItem(.idle)
    }

    private func updateStatusItem(_ phase: Review.SelectionPhase) {
        guard let button = statusItem?.button else { return }
        button.image = phase.icon()
        button.toolTip = phase.label
        button.setAccessibilityLabel(phase.label)
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        func item(_ title: String, _ action: Selector, enabled: Bool = true) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            item.isEnabled = enabled
            return item
        }
        menu.autoenablesItems = false
        menu.addItem(item("Open", #selector(showReview)))
        menu.addItem(item("Copy for Agent", #selector(copyReview), enabled: !review.notes.isEmpty))
        if !review.status.isEmpty { menu.addItem(item(review.status, #selector(showReview), enabled: false)) }
        menu.addItem(.separator())
        menu.addItem(item(review.mode == nil ? "Select Element  ⌃⇧A" : "Cancel Selection", #selector(togglePicker)))
        menu.addItem(item("Select Area", #selector(selectArea), enabled: review.mode == nil))
        menu.addItem(.separator())
        menu.addItem(item("Quit Anna", #selector(quit)))
    }

    @objc private func togglePicker() {
        if let composer {
            composer.focus()
        } else {
            dismissUndo()
            review.toggleSelection()
        }
    }

    @objc private func selectArea() {
        if let composer { composer.focus(); return }
        dismissUndo()
        review.toggleSelection(.region)
    }

    @objc private func copyReview() { review.copyForAgent() }
    @objc private func quit() { NSApp.terminate(nil) }

    @objc private func newSession() {
        guard review.mode == nil, !review.isCapturing else { return }
        guard confirm("Start a new session?",
                      detail: "This clears the current notes and screenshots. Saved exports stay available.",
                      action: "New Session"),
              review.resetDraft() else { return }
        dismissUndo()
        closeComment()
    }

    private func confirm(_ title: String, detail: String, action: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        let cancel = alert.addButton(withTitle: "Cancel")
        cancel.keyEquivalent = "\r"
        let confirm = alert.addButton(withTitle: action)
        confirm.hasDestructiveAction = true
        confirm.keyEquivalent = ""
        NSApp.activate()
        return alert.runModal() == .alertSecondButtonReturn
    }

    private func showComment(_ capture: Capture, near point: CGPoint, dismissOutline: @escaping () -> Void) {
        let panel = CommentPanel { [weak self] text in
            guard let self else { return false }
            guard let text else {
                self.closeComment()
                return true
            }
            guard let id = self.review.add(capture, text: text) else { return false }
            let frame = self.composer?.frame
            self.closeComment()
            if let frame { self.showUndo(for: id, near: frame) }
            return true
        }
        composer = panel
        self.dismissOutline = dismissOutline
        panel.show(near: point)
    }

    private func closeComment() {
        composer?.orderOut(nil)
        composer = nil
        dismissOutline?()
        dismissOutline = nil
    }

    private func showUndo(for id: UUID, near frame: CGRect) {
        dismissUndo()
        let panel = NoteUndoPanel(number: review.notes.count) { [weak self] in
            guard let self, self.review.delete(id) else { return }
            self.dismissUndo()
        }
        undoPanel = panel
        panel.show(near: frame)
        undoTimeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(5))
            guard !Task.isCancelled else { return }
            self?.dismissUndo()
        }
    }

    private func dismissUndo() {
        undoTimeout?.cancel()
        undoTimeout = nil
        undoPanel?.orderOut(nil)
        undoPanel = nil
    }

    private func registerHotkey() {
        var type = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let result = InstallEventHandler(GetApplicationEventTarget(), { _, _, pointer in
            guard let pointer else { return OSStatus(eventNotHandledErr) }
            MainActor.assumeIsolated {
                Unmanaged<AnnaApp>.fromOpaque(pointer).takeUnretainedValue().togglePicker()
            }
            return noErr
        }, 1, &type, Unmanaged.passUnretained(self).toOpaque(), &handler)
        if result != noErr || RegisterEventHotKey(UInt32(kVK_ANSI_A), UInt32(controlKey | shiftKey),
            EventHotKeyID(signature: 0x414E4E41, id: 1), GetApplicationEventTarget(), 0, &hotkey) != noErr {
            review.status = "The shortcut ⌃⇧A is unavailable. Use the Anna menu."
        }
    }
}

@MainActor
final class Review: ObservableObject {
    @Published private(set) var notes: [Note] = []
    @Published var selected: UUID?
    @Published private(set) var mode: Mode?
    @Published var status = ""
    @Published private(set) var isCapturing = false

    enum Mode { case element, region }
    enum SelectionPhase { case idle, starting, selecting }

    var lastApp: NSRunningApplication?
    var presentComment: ((Capture, CGPoint, @escaping () -> Void) -> Void)?
    var toolbarHit: ((CGPoint) -> Bool)?
    var selectionPhaseChanged: ((SelectionPhase) -> Void)?
    private let store = ReviewStore.standard
    private var initialized = false
    private var picker: NativePicker?
    private var regionPicker: RegionPicker?
    private var request: UUID?
    private let chrome = ChromeBridge()
    private var chromeRequest: UUID?
    private var chromePeer: UUID?
    private var selectionPhase = SelectionPhase.idle {
        didSet {
            if selectionPhase != oldValue { selectionPhaseChanged?(selectionPhase) }
        }
    }
    private var safariListener: NWListener?
    private var safariPeers: [UUID: NWConnection] = [:]
    private var selectionTask: Task<Void, Never>?

    init() {
        do {
            notes = try store.readDraft()
            initialized = true
        } catch {
            status = "Could not read the draft. \(error.localizedDescription)"
        }
    }

    func toggleSelection(_ newMode: Mode = .element) {
        if mode != nil {
            cancelSelection()
            return
        }
        guard initialized, !isCapturing else { return }
        let front = NSWorkspace.shared.frontmostApplication
        let source = front?.processIdentifier == ProcessInfo.processInfo.processIdentifier ? lastApp : front
        guard let source, source.activationPolicy == .regular, !source.isTerminated else {
            status = "Open the site or application you want to review."
            return
        }
        let id = UUID()
        request = id
        mode = newMode
        selectionPhase = .starting
        status = ""
        selectionTask = Task { @MainActor in
            if !source.isActive {
                source.activate()
                try? await Task.sleep(for: .milliseconds(160))
            }
            guard request == id else { return }
            guard source.isActive else { selectionFailed(id, "Could not activate the source application."); return }
            do {
                if newMode == .element && source.bundleIdentifier == "com.google.Chrome" {
                    try await selectInChrome(id)
                } else if newMode == .element && source.bundleIdentifier == "com.apple.Safari" {
                    try await selectInSafari(id)
                } else {
                    try selectNative(id, source: source, mode: newMode)
                }
            } catch {
                selectionFailed(id, error.localizedDescription)
            }
        }
    }

    func cancelSelection(keepBrowserOutline: Bool = false) {
        selectionTask?.cancel()
        selectionTask = nil
        picker?.stop()
        picker = nil
        regionPicker?.stop()
        regionPicker = nil
        safariListener?.cancel()
        for connection in safariPeers.values { connection.cancel() }
        safariPeers.removeAll()
        if let request, safariListener != nil, !keepBrowserOutline {
            safariRequestStop(request)
        }
        safariListener = nil
        if let chromeRequest, !keepBrowserOutline {
            try? chrome.send("stop", id: chromeRequest)
        }
        chromeRequest = nil
        chromePeer = nil
        request = nil
        mode = nil
        selectionPhase = .idle
    }

    private func selectNative(_ id: UUID, source: NSRunningApplication, mode: Mode) throws {
        guard CGPreflightScreenCaptureAccess() else {
            _ = CGRequestScreenCaptureAccess()
            throw AnnaError.message("Allow Anna under Screen & System Audio Recording, then try again.")
        }
        if mode == .region {
            let regionPicker = RegionPicker { [weak self] rect in
                let target = rect.map {
                    NativeTarget(app: source.localizedName ?? "Application", title: nil, role: nil,
                                 label: nil, contextNote: "Manual area. No element metadata.",
                                 target: $0, context: $0)
                }
                self?.finishNative(id, target: target, source: source)
            }
            self.regionPicker = regionPicker
            regionPicker.start()
            selectionPhase = .selecting
            return
        }
        guard AXIsProcessTrusted() else {
            let options = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
            _ = AXIsProcessTrustedWithOptions(options)
            throw AnnaError.message(
                "Allow Anna in System Settings → Privacy & Security → Accessibility, then try again."
            )
        }
        let picker = NativePicker(source: source, toolbarHit: { [weak self] point in
            self?.toolbarHit?(point) ?? false
        }, finish: { [weak self] target in
            self?.finishNative(id, target: target, source: source)
        })
        try picker.start()
        self.picker = picker
        selectionPhase = .selecting
    }

    private func finishNative(_ id: UUID, target: NativeTarget?, source: NSRunningApplication) {
        guard request == id else { return }
        cancelSelection()
        guard let target else {
            status = "Selection cancelled or no element found."
            return
        }
        isCapturing = true
        Task { @MainActor in
            defer { isCapturing = false }
            do {
                try await Task.sleep(for: .milliseconds(45))
                guard source.isActive else { throw AnnaError.message("The source application changed during capture.") }
                let capture = try await target.capture()
                guard source.isActive else { throw AnnaError.message("The source application changed during capture.") }
                let outline = TargetOutline(level: .floating)
                outline.show(target.target)
                let anchor = CGPoint(x: target.target.maxX, y: target.target.midY)
                presentComment?(capture, NativePicker.screenPoint(anchor)) { outline.hide() }
            } catch {
                status = error.localizedDescription
            }
        }
    }

    func startChrome() {
        chrome.receive = { [weak self] peer, payload in self?.receiveChrome(peer, payload: payload) }
        chrome.disconnected = { [weak self] peer in
            guard let self, self.chromePeer == peer, let id = self.chromeRequest else { return }
            self.selectionFailed(id, "Chrome companion disconnected during selection.")
        }
        chrome.failed = { [weak self] error in
            self?.status = "Chrome connection failed. \(error.localizedDescription)"
        }
        do { try chrome.start() } catch { status = error.localizedDescription }
    }

    func stopChrome() { chrome.stop() }

    private func selectInChrome(_ id: UUID) async throws {
        chromeRequest = id
        try chrome.send("start", id: id)
        try await Task.sleep(for: .seconds(5))
        guard selectionPhase == .selecting else {
            selectionFailed(id, "Chrome did not start element selection. Check Anna’s access to this tab.")
            return
        }
        try await Task.sleep(for: .seconds(55))
        selectionFailed(id, "Chrome element selection timed out.")
    }

    private func receiveChrome(_ peer: UUID, payload: [String: Any]) {
        guard let id = chromeRequest, let rawID = payload["id"] as? String, UUID(uuidString: rawID) == id,
              chromePeer == nil || chromePeer == peer else { return }
        if payload["ready"] as? Bool == true {
            chromePeer = peer
            selectionPhase = .selecting
        } else if let error = payload["error"] as? String {
            selectionFailed(id, String(error.prefix(350)))
        } else {
            do {
                let (capture, anchor) = try BrowserCapture.decode(payload, app: "Google Chrome")
                cancelSelection(keepBrowserOutline: true)
                presentComment?(capture, NativePicker.screenPoint(anchor)) { [weak self] in
                    try? self?.chrome.send("stop", id: id)
                }
            } catch {
                selectionFailed(id, error.localizedDescription)
            }
        }
    }

    private func selectInSafari(_ id: UUID) async throws {
        let state = try await SFSafariExtensionManager.stateOfSafariExtension(
            withIdentifier: SafariExchange.extensionID
        )
        guard request == id else { return }
        guard state.isEnabled else {
            throw AnnaError.message("Enable Anna under Safari Settings → Extensions, then try again.")
        }
        let listener = try SafariExchange.listener()
        safariListener = listener
        listener.newConnectionHandler = { [weak self] peer in
            Task { @MainActor in self?.receiveSafari(peer, id: id) }
        }
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            Task { @MainActor in
                guard let self, self.request == id else { return }
                switch state {
                case .ready:
                    guard let port = listener?.port else { return }
                    do {
                        try await SFSafariApplication.dispatchMessage(withName: "anna-start",
                            toExtensionWithIdentifier: SafariExchange.extensionID,
                            userInfo: ["id": id.uuidString, "port": Int(port.rawValue)])
                    } catch {
                        self.selectionFailed(id, error.localizedDescription)
                    }
                case .failed(let error):
                    self.selectionFailed(id, error.localizedDescription)
                default:
                    break
                }
            }
        }
        listener.start(queue: .main)
        try await Task.sleep(for: .seconds(5))
        guard selectionPhase == .selecting else {
            selectionFailed(
                id, "Safari did not start element selection. Check that Anna is enabled and has access to this page."
            )
            return
        }
        try await Task.sleep(for: .seconds(55))
        selectionFailed(id, "Safari element selection timed out.")
    }

    private func receiveSafari(_ connection: NWConnection, id: UUID) {
        guard request == id, safariPeers.count < 4 else { connection.cancel(); return }
        let peerID = UUID()
        safariPeers[peerID] = connection
        connection.start(queue: .main)
        SafariExchange.receive(connection, expected: id) { [weak self] reply in
            Task { @MainActor in
                guard let self, self.request == id else { return }
                if reply.ready {
                    self.selectionPhase = .selecting
                } else if let error = reply.error {
                    self.selectionFailed(id, error)
                } else if let capture = reply.capture, let anchor = reply.anchor {
                    self.cancelSelection(keepBrowserOutline: true)
                    self.presentComment?(capture, NativePicker.screenPoint(anchor)) { [weak self] in
                        self?.safariRequestStop(id)
                    }
                } else {
                    self.selectionFailed(id, "Safari returned no capture.")
                }
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in
            self?.safariPeers.removeValue(forKey: peerID)?.cancel()
        }
    }

    private func safariRequestStop(_ id: UUID) {
        let safari = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Safari")
        guard !safari.isEmpty else { return }
        SFSafariApplication.dispatchMessage(
            withName: "anna-stop", toExtensionWithIdentifier: SafariExchange.extensionID,
            userInfo: ["id": id.uuidString], completionHandler: nil
        )
    }

    private func selectionFailed(_ id: UUID, _ message: String) {
        guard request == id else { return }
        cancelSelection()
        status = message
    }

    func add(_ capture: Capture, text: String) -> UUID? {
        let note = Note(text: text, capture: capture)
        guard save(notes + [note]) else { return nil }
        selected = note.id
        status = ""
        return note.id
    }

    func edit(_ id: UUID, text: String) {
        guard let index = notes.firstIndex(where: { $0.id == id }) else { return }
        var next = notes
        next[index].text = text
        _ = save(next)
    }

    @discardableResult
    func delete(_ id: UUID) -> Bool {
        guard let index = notes.firstIndex(where: { $0.id == id }) else { return true }
        var next = notes
        next.remove(at: index)
        guard save(next) else { return false }
        if selected == id {
            selected = notes.isEmpty ? nil : notes[min(index, notes.count - 1)].id
        }
        return true
    }

    func resetDraft() -> Bool {
        guard save([]) else { return false }
        selected = nil
        status = "New session started."
        return true
    }

    func pruneExports() {
        do {
            try store.pruneExports()
        } catch {
            status = "Could not remove expired exports. \(error.localizedDescription)"
        }
    }

    private func save(_ draft: [Note]) -> Bool {
        do {
            try store.saveDraft(draft)
            notes = draft
            return true
        } catch {
            status = "Could not save the draft. \(error.localizedDescription)"
            return false
        }
    }

    func copyForAgent(selected ids: Set<UUID>? = nil) {
        let batch = ids.map { selection in notes.filter { selection.contains($0.id) } } ?? notes
        do {
            let id = try store.export(batch)
            let clipboard = NSPasteboard.general
            clipboard.clearContents()
            let prompt = "Run `anna get \(id)` to read my UI review. "
                + "Open the PNGs at the listed paths and review the notes in order."
            guard clipboard.setString(prompt, forType: .string)
            else { throw AnnaError.message("Could not copy the agent prompt.") }
            status = "Copied · anna get \(id)"
        } catch {
            status = error.localizedDescription
        }
    }

}
