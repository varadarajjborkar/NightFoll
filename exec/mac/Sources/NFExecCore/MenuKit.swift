import AppKit
import ApplicationServices
import Foundation

/// A node of a menu bar, a status item or a Control Center panel. The real one wraps an
/// AXUIElement; unit tests use a mock tree, so nothing here needs a click.
protocol MenuNode: AnyObject {
    var role: String { get }
    var title: String { get }
    /// AXDescription (status items carry their name here, e.g. "Wi-Fi", "Battery").
    var detail: String { get }
    /// AXIdentifier (status items: com.apple.menuextra.wifi; Control Center tiles: controlcenter-wifi).
    var identifier: String { get }
    var enabled: Bool { get }
    /// Switch state: AXValue 0 or 1, or a check mark in a menu. nil when the node has none.
    var isOn: Bool? { get }
    /// Items of the submenu, or the direct children for a container.
    func items() -> [MenuNode]
    func press() -> Bool
    /// Closes the menu this node opened.
    func dismiss()
    /// Middle of the node on screen, for a click when AXPress does nothing. nil when unknown.
    var center: CGPoint? { get }
}

extension MenuNode {
    var center: CGPoint? { nil }
    func dismiss() {}
}

/// Text rules shared by every lookup in this file.
enum MenuText {
    /// Lower-case letters and digits only: "Wi\u{2011}Fi", "Wi-Fi" and "wifi" all become "wifi",
    /// "Find\u{2026}" and "Find..." become "find".
    static func key(_ s: String) -> String {
        var t = s
        for dash in ["\u{2010}", "\u{2011}", "\u{2012}", "\u{2013}", "\u{2212}"] { t = t.replacingOccurrences(of: dash, with: "-") }
        t = t.replacingOccurrences(of: "\u{2026}", with: " ").replacingOccurrences(of: "...", with: " ")
        t = t.replacingOccurrences(of: "&", with: " and ")
        let kept = t.unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) || $0 == " " }
        return Fuzzy.squash(String(String.UnicodeScalarView(kept)))
    }
}

enum MenuMatch: Equatable {
    case one(Int)
    case none
    case ambiguous([Int])
}

enum MenuMatcher {
    /// Which of `labels` (each a list of acceptable texts for one node) the spoken name means.
    /// Tiers, first non-empty wins: exact, one starts with the other, whole-word containment,
    /// then a sound-alike or one-edit near miss. Two nodes in the same tier is `ambiguous`.
    static func find(_ spoken: String, labels: [[String]]) -> MenuMatch {
        let q = MenuText.key(spoken)
        guard !q.isEmpty else { return .none }
        let keyed = labels.map { $0.map(MenuText.key).filter { !$0.isEmpty } }
        let tiers: [(String, String) -> Bool] = [
            { $0 == $1 },
            { ($1.hasPrefix($0) && $0.count >= 3) || ($0.hasPrefix($1) && $1.count >= 4) },
            { $0.count >= 4 && $1.contains($0) },
            { a, b in
                guard a.count >= 4, b.count >= 4 else { return false }
                return SoundKey.near(a, b) || (abs(a.count - b.count) <= 1 && Fuzzy.jaroWinkler(a, b) >= 0.93)
            },
        ]
        for hit in tiers {
            let idx = keyed.indices.filter { i in keyed[i].contains { hit(q, $0) } }
            if idx.count == 1 { return .one(idx[0]) }
            if idx.count > 1 {
                // identical texts (a menu repeated in two places) are the same answer
                let firsts = Set(idx.map { keyed[$0].first ?? "" })
                return firsts.count == 1 ? .one(idx[0]) : .ambiguous(idx)
            }
        }
        return .none
    }

    static func find(_ spoken: String, in nodes: [MenuNode]) -> MenuMatch {
        find(spoken, labels: nodes.map { [$0.title, $0.detail] })
    }
}

/// Walks a menu path over a tree, reading children and pressing only the last node.
enum MenuWalker {
    struct Step {
        var node: MenuNode
        var title: String
    }

