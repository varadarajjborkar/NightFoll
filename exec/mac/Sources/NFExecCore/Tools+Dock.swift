import AppKit
import Foundation
import MCP

struct DockItem: Sendable {
    var section: String   // persistent-apps or persistent-others
    var index: Int
    var label: String
    var bundleID: String?
    var path: String?
}

enum DockKit {
    static let domain = "com.apple.dock" as CFString

    static func read(_ key: String) -> [[String: Any]] {
        CFPreferencesAppSynchronize(domain)
        return (CFPreferencesCopyAppValue(key as CFString, domain) as? [[String: Any]]) ?? []
    }

    static func write(_ key: String, _ items: [[String: Any]]) {
        CFPreferencesSetAppValue(key as CFString, items as CFArray, domain)
        CFPreferencesAppSynchronize(domain)
    }

    static func items() -> [DockItem] {
        var out: [DockItem] = []
        for section in ["persistent-apps", "persistent-others"] {
            for (i, item) in read(section).enumerated() {
                guard let td = item["tile-data"] as? [String: Any] else { continue }
                let label = (td["file-label"] as? String) ?? ""
                var path: String?
                if let fd = td["file-data"] as? [String: Any], let s = fd["_CFURLString"] as? String {
                    path = URL(string: s)?.path ?? s.replacingOccurrences(of: "file://", with: "")
                }
                if label.isEmpty, path == nil { continue }  // spacer tiles
                out.append(DockItem(section: section, index: i, label: label, bundleID: td["bundle-identifier"] as? String, path: path))
            }
        }
        return out
    }

    static func match(_ query: String, in items: [DockItem]) throws -> DockItem {
        let alias = AppAliases.canonical(query)
        let q = Fuzzy.normalize(query), qs = Fuzzy.squash(query)
        var scored: [(DockItem, Double)] = items.map { it in
            var best = 0.0
            let names = [it.label, ((it.path ?? "") as NSString).lastPathComponent.replacingOccurrences(of: ".app", with: "")]
            for n in names where !n.isEmpty {
                let nn = Fuzzy.normalize(n), ns = Fuzzy.squash(n)
                if nn == q || ns == qs { best = max(best, 1) } else if let a = alias, Fuzzy.normalize(a) == nn { best = max(best, 0.98) }
                else if ns.hasPrefix(qs) { best = max(best, 0.85) }
                else if qs.count >= 4, ns.contains(qs) { best = max(best, 0.75) }
                else { let j = Fuzzy.jaroWinkler(qs, ns); if j >= 0.9 { best = max(best, 0.5 + 0.2 * j) } }
            }
            if let b = it.bundleID?.lowercased(), b == query.lowercased() { best = 1 }
            return (it, best)
        }.filter { $0.1 > 0 }
        scored.sort { $0.1 > $1.1 }
        guard let top = scored.first else {
            throw ToolFailure(.notFound, "'\(query)' is not pinned to the Dock", extra: ["pinned": .strings(items.map(\.label))])
        }
        if scored.count > 1, scored[1].1 >= top.1 - 0.01, top.1 < 1 {
            throw ToolFailure(.ambiguous, "'\(query)' matches \(scored.prefix(3).map { $0.0.label }.joined(separator: ", ")) in the Dock",
                              extra: ["candidates": .strings(scored.prefix(3).map { $0.0.label })])
        }
        return top.0
    }

    /// One icon as it stands in the Dock now, from the left (or the top).
    struct Icon: Sendable, Equatable {
        var name: String
        /// app, folder, window or trash
        var kind: String
    }

    static func kind(ofSubrole s: String) -> String? {
        switch s {
        case "AXApplicationDockItem": "app"
        case "AXFolderDockItem", "AXDocumentDockItem", "AXURLDockItem": "folder"
        case "AXMinimizedWindowDockItem": "window"
        case "AXTrashDockItem": "trash"
        default: nil  // separators
        }
    }

