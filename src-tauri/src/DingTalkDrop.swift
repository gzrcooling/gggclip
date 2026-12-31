import AppKit
import ApplicationServices

// A successful system drop isn't proof that DingTalk inserted any text.
// Give this drag an exclusive destination while it is over DingTalk. Only
// performDragOperation can commit a paste. Neither mouse-up nor a successful
// native drop on a different view has that side effect.
private let dingBundle = "com.alibaba.DingTalkMac"

private struct DropWindow {
    let pid: pid_t
    let number: Int
    let bounds: CGRect // Global Quartz coordinates, origin at the upper left.

    init?(_ info: [String: Any]) {
        guard let pid = info[kCGWindowOwnerPID as String] as? pid_t,
              let number = info[kCGWindowNumber as String] as? Int, number > 0,
              info[kCGWindowLayer as String] as? Int == 0,
              let raw = info[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: raw), rect.width >= 120, rect.height >= 80
        else { return nil }
        self.pid = pid
        self.number = number
        bounds = rect
    }

    static func visible() -> [DropWindow] {
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: dingBundle)
        let pids = Set(running.map { $0.processIdentifier })
        guard !pids.isEmpty,
              let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                        kCGNullWindowID) as? [[String: Any]]
        else { return [] }
        return windows.compactMap { info in
            guard let pid = info[kCGWindowOwnerPID as String] as? pid_t,
                  pids.contains(pid) else { return nil }
            return DropWindow(info)
        }
    }
}

private final class DropView: NSView {
    weak var receiver: DingTalkDrop?
    private let target: DropWindow
    private let chip = NSView()

    init(_ target: DropWindow, receiver: DingTalkDrop) {
        self.target = target
        self.receiver = receiver
        super.init(frame: NSRect(origin: .zero, size: target.bounds.size))
        wantsLayer = true
        // Fully transparent pixels don't participate in window hit testing.
        layer?.backgroundColor = NSColor.white.withAlphaComponent(0.008).cgColor
        let english = Locale.preferredLanguages.first?.hasPrefix("zh") == false
        let hint = AXIsProcessTrusted()
            ? (english ? "Drop into DingTalk" : "松开填入钉钉")
            : (english ? "Allow Accessibility for GGGclip" : "请为 GGGclip 开启辅助功能")
        let label = NSTextField(labelWithString: hint)
        label.font = .systemFont(ofSize: 12, weight: .semibold)
        label.textColor = .white
        label.alignment = .center
        label.sizeToFit()
        let width = label.frame.width + 22
        chip.setFrameSize(NSSize(width: width, height: 25))
        chip.wantsLayer = true
        chip.layer?.cornerRadius = 8
        chip.layer?.backgroundColor = NSColor(srgbRed: 0.11, green: 0.31, blue: 0.70, alpha: 0.97).cgColor
        label.frame = NSRect(x: 0, y: (25 - label.frame.height) / 2, width: width, height: label.frame.height)
        chip.addSubview(label)
        chip.isHidden = true
        addSubview(chip)
    }

    required init?(coder: NSCoder) { nil }

    private func location(_ sender: NSDraggingInfo) -> NSPoint? {
        guard let receiver, receiver.drop == nil, let window,
              let source = sender.draggingSource as AnyObject?,
              receiver.source == Unmanaged.passUnretained(source).toOpaque(),
              sender.draggingSourceOperationMask.contains(.copy) else { return nil }
        let point = window.convertPoint(toScreen: sender.draggingLocation)
        guard NSWindow.windowNumber(at: point, belowWindowWithWindowNumber: window.windowNumber) == target.number
        else { return nil }
        return point
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        draggingUpdated(sender)
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard location(sender) != nil else {
            chip.isHidden = true
            return []
        }
        // Leave room for the full-sized card being dragged.
        let point = convert(sender.draggingLocation, from: nil)
        let x = min(max(6, point.x - chip.frame.width / 2), bounds.width - chip.frame.width - 6)
        let y = point.y + 170 < bounds.height ? point.y + 136 : max(6, point.y - 164)
        chip.setFrameOrigin(NSPoint(x: x, y: y))
        chip.isHidden = false
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) { chip.isHidden = true }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { location(sender) != nil }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard let point = location(sender), let receiver else { return false }
        return receiver.commit(target, point)
    }
}

