import AppKit
import Quartz

// The system panel asks the key window's responder chain for its data source.
// Keep the controller scoped to the file preview, without replacing Tauri's delegate.
private final class FileQuickLook: NSResponder, QLPreviewPanelDataSource {
    static let shared = FileQuickLook()
    private weak var owner: NSWindow?
    private var item: NSURL?

    func show(_ url: URL, in window: NSWindow) -> Bool {
        guard window.isKeyWindow, let panel = QLPreviewPanel.shared() else { return false }
        if owner !== window {
            detach()
            owner = window
            nextResponder = window.nextResponder
            window.nextResponder = self
            NotificationCenter.default.addObserver(
                self, selector: #selector(willClose(_:)),
                name: NSWindow.willCloseNotification, object: window)
        }
        item = url as NSURL
        panel.updateController()
        panel.makeKeyAndOrderFront(nil)
        guard panel.currentController as? FileQuickLook === self else {
            detach()
            return false
        }
        panel.reloadData()
        return true
    }

    @objc private func willClose(_ note: Notification) { detach() }

    private func detach() {
        if let owner {
            NotificationCenter.default.removeObserver(self, name: NSWindow.willCloseNotification, object: owner)
            if owner.nextResponder === self { owner.nextResponder = nextResponder }
        }
        owner = nil
        nextResponder = nil
        item = nil
        if QLPreviewPanel.sharedPreviewPanelExists(), let panel = QLPreviewPanel.shared(),
            panel.currentController as? FileQuickLook === self
        {
            panel.orderOut(nil)
            panel.updateController()
        }
    }

    override func acceptsPreviewPanelControl(_ panel: QLPreviewPanel!) -> Bool { item != nil }

    override func beginPreviewPanelControl(_ panel: QLPreviewPanel!) { panel.dataSource = self }

    override func endPreviewPanelControl(_ panel: QLPreviewPanel!) { panel.dataSource = nil }

    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int { item == nil ? 0 : 1 }

    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> QLPreviewItem! {
        index == 0 ? item : nil
    }
}

@MainActor
@_cdecl("ggg_quick_look")
public func quickLook(_ raw: UnsafeMutableRawPointer, _ path: UnsafePointer<CChar>) -> Bool {
    let window = Unmanaged<NSWindow>.fromOpaque(raw).takeUnretainedValue()
    let url = URL(fileURLWithPath: String(cString: path))
    return FileQuickLook.shared.show(url, in: window)
}
