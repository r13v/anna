import AppKit
import ApplicationServices
import Carbon.HIToolbox
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

struct NativeTarget {
    let app: String
    let title: String?
    let role: String?
    let label: String?
    var selectedText: String?
    var contextNote: String?
    let target: CGRect
    let context: CGRect
    var click: CGPoint?

    @MainActor
    func capture() async throws -> Snapshot {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        let center = CGPoint(x: context.midX, y: context.midY)
        guard let display = content.displays.first(where: { $0.frame.contains(center) }) else {
            throw AnnaError.message("The selection is not on a connected display.")
        }

        // Excluding Anna keeps its outline and selection overlays out of the image without waiting for them to hide.
        let anna = content.applications.filter { $0.processID == ProcessInfo.processInfo.processIdentifier }
        let filter = SCContentFilter(display: display, excludingApplications: anna, exceptingWindows: [])
        let scale = CGFloat(filter.pointPixelScale)

        let settings = SCStreamConfiguration()
        settings.sourceRect = context.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
        settings.width = Int((context.width * scale).rounded())
        settings.height = Int((context.height * scale).rounded())
        settings.showsCursor = false
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: settings)

        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)
        else { throw AnnaError.message("Could not encode the screenshot.") }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else {
            throw AnnaError.message("Could not encode the screenshot.")
        }
        let normalizedClick = click.map {
            CGPoint(x: ($0.x - context.minX) / context.width, y: ($0.y - context.minY) / context.height)
        }
        let capture = Capture(app: app, title: title, url: nil, role: role, label: label, selector: nil,
                       selectedText: selectedText, contextNote: contextNote,
                       frame: Frame(x: (target.minX - context.minX) / context.width,
                                    y: (target.minY - context.minY) / context.height,
                                    width: target.width / context.width, height: target.height / context.height),
                       click: normalizedClick, capturedAt: Date())

        return Snapshot(capture: capture, png: data as Data)
    }
}

@MainActor
final class TargetOutline {
    private let panel: NSPanel

    init(level: NSWindow.Level, fill: CGFloat = 0) {
        panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: true)
        panel.isOpaque = false
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.backgroundColor = .clear
        panel.level = level
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
        let outline = NSView()
        outline.wantsLayer = true
        outline.layer?.borderColor = NSColor.systemBlue.cgColor
        outline.layer?.borderWidth = 2
        outline.layer?.backgroundColor = NSColor.systemBlue.withAlphaComponent(fill).cgColor
        panel.contentView = outline
    }

    func show(_ rect: CGRect?) {
        guard let rect, !rect.isEmpty else { hide(); return }
        let origin = NativePicker.screenPoint(CGPoint(x: rect.minX, y: rect.maxY))
        panel.setFrame(CGRect(origin: origin, size: rect.size), display: true)
        panel.orderFrontRegardless()
    }

    func hide() { panel.orderOut(nil) }
}

@MainActor
final class NativePicker {
    private let source: NSRunningApplication
    private let root: AXUIElement
    private let outline = TargetOutline(level: .screenSaver, fill: 0.12)
    private let finish: (NativeTarget?) -> Void
    private let toolbarHit: (CGPoint) -> Bool
    private var tap: CFMachPort?
    private var runSource: CFRunLoopSource?
    private var timer: Timer?
    private var consumeMouseUp = false
    private let metadataLimit = 500

    init(source: NSRunningApplication, toolbarHit: @escaping (CGPoint) -> Bool,
         finish: @escaping (NativeTarget?) -> Void) {
        self.source = source
        self.toolbarHit = toolbarHit
        self.finish = finish
        root = AXUIElementCreateApplication(source.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 0.12)
    }