private final class DingTalkDrop {
    let source: UnsafeMutableRawPointer
    private var panels: [NSPanel] = []
    private let top: CGFloat
    private(set) var drop: (DropWindow, CGPoint)?

    init(source: UnsafeMutableRawPointer, targets: [DropWindow], top: CGFloat) {
        self.source = source
        self.top = top
        // AppKit resolves the destination BEFORE the first moved callback.
        // Pre-position each receiver directly above its own window so even
        // a one-event drag works, without covering apps in front of it.
        for target in targets {
            let b = target.bounds
            let frame = NSRect(x: b.minX, y: top - b.maxY, width: b.width, height: b.height)
            let panel = NSPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel],
                                backing: .buffered, defer: false)
            panel.isReleasedWhenClosed = false
            panel.hidesOnDeactivate = false
            panel.level = .normal
            panel.collectionBehavior = [.transient, .fullScreenAuxiliary, .ignoresCycle]
            panel.animationBehavior = .none
            panel.isOpaque = false
            panel.backgroundColor = .clear
            panel.hasShadow = false
            let view = DropView(target, receiver: self)
            panel.contentView = view
            view.registerForDraggedTypes([.string, .html, .rtf, .URL])
            panel.order(.above, relativeTo: target.number)
            panels.append(panel)
        }
    }

    func commit(_ shown: DropWindow, _ point: NSPoint) -> Bool {
        let location = CGPoint(x: point.x, y: top - point.y)
        guard drop == nil, shown.bounds.contains(location),
              DropWindow.visible().contains(where: {
                  $0.number == shown.number && $0.pid == shown.pid && $0.bounds == shown.bounds
              }) else { return false }
        drop = (shown, location)
        return true
    }

    func close() {
        for panel in panels {
            panel.orderOut(nil)
            panel.close()
        }
        panels.removeAll()
    }
}

@_cdecl("ggg_ding_begin")
public func dingBegin(_ source: UnsafeMutableRawPointer) -> UnsafeMutableRawPointer? {
    let targets = DropWindow.visible()
    guard !targets.isEmpty, let top = NSScreen.screens.first?.frame.maxY else { return nil }
    return Unmanaged.passRetained(DingTalkDrop(source: source, targets: targets, top: top)).toOpaque()
}

@_cdecl("ggg_ding_end")
public func dingEnd(_ raw: UnsafeMutableRawPointer, _ number: UnsafeMutablePointer<Int32>,
                    _ x: UnsafeMutablePointer<Double>, _ y: UnsafeMutablePointer<Double>) -> Int32 {
    let receiver = Unmanaged<DingTalkDrop>.fromOpaque(raw).takeRetainedValue()
    receiver.close()
    guard let (target, location) = receiver.drop, let id = Int32(exactly: target.number) else { return 0 }
    number.pointee = id
    x.pointee = location.x
    y.pointee = location.y
    return target.pid
}

// Check structural accessibility information only. Do not read chat text,
// window titles, selected text or the contents of the current editor.
private enum InspectionError: Error { case unavailable }

// A timeout or stale element must never masquerade as a custom Qt view.
private func check(_ status: AXError) throws {
    switch status {
    case .success, .noValue, .attributeUnsupported, .notImplemented: return
    default: throw InspectionError.unavailable
    }
}

private func attribute(_ element: AXUIElement, _ name: String) throws -> CFTypeRef? {
    AXUIElementSetMessagingTimeout(element, 0.08)
    var result: CFTypeRef?
    try check(AXUIElementCopyAttributeValue(element, name as CFString, &result))
    return result
}