    /// Resolves each title of `path` in turn. A submenu that reports no items is opened once
    /// (pressed) and read again, because some apps build menus when they open.
    /// Throws not_found or ambiguous with the titles that were available.
    /// With `refresh`, a menu that lists "Hide Sidebar" when "Show Sidebar" was asked for is opened
    /// once: apps change such a title only when the menu opens, so what was read may be old.
    static func resolve(path: [String], roots: [MenuNode], refresh: Bool = false, settle: () -> Void = { usleep(120_000) }) throws -> [Step] {
        guard !path.isEmpty else { throw ToolFailure(.failed, "missing menu path") }
        var level = roots.filter { !$0.title.isEmpty || !$0.detail.isEmpty }
        var chain: [Step] = []
        for (i, spoken) in path.enumerated() {
            switch MenuMatcher.find(spoken, in: level) {
            case .one(let k):
                let node = level[k]
                chain.append(Step(node: node, title: node.title.isEmpty ? node.detail : node.title))
                if i < path.count - 1 {
                    var kids = node.items().filter { !$0.title.isEmpty }
                    if kids.isEmpty, node.press() {
                        settle()
                        kids = node.items().filter { !$0.title.isEmpty }
                    }
                    level = kids
                }
            case .none:
                if refresh, i > 0, let parent = chain.last?.node, opposite(of: spoken, in: level), parent.press() {
                    // The new title may take a few frames, more so while a side bar still slides.
                    var found: MenuNode?
                    for _ in 0..<5 where found == nil {
                        settle()
                        let now = parent.items().filter { !$0.title.isEmpty }
                        if case .one(let k) = MenuMatcher.find(spoken, in: now) { found = now[k] }
                    }
                    // Closed again before the choice: an item pressed in the open menu may do nothing.
                    let shown = parent.items().filter { !$0.title.isEmpty }
                    parent.dismiss()
                    if let found {
                        settle()
                        chain.append(Step(node: found, title: found.title))
                        level = found.items().filter { !$0.title.isEmpty }
                        continue
                    }
                    // The open menu offers only the way back: it is as they asked already.
                    if i == path.count - 1, opposite(of: spoken, in: shown) {
                        throw ToolFailure(.notFound, "'\(spoken)' is done already", extra: ["already": .bool(true)])
                    }
                }
                throw ToolFailure(.notFound, "no menu item '\(spoken)'" + (i > 0 ? " under \(chain.last?.title ?? "")" : ""),
                                  extra: ["available": .strings(level.map { $0.title.isEmpty ? $0.detail : $0.title })])
            case .ambiguous(let ks):
                throw ToolFailure(.ambiguous, "'\(spoken)' matches more than one menu item",
                                  extra: ["candidates": .strings(ks.map { level[$0].title.isEmpty ? level[$0].detail : level[$0].title })])
            }
        }
        return chain
    }

    /// Whether `level` has the other half of a command that switches its title: "Hide Sidebar" for
    /// "Show Sidebar".
    static func opposite(of spoken: String, in level: [MenuNode]) -> Bool {
        let pairs = [("show", "hide"), ("enter", "exit"), ("enable", "disable"), ("start", "stop"), ("turn on", "turn off"),
                     ("lock", "unlock"), ("mute", "unmute"), ("play", "pause"), ("expand", "collapse"), ("pin", "unpin")]
        let said = spoken.lowercased()
        let others = (pairs + pairs.map { ($0.1, $0.0) }).filter { said.hasPrefix($0.0 + " ") }.map { $0.1 + said.dropFirst($0.0.count) }
        return level.contains { n in others.contains { MenuText.key($0) == MenuText.key(n.title) } }
    }
}

/// Names people use for status items (menu bar extras) and the identifiers and words that find them.
enum ExtrasCatalog {
    struct Entry {
        let canonical: String
        let spoken: [String]
        let identifiers: [String]
        let words: [String]
    }

