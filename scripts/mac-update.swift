// Only used for the explicit local update command. Never force quit, reset
// privacy grants, or launch a second instance over an unsaved preview.
import AppKit
import Security

func fail(_ reason: String) -> Never {
    FileHandle.standardError.write(Data((reason + "\n").utf8))
    exit(1)
}

func waitFor(_ seconds: Double, condition: () -> Bool) -> Bool {
    let end = Date().addingTimeInterval(seconds)
    repeat {
        if condition() { return true }
        RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    } while Date() < end
    return condition()
}

let args = CommandLine.arguments
guard args.count == 4 else { fail("更新参数无效") }
let destination = URL(fileURLWithPath: args[3], isDirectory: true).standardizedFileURL
let identifier = args[2]
func instances() -> [NSRunningApplication] {
    NSRunningApplication.runningApplications(withBundleIdentifier: identifier).filter { !$0.isTerminated }
}

switch args[1] {
case "stop":
    let old = instances()
    guard old.count <= 1 else { fail("请先从菜单栏退出重复运行的 GGGclip。") }
    if let running = old.first {
        guard running.terminate(), waitFor(30, condition: { instances().isEmpty }) else {
            fail("旧版尚未退出。请先处理未保存的内容，原应用没有被替换。")
        }
    }
case "swap":
    let source = URL(fileURLWithPath: args[2], isDirectory: true)
    guard let id = Bundle(url: source)?.bundleIdentifier,
        NSRunningApplication.runningApplications(withBundleIdentifier: id).isEmpty
    else {
        fail("应用仍在运行，已取消替换。")
    }
    let flags = FileManager.default.fileExists(atPath: destination.path) ? RENAME_SWAP : RENAME_EXCL
    guard renamex_np(source.path, destination.path, UInt32(flags)) == 0 else {
        fail("无法在原位置更新应用。请检查应用程序目录的写入权限。")
    }
case "start":
    var launched: NSRunningApplication?
    var done = false
    NSWorkspace.shared.openApplication(at: destination, configuration: NSWorkspace.OpenConfiguration()) { app, _ in
        launched = app
        done = true
    }
    guard waitFor(20, condition: { done }), let app = launched,
        waitFor(20, condition: { app.isFinishedLaunching || app.isTerminated }),
        !app.isTerminated, app.bundleIdentifier == identifier,
        app.bundleURL?.resolvingSymlinksInPath().path == destination.resolvingSymlinksInPath().path
    else {
        fail("未能从原安装位置启动新版。")
    }
    let attributes = [kSecGuestAttributePid as String: NSNumber(value: app.processIdentifier)]
    var running: SecCode?
    guard SecCodeCopyGuestWithAttributes(nil, attributes as CFDictionary, [], &running) == errSecSuccess,
        let running, SecCodeCheckValidity(running, [], nil) == errSecSuccess
    else {
        fail("运行的进程与刚安装的程序不匹配，请退出后从应用程序目录重新启动。")
    }
default: fail("未知更新操作")
}
