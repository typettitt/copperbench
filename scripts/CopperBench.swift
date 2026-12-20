import Network
import SwiftUI
import AppKit

typealias Row = [String:String]
struct Port: Codable, Identifiable {
    var dev, name: String
    var speed: Int
    var id: String { dev }
}

let base = FileManager.default.homeDirectoryForCurrentUser
let script = Bundle.main.url(forResource: "cable_test", withExtension: "py") ??
    URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("cable_test.py")

func python(_ args: [String], started: ((Process) -> Void)? = nil, event: ((String) -> Void)? = nil) -> Data {
    let proc = Process(), pipe = Pipe()
    proc.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    proc.arguments = ["-u", script.path] + args
    proc.standardOutput = pipe
    proc.standardError = pipe
    var env = ProcessInfo.processInfo.environment
    env["PATH"] = "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    proc.environment = env
    do { try proc.run() } catch { return Data() }
    started?(proc)
    var output = Data(), pending = Data()
    while true {
        let chunk = pipe.fileHandleForReading.availableData
        if chunk.isEmpty { break }
        output.append(chunk)
        guard let event = event else { continue }
        pending.append(chunk)
        while let i = pending.firstIndex(of: 10) {
            event(String(decoding: pending[..<i], as: UTF8.self))
            pending.removeSubrange(...i)
        }
    }
    proc.waitUntilExit()
    return output
}

func tone(_ status: String) -> Color {
    switch status {
    case "PASS": return ink
    case "CHECK": return Color(red:1,green:0.46,blue:0.48)
    case "LIMITED", "REVIEW", "INCONCLUSIVE": return amber
    default: return sky
    }
}
final class Model: ObservableObject {
    @Published var ports = [Port]()
    @Published var selected = ""
    @Published var status = "READY"
    @Published var detail = "Connect a cable and enter a label."
    @Published var result = Row()
    @Published var history = [Row]()
    @Published var samples = [Double]()
    @Published var busy = false
    @Published var label = ""
    @Published var phase = 0
    @Published var selectedRow: Int?
    @Published var historyError = false
    var polling = false
    var current: Port? { ports.first { $0.dev == selected } }
    func refresh() {
        DispatchQueue.global().async {
            let rows = try? JSONDecoder().decode([Row].self, from: python(["--history"]))
            DispatchQueue.main.async {
                self.historyError = rows == nil
                if let rows {
                    self.history = rows
                    if self.status == "READY", let first = rows.first { self.show(first, index: 0) }
                    if self.phase == 4 && self.selectedRow == nil {
                        self.selectedRow = rows.firstIndex { $0["time"] == self.result["time"] && $0["cable"] == self.result["cable"] }
                    }
                }
             }
        }
    }
    func poll() {
        if busy || polling { return }
        polling = true
        DispatchQueue.global().async {
            let found = try? JSONDecoder().decode([Port].self, from: python(["--probe"]))
            DispatchQueue.main.async {
                self.polling = false
                guard let found = found, !self.busy else { return }
                self.ports = found
                if self.current == nil {
                    self.selected = (found.first { $0.speed > 0 } ?? found.first)?.dev ?? ""
                }
            }
        }
    }

    func show(_ row: Row, index: Int) {
        guard !busy else { return }
        selectedRow = index
        result = row
        status = row["status"] ?? "SAVED"
        detail = row["reason"] ?? ""
        samples = (row["trace"] ?? "").split(separator: ",").compactMap { Double($0) }.filter { $0.isFinite && $0 >= 0 }
    }

    private var process: Process?
    @Published var cancelling = false
    func cancel() {
        guard busy, !cancelling else { return }
        cancelling = true
        if let process, process.isRunning { process.terminate() }
    }

