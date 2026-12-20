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
    static func resolve(path: [String], roots: [MenuNode], settle: () -> Void = { usleep(120_000) }) throws -> [Step] {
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
                throw ToolFailure(.notFound, "no menu item '\(spoken)'" + (i > 0 ? " under \(chain.last?.title ?? "")" : ""),
                                  extra: ["available": .strings(level.map { $0.title.isEmpty ? $0.detail : $0.title })])
            case .ambiguous(let ks):
                throw ToolFailure(.ambiguous, "'\(spoken)' matches more than one menu item",
                                  extra: ["candidates": .strings(ks.map { level[$0].title.isEmpty ? level[$0].detail : level[$0].title })])
            }
        }
        return chain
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
}

enum MenuBars {
    static let controlCenterBundle = "com.apple.controlcenter"
    static let systemUIServerBundle = "com.apple.systemuiserver"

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

    /// Status items at the right of the menu bar: Control Center, Wi-Fi, Battery, Clock and the
    /// SystemUIServer extras, plus third-party items of their own apps are not included.
    static func extras() throws -> [MenuNode] {
        try AX.requireTrusted("reading the menu bar status items")
        var out: [MenuNode] = []
        for id in [controlCenterBundle, systemUIServerBundle] {
            for run in AppResolver.fresh(bundleID: id) {
                let app = AXUIElementCreateApplication(run.processIdentifier)
                AXUIElementSetMessagingTimeout(app, 2)
                if let bar = AX.attr(app, "AXExtrasMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID() {
                    out += AX.children(bar as! AXUIElement).map { AXMenuNode($0) }
                }
            }
        }
        return out
    }

    static func describe(_ n: MenuNode) -> String {
        let t = n.title.isEmpty ? n.detail : n.title
        return t.isEmpty ? n.identifier : t
    }
}