    func start() throws {
        let eventTypes: [CGEventType] = [.leftMouseDown, .leftMouseUp, .keyDown]
        let mask = eventTypes.reduce(CGEventMask(0)) { $0 | (1 << $1.rawValue) }
        guard let tap = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap,
                                          options: .defaultTap, eventsOfInterest: mask,
                                          callback: { _, type, event, pointer in
            guard let pointer else { return Unmanaged.passUnretained(event) }
            let point = event.location
            let key = event.getIntegerValueField(.keyboardEventKeycode)
            let consumed = MainActor.assumeIsolated {
                let picker = Unmanaged<NativePicker>.fromOpaque(pointer).takeUnretainedValue()
                return picker.route(type, point: point, key: key)
            }

            return consumed ? nil : Unmanaged.passUnretained(event)
        }, userInfo: Unmanaged.passUnretained(self).toOpaque()) else {
            throw AnnaError.message("Anna could not intercept the selection click. Check Accessibility permissions.")
        }
        self.tap = tap
        let runSource = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0)
        self.runSource = runSource
        CFRunLoopAddSource(CFRunLoopGetMain(), runSource, .commonModes)
        CGEvent.tapEnable(tap: tap, enable: true)
        let timer = Timer(timeInterval: 0.065, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.hover() }
        }
        self.timer = timer
        RunLoop.main.add(timer, forMode: .common)
        hover()
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        outline.hide()
        if let runSource { CFRunLoopRemoveSource(CFRunLoopGetMain(), runSource, .commonModes) }
        if let tap { CFMachPortInvalidate(tap) }
        runSource = nil
        tap = nil
    }

    private func route(_ type: CGEventType, point: CGPoint, key: Int64) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            complete(nil)
            return false
        }
        if type == .keyDown && key == kVK_Escape {
            complete(nil)
            return true
        }
        if type == .leftMouseDown, !toolbarHit(point) {
            consumeMouseUp = true
            return true
        }
        if type == .leftMouseUp, consumeMouseUp {
            stop()
            Task { @MainActor in
                guard self.source.isActive else { self.finish(nil); return }
                self.finish(self.element(at: point))
            }
            return true
        }
        return false
    }

    private func complete(_ result: NativeTarget?) {
        stop()
        Task { @MainActor in self.finish(result) }
    }

    private func hover() {
        guard source.isActive else { complete(nil); return }
        let mouse = NSEvent.mouseLocation
        let point = Self.screenPoint(mouse)
        if toolbarHit(point) {
            outline.hide()
            return
        }
        outline.show(element(at: point)?.target)
    }

    private func element(at point: CGPoint) -> NativeTarget? {
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(root, Float(point.x), Float(point.y), &hit) == .success,
              let hit, let target = bounds(hit), target.contains(point),
              let display = display(at: point) else { return nil }
        let window = axElement(attribute(hit, kAXWindowAttribute))
            ?? axElement(attribute(root, kAXFocusedWindowAttribute))
        let context = (window.flatMap(bounds) ?? target).intersection(display)
        let visible = target.intersection(context)
        guard visible.contains(point) else { return nil }

        let role = attribute(hit, kAXRoleAttribute) as? String
        let subrole = attribute(hit, kAXSubroleAttribute) as? String
        let isSecure = subrole == "AXSecureTextField"
        var label: String?
        var selectedText: String?
        if !isSecure {
            let title = attribute(hit, kAXTitleAttribute) as? String
            let description = attribute(hit, kAXDescriptionAttribute) as? String
            let value = role == kAXStaticTextRole ? attribute(hit, kAXValueAttribute) as? String : nil
            label = firstNonempty([title, description, value])
            selectedText = (attribute(hit, kAXSelectedTextAttribute) as? String)
                .map { String($0.prefix(metadataLimit)) }
        }

        let nativeTarget = NativeTarget(
            app: source.localizedName ?? "Application",
            title: window.flatMap { attribute($0, kAXTitleAttribute) as? String },
            role: role, label: label, selectedText: selectedText,
            contextNote: role == nil ? "Accessibility did not return an element role." : nil,
            target: visible, context: context, click: point
        )

        return nativeTarget
    }

    private func bounds(_ element: AXUIElement) -> CGRect? {
        guard let position = axValue(attribute(element, kAXPositionAttribute)),
              let size = axValue(attribute(element, kAXSizeAttribute)) else { return nil }
        var point = CGPoint.zero
        var extent = CGSize.zero
        guard AXValueGetValue(position, .cgPoint, &point), AXValueGetValue(size, .cgSize, &extent),
              extent.width > 0, extent.height > 0 else { return nil }

        return CGRect(origin: point, size: extent)
    }

    private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }

        return value
    }

    private func axElement(_ value: CFTypeRef?) -> AXUIElement? {
        guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        // swiftlint:disable:next force_cast
        return (value as! AXUIElement)
    }

    private func axValue(_ value: CFTypeRef?) -> AXValue? {
        guard let value, CFGetTypeID(value) == AXValueGetTypeID() else { return nil }
        // swiftlint:disable:next force_cast
        return (value as! AXValue)
    }

    private func firstNonempty(_ candidates: [String?]) -> String? {
        candidates.compactMap { $0 }.first { !$0.isEmpty }.map { String($0.prefix(metadataLimit)) }
    }

    private static var mainHeight: CGFloat { CGDisplayBounds(CGMainDisplayID()).height }

    static func screenPoint(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x, y: mainHeight - point.y)
    }

    private func display(at point: CGPoint) -> CGRect? {
        NSScreen.screens.map { screen in
            let rect = screen.frame
            return CGRect(x: rect.minX, y: Self.mainHeight - rect.maxY, width: rect.width, height: rect.height)
        }.first { $0.contains(point) }
    }

}