    func start(_ full: Bool, _ host: String, target: Int, peer: Int, reference: String) {
        guard !busy, let port = current else { return }
        let name = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        selectedRow = nil
        result = ["cable": name]
        samples = []
        phase = 0
        busy = true; status = "TESTING"; detail = "Checking the link and waiting for a LAN address…"
        var options = ["--target",String(target),"--events","--interface",port.dev,"--once=" + name] + (full ? ["--server",host] : [])
        if full && peer > 0 { options += ["--peer-mbps", String(peer)] }
        if full && !reference.isEmpty { options += ["--reference", reference] }
        let args = options
        DispatchQueue.global().async {
            let data = python(args, started: { proc in
                DispatchQueue.main.async {
                    self.process = proc
                    if self.cancelling && proc.isRunning { proc.terminate() }
                }
            }) { line in
                guard line.first == "{",
                      let event = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String:Any],
                      let step = event["event"] as? String, let raw = event["data"] as? [String:Any] else { return }
                DispatchQueue.main.async {
                    if step == "samples" { self.samples = raw["values"] as? [Double] ?? []; return }
                    self.result = raw.mapValues { String(describing: $0) }
                    switch step {
                    case "ping": self.phase = 1; self.detail = "50 pings to your router. Gently move each plug."
                    case "upload": self.phase = 2; self.detail = "Sending data to the LAN server for 5 seconds…"
                    case "download": self.phase = 3; self.detail = "Receiving data from the LAN server for 5 seconds…"
                    case "done":
                        self.phase = 4; self.status = self.result["status"] ?? "CHECK"
                        self.detail = self.result["reason"] ?? ""
                        self.label = ""; self.refresh()
                    default: break
                    }
                }
            }
            DispatchQueue.main.async {
                self.busy = false
                self.process = nil
                defer { self.cancelling = false }
                if self.cancelling && self.phase != 4 {
                    self.status = "CANCELLED"
                    self.detail = "Test stopped."
                    self.result = [:]
                    self.samples = []
                } else if self.phase != 4 {
                    self.status = "INCONCLUSIVE"
                    self.detail = String(decoding:data, as:UTF8.self).split(separator:"\n").last.map(String.init) ?? "Check the adapter and server address."
                }
            }
        }
    }
}

private let ink = Color(red:0.29, green:0.95, blue:0.78)
private let sky = Color(red:0.36, green:0.73, blue:1)
private let amber = Color(red:1, green:0.76, blue:0.36)
private let muted = Color(red:0.67, green:0.74, blue:0.82)
private let navy = Color(red:0.036, green:0.064, blue:0.105)
private let panel = Color(red:0.074, green:0.112, blue:0.164)
private let edge = Color.white.opacity(0.12)
private let small = Font.system(size:12, weight:.medium)


extension View {
    func surface(_ fill: Color = panel, border: Color = edge, radius: CGFloat = 14) -> some View {
        background(fill, in: RoundedRectangle(cornerRadius:radius))
            .overlay(RoundedRectangle(cornerRadius:radius).strokeBorder(border).allowsHitTesting(false))
    }
}

struct Dial: View {
    var upload: Bool
    var reading: String
    var limit: Double
    var tint: Color { upload ? sky : ink }
    var title: String { upload ? "Upload" : "Download" }

    var body: some View {
        ZStack {
            Canvas { ctx, size in
                let center = CGPoint(x:size.width / 2, y:101)
                let fraction = (Double(reading) ?? 0) / limit
                func point(_ ratio:Double, _ radius:Double) -> CGPoint {
                    let a = (150 + 240 * ratio) * Double.pi / 180
                    return CGPoint(x:center.x + radius * cos(a), y:center.y + radius * sin(a))
                }
                func mark(_ ratio:Double, _ r1:Double, _ r2:Double, _ color:Color, _ width:Double) {
                    var p = Path()
                    p.move(to:point(ratio,r1))
                    p.addLine(to:point(ratio,r2))
                    ctx.stroke(p, with:.color(color), lineWidth:width)
                }
                for i in 0..<80 {
                    let ratio = (Double(i)+0.5)/80
                    mark(ratio, 78, 93, ratio <= fraction ? tint.opacity(0.56 + 0.44 * ratio) : .white.opacity(0.13), 3)
                }
                for i in 0...20 {
                    mark(Double(i)/20, 69, i%5 == 0 ? 61 : 66, muted.opacity(0.65), 1)
                }
                if fraction > 0 {
                    mark(min(fraction,1), 75, 97, .white, 2)
                }
            }.accessibilityHidden(true)
            VStack(spacing:2) {
                Label(title, systemImage:upload ? "arrow.up.circle.fill" : "arrow.down.circle.fill")
                    .font(.headline).foregroundStyle(tint)
                Text(reading).font(.system(size:38,weight:.semibold,design:.rounded).monospacedDigit())
                    .lineLimit(1).minimumScaleFactor(0.6).frame(width:136)
                Text("Mbps").font(small).foregroundStyle(muted)
            }.offset(y:9)
            HStack {
                Text("0")
                Spacer()
                Text(String(Int(limit)))
            }.font(.system(size:12,design:.monospaced)).foregroundStyle(muted)
                .frame(width:156).offset(y:77).accessibilityHidden(true)
        }
        .frame(maxWidth:.infinity).frame(height:178)
        .background(RadialGradient(colors:[tint.opacity(0.075),.clear],center:.center,startRadius:6,endRadius:132))
        .accessibilityElement(children:.combine)
    }
}

