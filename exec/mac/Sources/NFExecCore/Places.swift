import AppKit
import ApplicationServices
import CoreServices
import Foundation
import MCP

/// A place of the computer that is not the front window. Each is read live when it is asked for.
enum Place: String, CaseIterable, Sendable {
    case dock, menuBar = "menu_bar", desktop, windows, tabs, notifications, downloads, apps
    /// What the user's own pointer rests on, and the text they have selected.
    case here

    /// The places a search without a named place goes through.
    static let searched: [Place] = allCases.filter { $0 != .here }

    static func parse(_ s: String) -> Place? {
        Place(rawValue: s.lowercased().replacingOccurrences(of: " ", with: "_"))
    }
}

/// What opening an item does.
enum PlaceTarget: @unchecked Sendable {
    /// An element that is pressed, or opened where it has an "open" action (a desktop icon).
    case element(AXUIElement)
    case app(URL)
    case file(URL)
    case window(pid: pid_t, title: String)
    /// A tab of a browser window that may be behind others.
    case tab(AXUIElement, pid: pid_t)
}

struct PlaceItem: @unchecked Sendable {
    var name: String
    var kind: String
    var place: Place
    var target: PlaceTarget
    var app: String?
    var frame: CGRect?
    /// The red badge of a Dock icon ("3").
    var badge: String?
    var running: Bool?
    /// Whose menu is shown, when that is not the target itself.
    var menu: AXUIElement?
    /// What can be done with it besides opening it: "menu", "windows".
    var can: [String] = []
    /// Seconds since the user last moved the pointer, for what it rests on.
    var movedAgo: Double?

    func value(ref: String) -> Value {
        var o: [String: Value] = ["ref": .string(ref), "name": .string(name), "kind": .string(kind), "place": .string(place.rawValue)]
        if let app { o["app"] = .string(app) }
        if let f = frame { o["at"] = .array([f.minX, f.minY, f.width, f.height].map { .int(Int($0)) }) }
        if let badge, !badge.isEmpty { o["badge"] = .string(badge) }
        if let running { o["running"] = .bool(running) }
        if !can.isEmpty { o["can"] = .strings(can) }
        if let movedAgo { o["moved_ago"] = .double((movedAgo * 10).rounded() / 10) }
        return .object(o)
    }
}

/// Refs of place items: "p12". They live beside the refs of `ui_tree` and outlast its next read, since a
/// Dock icon does not move when a page does. The oldest are dropped.
final class PlaceStore: @unchecked Sendable {
    static let shared = PlaceStore()
    static let keep = 1200
    private let lock = NSLock()
    private var items: [Int: PlaceItem] = [:]
    private var next = 1

    /// "p12", or "p12:windows" for something else than opening it.
    static func parse(_ r: String) -> (number: Int, action: String)? {
        let parts = r.split(separator: ":", omittingEmptySubsequences: false).map(String.init)
        guard parts.count <= 2, parts[0].first == "p", let n = Int(parts[0].dropFirst()), n > 0 else { return nil }
        let action = parts.count == 2 ? parts[1] : "open"
        return ["open", "menu", "windows"].contains(action) ? (n, action) : nil
    }

    static func isRef(_ r: String) -> Bool { parse(r) != nil }

    func add(_ i: PlaceItem) -> String {
        lock.lock(); defer { lock.unlock() }
        let n = next
        next += 1
        items[n] = i
        items[n - Self.keep] = nil
        return "p\(n)"
    }

    func get(_ ref: String) -> PlaceItem? {
        guard let n = Self.parse(ref)?.number else { return nil }
        lock.lock(); defer { lock.unlock() }
        return items[n]
    }
}

enum PlaceKit {
    // MARK: reading

    static func read(_ p: Place) -> [PlaceItem] {
        switch p {
        case .dock: dock()
        case .menuBar: menuBar()
        case .desktop: desktop()
        case .windows: windows()
        case .tabs: tabs()
        case .notifications: notifications()
        case .downloads: downloads()
        case .apps: apps()
        case .here: here()
        }
    }