    static let entries: [Entry] = [
        Entry(canonical: "control_center", spoken: ["control center", "control centre", "command center", "command centre", "control panel", "quick settings", "control sensor", "controls"],
              identifiers: ["com.apple.menuextra.controlcenter"], words: ["control center"]),
        Entry(canonical: "wifi", spoken: ["wifi", "wi fi", "wireless", "internet", "network"], identifiers: ["com.apple.menuextra.wifi", "com.apple.menuextra.airport"], words: ["wi-fi", "wifi"]),
        Entry(canonical: "bluetooth", spoken: ["bluetooth", "blue tooth"], identifiers: ["com.apple.menuextra.bluetooth"], words: ["bluetooth"]),
        Entry(canonical: "battery", spoken: ["battery", "power", "charge", "charging"], identifiers: ["com.apple.menuextra.battery"], words: ["battery"]),
        Entry(canonical: "clock", spoken: ["clock", "time", "date", "date and time", "calendar"], identifiers: ["com.apple.menuextra.clock"], words: ["clock"]),
        Entry(canonical: "sound", spoken: ["sound", "volume", "audio", "speaker"], identifiers: ["com.apple.menuextra.sound", "com.apple.menuextra.volume"], words: ["sound", "volume"]),
        Entry(canonical: "focus", spoken: ["focus", "do not disturb", "dnd"], identifiers: ["com.apple.menuextra.focusmode"], words: ["focus"]),
        Entry(canonical: "screen_mirroring", spoken: ["screen mirroring", "mirroring", "airplay", "cast"], identifiers: ["com.apple.menuextra.screen-mirroring", "com.apple.menuextra.airplay"], words: ["screen mirroring", "airplay"]),
        Entry(canonical: "display", spoken: ["display", "brightness"], identifiers: ["com.apple.menuextra.display"], words: ["display"]),
        Entry(canonical: "airdrop", spoken: ["airdrop", "air drop"], identifiers: ["com.apple.menuextra.airdrop"], words: ["airdrop"]),
        Entry(canonical: "vpn", spoken: ["vpn"], identifiers: ["com.apple.menuextra.vpn"], words: ["vpn"]),
        Entry(canonical: "time_machine", spoken: ["time machine", "backup"], identifiers: ["com.apple.menuextra.TimeMachine"], words: ["time machine"]),
        Entry(canonical: "input_menu", spoken: ["input menu", "keyboard layout", "input source", "language"], identifiers: ["com.apple.menuextra.textinput"], words: ["input"]),
        Entry(canonical: "user", spoken: ["user", "fast user switching", "account", "user switcher"], identifiers: ["com.apple.menuextra.user", "com.apple.menuextra.appleuser"], words: ["user"]),
        Entry(canonical: "siri", spoken: ["siri"], identifiers: ["com.apple.menuextra.siri"], words: ["siri"]),
        Entry(canonical: "spotlight", spoken: ["spotlight", "search"], identifiers: ["com.apple.menuextra.spotlight"], words: ["spotlight"]),
        Entry(canonical: "accessibility", spoken: ["accessibility shortcuts", "accessibility"], identifiers: ["com.apple.menuextra.accessibility-shortcuts", "com.apple.menuextra.universalaccess"], words: ["accessibility"]),
        Entry(canonical: "keyboard_brightness", spoken: ["keyboard brightness", "keyboard backlight"], identifiers: ["com.apple.menuextra.keyboard-brightness"], words: ["keyboard brightness"]),
        Entry(canonical: "now_playing", spoken: ["now playing", "media", "music"], identifiers: ["com.apple.menuextra.now-playing"], words: ["now playing"]),
    ]

    static func canonical(_ spoken: String) -> Entry? {
        let q = MenuText.key(spoken.replacingOccurrences(of: "_", with: " "))
        guard !q.isEmpty else { return nil }
        if let e = entries.first(where: { $0.canonical.replacingOccurrences(of: "_", with: "") == q || $0.spoken.contains { MenuText.key($0) == q } }) { return e }
        var best: (Entry, Double)?
        for e in entries {
            for s in e.spoken {
                let k = MenuText.key(s)
                let score = (k.count >= 4 && SoundKey.near(q, k)) ? 0.95 : (q.count >= 4 && k.count >= 4 ? Fuzzy.jaroWinkler(q, k) : 0)
                if score >= 0.92, score > (best?.1 ?? 0) { best = (e, score) }
            }
        }
        return best?.0
    }

    /// True when the words mean the Control Center panel (never an app, and never Mission Control).
    static func isControlCenterName(_ spoken: String) -> Bool {
        let q = MenuText.key(spoken.replacingOccurrences(of: "_", with: " "))
        return ["controlcenter", "controlcentre", "commandcenter", "commandcentre", "quicksettings"].contains(q)
    }

    /// The Control Center icon among status items: by its identifier, then by its text. Nil when none looks like it.
    static func controlCenterItem(in items: [MenuNode]) -> Int? {
        if let i = items.firstIndex(where: { $0.identifier.lowercased() == "com.apple.menuextra.controlcenter" }) { return i }
        let names: Set<String> = ["controlcenter", "controlcentre"]
        return items.firstIndex { n in [n.title, n.detail].map(MenuText.key).contains { names.contains($0) } }
    }

