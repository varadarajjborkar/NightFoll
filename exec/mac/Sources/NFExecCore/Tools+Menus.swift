import AppKit
import ApplicationServices
import Foundation
import MCP

/// Opening and closing Control Center through its menu bar item, bounded and testable.
enum ControlCenterPanel {
    /// Window of the ControlCenter process that holds the tiles, if open.
    nonisolated(unsafe) static var panelRootsOverride: (() -> [MenuNode])?

    static func panelRoots() -> [MenuNode] {
        if let o = panelRootsOverride { return o() }
        var roots: [MenuNode] = []
        for run in [MenuBars.controlCenterBundle, MenuBars.menuBarAgentBundle].flatMap({ AppResolver.fresh(bundleID: $0) }) {
            roots += AX.windows(of: run.processIdentifier).map { AXMenuNode($0) }
        }
        return roots
    }

    nonisolated(unsafe) static var onScreenOverride: (() -> Bool)?

    /// A window big enough to be the panel, of the Control Center process. Its status items are
    /// windows too, no taller than the menu bar.
    static func isPanel(owner: pid_t, among pids: Set<pid_t>, bounds: CGRect, alpha: Double) -> Bool {
        pids.contains(owner) && bounds.width >= 150 && bounds.height >= 100 && alpha > 0.05
    }

    /// Whether the panel is on the screen now. The accessibility tree of the process keeps
    /// buttons while the panel is closed, so it cannot say this: "Opened Control Center" was
    /// reported without a press, 36 ms after the request, and nothing had opened.
    static func onScreen() -> Bool {
        if let o = onScreenOverride { return o() }
        if panelRootsOverride != nil { return !tiles(from: panelRoots()).isEmpty }
        let pids = Set([MenuBars.controlCenterBundle, MenuBars.menuBarAgentBundle].flatMap { AppResolver.fresh(bundleID: $0) }.map(\.processIdentifier))
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return false }
        return list.contains { d in
            guard let pid = d[kCGWindowOwnerPID as String] as? Int32,
                  let b = d[kCGWindowBounds as String] as? [String: CGFloat] else { return false }
            let rect = CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0)
            return isPanel(owner: pid, among: pids, bounds: rect, alpha: d[kCGWindowAlpha as String] as? Double ?? 1)
        }
    }

    static func tiles(from roots: [MenuNode]) -> [MenuNode] {
        ControlCenterTiles.flatten(roots).filter { ControlCenterTiles.clickable.contains($0.role) }
    }

    /// Presses the Control Center status item and waits for tiles to appear.
    static func open() async throws -> [MenuNode] {
        if onScreen(), !tiles(from: panelRoots()).isEmpty { return panelRoots() }
        let scan = try MenuBars.scan(until: { ExtrasCatalog.controlCenterItem(in: [$0]) != nil })
        guard let k = ExtrasCatalog.controlCenterItem(in: scan.items) else {
            throw ToolFailure(.notFound, "the Control Center icon was not found in the menu bar (\(scan.summary))",
                              extra: ["extras_seen": .strings(scan.items.map { MenuBars.describe($0) }), "sources": .strings(scan.lines)])
        }
        guard MenuBars.pressStatusItem(scan.items[k]) else { throw ToolFailure(.failed, "could not press the Control Center icon (\(MenuBars.describe(scan.items[k])))") }
        if let roots = await appears() { return roots }
        throw ToolFailure(.timeout, "Control Center did not open")
    }

    private static func appears() async -> [MenuNode]? {
        for _ in 0..<20 {
            try? await Task.sleep(nanoseconds: 100_000_000)
            let roots = panelRoots()
            if onScreen(), !tiles(from: roots).isEmpty { return roots }
        }
        return nil
    }

    /// Closes the panel with Escape (the status item would only toggle it), then with the status item if it is still there.
    static func close() async {
        guard onScreen() else { return }
        try? Keyboard.press(chord: "escape")
        try? await Task.sleep(nanoseconds: 250_000_000)
        guard onScreen() else { return }
        if let scan = try? MenuBars.scan(until: { ExtrasCatalog.controlCenterItem(in: [$0]) != nil }),
           let k = ExtrasCatalog.controlCenterItem(in: scan.items) {
            _ = MenuBars.pressStatusItem(scan.items[k])
        }
    }
}