    static func actions(_ el: AXUIElement) -> [String] {
        var names: CFArray?
        AXUIElementCopyActionNames(el, &names)
        return (names as? [String]) ?? []
    }

    static func dock() -> [PlaceItem] {
        guard AXIsProcessTrusted(), let d = AppResolver.fresh(bundleID: "com.apple.dock").first else { return pinned() }
        let app = AXUIElementCreateApplication(d.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.5)
        let icons = AX.children(app).flatMap { AX.children($0) }.compactMap { el -> PlaceItem? in
            guard let sub = AX.string(el, kAXSubroleAttribute), let kind = DockKit.kind(ofSubrole: sub),
                  let name = AX.string(el, kAXTitleAttribute), !name.isEmpty else { return nil }
            var can: [String] = []
            let has = actions(el)
            if has.contains("AXShowMenu") { can.append("menu") }
            if has.contains("AXShowExpose") { can.append("windows") }
            return PlaceItem(name: name, kind: kind, place: .dock, target: .element(el), frame: AX.frame(el),
                             badge: AX.string(el, "AXStatusLabel"), running: kind == "app" ? AX.bool(el, "AXIsApplicationRunning") : nil, can: can)
        }
        return icons.isEmpty ? pinned() : icons
    }

    /// The pinned ones from the Dock's own settings, when its icons cannot be read.
    static func pinned() -> [PlaceItem] {
        DockKit.items().compactMap { i in
            guard let path = i.path else { return nil }
            let url = URL(fileURLWithPath: path)
            let isApp = i.section == "persistent-apps"
            return PlaceItem(name: i.label, kind: isApp ? "app" : "folder", place: .dock, target: isApp ? .app(url) : .file(url))
        }
    }

    static func menuBar() -> [PlaceItem] {
        guard AXIsProcessTrusted() else { return [] }
        var out: [PlaceItem] = []
        if let front = AppResolver.frontmost(), let bar = try? MenuBars.appBar(pid: front.processIdentifier) {
            for n in bar {
                guard let n = n as? AXMenuNode, !n.title.isEmpty else { continue }
                out.append(PlaceItem(name: n.title, kind: "menu", place: .menuBar, target: .element(n.el), app: front.localizedName, frame: AX.frame(n.el)))
            }
        }
        for n in MenuBars.gather(MenuBars.extrasSources().filter { !$0.label.contains("sweep") }).items {
            guard let n = n as? AXMenuNode else { continue }
            var owner: pid_t = 0
            AXUIElementGetPid(n.el, &owner)
            let app = NSRunningApplication(processIdentifier: owner)
            let system = MenuBars.systemBundles.contains(app?.bundleIdentifier ?? "")
            // An icon without a name of its own is called by the app it belongs to.
            // Its state is not part of the name: "Wi-Fi, connected, 3 bars".
            let own = [n.detail, n.title].first { !$0.isEmpty }?.split(separator: ",").first.map(String.init)
            let name = own ?? (system ? "" : app?.localizedName ?? "")
            if name.isEmpty { continue }
            out.append(PlaceItem(name: name, kind: "status icon", place: .menuBar, target: .element(n.el),
                                 app: system ? nil : app?.localizedName, frame: AX.frame(n.el)))
        }
        return out
    }