    /// The icons in view, Finder and running apps that are not pinned included. Empty without the
    /// Accessibility permission.
    static func icons() -> [Icon] {
        guard let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first else { return [] }
        let app = AXUIElementCreateApplication(dock.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.5)
        let lists = (AX.attr(app, kAXChildrenAttribute) as? [AXUIElement]) ?? []
        return lists.flatMap { (AX.attr($0, kAXChildrenAttribute) as? [AXUIElement]) ?? [] }.compactMap { el in
            guard let sub = AX.attr(el, kAXSubroleAttribute) as? String, let kind = kind(ofSubrole: sub),
                  let name = AX.attr(el, kAXTitleAttribute) as? String, !name.isEmpty else { return nil }
            return Icon(name: name, kind: kind)
        }
    }

    static func restartDock() async {
        _ = await Shell.run("/usr/bin/killall", ["Dock"], timeout: 5)
    }

    static func tile(for app: AppInfo) -> [String: Any]? {
        guard let url = app.url else { return nil }
        var td: [String: Any] = [
            "file-data": ["_CFURLString": url.absoluteString.hasSuffix("/") ? url.absoluteString : url.absoluteString + "/", "_CFURLStringType": 15],
            "file-label": app.name,
            "file-type": 41,
        ]
        if let b = app.bundleID { td["bundle-identifier"] = b }
        return ["tile-data": td, "tile-type": "file-tile"]
    }
}

extension ToolRegistry {
    func registerDock() {
        register("dock_list") { _ in
            let items = DockKit.items()
            let running = Set(AppResolver.freshRunning().compactMap(\.bundleIdentifier))
            let list: [Value] = items.map { it in
                var o: [String: Value] = ["name": .string(it.label), "section": .string(it.section == "persistent-apps" ? "apps" : "folders_and_files"), "position": .int(it.index + 1)]
                if let b = it.bundleID { o["bundle_id"] = .string(b); o["running"] = .bool(running.contains(b)) }
                if let p = it.path { o["path"] = .string(p) }
                return .object(o)
            }
            let apps = items.filter { $0.section == "persistent-apps" }.map(\.label)
            let icons: [Value] = DockKit.icons().map { .object(["name": .string($0.name), "kind": .string($0.kind)]) }
            return ToolOutput("\(apps.count) apps pinned to the Dock.", ["items": .array(list), "apps": .strings(apps), "icons": .array(icons)])
        }

        register("dock_remove") { args in
            let query = try args.requireString("app")
            let all = DockKit.items()
            let item = try DockKit.match(query, in: all)
            if args.dry { return args.wouldDo("remove \(item.label) from the Dock and restart the Dock", ["item": .string(item.label), "position": .int(item.index + 1)]) }
            var arr = DockKit.read(item.section)
            guard item.index < arr.count else { throw ToolFailure(.failed, "the Dock changed while removing; try again") }
            arr.remove(at: item.index)
            DockKit.write(item.section, arr)
            await DockKit.restartDock()
            return ToolOutput("Removed \(item.label) from the Dock.", ["removed": .string(item.label), "position": .int(item.index + 1)])
        }

        register("dock_add") { args in
            let query = try args.requireString("app")
            let app = try AppResolver.resolve(query)
            let existing = DockKit.items().filter { $0.section == "persistent-apps" }
            if existing.contains(where: { ($0.bundleID != nil && $0.bundleID == app.bundleID) || ($0.path != nil && $0.path == app.url?.path) }) {
                return ToolOutput("\(app.name) is already in the Dock.", ["added": .bool(false), "app": appValue(app)])
            }
            guard let tile = DockKit.tile(for: app) else { throw ToolFailure(.failed, "no bundle path for \(app.name)") }
            if args.dry { return args.wouldDo("add \(app.name) to the Dock and restart the Dock", ["app": appValue(app)]) }
            var arr = DockKit.read("persistent-apps")
            arr.append(tile)
            DockKit.write("persistent-apps", arr)
            await DockKit.restartDock()
            return ToolOutput("Added \(app.name) to the Dock.", ["added": .bool(true), "app": appValue(app), "position": .int(arr.count)])
        }
    }
}
