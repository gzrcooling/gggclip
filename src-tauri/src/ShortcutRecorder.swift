import AppKit

// Only the key settings window participates. AppKit delivers key equivalents
// and non-primary buttons here even when WKWebView would consume the event.
private typealias Recorded = @convention(c) (UInt32, Bool, UnsafePointer<CChar>) -> Void

struct ShortcutStroke {
    private static let names: [UInt16: String] = [
        0: "KeyA", 1: "KeyS", 2: "KeyD", 3: "KeyF", 4: "KeyH", 5: "KeyG", 6: "KeyZ", 7: "KeyX",
        8: "KeyC", 9: "KeyV", 11: "KeyB", 12: "KeyQ", 13: "KeyW", 14: "KeyE", 15: "KeyR",
        16: "KeyY", 17: "KeyT", 18: "Digit1", 19: "Digit2", 20: "Digit3", 21: "Digit4", 22: "Digit6",
        23: "Digit5", 24: "Equal", 25: "Digit9", 26: "Digit7", 27: "Minus", 28: "Digit8", 29: "Digit0",
        30: "BracketRight", 31: "KeyO", 32: "KeyU", 33: "BracketLeft", 34: "KeyI", 35: "KeyP",
        36: "Enter", 37: "KeyL", 38: "KeyJ", 39: "Quote", 40: "KeyK", 41: "Semicolon", 42: "Backslash",
        43: "Comma", 44: "Slash", 45: "KeyN", 46: "KeyM", 47: "Period", 48: "Tab", 49: "Space",
        50: "Backquote", 51: "Backspace", 64: "F17", 79: "F18", 80: "F19", 90: "F20", 96: "F5",
        97: "F6", 98: "F7", 99: "F3", 100: "F8", 101: "F9", 103: "F11", 105: "F13", 106: "F16",
        107: "F14", 109: "F10", 111: "F12", 113: "F15", 115: "Home", 116: "PageUp", 117: "Delete",
        118: "F4", 119: "End", 120: "F2", 121: "PageDown", 122: "F1", 123: "ArrowLeft",
        124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp",
    ]
    private static func modifiers(_ flags: NSEvent.ModifierFlags) -> [String] {
        var parts = [String]()
        if flags.contains(.control) { parts.append("Control") }
        if flags.contains(.option) { parts.append("Alt") }
        if flags.contains(.shift) { parts.append("Shift") }
        if flags.contains(.command) { parts.append("Command") }
        return parts
    }
    static func keyboard(_ code: UInt16, _ flags: NSEvent.ModifierFlags) -> String? {
        guard let name = names[code], !flags.intersection([.command, .option, .control]).isEmpty else {
            return nil
        }
        return (modifiers(flags) + [name]).joined(separator: "+")
    }
    static func mouse(_ button: Int, _ flags: NSEvent.ModifierFlags, held: UInt16?) -> String? {
        var parts = modifiers(flags)
        if let held {
            guard let name = names[held], name.hasPrefix("Key") || name.hasPrefix("Digit") else { return nil }
            parts.append(name)
        }
        guard (0...31).contains(button), button >= 2 || !parts.isEmpty else { return nil }
        return (parts + ["Mouse\(button)"]).joined(separator: "+")
    }
}

private final class ShortcutRecorder {
    static let shared = ShortcutRecorder()
    private weak var window: NSWindow?
    private var monitor: Any?
    private var resigned: NSObjectProtocol?
    private var callback: Recorded?
    private var session: UInt32 = 0
    private var mouse = false
    private var held: UInt16?
    private var keyboardValue: String?
    private var pending: (Int, String)?

    func start(_ window: NSWindow, mouse: Bool, session: UInt32, callback: @escaping Recorded) -> Bool {
        stop()
        guard window.isKeyWindow else { return false }
        self.window = window
        self.mouse = mouse
        self.session = session
        self.callback = callback
        let mask: NSEvent.EventTypeMask = [
            .keyDown, .keyUp, .flagsChanged, .leftMouseDown, .rightMouseDown,
            .otherMouseDown, .leftMouseUp, .rightMouseUp, .otherMouseUp, .leftMouseDragged, .rightMouseDragged,
            .otherMouseDragged,
        ]
        monitor = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
            self?.consume(event) == true ? nil : event
        }
        guard monitor != nil else {
            stop()
            return false
        }
        resigned = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification,
            object: window, queue: .main
        ) { [weak self] _ in self?.finish("") }
        return true
    }

    func stop() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        if let resigned { NotificationCenter.default.removeObserver(resigned) }
        monitor = nil
        resigned = nil
        held = nil
        pending = nil
        keyboardValue = nil
        callback = nil
        window = nil
    }

    private func finish(_ value: String) {
        guard let callback else { return }
        let token = session
        let kind = mouse
        stop()
        value.withCString { callback(token, kind, $0) }
    }

    private func consume(_ event: NSEvent) -> Bool {
        guard let window, window.isKeyWindow, event.window == nil || event.window === window else { return false }
        switch event.type {
        case .keyDown:
            guard !event.isARepeat else { return true }
            if event.keyCode == 53 {
                finish("")
                return true
            }
            guard pending == nil else { return true }
            held = event.keyCode
            if !mouse {
                keyboardValue = ShortcutStroke.keyboard(event.keyCode, event.modifierFlags)
                if keyboardValue == nil { NSSound.beep() }
            }
            return true
        case .keyUp:
            guard event.keyCode == held else { return true }
            held = nil
            if let keyboardValue { finish(keyboardValue) }
            return true
        case .flagsChanged:
            // Some key equivalents never send their key-up to the WebView.
            if let keyboardValue, event.modifierFlags.intersection([.command, .control, .option]).isEmpty {
                finish(keyboardValue)
            }
            return false
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            guard mouse, pending == nil,
                let value = ShortcutStroke.mouse(event.buttonNumber, event.modifierFlags, held: held)
            else {
                // Let the settings view route a plain click to Cancel, Clear
                // or a preset without disabling that button before mouse-up.
                if event.type == .leftMouseDown, pending == nil { return false }
                return true
            }
            pending = (event.buttonNumber, value)
            held = nil
            return true
        case .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            return true
        case .leftMouseUp, .rightMouseUp, .otherMouseUp:
            guard let pending, pending.0 == event.buttonNumber else { return event.type != .leftMouseUp }
            finish(pending.1)
            return true
        default:
            return false
        }
    }
}

@_cdecl("ggg_begin_recording")
public func beginRecording(
    _ raw: UnsafeMutableRawPointer, _ mouse: Bool, _ session: UInt32,
    _ callback: @escaping @convention(c) (UInt32, Bool, UnsafePointer<CChar>) -> Void
) -> Bool {
    guard Thread.isMainThread else { return false }
    let window = Unmanaged<NSWindow>.fromOpaque(raw).takeUnretainedValue()
    return ShortcutRecorder.shared.start(window, mouse: mouse, session: session, callback: callback)
}

@_cdecl("ggg_end_recording")
public func endRecording() {
    if Thread.isMainThread { ShortcutRecorder.shared.stop() }
}
