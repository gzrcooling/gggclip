import AppKit

// Reproduce an editor which reports a successful drop without inserting text.
private final class SilentEditor: NSView {
    var received = false
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { true }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        received = true
        return true
    }
}

private func check(_ passed: Bool, _ message: String) {
    if !passed {
        fputs("Drop fixture failed: \(message)\n", stderr)
        exit(1)
    }
}

@main @MainActor
private final class DropFixture: NSObject, NSDraggingSource {
    private let scenario = CommandLine.arguments[1]
    private let editor = SilentEditor()
    private let source: NSPanel
    private let target: NSPanel
    private var receiver: UnsafeMutableRawPointer?

    static func main() {
        check(Bundle.main.bundleIdentifier?.hasPrefix("test.invalid.gggclip.drop.") == true, "wrong test app")
        check(DingElement.classify("AXTextArea", nil) == .editor, "editor")
        check(DingElement.classify("AXTextField", nil) == .editor, "text field")
        check(DingElement.classify("AXWebArea", nil) == .opaque, "web container")
        check(DingElement.classify(nil, nil) == .blocked, "missing role")
        for subrole in ["AXSecureTextField", "AXSearchField"] {
            check(DingElement.classify("AXTextField", subrole) == .blocked, subrole)
        }
        for role in ["AXButton", "AXLink", "AXStaticText"] {
            check(DingElement.classify(role, nil) == .blocked, role)
        }

        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        // Avoid starting a test in the middle of a real mouse gesture.
        for _ in 0..<40 {
            if NSEvent.pressedMouseButtons == 0 { break }
            Thread.sleep(forTimeInterval: 0.05)
        }
        check(!NSScreen.screens.isEmpty && NSEvent.pressedMouseButtons == 0, "requires an idle desktop")
        let fixture = DropFixture()
        DispatchQueue.global().asyncAfter(deadline: .now() + 5) { check(false, "timed out") }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { fixture.run() }
        withExtendedLifetime(fixture) { app.run() }
    }

    private override init() {
        let frame = NSScreen.screens[0].visibleFrame
        func panel(_ offset: CGFloat, _ width: CGFloat, _ level: NSWindow.Level) -> NSPanel {
            let rect = NSRect(x: frame.maxX - offset, y: frame.minY + 40, width: width, height: 120)
            let window = NSPanel(contentRect: rect, styleMask: [.borderless, .nonactivatingPanel],
                                 backing: .buffered, defer: false)
            window.level = level
            window.hidesOnDeactivate = false
            window.hasShadow = false
            window.isOpaque = false
            window.animationBehavior = .none
            window.backgroundColor = NSColor(white: 0.7, alpha: 0.02)
            window.orderFrontRegardless()
            return window
        }
        // Only the editor window is on the normal level.
        source = panel(350, 104, .floating)
        target = panel(232, 220, .normal)
        super.init()
        editor.frame = target.contentView!.bounds
        editor.registerForDraggedTypes([.string])
        target.contentView = editor
    }

    private func run() {
        check(!NSApp.isActive, "fixture unexpectedly active")
        if NSEvent.pressedMouseButtons != 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.run() }
            return
        }
        let start = NSPoint(x: source.frame.midX, y: source.frame.midY)
        let end = scenario == "outside" ? NSPoint(x: start.x + 30, y: start.y)
            : NSPoint(x: target.frame.midX, y: target.frame.midY)
        let destination = scenario == "outside" ? source : target
        check(NSWindow.windowNumber(at: start, belowWindowWithWindowNumber: 0) == source.windowNumber &&
              NSWindow.windowNumber(at: end, belowWindowWithWindowNumber: 0) == destination.windowNumber,
              "fixture windows obstructed")
        let matches = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle.main.bundleIdentifier!)
        check(matches.count == 1 && matches.first?.processIdentifier == getpid(), "test app is not isolated")
        if scenario != "native" {
            receiver = dingBegin(Unmanaged.passUnretained(self).toOpaque())
            check(receiver != nil, "receiver unavailable")
        }
        func event(_ point: NSPoint, _ type: NSEvent.EventType) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: source.convertPoint(fromScreen: point), modifierFlags: [],
                               timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: source.windowNumber,
                               context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
        }
        // Post only to our own queue. The first movement crosses directly into
        // the target and immediately releases, with no time to install a panel.
        let first = event(start, .leftMouseDragged)
        let payload = NSPasteboardItem()
        if scenario == "mixed" {
            check(payload.setString("<b>测试</b><br>两段", forType: .html), "HTML format")
        }
        check(payload.setData(Data("测试\n两段".utf8), forType: .string), "text format")
        let item = NSDraggingItem(pasteboardWriter: payload)
        let image = NSImage(size: NSSize(width: 2, height: 2), flipped: false) { rect in
            NSColor.gray.setFill()
            rect.fill()
            return true
        }
        item.setDraggingFrame(NSRect(origin: first.locationInWindow, size: image.size), contents: image)
        for e in [first, event(end, .leftMouseDragged), event(end, .leftMouseUp)] {
            NSApp.postEvent(e, atStart: false)
        }
        let session = source.contentView!.beginDraggingSession(with: [item], event: first, source: self)
        session.animatesToStartingPositionsOnCancelOrFail = false
    }

    func draggingSession(_ session: NSDraggingSession,
                         sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? [.copy, .generic] : []
    }

    func draggingSession(_ session: NSDraggingSession, endedAt point: NSPoint, operation: NSDragOperation) {
        check(!NSApp.isActive, "fixture took focus")
        check(editor.received == (scenario == "native"), "unexpected editor delivery")
        check(operation == (scenario == "outside" ? [] : .copy), "unexpected drag operation")
        if let receiver {
            var number: Int32 = 0, x = 0.0, y = 0.0
            let pid = dingEnd(receiver, &number, &x, &y)
            if scenario == "drop" || scenario == "mixed" {
                check(pid == getpid() && number == target.windowNumber, "wrong target")
                check(abs(x - target.frame.midX) < 2 &&
                      abs(y - (NSScreen.screens[0].frame.maxY - target.frame.midY)) < 2, "wrong drop point")
            } else {
                check(pid == 0 && source.frame.contains(point), "committed outside target")
            }
        }
        // WindowServer finishes ordering out the drag image after this callback.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [self] in
            let center = NSPoint(x: target.frame.midX, y: target.frame.midY)
            check(NSWindow.windowNumber(at: center, belowWindowWithWindowNumber: 0) == target.windowNumber,
                  "receiver panel left on screen")
            print("AppKit \(scenario) passed.")
            exit(0)
        }
    }
}