extension ToolRegistry {
    func registerMenus() {
        register("menu_list") { args in
            let scope = args.string("scope") ?? "app"
            let path = (args.raw["path"]?.arrayValue ?? []).compactMap { $0.stringValue }
            if scope == "extras" {
                let items = try MenuBars.extras()
                let names = items.map { MenuBars.describe($0) }
                return ToolOutput("Menu bar status items: \(names.joined(separator: ", ")).",
                                  ["scope": .string("extras"), "items": .strings(names), "identifiers": .strings(items.map(\.identifier))])
            }
            let (appName, pid) = try MenuBars.target(app: args.string("app"))
            let roots = try MenuBars.appBar(pid: pid)
            var level = roots
            var trail: [String] = []
            if !path.isEmpty {
                let chain = try MenuWalker.resolve(path: path, roots: roots)
                trail = chain.map(\.title)
                level = chain.last?.node.items() ?? []
            }
            let titles = level.map { $0.title }.filter { !$0.isEmpty }
            let where_ = trail.isEmpty ? "the menu bar of \(appName)" : "\(trail.joined(separator: " > ")) in \(appName)"
            return ToolOutput("\(where_.capitalizedFirst): \(titles.joined(separator: ", ")).",
                              ["app": .string(appName), "path": .strings(trail), "items": .strings(titles),
                               "enabled": .strings(level.filter { $0.enabled && !$0.title.isEmpty }.map { $0.title })])
        }

        register("menu_select") { args in
            let path = (args.raw["path"]?.arrayValue ?? []).compactMap { $0.stringValue }
            let (appName, pid) = try MenuBars.target(app: args.string("app"))
            let chain: [MenuWalker.Step]
            do {
                chain = try MenuWalker.resolve(path: path, roots: try MenuBars.appBar(pid: pid), refresh: !args.dry)
            } catch let e as ToolFailure where e.extra["already"] == .bool(true) {
                return ToolOutput("\(path.joined(separator: " > ")): it is so already in \(appName), nothing to change.",
                                  ["app": .string(appName), "path": .strings(path), "changed": .bool(false)])
            }
            let titles = chain.map(\.title)
            let label = titles.joined(separator: " > ")
            guard let last = chain.last else { throw ToolFailure(.failed, "missing menu path") }
            if !last.node.enabled {
                throw ToolFailure(.failed, "\(label) is greyed out in \(appName)", extra: ["path": .strings(titles)])
            }
            if args.dry { return args.wouldDo("choose \(label) in \(appName)", ["app": .string(appName), "path": .strings(titles)]) }
            guard last.node.press() else { throw ToolFailure(.failed, "could not press \(label) in \(appName)") }
            let opened = path.count == 1
            return ToolOutput(opened ? "Opened the \(label) menu in \(appName)." : "Chose \(label) in \(appName).",
                              ["app": .string(appName), "path": .strings(titles), "opened_only": .bool(opened)])
        }

        register("menubar_click") { args in
            let item = try args.requireString("item")
            let scan = try MenuBars.scan(until: { ExtrasCatalog.pick(item, from: [$0]) != .none })
            let extras = scan.items
            switch ExtrasCatalog.pick(item, from: extras) {
            case .none:
                throw ToolFailure(.notFound, "no menu bar status item matches '\(item)' (\(scan.summary))",
                                  extra: ["available": .strings(extras.map { MenuBars.describe($0) }), "sources": .strings(scan.lines)])
            case .ambiguous(let ks):
                throw ToolFailure(.ambiguous, "'\(item)' matches more than one status item", extra: ["candidates": .strings(ks.map { MenuBars.describe(extras[$0]) })])
            case .one(let k):
                let node = extras[k]
                let name = MenuBars.describe(node)
                if args.dry { return args.wouldDo("click the \(name) item in the menu bar", ["item": .string(name), "identifier": .string(node.identifier)]) }
                guard MenuBars.pressStatusItem(node) else { throw ToolFailure(.failed, "could not press the \(name) item") }
                return ToolOutput("Clicked \(name) in the menu bar.", ["item": .string(name), "identifier": .string(node.identifier)])
            }
        }

        register("control_center") { [unowned self] args in
            let action = try args.requireString("action")
            let keepOpen = args.bool("keep_open") ?? false
            switch action {
            case "open":
                if args.dry { return args.wouldDo("open Control Center") }
                do {
                    _ = try await ControlCenterPanel.open()
                } catch let e as ToolFailure where e.code == .timeout {
                    // The icon took the press and the panel can not be read: said as it is.
                    return ToolOutput("Pressed the Control Center icon, but I could not check that it opened.", ["open": .bool(true), "verified": .bool(false)])
                }
                return ToolOutput("Opened Control Center.", ["open": .bool(true)])
            case "close":
                if args.dry { return args.wouldDo("close Control Center") }
                await ControlCenterPanel.close()
                return ToolOutput("Closed Control Center.", ["open": .bool(false)])
            case "list":
                if args.dry { return args.wouldDo("open Control Center, read its tiles and close it") }
                let roots = try await ControlCenterPanel.open()
                let tiles = ControlCenterPanel.tiles(from: roots)
                let names = tiles.map { MenuBars.describe($0) }.filter { !$0.isEmpty }
                if !keepOpen { await ControlCenterPanel.close() }
                return ToolOutput("Control Center shows: \(names.joined(separator: ", ")).", ["tiles": .strings(names)])
            case "toggle":
                let item = try args.requireString("item")
                let wanted = args.bool("enabled")
                // Wi-Fi and Bluetooth have a direct API: no panel needed, same result.
                if let tile = ControlCenterTiles.canonical(item), ["wifi", "bluetooth"].contains(tile.canonical), let wanted {
                    let (v, _) = await self.run(name: "system_toggle", arguments: ["feature": .string(tile.canonical), "enabled": .bool(wanted)])
                    let o = v.objectValue ?? [:]
                    if o["ok"]?.boolValue == true {
                        var f = o
                        for k in ["ok", "summary", "elapsed_ms"] { f.removeValue(forKey: k) }
                        f["route"] = .string("api")
                        return ToolOutput(o["summary"]?.stringValue ?? "Done.", f)
                    }
                    let err = o["error"]?.objectValue
                    throw ToolFailure(ErrorCode(rawValue: err?["code"]?.stringValue ?? "failed") ?? .failed, err?["message"]?.stringValue ?? "toggle failed")
                }
                if args.dry {
                    return args.wouldDo("open Control Center and \(wanted.map { $0 ? "turn on" : "turn off" } ?? "flip") \(item)",
                                        ["item": .string(ControlCenterTiles.canonical(item)?.canonical ?? item), "route": .string("control_center")])
                }
                let roots = try await ControlCenterPanel.open()
                let nodes = ControlCenterTiles.flatten(roots)
                let closeAfter = !keepOpen
                let match = ControlCenterTiles.find(item, in: nodes)
                guard case .one(let k) = match else {
                    if closeAfter { await ControlCenterPanel.close() }
                    let names = nodes.filter { ControlCenterTiles.clickable.contains($0.role) }.map { MenuBars.describe($0) }.filter { !$0.isEmpty }
                    if case .ambiguous = match { throw ToolFailure(.ambiguous, "more than one Control Center tile matches '\(item)'", extra: ["tiles": .strings(names)]) }
                    throw ToolFailure(.notFound, "Control Center has no tile '\(item)'", extra: ["tiles": .strings(names)])
                }
                let tile = nodes[k]
                let name = MenuBars.describe(tile)
                let before = tile.isOn
                var changed = false
                if let wanted, let before, before == wanted {
                    changed = false
                } else {
                    guard tile.press() else {
                        if closeAfter { await ControlCenterPanel.close() }
                        throw ToolFailure(.failed, "could not press \(name) in Control Center")
                    }
                    changed = true
                    try? await Task.sleep(nanoseconds: 250_000_000)
                }
                let after = tile.isOn
                if closeAfter { await ControlCenterPanel.close() }
                var fields: [String: Value] = ["item": .string(name), "changed": .bool(changed), "route": .string("control_center")]
                if let after { fields["enabled"] = .bool(after) }
                let state = after.map { $0 ? " (on)" : " (off)" } ?? ""
                return ToolOutput(changed ? "Toggled \(name) in Control Center\(state)." : "\(name) was already \(wanted == true ? "on" : "off").", fields)
            default:
                throw ToolFailure(.failed, "unknown action '\(action)'")
            }
        }
    }
}