    /// The status item for a spoken name: by identifier of the known entry first, then by the
    /// text on the item.
    static func pick(_ spoken: String, from items: [MenuNode]) -> MenuMatch {
        if let e = canonical(spoken) {
            let ids = Set(e.identifiers.map { $0.lowercased() })
            let byID = items.indices.filter { ids.contains(items[$0].identifier.lowercased()) }
            if byID.count == 1 { return .one(byID[0]) }
            let words = e.words.map { MenuText.key($0) }
            let byText = items.indices.filter { i in
                let texts = [items[i].title, items[i].detail].map(MenuText.key)
                return texts.contains { t in !t.isEmpty && words.contains { t == $0 || t.hasPrefix($0) } }
            }
            if byText.count == 1 { return .one(byText[0]) }
            if !byID.isEmpty { return .one(byID[0]) }
            if !byText.isEmpty { return .one(byText[0]) }
        }
        return MenuMatcher.find(spoken, labels: items.map { [$0.title, $0.detail, $0.identifier.components(separatedBy: ".").last ?? ""] })
    }
}

/// Control Center tiles: the words and identifier fragments that find each one in the panel.
enum ControlCenterTiles {
    struct Tile {
        let canonical: String
        let spoken: [String]
        /// lower-case fragments of AXIdentifier, checked first
        let idFragments: [String]
        /// texts in AXTitle or AXDescription
        let words: [String]
    }

    static let tiles: [Tile] = [
        Tile(canonical: "wifi", spoken: ["wifi", "wi fi", "wireless"], idFragments: ["controlcenter-wifi"], words: ["wi-fi", "wifi"]),
        Tile(canonical: "bluetooth", spoken: ["bluetooth", "blue tooth"], idFragments: ["controlcenter-bluetooth"], words: ["bluetooth"]),
        Tile(canonical: "airdrop", spoken: ["airdrop", "air drop"], idFragments: ["controlcenter-airdrop"], words: ["airdrop"]),
        Tile(canonical: "focus", spoken: ["focus", "do not disturb", "dnd", "focus mode"], idFragments: ["controlcenter-focus", "focus-modes"], words: ["focus", "do not disturb"]),
        Tile(canonical: "stage_manager", spoken: ["stage manager", "stage"], idFragments: ["stagemanager", "stage-manager"], words: ["stage manager"]),
        Tile(canonical: "screen_mirroring", spoken: ["screen mirroring", "mirroring", "airplay"], idFragments: ["controlcenter-screen-mirroring", "controlcenter-airplay"], words: ["screen mirroring", "airplay"]),
        Tile(canonical: "dark_mode", spoken: ["dark mode", "dark", "appearance", "theme", "light mode"], idFragments: ["dark-mode", "darkmode"], words: ["dark mode"]),
        Tile(canonical: "night_shift", spoken: ["night shift", "night light"], idFragments: ["night-shift", "nightshift"], words: ["night shift"]),
        Tile(canonical: "true_tone", spoken: ["true tone"], idFragments: ["true-tone", "truetone"], words: ["true tone"]),
        Tile(canonical: "keyboard_brightness", spoken: ["keyboard brightness", "keyboard backlight"], idFragments: ["keyboard-brightness"], words: ["keyboard brightness"]),
        Tile(canonical: "now_playing", spoken: ["now playing", "music", "media"], idFragments: ["now-playing", "nowplaying"], words: ["now playing"]),
        Tile(canonical: "display", spoken: ["display", "brightness"], idFragments: ["controlcenter-display"], words: ["display"]),
        Tile(canonical: "sound", spoken: ["sound", "volume"], idFragments: ["controlcenter-volume"], words: ["sound", "volume"]),
    ]

    static func canonical(_ spoken: String) -> Tile? {
        let q = MenuText.key(spoken.replacingOccurrences(of: "_", with: " "))
        guard !q.isEmpty else { return nil }
        if let t = tiles.first(where: { $0.canonical.replacingOccurrences(of: "_", with: "") == q || $0.spoken.contains { MenuText.key($0) == q } }) { return t }
        var best: (Tile, Double)?
        for t in tiles {
            for s in t.spoken {
                let k = MenuText.key(s)
                guard q.count >= 4, k.count >= 4 else { continue }
                let score = SoundKey.near(q, k) ? 0.95 : Fuzzy.jaroWinkler(q, k)
                if score >= 0.92, score > (best?.1 ?? 0) { best = (t, score) }
            }
        }
        return best?.0
    }

    /// All nodes under `roots`, depth first, bounded.
    static func flatten(_ roots: [MenuNode], maxDepth: Int = 9, maxNodes: Int = 600) -> [MenuNode] {
        var out: [MenuNode] = []
        func walk(_ n: MenuNode, _ d: Int) {
            guard out.count < maxNodes else { return }
            out.append(n)
            if d < maxDepth { for c in n.items() { walk(c, d + 1) } }
        }
        for r in roots { walk(r, 0) }
        return out
    }