    static func desktop() -> [PlaceItem] {
        guard AXIsProcessTrusted(), let f = AppResolver.fresh(bundleID: "com.apple.finder").first else { return [] }
        let app = AXUIElementCreateApplication(f.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.7)
        guard let area = AX.children(app).first(where: { AX.string($0, kAXRoleAttribute) == "AXScrollArea" }) else { return [] }
        return AX.children(area).flatMap { AX.children($0) }.compactMap { el in
            guard actions(el).contains("AXOpen") else { return nil }
            guard let name = [kAXFilenameAttribute, kAXTitleAttribute, kAXDescriptionAttribute].lazy.compactMap({ AX.string(el, $0) }).first(where: { !$0.isEmpty })
            else { return nil }
            let file = (AX.attr(el, kAXURLAttribute) as? URL).map { PlaceTarget.file($0) }
            return PlaceItem(name: name, kind: "file", place: .desktop, target: file ?? .element(el), frame: AX.frame(el), menu: el, can: ["menu"])
        }
    }

    static func windows() -> [PlaceItem] {
        // Through accessibility: it knows the minimised ones, and the window server hides titles
        // from a program that may not record the screen.
        guard AXIsProcessTrusted() else { return [] }
        return AppResolver.freshRunning().filter { $0.activationPolicy == .regular }.flatMap { run -> [PlaceItem] in
            let app = AXUIElementCreateApplication(run.processIdentifier)
            AXUIElementSetMessagingTimeout(app, 0.4)  // one app that hangs does not hold up the rest
            return ((AX.attr(app, kAXWindowsAttribute) as? [AXUIElement]) ?? []).compactMap { w in
                guard let title = AX.string(w, kAXTitleAttribute), !title.isEmpty else { return nil }
                return PlaceItem(name: title, kind: "window", place: .windows, target: .window(pid: run.processIdentifier, title: title), app: run.localizedName,
                                 frame: AX.bool(w, kAXMinimizedAttribute) == true ? nil : AX.frame(w))
            }
        }
    }

    static func tabs() -> [PlaceItem] {
        guard AXIsProcessTrusted() else { return [] }
        let ids = Set(BrowserKit.webHandlers().map(\.bundleID))
        var out: [PlaceItem] = []
        for run in AppResolver.freshRunning().filter({ ids.contains($0.bundleIdentifier ?? "") }).prefix(3) {
            guard let win = AX.focusedWindow(of: run.processIdentifier) else { continue }
            AXUIElementSetMessagingTimeout(win, 0.5)
            for t in TabStrip.find(in: AXStripNode(win), maxNodes: 900).tabs {
                guard let t = t as? AXStripNode, !t.label.isEmpty else { continue }
                out.append(PlaceItem(name: TabTitles.clean(t.label), kind: "tab", place: .tabs, target: .tab(t.el, pid: run.processIdentifier),
                                     app: run.localizedName, frame: AX.frame(t.el)))
            }
        }
        return out
    }

    /// Banners and alerts in view and the list of the open Notification Centre. Widgets are not notifications.
    static func notifications() -> [PlaceItem] {
        guard AXIsProcessTrusted(), let n = AppResolver.fresh(bundleID: "com.apple.notificationcenterui").first else { return [] }
        let app = AXUIElementCreateApplication(n.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.5)
        var out: [PlaceItem] = []
        var queue = AX.children(app).filter { AX.string($0, kAXRoleAttribute) == "AXWindow" }.map { ($0, 0) }
        var seen = 0
        while !queue.isEmpty, seen < 400, out.count < 30 {
            let (el, depth) = queue.removeFirst()
            seen += 1
            if (AX.string(el, kAXIdentifierAttribute) ?? "").hasPrefix("widget-") { continue }
            if (AX.string(el, kAXSubroleAttribute) ?? "").hasPrefix("AXNotificationCenter") {
                let texts = AX.children(el).compactMap { AX.string($0, kAXValueAttribute) }.filter { !$0.isEmpty }
                let name = texts.isEmpty ? (AX.string(el, kAXDescriptionAttribute) ?? "") : texts.joined(separator: ": ")
                if !name.isEmpty { out.append(PlaceItem(name: name, kind: "notification", place: .notifications, target: .element(el), frame: AX.frame(el), can: ["menu"])) }
                continue
            }
            if depth < 9 { queue += AX.children(el).map { ($0, depth + 1) } }
        }
        return out
    }

