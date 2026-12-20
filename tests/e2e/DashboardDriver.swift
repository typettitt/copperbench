import SwiftUI
import AppKit

// Locate SwiftUI controls by their actual layout, even on different display scales.
private var frames = [String: CGRect]()
extension View {
    func testFrame(_ key: String) -> some View {
        background(GeometryReader { proxy in
            Color.clear.onChange(of: proxy.frame(in: .named("dashboard")), initial: true) { _, frame in
                frames[key] = frame
            }
        })
    }
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

@main
struct DashboardDriver {
    @MainActor static func main() {
        guard script.path.contains("CopperBenchTests.app/Contents/Resources/"),
              let home = ProcessInfo.processInfo.environment["COPPERBENCH_TEST_HOME"] else { exit(2) }
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        app.finishLaunching()
        let model = Model()
        let suite = "CopperBenchTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let view = NSHostingView(rootView: Dashboard(m: model).coordinateSpace(name:"dashboard").defaultAppStorage(defaults))
        let window = NSWindow(contentRect: NSRect(x:0,y:0,width:974,height:724),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = view
        window.alphaValue = 0
        window.orderFrontRegardless()
        func pump(_ seconds: Double = 0.08) {
            RunLoop.main.run(until: Date().addingTimeInterval(seconds))
        }
        func wait(_ name: String, _ condition: () -> Bool) {
            let end = Date().addingTimeInterval(8)
            while !condition() {
                if Date() > end { fail("Timeout at \(name) · \(model.status) · \(model.detail) · \(frames)") }
                pump(0.02)
            }
            pump()
        }
        func click(_ key: String) {
            wait(key) { frames[key] != nil }
            let rect = frames[key]!
            let point = view.convert(NSPoint(x:rect.midX, y:rect.midY), to:nil)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with:type, location:point, modifierFlags:[],
                    timestamp:ProcessInfo.processInfo.systemUptime, windowNumber:window.windowNumber,
                    context:nil, eventNumber:1, clickCount:1, pressure:1)!
                window.sendEvent(event)
            }
            pump()
        }
        func fields(_ v: NSView) -> [NSTextField] {
            if let field = v as? NSTextField, field.isEditable { return [field] }
            return v.subviews.flatMap(fields)
        }
        func fill(_ placeholder: String, _ value: String) {
            guard let field = fields(view).first(where: { $0.placeholderString == placeholder }) else {
                fail("Missing \(placeholder) fields \(fields(view).map { $0.placeholderString })")
            }
            field.selectText(nil)
            guard let editor = field.currentEditor() as? NSTextView else { fail("No editor") }
            editor.insertText(value, replacementRange:NSRange(location:0,length:editor.string.utf16.count))
            window.makeFirstResponder(nil)
            pump()
        }
        let scenario = CommandLine.arguments[1]
        func require(_ ok: Bool, _ description: String) {
            if !ok { fail("\(description) · \(model.status) · \(model.result)") }
        }
        if scenario == "offline" {
            wait("offline probe") { FileManager.default.fileExists(atPath: home + "/calls.jsonl") && !model.polling }
            require(model.current == nil && model.history.isEmpty, "Expected empty state")
            fill("Office jack 01", "No port")
            click("run")
            require(!model.busy && model.status == "READY", "Ran without hardware")
            return
        }
        wait("probe") { model.selected == "en7" }
        if scenario == "reopen" {
            wait("restore") { model.selectedRow == 0 }
            require(model.result["cable"] == "Desk" && model.samples.count == 50, "Failed to restore trace")
            return
        }
        click("run")
        require(!model.busy && model.status == "READY", "Ran without a label")
        fill("Office jack 01", "Desk")
        click("full")
        fill("IPv4 address", "10.42.0.999")
        click("run")
        require(!model.busy && model.status == "READY", "Ran with invalid IPv4")
        fill("IPv4 address", "10.42.0.2")
        click("run")
        wait("start") { model.busy }
        if scenario == "cancel" {
            wait("child") { FileManager.default.fileExists(atPath: home + "/holding") }
            click("run")
            wait("cancel") { !model.busy }
            require(model.status == "CANCELLED" && model.history.isEmpty && model.samples.isEmpty,
                    "Cancellation left a result")
            return
        }
        wait("saved") { !model.busy && model.history.count == 1 }
        require(model.status == scenario && model.result["mode"] == "Full", "Unexpected verdict")
        require(model.label.isEmpty && model.selectedRow == 0 && !model.historyError, "History selection")
        var saved = model.history[0]
        saved.removeValue(forKey:"trace")
        require(model.result == saved, "Saved result differs from live result")
        guard scenario == "PASS" else { return }
        require(model.samples.count == 50 && model.result["download_mbps"] == "940.0", "Full metrics")
        click("quick")
        fill("Office jack 01", "Closet · " + String(repeating:"長", count:100))
        click("run")
        wait("second result") { !model.busy && model.history.count == 2 }
        require(model.result["mode"] == "Quick" && model.result["upload_mbps"] == "", "Stale speed")
        fill("Search tests", "desk")
        click("history-1")
        wait("selected older run") { model.selectedRow == 1 }
        require(model.result["cable"] == "Desk" && model.samples.count == 50, "Wrong search result")
    }
}