    static let clickable: Set<String> = ["AXCheckBox", "AXButton", "AXRadioButton", "AXSwitch", "AXMenuButton", "AXPopUpButton", "AXDisclosureTriangle"]

    /// The control for a tile. Identifier fragments first, then the text; a control whose text
    /// only mentions the word ("Wi-Fi settings...") loses to the one named exactly.
    static func find(_ spoken: String, in nodes: [MenuNode]) -> MenuMatch {
        let cands = nodes.indices.filter { clickable.contains(nodes[$0].role) }
        guard let tile = canonical(spoken) else {
            return MenuMatcher.find(spoken, labels: cands.map { [nodes[$0].title, nodes[$0].detail] }).mapped(cands)
        }
        let byID = cands.filter { i in tile.idFragments.contains { nodes[i].identifier.lowercased().contains($0) } }
        if let first = byID.first {
            // the tile itself beats its sliders and "more" buttons
            let plain = byID.filter { !nodes[$0].identifier.lowercased().contains("slider") && !nodes[$0].identifier.lowercased().contains("more") }
            return .one((plain.first ?? first))
        }
        let words = tile.words.map(MenuText.key)
        let exact = cands.filter { i in [nodes[i].title, nodes[i].detail].map(MenuText.key).contains { words.contains($0) } }
        if let e = exact.first { return .one(e) }
        let partial = cands.filter { i in [nodes[i].title, nodes[i].detail].map(MenuText.key).contains { t in words.contains { t.contains($0) } } }
        if partial.count == 1 { return .one(partial[0]) }
        if partial.count > 1 { return .ambiguous(partial) }
        return .none
    }
}

extension MenuMatch {
    /// Maps indices of a filtered list back to the original indices.
    func mapped(_ source: [Int]) -> MenuMatch {
        switch self {
        case .one(let k): return .one(source[k])
        case .ambiguous(let ks): return .ambiguous(ks.map { source[$0] })
        case .none: return .none
        }
    }
}

// MARK: - real nodes

final class AXMenuNode: MenuNode {
    let el: AXUIElement
    init(_ el: AXUIElement) { self.el = el }

    var role: String { AX.string(el, kAXRoleAttribute) ?? "" }
    var title: String { AX.string(el, kAXTitleAttribute) ?? "" }
    var detail: String { AX.string(el, kAXDescriptionAttribute) ?? "" }
    var identifier: String { AX.string(el, "AXIdentifier") ?? "" }
    var enabled: Bool { AX.bool(el, kAXEnabledAttribute) ?? true }
    var isOn: Bool? {
        if let mark = AX.string(el, "AXMenuItemMarkChar"), !mark.isEmpty { return true }
        if let v = AX.attr(el, kAXValueAttribute) {
            if let n = v as? NSNumber { return n.intValue != 0 }
            if let s = v as? String { return s == "1" || s.lowercased() == "on" }
        }
        return nil
    }

    func items() -> [MenuNode] {
        AX.children(el).flatMap { c -> [AXUIElement] in
            AX.string(c, kAXRoleAttribute) == "AXMenu" ? AX.children(c) : [c]
        }.map { AXMenuNode($0) }
    }

    func press() -> Bool { AXUIElementPerformAction(el, kAXPressAction as CFString) == .success }

    func dismiss() {
        for c in AX.children(el) where AX.string(c, kAXRoleAttribute) == "AXMenu" {
            AXUIElementPerformAction(c, kAXCancelAction as CFString)
        }
    }

    var center: CGPoint? {
        guard let p = AX.point(el, kAXPositionAttribute), let sz = AX.size(el, kAXSizeAttribute), sz.width > 0, sz.height > 0 else { return nil }
        return CGPoint(x: p.x + sz.width / 2, y: p.y + sz.height / 2)
    }
}

enum MenuBars {
    static let controlCenterBundle = "com.apple.controlcenter"
    static let systemUIServerBundle = "com.apple.systemuiserver"
    /// From macOS 27 on, the icons at the right of the menu bar belong to this process.
    static let menuBarAgentBundle = "com.apple.MenuBarAgent"
    static let systemBundles = [controlCenterBundle, menuBarAgentBundle, systemUIServerBundle]