    /// Files of a folder, the newest first, as Spotlight knows them: no folder is opened for it.
    static func downloads() -> [PlaceItem] {
        let dir = NSHomeDirectory() + "/Downloads"
        var found = Spotlight.paths("kMDItemContentTypeTree == 'public.item'", in: dir, newest: 60)
            .filter { ($0 as NSString).deletingLastPathComponent == dir }
        // Without an index the folder itself is read.
        if found.isEmpty {
            let keys: [URLResourceKey] = [.addedToDirectoryDateKey]
            let files = (try? FileManager.default.contentsOfDirectory(at: URL(fileURLWithPath: dir), includingPropertiesForKeys: keys, options: .skipsHiddenFiles)) ?? []
            let added = { (u: URL) in (try? u.resourceValues(forKeys: Set(keys)).addedToDirectoryDate) ?? .distantPast }
            found = files.map { ($0, added($0)) }.sorted { $0.1 > $1.1 }.prefix(60).map(\.0.path)
        }
        return found
            .map { PlaceItem(name: ($0 as NSString).lastPathComponent, kind: "file", place: .downloads, target: .file(URL(fileURLWithPath: $0))) }
    }

    static func apps() -> [PlaceItem] {
        let running = Set(AppResolver.running().compactMap { $0.url?.path })
        var seen = Set<String>()
        return AppResolver.installed().compactMap { a in
            guard let url = a.url, !AppResolver.isSystemBackground(a), seen.insert(url.path + "|" + a.name).inserted else { return nil }
            return PlaceItem(name: a.name, kind: "app", place: .apps, target: .app(url), running: running.contains(url.path))
        }
    }

    static let pressable: Set<String> = ["AXButton", "AXLink", "AXMenuItem", "AXMenuBarItem", "AXMenuButton", "AXPopUpButton", "AXCheckBox", "AXRadioButton",
                                         "AXDisclosureTriangle", "AXDockItem", "AXTab", "AXTextField", "AXTextArea", "AXComboBox", "AXCell", "AXRow", "AXImage"]

    /// The element under a point that has a name or can be pressed: a word inside a link stands for the link.
    static func meant(_ hit: AXUIElement) -> AXUIElement? {
        var el = hit
        var named: AXUIElement?
        for _ in 0..<6 {
            let n = UITree.read(el)
            if pressable.contains(n.role), actions(el).contains(kAXPressAction as String) || !n.label.isEmpty { return el }
            if named == nil, !n.label.isEmpty || !n.value.isEmpty, n.role == "AXStaticText" || n.role == "AXHeading" { named = el }
            guard let up = AX.attr(el, kAXParentAttribute), CFGetTypeID(up) == AXUIElementGetTypeID() else { break }
            el = up as! AXUIElement
            if ["AXWindow", "AXWebArea", "AXApplication"].contains(AX.string(el, kAXRoleAttribute) ?? "") { break }
        }
        return named
    }