@MainActor
final class RegionPicker {
    private var panels: [NSPanel] = []
    private let finish: (CGRect?) -> Void

    init(finish: @escaping (CGRect?) -> Void) {
        self.finish = finish
    }

    func start() {
        for screen in NSScreen.screens {
            let panel = RegionPanel(contentRect: CGRect(origin: .zero, size: screen.frame.size),
                                    styleMask: [.borderless, .nonactivatingPanel],
                                    backing: .buffered, defer: false, screen: screen)
            panel.isOpaque = false
            panel.hasShadow = false
            panel.backgroundColor = .clear
            panel.level = .screenSaver
            panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
            let overlay = RegionView { [weak self] localRect in
                let screenRect = localRect.map { local in
                    CGRect(x: screen.frame.minX + local.minX,
                           y: CGDisplayBounds(CGMainDisplayID()).height - screen.frame.minY - local.maxY,
                           width: local.width, height: local.height)
                }
                self?.finish(screenRect)
            }
            panel.contentView = overlay
            panel.makeFirstResponder(overlay)
            panel.orderFrontRegardless()
            panels.append(panel)
        }
        let mouse = NSEvent.mouseLocation
        panels.first(where: { $0.frame.contains(mouse) })?.makeKey()
    }

    func stop() {
        for panel in panels { panel.orderOut(nil) }
        panels.removeAll()
    }
}

private final class RegionPanel: NSPanel {
    override var canBecomeKey: Bool { true }
}

private final class RegionView: NSView {
    private let finish: (CGRect?) -> Void
    private var start: CGPoint?
    private var rect = CGRect.zero

    init(finish: @escaping (CGRect?) -> Void) {
        self.finish = finish
        super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }

    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .crosshair)
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.black.withAlphaComponent(0.20).setFill()
        bounds.fill()
        NSColor.systemBlue.withAlphaComponent(0.16).setFill()
        rect.fill()
        NSColor.systemBlue.setStroke()
        NSBezierPath(rect: rect).stroke()
    }

    override func mouseDown(with event: NSEvent) {
        start = convert(event.locationInWindow, from: nil)
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start else { return }
        let end = convert(event.locationInWindow, from: nil)
        rect = CGRect(x: min(start.x, end.x), y: min(start.y, end.y),
                      width: abs(start.x - end.x), height: abs(start.y - end.y)).intersection(bounds)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        mouseDragged(with: event)
        finish(rect.width >= 4 && rect.height >= 4 ? rect : nil)
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == kVK_Escape { finish(nil) } else { super.keyDown(with: event) }
    }
}
