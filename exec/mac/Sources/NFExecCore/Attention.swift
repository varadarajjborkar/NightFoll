import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import MCP

/// Geometry of the window stack, pure and unit tested.
enum AttentionGeometry {
    /// Share of each window (front to back) that no window in front of it covers.
    static func visibleFractions(_ rects: [CGRect]) -> [Double] {
        rects.enumerated().map { i, r in
            let area = Double(r.width * r.height)
            guard area > 0 else { return 0 }
            let covers = rects[..<i].map { r.intersection($0) }.filter { !$0.isNull && $0.width > 0 && $0.height > 0 }
            return max(0, 1 - unionArea(covers) / area)
        }
    }

    static func unionArea(_ rs: [CGRect]) -> Double {
        guard !rs.isEmpty else { return 0 }
        let xs = Array(Set(rs.flatMap { [$0.minX, $0.maxX] })).sorted()
        var total = 0.0
        for k in 0..<(xs.count - 1) {
            let (x0, x1) = (xs[k], xs[k + 1])
            let spans = rs.filter { $0.minX <= x0 && $0.maxX >= x1 }.map { ($0.minY, $0.maxY) }.sorted { $0.0 < $1.0 }
            var covered = 0.0
            var end = -CGFloat.greatestFiniteMagnitude
            for (a, b) in spans {
                let a2 = max(a, end)
                if b > a2 { covered += Double(b - a2); end = b }
            }
            total += covered * Double(x1 - x0)
        }
        return total
    }
}

/// Which apps only build their accessibility tree for web content when asked, and asking once.
enum WebAccess {
    nonisolated(unsafe) static var asked = Set<pid_t>()
    private static let lock = NSLock()

    static let chromiumBundleIDs: [String] = [
        "com.google.Chrome", "com.google.Chrome.canary", "com.microsoft.edgemac", "com.brave.Browser",
        "company.thebrowser.Browser", "com.operasoftware.Opera", "com.vivaldi.Vivaldi", "org.chromium.Chromium",
        "ai.perplexity.comet", "com.perplexity.comet",
    ]

    /// Chromium browsers ship "<App> Framework.framework"; Electron and CEF apps ship their own.
    /// Pure so it can be tested without an installed app.
    static func isChromiumFamily(frameworks: [String], appName: String, bundleID: String) -> Bool {
        if chromiumBundleIDs.contains(bundleID) { return true }
        let names = Set(frameworks)
        return names.contains("Electron Framework.framework")
            || names.contains("Chromium Embedded Framework.framework")
            || names.contains("\(appName) Framework.framework")
    }