    static func here() -> [PlaceItem] {
        guard AXIsProcessTrusted() else { return [] }
        var out: [PlaceItem] = []
        if let p = CGEvent(source: nil)?.location {
            var hit: AXUIElement?
            let sys = AXUIElementCreateSystemWide()
            AXUIElementSetMessagingTimeout(sys, 0.6)
            if AXUIElementCopyElementAtPosition(sys, Float(p.x), Float(p.y), &hit) == .success, let h = hit, let el = meant(h), !SecureField.isSecure(el) {
                var n = UITree.read(el)
                if n.label.isEmpty { n.label = UITree.aggregateLabel(n) ?? n.value }
                let role = (AX.string(el, kAXRoleDescriptionAttribute) ?? "item").lowercased()
                out.append(PlaceItem(name: UITree.clip(n.label, 120), kind: role, place: .here, target: .element(el), frame: n.frame,
                                     can: actions(el).contains("AXShowMenu") ? ["menu"] : [],
                                     movedAgo: CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: .mouseMoved)))
            }
        }
        if let f = SecureField.focusedElement() ?? AppResolver.frontmost().flatMap({ focused(in: $0.processIdentifier) }), !SecureField.isSecure(f),
           let t = AX.string(f, kAXSelectedTextAttribute)?.trimmingCharacters(in: .whitespacesAndNewlines), !t.isEmpty {
            out.append(PlaceItem(name: UITree.clip(t, 600), kind: "selected text", place: .here, target: .element(f)))
        }
        return out
    }

    /// The focused element as the app itself tells it, when the system does not.
    static func focused(in pid: pid_t) -> AXUIElement? {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.6)
        guard let f = AX.attr(app, kAXFocusedUIElementAttribute), CFGetTypeID(f) == AXUIElementGetTypeID() else { return nil }
        return (f as! AXUIElement)
    }

    // MARK: finding

    /// How well an item answers to a name, 0 to 1.
    static func score(_ q: String, _ name: String) -> Double {
        let a = Fuzzy.normalize(q), b = Fuzzy.normalize(name)
        if a.isEmpty || b.isEmpty { return 0 }
        if a == b || Fuzzy.squash(q) == Fuzzy.squash(name) { return 1 }
        // "budget" for "budget.xlsx"
        let stem = Fuzzy.normalize((name as NSString).deletingPathExtension)
        if a == stem { return 0.98 }
        let at = a.split(separator: " ").map(String.init), bt = b.split(separator: " ").map(String.init)
        if Fuzzy.squash(q).count < 3 { return 0 }
        if at.allSatisfy({ bt.contains($0) }) { return 0.8 + 0.15 * Double(at.count) / Double(bt.count) }
        if at.allSatisfy({ t in bt.contains { $0.hasPrefix(t) && t.count >= 3 } }) { return 0.72 + 0.1 * Double(at.count) / Double(bt.count) }
        let jw = Fuzzy.jaroWinkler(Fuzzy.squash(q), Fuzzy.squash(stem.isEmpty ? name : stem))
        if jw >= 0.9 { return 0.55 + 0.2 * jw }
        return SoundKey.near(q, name) ? 0.7 : 0
    }

    static func find(_ q: String, in items: [PlaceItem], limit: Int) -> [(PlaceItem, Double)] {
        items.map { ($0, score(q, $0.name)) }.filter { $0.1 > 0 }
            .enumerated().sorted { $0.element.1 != $1.element.1 ? $0.element.1 > $1.element.1 : $0.offset < $1.offset }
            .prefix(limit).map(\.element)
    }

    /// Reads several places at the same time; the answer keeps the order asked for.
    static func readAll(_ places: [Place]) async -> [Place: [PlaceItem]] {
        await withTaskGroup(of: (Place, [PlaceItem]).self) { g in
            for p in places { g.addTask { (p, read(p)) } }
            var out: [Place: [PlaceItem]] = [:]
            for await (p, items) in g { out[p] = items }
            return out
        }
    }

    // MARK: acting

    private static func openURL(_ url: URL, app: Bool) async throws {
        let cfg = NSWorkspace.OpenConfiguration()
        cfg.activates = true
        if app { _ = try await NSWorkspace.shared.openApplication(at: url, configuration: cfg) } else { _ = try await NSWorkspace.shared.open(url, configuration: cfg) }
    }

    /// Opens, shows the menu of, or shows the windows of an item. Everything goes through
    /// accessibility or the system: the user's pointer stays where it is.
    static func act(_ ref: String, menu: Bool, dry: Bool) async throws -> ToolOutput {
        let action = menu ? "menu" : PlaceStore.parse(ref)?.action ?? "open"
        guard let i = PlaceStore.shared.get(ref) else { throw ToolFailure(.notFound, "unknown item '\(ref)'; look at the place again") }
        let data: [String: Value] = ["ref": .string(ref), "name": .string(i.name), "place": .string(i.place.rawValue), "kind": .string(i.kind),
                                     "route": .string("place"), "input_route": .string(InputRoute.ax.rawValue)]
        if dry { return ToolOutput("Dry run: would \(action) \(i.name).", data) }
        if let f = i.frame { AgentCursor.shared.showAction(at: CGPoint(x: f.midX, y: f.midY)) }
        if action != "open" {
            let own: AXUIElement? = if case .element(let e) = i.target { e } else { nil }
            guard let el = i.menu ?? own else { throw ToolFailure(.unsupported, "\(i.name) has no \(action)") }
            let name = action == "windows" ? "AXShowExpose" : "AXShowMenu"
            // What has no menu through accessibility gets a real right click where it stands.
            if action == "menu", !actions(el).contains(name), let f = i.frame {
                let (report, check) = try await ActionVerify.click(at: CGPoint(x: f.midX, y: f.midY), button: "right", count: 1, flags: [], holdMs: 0)
                var out = data
                out.merge(report.fields) { _, new in new }
                if let check { out.merge(ActionVerify.fields(check)) { _, new in new } }
                return ToolOutput("Right-clicked \(i.name).", out)
            }
            guard AXUIElementPerformAction(el, name as CFString) == .success else { throw ToolFailure(.failed, "\(i.name) did not show its \(action)") }
            guard action == "menu" else { return ToolOutput("Showed the windows of \(i.name).", data) }
            try? await Task.sleep(nanoseconds: 250_000_000)
            var out = data
            out["items"] = .array(menuItems(el).map { $0.value(ref: PlaceStore.shared.add($0)) })
            return ToolOutput("Opened the menu of \(i.name).", out)
        }
        switch i.target {
        case .app(let u), .file(let u):
            do { try await openURL(u, app: { if case .app = i.target { true } else { false } }()) } catch {
                throw ToolFailure(.failed, "could not open \(i.name): \(error.localizedDescription)")
            }
        case .element(let el):
            let has = actions(el)
            let name = has.contains("AXOpen") ? "AXOpen" : kAXPressAction as String
            guard AXUIElementPerformAction(el, name as CFString) == .success else { throw ToolFailure(.failed, "\(i.name) did not open") }
        case .tab(let el, let pid):
            guard AXStripNode(el).press() else { throw ToolFailure(.failed, "the tab \(i.name) did not open") }
            NSRunningApplication(processIdentifier: pid)?.activate()
        case .window(let pid, let title):
            guard let w = AX.windows(of: pid).first(where: { AX.string($0, kAXTitleAttribute) == title }) else {
                throw ToolFailure(.notFound, "the window \(title) is gone")
            }
            if AX.bool(w, kAXMinimizedAttribute) == true { AXUIElementSetAttributeValue(w, kAXMinimizedAttribute as CFString, kCFBooleanFalse) }
            AXUIElementPerformAction(w, kAXRaiseAction as CFString)
            NSRunningApplication(processIdentifier: pid)?.activate()
        }
        return ToolOutput("Opened \(i.name).", data)
    }

    /// The items of the menu an element has just opened.
    static func menuItems(_ el: AXUIElement) -> [PlaceItem] {
        AX.children(el).filter { AX.string($0, kAXRoleAttribute) == "AXMenu" }.flatMap { AX.children($0) }.compactMap { m in
            guard let t = AX.string(m, kAXTitleAttribute), !t.isEmpty else { return nil }
            return PlaceItem(name: t, kind: "menu item", place: .menuBar, target: .element(m), frame: AX.frame(m))
        }
    }
}