    static func target(app name: String?) throws -> (name: String, pid: pid_t) {
        if let name, !name.trimmingCharacters(in: .whitespaces).isEmpty {
            let info = try AppResolver.resolve(name, runningOnly: true)
            guard let run = AppResolver.runningApp(info) else { throw ToolFailure(.notFound, "\(info.name) is not running") }
            return (info.name, run.processIdentifier)
        }
        guard let front = AppResolver.frontmost() else { throw ToolFailure(.notFound, "no app is in front") }
        return (front.localizedName ?? "front app", front.processIdentifier)
    }

    /// The menu bar items (Apple, File, Edit, ...) of an app.
    static func appBar(pid: pid_t) throws -> [MenuNode] {
        try AX.requireTrusted("reading a menu bar")
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 2)
        guard let bar = AX.attr(app, kAXMenuBarAttribute), CFGetTypeID(bar) == AXUIElementGetTypeID() else {
            throw ToolFailure(.notFound, "this app has no menu bar")
        }
        return AX.children(bar as! AXUIElement).map { AXMenuNode($0) }
    }

    /// One place status items can be read from, and what it found.
    struct ExtrasSource {
        var label: String
        var read: () -> [MenuNode]
    }

    /// Roles the menu bar nests status items in. The scan looks inside them (never inside an item, whose
    /// only child is its menu and reading it opens the menu).
    static let groupingRoles: Set<String> = ["AXGroup", "AXGenericElement", "AXSplitGroup"]
    static let maxGroupDepth = 8
    static let maxScanNodes = 256

    /// The status items under the children of a bar, looking through grouping wrappers. `incomplete` is true
    /// when the depth or node limit stopped the walk, so the caller can say "not fully scanned" and not "not found".
    static func flattenBar(_ top: [MenuNode]) -> (items: [MenuNode], incomplete: Bool) {
        var items: [MenuNode] = []
        var incomplete = false
        var visited = 0
        func walk(_ nodes: [MenuNode], _ depth: Int) {
            for n in nodes {
                visited += 1
                if visited > maxScanNodes { incomplete = true; return }
                if groupingRoles.contains(n.role) {
                    if depth >= maxGroupDepth { incomplete = true; continue }
                    walk(n.items(), depth + 1)
                } else {
                    items.append(n)
                }
            }
        }
        walk(top, 0)
        return (items, incomplete)
    }

    /// What a scan of the status items saw: the items and one line per source for the error message and the
    /// diagnostic command (so a demo log says where the Control Center icon was looked for).
    struct ExtrasScan {
        var items: [MenuNode] = []
        var lines: [String] = []

        var summary: String {
            let ids = items.map { $0.identifier.isEmpty ? describe($0) : $0.identifier }
            let partial = MenuBars.incompleteBars.isEmpty ? "" : "; NOT FULLY SCANNED (limit reached): \(MenuBars.incompleteBars.sorted().joined(separator: ", "))"
            return "found \(items.count) status item(s) [\(ids.prefix(24).joined(separator: ", "))]; looked at: \(lines.joined(separator: "; "))\(partial)"
        }
    }

    /// Reads the sources in order, dropping repeats, and stops early once `until` accepts an item (the
    /// expensive hit-test sweep only runs when the cheap reads found nothing).
    static func gather(_ sources: [ExtrasSource], until: (MenuNode) -> Bool = { _ in false }) -> ExtrasScan {
        var scan = ExtrasScan()
        var seen = Set<String>()
        for src in sources {
            let nodes = src.read()
            for n in nodes {
                let key = [n.identifier, n.title, n.detail].joined(separator: "|")
                if key != "||", !seen.insert(key).inserted { continue }
                scan.items.append(n)
            }
            scan.lines.append("\(src.label) \(nodes.count)")
            if scan.items.contains(where: until) { break }
        }
        return scan
    }

    /// Test hook: replaces the real sources.
    nonisolated(unsafe) static var sourcesOverride: [ExtrasSource]?
    /// Bars the last read stopped inside (depth or node limit); named in the not-found message.
    nonisolated(unsafe) static var incompleteBars = Set<String>()

    /// The places a status item can live. macOS has moved them between releases: SystemUIServer keeps its
    /// items in AXExtrasMenuBar; the ControlCenter process has been seen with them in AXExtrasMenuBar and in
    /// its AXMenuBar (System Events scripts say `menu bar 1` of process "ControlCenter"); both are read, then
    /// the menu bar strip is hit-tested point by point, which needs no knowledge of the tree shape.
    static func extrasSources() -> [ExtrasSource] {
        if let o = sourcesOverride { return o }
        var out: [ExtrasSource] = []
        incompleteBars = []
        for id in systemBundles {
            let short = id.replacingOccurrences(of: "com.apple.", with: "")
            let runs = AppResolver.fresh(bundleID: id)
            if runs.isEmpty, id != menuBarAgentBundle { out.append(ExtrasSource(label: "\(short) not running", read: { [] })) }
            for run in runs {
                for attr in ["AXExtrasMenuBar", kAXMenuBarAttribute as String] {
                    out.append(ExtrasSource(label: "\(short) pid \(run.processIdentifier) \(attr)") {
                        let app = AXUIElementCreateApplication(run.processIdentifier)
                        AXUIElementSetMessagingTimeout(app, 2)
                        guard let bar = AX.attr(app, attr), CFGetTypeID(bar) == AXUIElementGetTypeID() else { return [] }
                        let flat = flattenBar(AX.children(bar as! AXUIElement).map { AXMenuNode($0) })
                        if flat.incomplete { incompleteBars.insert("\(short) \(attr)") }
                        return flat.items
                    })
                }
                out.append(ExtrasSource(label: "\(short) pid \(run.processIdentifier) AXChildren") {
                    let app = AXUIElementCreateApplication(run.processIdentifier)
                    AXUIElementSetMessagingTimeout(app, 2)
                    return AX.children(app).flatMap { c -> [AXUIElement] in
                        let r = AX.string(c, kAXRoleAttribute) ?? ""
                        return r == "AXMenuBar" ? AX.children(c) : (r == "AXMenuBarItem" || r == "AXMenuExtra" ? [c] : [])
                    }.map { AXMenuNode($0) }
                })
            }
        }
        // Menu bar apps (accessory apps) present their own AXExtrasMenuBar on their application element.
        out.append(ExtrasSource(label: "accessory apps' AXExtrasMenuBar") {
            let system = Set(systemBundles)
            var nodes: [MenuNode] = []
            for run in AppResolver.freshRunning().filter({ $0.activationPolicy == .accessory && !system.contains($0.bundleIdentifier ?? "") }).prefix(24) {
                let app = AXUIElementCreateApplication(run.processIdentifier)
                AXUIElementSetMessagingTimeout(app, 0.5)
                guard let bar = AX.attr(app, "AXExtrasMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID() else { continue }
                nodes += flattenBar(AX.children(bar as! AXUIElement).map { AXMenuNode($0) }).items
            }
            return nodes
        })
        let pids = Set(systemBundles.flatMap { AppResolver.fresh(bundleID: $0) }.map(\.processIdentifier))
        out.append(ExtrasSource(label: "menu bar hit-test sweep") { sweepMenuBar(owners: pids) })
        return out
    }

    /// Whether what a hit-test found in the menu bar is a status item: of a system process, or marked
    /// as one by its identifier whatever process draws it. A plain button counts in the system's own.
    static func isStatusItem(role: String, ours: Bool, known: Bool) -> Bool {
        let bar = ["AXMenuBarItem", "AXMenuExtra", "AXMenuBarExtra", "AXStatusItem"].contains(role)
        return known || (ours && (bar || ["AXButton", "AXMenuButton", "AXPopUpButton"].contains(role)))
    }

    /// Walks the right part of the menu bar with accessibility hit-tests and returns the status items that
    /// belong to the system processes in `owners`. Read only.
    static func sweepMenuBar(owners: Set<pid_t>) -> [MenuNode] {
        guard AXIsProcessTrusted(), let screen = Displays.bounds().first else { return [] }
        let sys = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(sys, 1)
        var found: [MenuNode] = []
        var seen = Set<String>()
        var x = screen.maxX - 6
        let y = screen.minY + 10
        while x > screen.maxX - 700 {
            var hit: AXUIElement?
            if AXUIElementCopyElementAtPosition(sys, Float(x), Float(y), &hit) == .success, var el = hit {
                for _ in 0..<3 {
                    var pid: pid_t = 0
                    AXUIElementGetPid(el, &pid)
                    let role = AX.string(el, kAXRoleAttribute) ?? ""
                    let known = AX.string(el, "AXIdentifier")?.hasPrefix("com.apple.menuextra") ?? false
                    if isStatusItem(role: role, ours: owners.contains(pid), known: known) {
                        let n = AXMenuNode(el)
                        let key = n.identifier + "|" + n.title + "|" + n.detail
                        if seen.insert(key).inserted { found.append(n) }
                        break
                    }
                    guard let parent = AX.attr(el, kAXParentAttribute), CFGetTypeID(parent) == AXUIElementGetTypeID() else { break }
                    el = parent as! AXUIElement
                }
            }
            x -= 10
        }
        return found
    }

    /// Status items at the right of the menu bar: Control Center, Wi-Fi, Battery, Clock and the
    /// SystemUIServer extras, plus third-party items of their own apps are not included.
    static func scan(until: (MenuNode) -> Bool = { _ in false }) throws -> ExtrasScan {
        if sourcesOverride == nil { try AX.requireTrusted("reading the menu bar status items") }
        return gather(extrasSources(), until: until)
    }

    static func extras() throws -> [MenuNode] { try scan().items }

    /// Presses a status item: AXPress first, then a click at its middle when the press is refused.
    static func pressStatusItem(_ n: MenuNode) -> Bool {
        if n.press() { return true }
        guard let c = n.center else { return false }
        return (try? Mouse.click(at: c)) != nil
    }

    static func describe(_ n: MenuNode) -> String {
        let t = n.title.isEmpty ? n.detail : n.title
        return t.isEmpty ? n.identifier : t
    }
}