    static func isChromiumFamily(_ app: NSRunningApplication) -> Bool {
        guard let url = app.bundleURL else { return false }
        let dir = url.appendingPathComponent("Contents/Frameworks")
        let frameworks = (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []
        return isChromiumFamily(frameworks: frameworks, appName: app.localizedName ?? "", bundleID: app.bundleIdentifier ?? "")
    }

    /// Ask a Chromium or Electron app once per run to expose its page content to accessibility
    /// (AXManualAccessibility). Changes nothing visible and takes no focus. Returns true when the
    /// request was just made, so the caller gives the page a moment to build its tree.
    @discardableResult
    static func ensure(_ app: NSRunningApplication) -> Bool {
        guard AXIsProcessTrusted() else { return false }
        let pid = app.processIdentifier
        lock.lock()
        let fresh = asked.insert(pid).inserted
        lock.unlock()
        guard fresh, isChromiumFamily(app) else { return false }
        let el = AXUIElementCreateApplication(pid)
        return AXUIElementSetAttributeValue(el, "AXManualAccessibility" as CFString, kCFBooleanTrue) == .success
    }

    /// A Chromium browser exposes its pages (and its own WebUI windows, such as the profile
    /// chooser) only after `AXEnhancedUserInterface`; `AXManualAccessibility` is an Electron
    /// switch that browsers ignore. A tree with no web area is the sign that nothing inside the
    /// page was read. Pure so it can be tested without a browser.
    static func pageMissing(bundleID: String, tree: String) -> Bool {
        chromiumBundleIDs.contains(bundleID) && !tree.split(separator: "\n").contains { line in
            line.drop(while: { $0 == " " }).split(separator: " ").dropFirst().first == "WebArea"
        }
    }

    /// Fallback for other toolkits whose tree stayed nearly empty (Firefox): the older switch.
    static func enhanced(_ pid: pid_t) {
        let el = AXUIElementCreateApplication(pid)
        AXUIElementSetAttributeValue(el, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
    }

    /// Page address of the first web area below `root`, when the app exposes one.
    static func pageURL(_ root: AXUIElement) -> String? {
        var queue: [(AXUIElement, Int)] = [(root, 0)]
        var seen = 0
        while !queue.isEmpty, seen < 400 {
            let (el, d) = queue.removeFirst()
            seen += 1
            if (AX.string(el, kAXRoleAttribute) ?? "") == "AXWebArea" {
                if let u = AX.attr(el, "AXURL") {
                    if let url = u as? URL { return url.absoluteString }
                    if let s = u as? String { return s }
                }
                return nil
            }
            if d < 7 { for c in AX.children(el) { queue.append((c, d + 1)) } }
        }
        return nil
    }
}

/// The executor extra `attention_read`: the frontmost app, the windows on screen front to back
/// with their visible share, and the accessibility elements of the top windows (also the ones
/// behind the front one). Read-only; its refs replace those of an earlier ui_tree and are bound
/// to a fresh observation, so a click on them is checked against this read, not an older tree.
public enum AttentionTools {
    public static let names: Set<String> = ["attention_read"]

    public static var tools: [Tool] {
        let open: Value = .object(["type": .string("object"), "properties": .object([
            "trees": .object(["type": .string("integer")]), "max_nodes": .object(["type": .string("integer")]),
            "max_depth": .object(["type": .string("integer")]), "skip_apps": .object(["type": .string("array")]),
        ]), "additionalProperties": .bool(true)])
        return [Tool(name: "attention_read", description: "Executor extra: visible windows front to back with their visible share and the elements of the top windows.", inputSchema: open)]
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let out = read(Args(params.arguments))
        var obj = out.fields
        obj["ok"] = .bool(true)
        obj["summary"] = .string(out.summary)
        let v = Value.object(obj)
        return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
    }

    static func read(_ a: Args) -> ToolOutput {
        let wanted = max(0, min(4, a.int("trees") ?? 2))
        let maxNodes = max(20, min(1500, a.int("max_nodes") ?? 300))
        let maxDepth = max(2, min(30, a.int("max_depth") ?? 14))
        let skip = Set((a.raw["skip_apps"]?.arrayValue ?? []).compactMap { $0.stringValue?.lowercased() })
        let started = Date()
        let front = AppResolver.frontmost()
        let all = WindowKit.list(onScreenOnly: true).filter { $0.onScreen }
        let fractions = AttentionGeometry.visibleFractions(all.map(\.bounds))
        var windows: [Value] = []
        var readable: [(WindowInfo, Double, NSRunningApplication)] = []
        var frontSeen = false
        for (info, vis) in zip(all, fractions) {
            guard let run = NSRunningApplication(processIdentifier: info.pid), run.activationPolicy == .regular else { continue }
            let isFront = front?.processIdentifier == info.pid && !frontSeen
            if isFront { frontSeen = true }
            windows.append(.object([
                "id": .int(Int(info.id)), "pid": .int(Int(info.pid)), "app": .string(run.localizedName ?? info.app),
                "title": .string(info.title), "x": .int(Int(info.bounds.minX)), "y": .int(Int(info.bounds.minY)),
                "w": .int(Int(info.bounds.width)), "h": .int(Int(info.bounds.height)),
                "visible": .double((vis * 100).rounded() / 100), "focused": .bool(isFront), "minimized": .bool(false),
            ]))
            if vis >= 0.15, !skip.contains((run.localizedName ?? info.app).lowercased()) { readable.append((info, vis, run)) }
        }
        var trees: [Value] = []
        var urls: [Int: String] = [:]
        var stateID: String?
        if wanted > 0, AXIsProcessTrusted() {
            // the probe comes first, as in ui_tree: a screen that changes during the walk is caught at action time
            let probe = StateBook.shared.probe()
            ElementStore.shared.reset()
            // The front app's window first, then the others in stack order.
            readable.sort { l, r in
                let lf = l.2.processIdentifier == front?.processIdentifier, rf = r.2.processIdentifier == front?.processIdentifier
                return lf != rf ? lf : false
            }
            var seenPids = Set<pid_t>()
            for (info, _, run) in readable {
                guard trees.count < wanted, Date().timeIntervalSince(started) < 2.0 else { break }
                // One tree per window; two windows of one app are read separately.
                _ = seenPids.insert(info.pid)
                let fresh = WebAccess.ensure(run)
                if fresh { usleep(350_000) }
                let ax = AX.windows(of: info.pid).first { el in
                    guard let f = AX.frame(el) else { return false }
                    return abs(f.minX - info.bounds.minX) < 3 && abs(f.minY - info.bounds.minY) < 3 && abs(f.width - info.bounds.width) < 3
                } ?? (run.processIdentifier == front?.processIdentifier ? AX.focusedWindow(of: info.pid) : nil)
                guard let win = ax else { continue }
                var built = UITree.build(root: win, maxDepth: maxDepth, maxNodes: maxNodes)
                let pageless = WebAccess.pageMissing(bundleID: run.bundleIdentifier ?? "", tree: built.text)
                if pageless ? UITree.requestedManual.insert(info.pid).inserted : (built.count < 8 && !WebAccess.isChromiumFamily(run)) {
                    WebAccess.enhanced(info.pid)
                    // A page's tree is built after the ask, and not at once: wait for it briefly.
                    for _ in 0..<5 {
                        usleep(200_000)
                        built = UITree.build(root: win, maxDepth: maxDepth, maxNodes: maxNodes)
                        if !WebAccess.pageMissing(bundleID: run.bundleIdentifier ?? "", tree: built.text) { break }
                    }
                }
                if let u = WebAccess.pageURL(win) { urls[Int(info.id)] = u }
                trees.append(.object([
                    "window": .int(Int(info.id)), "pid": .int(Int(info.pid)), "app": .string(run.localizedName ?? info.app),
                    "nodes": .int(built.count), "truncated": .bool(built.truncated), "tree": .string(built.text),
                ]))
            }
            stateID = bindRefs(probe: probe)
        }
        if !urls.isEmpty {
            windows = windows.map { w in
                guard var o = w.objectValue, let id = o["id"]?.intValue, let u = urls[id] else { return w }
                o["url"] = .string(u)
                return .object(o)
            }
        }
        let frontName = front?.localizedName ?? ""
        var fields: [String: Value] = [
            "front": .object(["app": .string(frontName), "pid": .int(Int(front?.processIdentifier ?? 0))]),
            "windows": .array(windows), "trees": .array(trees),
            "read_ms": .int(Int(Date().timeIntervalSince(started) * 1000)),
        ]
        if let id = stateID { fields["state_id"] = .string(id) }
        return ToolOutput("\(windows.count) windows, \(trees.count) read.", fields)
    }

    /// The element store was reset and refilled by this read: record the observation and bind
    /// the refs to it. Without this a ref from attention_read was checked against the last
    /// ui_tree, which could be minutes old, and every click on it was refused as expired.
    static func bindRefs(probe: MacProbe) -> String {
        let id = StateBook.shared.observe(kind: "attention", probe: probe)
        StateBook.shared.bindRefs(id)
        return id
    }
}