private func child(_ element: AXUIElement, _ name: String) throws -> AXUIElement? {
    guard let item = try attribute(element, name), CFGetTypeID(item) == AXUIElementGetTypeID() else { return nil }
    return (item as! AXUIElement)
}

private func frameOf(_ element: AXUIElement) throws -> CGRect? {
    guard let position = try attribute(element, kAXPositionAttribute),
          let size = try attribute(element, kAXSizeAttribute),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var extent = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &extent),
          extent.width > 0, extent.height > 0 else { return nil }
    return CGRect(origin: origin, size: extent)
}

enum DingElement {
    case editor, opaque, blocked
    static func classify(_ role: String?, _ subrole: String?) -> Self {
        if ["AXSecureTextField", "AXSearchField"].contains(subrole ?? "") { return .blocked }
        switch role {
        case "AXTextArea", "AXTextField": return .editor
        case "AXUnknown", "AXWindow", "AXApplication", "AXWebArea", "AXGroup",
             "AXSplitGroup", "AXScrollArea", "AXLayoutArea": return .opaque
        default: return .blocked
        }
    }
    static func inspect(_ element: AXUIElement) throws -> Self {
        let role = try attribute(element, kAXRoleAttribute) as? String
        let subrole = try role == "AXTextField" ? attribute(element, kAXSubroleAttribute) as? String : nil
        return classify(role, subrole)
    }
}

// Static placeholder text and formatting groups may be inside an editor.
// Never cross a link, button or other actionable control looking for it.
private func resolve(_ element: AXUIElement) throws -> AXUIElement {
    var node = element
    for _ in 0..<4 {
        let role = try attribute(node, kAXRoleAttribute) as? String
        guard ["AXStaticText", "AXGroup", "AXScrollArea"].contains(role ?? ""),
              let parent = try child(node, kAXParentAttribute) else { break }
        if try DingElement.inspect(parent) == .editor { return parent }
        node = parent
    }
    return element
}

private func canInsert(_ target: DropWindow, _ point: CGPoint, _ focus: Bool) throws -> Bool {
    let app = AXUIElementCreateApplication(target.pid)
    AXUIElementSetMessagingTimeout(app, 0.08)
    if let window = try child(app, kAXFocusedWindowAttribute), let frame = try frameOf(window) {
        guard frame.contains(point), abs(frame.midX - target.bounds.midX) < 8,
              abs(frame.midY - target.bounds.midY) < 8 else { return false }
    }
    var found: AXUIElement?
    try check(AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &found))
    let hit = try found.map(resolve)
    let kind = try hit.map(DingElement.inspect)
    guard kind != .blocked else { return false }
    if let hit, kind == .editor, focus {
        // Setting focus cannot press a link, attachment or Send button.
        _ = AXUIElementSetAttributeValue(hit, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    }
    if let active = try child(app, kAXFocusedUIElementAttribute) {
        switch try DingElement.inspect(active) {
        case .blocked: return false
        case .editor:
            if let hit, CFEqual(hit, active) { return true }
            return try frameOf(active)?.contains(point) == true
        case .opaque:
            if let frame = try frameOf(active), !frame.contains(point) { return false }
        }
    }
    // Qt can expose only a container. Only accept a positive hit on that
    // container, keeping its existing keyboard focus. No synthesized clicks.
    return kind == .opaque
}

@_cdecl("ggg_ding_editor")
public func dingEditor(_ pid: Int32, _ number: Int32, _ x: Double, _ y: Double, _ focus: Bool) -> Bool {
    autoreleasepool {
        let point = CGPoint(x: x, y: y)
        guard AXIsProcessTrusted(), NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
              let target = DropWindow.visible().first(where: { $0.pid == pid }),
              target.number == Int(number), target.bounds.contains(point)
        else { return false }
        return (try? canInsert(target, point, focus)) == true
    }
}