struct Trace: View {
    var samples: [Double]
    var body: some View {
        Canvas { ctx, size in
            let top = max(1, (samples.max() ?? 1) * 1.12)
            for i in 0...3 {
                let y = CGFloat(i)*size.height/3
                ctx.fill(Path(CGRect(x:0,y:y,width:size.width,height:1)), with:.color(edge))
            }
            var line = Path()
            for (i,v) in samples.enumerated() {
                let point = CGPoint(x:Double(i)*size.width/Double(max(49,samples.count-1)),y:size.height*(1-v/top))
                if i == 0 { line.move(to:point) } else { line.addLine(to:point) }
            }
            ctx.stroke(line,with:.color(ink),lineWidth:1.6)
            if let last = line.currentPoint {
                line.addLine(to:CGPoint(x:last.x,y:size.height))
                line.addLine(to:CGPoint(x:0,y:size.height))
                line.closeSubpath()
                ctx.fill(line,with:.color(ink.opacity(0.12)))
            }
        }.accessibilityLabel("Router latency in milliseconds, \(samples.count) replies")
    }
}

struct Dashboard: View {
    @StateObject var m = Model()
    @AppStorage("fullTest") var full = false
    @AppStorage("server") var host = ""
    @AppStorage("targetMbps") var target = 1000
    @State var peer = 0
    @State var reference = ""
    @State var settings = false
    let rates = [100, 1000, 2500, 5000, 10000]
    var references: [Row] {
        m.history.filter { row in
            row["status"] == "PASS" && row["mode"] == "Full" &&
            row["device"] == m.selected && row["adapter"] == m.current?.name &&
            row["target_mbps"] == String(target) && row["server"] == host &&
            row["peer_mbps"] == (peer == 0 ? "" : String(peer))
        }
    }
    var testSettings: some View {
        Form {
            Picker("Expected link", selection: $target) {
                ForEach(rates, id: \.self) { Text("\(String($0)) Mbps").tag($0) }
            }
            if full {
                Picker("Server link", selection: $peer) {
                    Text("Unknown").tag(0)
                    ForEach(rates, id: \.self) { Text("\(String($0)) Mbps").tag($0) }
                }
                Picker("Reference", selection: $reference) {
                    Text("None").tag("")
                    ForEach(references, id: \.self) { row in
                        Text((row["cable"] ?? "") + " · " + date(row)).tag(row["time"] ?? "")
                    }
                }
                Text("TCP minimum per direction is 80% of target or 90% of a matching Full pass, whichever is higher.")
                    .font(small).fixedSize(horizontal:false, vertical:true)
            }
        }.padding().frame(width:340)
    }
    @State var query = ""
    @FocusState var focused: Bool
    let timer = Timer.publish(every: 2, on: .main, in: .common).autoconnect()
    var speed: Int { m.current?.speed ?? 0 }
    var valid: Bool {
        !m.busy && m.current != nil && !m.label.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty
            && (!full || IPv4Address(host) != nil)
    }
    var body: some View {
        HStack(spacing:0) {
            setup.frame(width:264).background(panel)
            Divider()
            VStack(spacing:14) {
                summary
                readings
                history
            }.padding(18)
        }.frame(minWidth:864,minHeight:644)
        .background(navy).preferredColorScheme(.dark).tint(ink)
        .onAppear { m.poll(); m.refresh(); focused = true }
        .onChange(of: host) { _, _ in peer = 0 }
        .onChange(of: references) { _, rows in
            if !rows.contains(where: { $0["time"] == reference }) { reference = "" }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in m.cancel() }
        .onReceive(timer) { _ in m.poll() }
        .onChange(of:m.busy) { _, busy in if !busy { focused = true } }
    }

