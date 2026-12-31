// Two disposable, independently signed app versions share this synthetic
// service. No GGGclip database, user model, or TCC permission is accessed.
import AppKit
import Security

@main struct UpgradeFixture {
    @MainActor static func main() {
        let service = Bundle.main.bundleIdentifier!
        precondition(service.hasPrefix("test.invalid.gggclip."))
        let account = "test.account"
        let value = "upgrade-test-only"
        precondition(SecKeychainSetUserInteractionAllowed(false) == 0)
        let mode = CommandLine.arguments.dropFirst().first ?? ""
        if mode == "write" {
            let result = SecKeychainAddGenericPassword(
                nil, UInt32(service.utf8.count), service,
                UInt32(account.utf8.count), account, UInt32(value.utf8.count), value, nil)
            guard result == 0 else { exit(2) }
            return
        }
        if mode == "read" || mode == "remove" {
            var size: UInt32 = 0
            var bytes: UnsafeMutableRawPointer?
            var item: SecKeychainItem?
            let result = SecKeychainFindGenericPassword(
                nil, UInt32(service.utf8.count), service,
                UInt32(account.utf8.count), account, &size, &bytes, &item)
            guard result == 0, let bytes, let item else { exit(3) }
            defer { SecKeychainItemFreeContent(nil, bytes) }
            guard Data(bytes: bytes, count: Int(size)) == Data(value.utf8) else { exit(4) }
            if mode == "remove" && SecKeychainItemDelete(item) != 0 { exit(5) }
            return
        }
        if mode == "strokes" {
            precondition(ShortcutStroke.keyboard(9, [.command, .shift]) == "Shift+Command+KeyV")
            precondition(ShortcutStroke.keyboard(48, [.control, .shift]) == "Control+Shift+Tab")
            precondition(ShortcutStroke.keyboard(0, [.shift]) == nil)
            precondition(ShortcutStroke.mouse(1, [], held: nil) == nil)
            precondition(ShortcutStroke.mouse(3, [.option], held: 9) == "Alt+KeyV+Mouse3")
            for button in 2...4 {
                let cg = CGEvent(
                    mouseEventSource: nil, mouseType: .otherMouseDown,
                    mouseCursorPosition: .zero, mouseButton: CGMouseButton(rawValue: UInt32(button))!)!
                cg.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button))
                let native = NSEvent(cgEvent: cg)!
                precondition(ShortcutStroke.mouse(native.buttonNumber, [], held: nil) == "Mouse\(button)")
            }
            return
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        // In case a test fails this windowless process also exits by itself.
        DispatchQueue.main.asyncAfter(deadline: .now() + 20) { app.terminate(nil) }
        app.run()
    }
}