/// Spotlight, asked in process: about a fifth of a second for every app of the computer.
enum Spotlight {
    static func paths(_ query: String, in scope: String? = nil, newest: Int? = nil) -> [String] {
        guard let q = MDQueryCreate(nil, query as CFString, nil, newest == nil ? nil : [kMDItemDateAdded] as CFArray) else { return [] }
        MDQuerySetSearchScope(q, (scope.map { [$0] } ?? [kMDQueryScopeComputer as String]) as CFArray, 0)
        if newest != nil { MDQuerySetSortOptionFlagsForAttribute(q, kMDItemDateAdded, UInt32(kMDQueryReverseSortOrderFlag.rawValue)) }
        guard MDQueryExecute(q, CFOptionFlags(kMDQuerySynchronous.rawValue)) else { return [] }
        let n = min(MDQueryGetResultCount(q), newest ?? 4000)
        return (0..<n).compactMap { i in
            MDQueryGetResultAtIndex(q, i).flatMap { MDItemCopyAttribute(unsafeBitCast($0, to: MDItem.self), kMDItemPath) as? String }
        }
    }

    /// Whether an app found anywhere on the disk is one the user could mean: not a helper inside
    /// another bundle, not a part of the system, not a build product or something thrown away.
    static func isUserApp(_ path: String, home: String) -> Bool {
        let parts = path.split(separator: "/").map(String.init)
        guard parts.last?.hasSuffix(".app") == true else { return false }
        if parts.dropLast().contains(where: { p in [".app", ".framework", ".bundle", ".xcarchive", ".dSYM", ".appex"].contains { p.hasSuffix($0) } || p.hasPrefix(".") }) { return false }
        if ["DerivedData", "build", "Build", "node_modules", "target"].contains(where: parts.dropLast().contains) { return false }
        for p in ["/System/Library/", "/Library/", "/usr/", "/private/", "/Volumes/", "/Users/Shared/", home + "/Library/"] where path.hasPrefix(p) { return false }
        return true
    }
}