    var setup: some View {
        VStack(alignment:.leading,spacing:12) {
            HStack(spacing:10) {
                Image(systemName:"cable.connector").font(.system(size:23,weight:.semibold))
                    .foregroundStyle(navy).frame(width:38,height:38).background(ink.gradient,in:RoundedRectangle(cornerRadius:11))
                    .accessibilityHidden(true)
                Text("CopperBench").font(.system(size:23,weight:.bold,design:.rounded))
            }
            Divider()
            VStack(alignment:.leading,spacing:8) {
                HStack {
                    Text("Ethernet adapter").font(.headline)
                    Spacer()
                    Circle().fill(speed >= target ? ink : amber).frame(width:7,height:7)
                    Text(speed > 0 ? "\(String(speed)) Mbps" : "No link").font(small).foregroundStyle(speed >= target ? ink : amber)
                }
                Picker("Adapter",selection:$m.selected) {
                    if m.ports.isEmpty { Text("No adapter").tag("") }
                    ForEach(m.ports) { p in Text("\(p.name) · \(p.dev)").tag(p.dev) }
                }.labelsHidden().controlSize(.large).frame(maxWidth:.infinity).disabled(m.ports.isEmpty || m.busy)
            }
            VStack(alignment:.leading,spacing:8) {
                Text("Cable label").font(.headline)
                TextField("Office jack 01",text:$m.label).focused($focused)
                    .accessibilityLabel("Cable label").textFieldStyle(.roundedBorder).controlSize(.large)
            }.disabled(m.busy)
            VStack(alignment:.leading,spacing:8) {
                HStack {
                    Text("Test mode").font(.headline)
                    Spacer()
                    Button { settings = true } label: {
                        Label("\(String(target)) Mbps", systemImage:"slider.horizontal.3")
                    }.popover(isPresented:$settings) { testSettings }
                    .help("Expected link, server speed and reference run")
                }
                mode(true)
                mode(false)
            }.disabled(m.busy)
            if full {
                VStack(alignment:.leading,spacing:8) {
                    Text("iPerf3 server").font(.headline)
                    TextField("IPv4 address",text:$host).accessibilityLabel("Server IPv4 address")
                        .font(.body.monospaced()).textFieldStyle(.roundedBorder).controlSize(.large)
                    if host.isEmpty { Text("Enter the address of an iPerf3 server on this Ethernet subnet.").font(small).foregroundStyle(muted).fixedSize(horizontal:false, vertical:true) }
                    else if IPv4Address(host) == nil { Text("Enter a valid IPv4 address.").font(small).foregroundStyle(amber) }
                }.disabled(m.busy)
            }
            Spacer(minLength:0)
            VStack(alignment:.leading,spacing:10) {
                Text(instruction).font(small).foregroundStyle(muted).fixedSize(horizontal:false,vertical:true)
                Button {
                    query = ""
                    if m.busy { m.cancel() }
                    else { m.start(full,host,target:target,peer:peer,reference:reference) }
                } label: {
                    Label(m.busy ? "Cancel" : "Run test",systemImage:m.busy ? "stop.fill" : "play.fill")
                        .font(.system(size:15,weight:.bold)).foregroundStyle(navy)
                        .frame(maxWidth:.infinity).frame(height:44)
                        .background(ink.opacity(valid ? 1 : 0.55),in:RoundedRectangle(cornerRadius:10))
                }.buttonStyle(.plain).keyboardShortcut(.defaultAction).disabled(m.busy ? m.cancelling : !valid)
                #if COPPERBENCH_E2E
                .testFrame("run")
                #endif
            }
        }.padding(18)
    }
    var instruction: String {
        if m.busy { return "Keep the cable connected until the test finishes." }
        if m.current == nil { return "Connect a USB or Thunderbolt Ethernet adapter." }
        if speed == 0 { return "Connect both ends of the cable. The test can wait for a link." }
        if full && peer > 0 && peer < target { return "Server link is below target. Full results will be limited." }
        if full && !reference.isEmpty { return "Comparing with your selected reference run." }
        return full ? "TCP minimum \(String(target * 4 / 5)) Mbps each way. Check server speed in test settings." : "Use Full to check transfer speeds."
    }
    func mode(_ extended:Bool) -> some View {
        let chosen = full == extended
        return Button { full = extended } label: {
            HStack(spacing:9) {
                Image(systemName:chosen ? "checkmark.circle.fill" : "circle").foregroundStyle(chosen ? ink : muted)
                    .accessibilityHidden(true)
                VStack(alignment:.leading,spacing:3) {
                    HStack {
                        Text(extended ? "Full" : "Quick").font(.headline)
                        Spacer()
                        Text(extended ? "~22 s" : "~10 s").font(small).foregroundStyle(muted)
                    }
                    Text(extended ? "Quick checks + speed" : "Link, loss and latency").font(small).foregroundStyle(muted)
                }
            }.padding(10).surface(chosen ? ink.opacity(0.09) : navy.opacity(0.5),border:chosen ? ink.opacity(0.7) : edge,radius:10)
        }.buttonStyle(.plain).accessibilityAddTraits(chosen ? .isSelected : [])
        #if COPPERBENCH_E2E
        .testFrame(extended ? "full" : "quick")
        #endif
    }
    func value(_ key:String) -> String {
        guard let v = m.result[key], !v.isEmpty else { return "—" }
        return v
    }
    func date(_ row:Row) -> String {
        guard let d = ISO8601DateFormatter().date(from:row["time"] ?? "") else { return row["time"] ?? "" }
        return d.formatted(date:.abbreviated,time:.shortened)
    }
    var context: String {
        if m.busy { return "LIVE TEST   /   " + ["LINK","PING","UPLOAD","DOWNLOAD","DONE"][m.phase] }
        if m.result["time"] == nil { return m.status == "READY" ? "TEST RESULTS" : "UNSAVED TEST" }
        let source = m.selectedRow == 0 ? "LATEST RESULT" : "SAVED RESULT"
        let server = m.result["server"] ?? ""
        let mode = (server.isEmpty ? "Quick" : "Full · " + server) +
            (value("target_mbps") == "—" ? "" : " · " + value("target_mbps") + " Mbps target")
        return "\(source)    /    \(date(m.result))    /    \(mode)"
    }
    var summary: some View {
        VStack(alignment:.leading,spacing:5) {
            Text(context).font(.system(size:12,weight:.medium,design:.monospaced)).foregroundStyle(muted).lineLimit(1)
            HStack {
                let name = m.result["cable"] ?? (m.busy ? m.label : "No tests yet")
                Text(name).font(.system(size:24,weight:.bold)).lineLimit(1).help(name)
                Spacer()
                if m.busy { ProgressView().controlSize(.small) }
                Text(m.status).font(.system(size:13,weight:.bold,design:.monospaced))
                    .foregroundStyle(tone(m.status)).padding(.horizontal,12).padding(.vertical,6)
                    .surface(tone(m.status).opacity(0.11),border:tone(m.status).opacity(0.34),radius:8).fixedSize()
            }
            Text(m.detail).foregroundStyle(muted).lineLimit(2).help(m.detail)
            if m.busy {
                HStack {
                    ForEach(0..<(full ? 4 : 2), id:\.self) { i in
                        Capsule().fill(i <= m.phase ? ink : edge).frame(height:3)
                    }
                }
            }
        }
    }
    var readings: some View {
        let limit = max(Double(value("target_mbps")) ?? (m.result["time"] == nil ? Double(target) : 1),Double(value("mbps")) ?? 0,Double(value("upload_mbps")) ?? 0,Double(value("download_mbps")) ?? 0)
        return VStack(spacing:12) {
            HStack(spacing:0) {
                Dial(upload:true,reading:value("upload_mbps"),limit:limit)
                Divider().frame(height:128)
                Dial(upload:false,reading:value("download_mbps"),limit:limit)
            }
            Divider()
            HStack(spacing:8) {
                metric("Average","avg_ms","ms")
                metric("Jitter","jitter_ms","ms")
                metric("Peak","max_ms","ms")
                if m.samples.count > 1 {
                    Trace(samples:m.samples).frame(height:42).frame(maxWidth:.infinity)
                        .help("Router latency · \(m.samples.count) replies")
                } else {
                    metric("Link","mbps","Mbps")
                }
            }
            HStack {
                Text("Replies  \(value("received")) / \(value("sent"))")
                Spacer()
                Text("RX errors  \(value("rx_errors"))")
                Spacer()
                Text("TX errors  \(value("tx_errors"))")
                if m.samples.count > 1 {
                    Spacer()
                    Text("Link  \(value("mbps")) Mbps")
                }
            }.font(small.monospacedDigit()).foregroundStyle(muted)
        }.padding(.vertical,14).padding(.horizontal,20).surface()
    }
    func metric(_ title:String,_ key:String,_ unit:String) -> some View {
        VStack(alignment:.leading,spacing:2) {
            Text(title).font(small).foregroundStyle(muted)
            HStack(alignment:.firstTextBaseline,spacing:4) {
                Text(value(key)).font(.system(size:21,weight:.semibold,design:.rounded).monospacedDigit())
                Text(unit).font(small).foregroundStyle(muted)
            }.lineLimit(1).minimumScaleFactor(0.7)
        }.frame(maxWidth:.infinity,alignment:.leading).accessibilityElement(children:.combine)
    }
    var filtered: [Int] {
        m.history.indices.filter { i in
            query.isEmpty || ["cable","status","server","time"].contains { key in
                m.history[i][key]?.localizedCaseInsensitiveContains(query) == true
            }
        }
    }
    var history: some View {
        VStack(spacing:8) {
            HStack {
                Text("Test history").font(.system(size:17,weight:.semibold))
                Spacer()
                TextField("Search tests",text:$query).textFieldStyle(.roundedBorder).frame(width:160)
                Button {
                    let urls = ["CopperBench.csv"].map { base.appendingPathComponent($0) }
                    let files = urls.filter { FileManager.default.fileExists(atPath:$0.path) }
                    if files.isEmpty { NSWorkspace.shared.open(base) }
                    else { NSWorkspace.shared.activateFileViewerSelecting(files) }
                } label: { Label("Show CSV",systemImage:"folder") }.help("Show CSV in Finder")
            }
            columns(["Cable","Link","Avg ms","↑ Mbps","↓ Mbps","Result"]).font(small).foregroundStyle(muted)
            let indices = filtered
            ScrollView {
                LazyVStack(spacing:2) {
                    ForEach(indices,id:\.self) { i in
                        let row = m.history[i]
                        let chosen = m.selectedRow == i
                        Button { m.show(row,index:i) } label: {
                            columns(["cable","mbps","avg_ms","upload_mbps","download_mbps","status"].map { row[$0] ?? "" },row:row)
                                .frame(height:42).surface(chosen ? ink.opacity(0.09) : panel,border:chosen ? ink.opacity(0.44) : .clear,radius:8)
                        }.buttonStyle(.plain).disabled(m.busy).accessibilityAddTraits(chosen ? .isSelected : [])
                            #if COPPERBENCH_E2E
                            .testFrame("history-\(i)")
                            #endif
                            .help([row["time"],row["cable"],row["reason"]].compactMap{$0}.joined(separator:" • "))
                    }
                }
            }.frame(minHeight:68).overlay {
                if indices.isEmpty {
                    Text(m.historyError ? "Couldn’t read test history." : query.isEmpty ? "Saved tests will appear here." : "No matching tests.")
                        .foregroundStyle(muted)
                }
            }
        }.padding(14).surface()
    }
    func columns(_ items:[String],row:Row? = nil) -> some View {
        HStack(spacing:4) {
            VStack(alignment:.leading,spacing:1) {
                Text(items[0]).lineLimit(1)
                if let row { Text(date(row)).font(small).foregroundStyle(muted).lineLimit(1) }
            }.frame(maxWidth:.infinity,alignment:.leading)
            ForEach(1...4,id:\.self) { n in
                Text(items[n].isEmpty ? "—" : items[n]).lineLimit(1).minimumScaleFactor(0.8).frame(width:60)
            }
            Text(items[5]).font(small.bold()).foregroundStyle(row == nil ? muted : tone(items[5])).frame(width:104)
        }.monospacedDigit().padding(.horizontal,8)
    }
}

#if !COPPERBENCH_E2E
@main struct CopperBench: App {
    var body: some Scene {
        Window("CopperBench",id:"tester") { Dashboard() }
            .defaultSize(width:974,height:724)
    }
}
#endif