/// `nf-exec-mac --diagnose-menubar`: prints what the menu bar status item lookup sees, with no click and no
/// focus change. Run it from a Terminal that has Accessibility permission; the output says which reads find
/// the Control Center icon on this macOS, which is what the next demo log needs when it cannot be opened.
public enum MenuBarDiagnostic {
    public static func report(trusted: Bool = AXIsProcessTrusted()) -> String {
        var out: [String] = []
        out.append("nf-exec-mac menu bar diagnostic")
        out.append("macOS \(ProcessInfo.processInfo.operatingSystemVersionString), Accessibility trusted: \(trusted)")
        if !trusted && MenuBars.sourcesOverride == nil {
            out.append("Accessibility is not granted to this process (or to the Terminal that started it), so no status item can be read.")
            return out.joined(separator: "\n") + "\n"
        }
        for id in MenuBars.systemBundles {
            let runs = MenuBars.sourcesOverride == nil ? AppResolver.fresh(bundleID: id) : []
            out.append("process \(id): " + (runs.isEmpty ? "not found" : runs.map { "pid \($0.processIdentifier)" }.joined(separator: ", ")))
        }
        let scan = MenuBars.gather(MenuBars.extrasSources())
        out.append("sources: " + scan.lines.joined(separator: "; "))
        out.append("status items: \(scan.items.count)")
        for (i, n) in scan.items.enumerated() {
            let c = n.center.map { "(\(Int($0.x)),\(Int($0.y)))" } ?? "-"
            out.append("  \(i + 1). role=\(n.role) id=\(n.identifier.isEmpty ? "-" : n.identifier) title=\(n.title.isEmpty ? "-" : n.title) description=\(n.detail.isEmpty ? "-" : n.detail) at \(c)")
        }
        if let k = ExtrasCatalog.controlCenterItem(in: scan.items) {
            out.append("control_center: item \(k + 1) would be pressed (\(MenuBars.describe(scan.items[k])))")
        } else {
            out.append("control_center: NOT FOUND among the items above")
        }
        for spoken in ["wifi", "battery", "clock"] {
            switch ExtrasCatalog.pick(spoken, from: scan.items) {
            case .one(let k): out.append("\(spoken): item \(k + 1)")
            case .ambiguous(let ks): out.append("\(spoken): ambiguous \(ks.map { $0 + 1 })")
            case .none: out.append("\(spoken): not found")
            }
        }
        if MenuBars.sourcesOverride == nil, let screen = Displays.bounds().first {
            out.append("hit-test along the menu bar (x: role, owner pid, identifier):")
            let sys = AXUIElementCreateSystemWide()
            AXUIElementSetMessagingTimeout(sys, 1)
            var x = screen.maxX - 8
            while x > screen.maxX - 640 {
                var hit: AXUIElement?
                if AXUIElementCopyElementAtPosition(sys, Float(x), Float(screen.minY + 10), &hit) == .success, let el = hit {
                    var pid: pid_t = 0
                    AXUIElementGetPid(el, &pid)
                    out.append("  \(Int(x)): \(AX.string(el, kAXRoleAttribute) ?? "-"), pid \(pid), \(AX.string(el, "AXIdentifier") ?? "-"), \(AX.string(el, kAXDescriptionAttribute) ?? AX.string(el, kAXTitleAttribute) ?? "-")")
                } else {
                    out.append("  \(Int(x)): nothing")
                }
                x -= 40
            }
        }
        return out.joined(separator: "\n") + "\n"
    }
}