/// The executor extras for places, outside the spec like `page_find`.
public enum PlaceTools {
    public static let names: Set<String> = ["places_look"]

    public static var tools: [Tool] {
        func schema(_ p: [String: Value]) -> Value { .object(["type": .string("object"), "properties": .object(p), "additionalProperties": .bool(true)]) }
        let text: Value = .object(["type": .string("string")]), list: Value = .object(["type": .string("array"), "items": text])
        return [
            Tool(name: "places_look", description: "Executor extra: what is in the Dock, the menu bar, on the desktop, in the notifications, the downloads, the open windows and tabs and the installed apps, read now; `names` keeps what answers to one of them. Every item has a ref that ui_click opens.",
                 inputSchema: schema(["places": list, "names": list, "limit": .object(["type": .string("integer")])])),
        ]
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let a = Args(params.arguments)
        let asked = (params.arguments?["places"]?.arrayValue ?? []).compactMap(\.stringValue)
        let places = asked.isEmpty ? Place.searched : asked.compactMap(Place.parse)
        let names = (params.arguments?["names"]?.arrayValue ?? []).compactMap(\.stringValue)
        let limit = max(1, min(400, a.int("limit") ?? 60))
        let read = await PlaceKit.readAll(places)
        let all = places.flatMap { read[$0] ?? [] }
        var items: [Value] = []
        if names.isEmpty {
            items = places.flatMap { (read[$0] ?? []).prefix(limit) }.map { $0.value(ref: PlaceStore.shared.add($0)) }
        } else {
            for n in names {
                for (i, s) in PlaceKit.find(n, in: all, limit: limit) {
                    guard case .object(var o) = i.value(ref: PlaceStore.shared.add(i)) else { continue }
                    o["score"] = .double((s * 100).rounded() / 100)
                    items.append(.object(o))
                }
            }
        }
        let out = ToolOutput("\(items.count) items.", ["items": .array(items), "accessibility": .bool(AXIsProcessTrusted())])
        var obj = out.fields
        obj["ok"] = .bool(true)
        obj["summary"] = .string(out.summary)
        let v = Value.object(obj)
        return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
    }
}
