import AppKit

// The WebView's asynchronous drag request can arrive after currentEvent
// has changed. Keep the original press for AppKit on the main thread.
private final class DesktopPinDrag {
    static let shared = DesktopPinDrag()
    private let pins = NSHashTable<NSWindow>.weakObjects()
    private let exporting = NSHashTable<NSWindow>.weakObjects()
    private var monitor: Any?
    private var closing: NSObjectProtocol?
    private var down: NSEvent?

    func register(_ window: NSWindow) {
        pins.add(window)
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.leftMouseDown, .leftMouseDragged, .leftMouseUp]
        ) { [weak self] event in
            self?.track(event)
            // WK also needs the movement to cancel a pending click-to-paste.
            return event
        }
        guard monitor != nil else { return }
        closing = NotificationCenter.default.addObserver(
            forName: NSWindow.willCloseNotification, object: nil, queue: .main
        ) { [weak self] note in
            if let window = note.object as? NSWindow { self?.remove(window) }
        }
    }

    // Selected groups start a data drag in the WebView. Don't let AppKit's
    // window move consume the same press, even if the group changes mid-drag.
    func setExport(_ window: NSWindow, enabled: Bool) {
        if enabled {
            exporting.add(window)
            if down?.window === window { down = nil }
        } else {
            exporting.remove(window)
        }
    }

    private func track(_ event: NSEvent) {
        switch event.type {
        case .leftMouseDown:
            down = pins.contains(event.window) && !exporting.contains(event.window) ? event : nil
        case .leftMouseUp:
            down = nil
        case .leftMouseDragged:
            guard let press = down, let window = event.window, press.window === window else { return }
            let start = press.locationInWindow
            let point = event.locationInWindow
            guard hypot(point.x - start.x, point.y - start.y) >= 5 else { return }
            // performDrag can take over the sequence without sending mouseUp.
            down = nil
            window.performDrag(with: press)
        default:
            break
        }
    }

    private func remove(_ window: NSWindow) {
        guard pins.contains(window) else { return }
        pins.remove(window)
        exporting.remove(window)
        if down?.window === window { down = nil }
        guard pins.count == 0 else { return }
        if let monitor { NSEvent.removeMonitor(monitor) }
        if let closing { NotificationCenter.default.removeObserver(closing) }
        monitor = nil
        closing = nil
    }
}

@_cdecl("ggg_set_pin_export")
public func setPinExport(_ raw: UnsafeMutableRawPointer, _ enabled: Bool) {
    let window = Unmanaged<NSWindow>.fromOpaque(raw).takeUnretainedValue()
    DesktopPinDrag.shared.setExport(window, enabled: enabled)
}

@_cdecl("ggg_prepare_desktop_pin")
public func prepareDesktopPin(_ raw: UnsafeMutableRawPointer) {
    let window = Unmanaged<NSWindow>.fromOpaque(raw).takeUnretainedValue()
    window.isOpaque = false
    window.backgroundColor = .clear
    if let content = window.contentView {
        // Clip the opaque WebView along the card's 12 pt CSS border radius.
        content.wantsLayer = true
        content.layer?.cornerRadius = 12
        content.layer?.masksToBounds = true
        window.invalidateShadow()
    }
    DesktopPinDrag.shared.register(window)
}
