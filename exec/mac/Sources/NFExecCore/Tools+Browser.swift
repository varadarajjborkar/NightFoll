import AppKit
import Foundation
import UniformTypeIdentifiers
import MCP

enum BrowserFamily { case safari, chromium, firefox }

struct Browser: Sendable {
    var name: String
    var bundleID: String
    var family: BrowserFamily
}

enum BrowserKit {
    static let known: [Browser] = [
        Browser(name: "Safari", bundleID: "com.apple.Safari", family: .safari),
        Browser(name: "Google Chrome", bundleID: "com.google.Chrome", family: .chromium),
        Browser(name: "Brave Browser", bundleID: "com.brave.Browser", family: .chromium),
        Browser(name: "Microsoft Edge", bundleID: "com.microsoft.edgemac", family: .chromium),
        Browser(name: "Arc", bundleID: "company.thebrowser.Browser", family: .chromium),
        Browser(name: "Vivaldi", bundleID: "com.vivaldi.Vivaldi", family: .chromium),
        Browser(name: "Opera", bundleID: "com.operasoftware.Opera", family: .chromium),
        Browser(name: "Chromium", bundleID: "org.chromium.Chromium", family: .chromium),
        Browser(name: "Comet", bundleID: "ai.perplexity.comet", family: .chromium),
        Browser(name: "Dia", bundleID: "company.thebrowser.dia", family: .chromium),
        Browser(name: "Firefox", bundleID: "org.mozilla.firefox", family: .firefox),
    ]

    static func isRunning(_ b: Browser) -> Bool { !AppResolver.fresh(bundleID: b.bundleID).isEmpty }

    /// Every installed app that opens both web links and HTML files: the generic definition of
    /// a browser, so Zen, Orion, Floorp or any new one works without a list entry. Both are
    /// needed: ChatGPT.app claims https links, while Notes and editors claim HTML files.
    static func webHandlers() -> [(name: String, bundleID: String, url: URL)] {
        let urls = NSWorkspace.shared.urlsForApplications(toOpen: URL(string: "https://example.com")!)
        let html = Set(NSWorkspace.shared.urlsForApplications(toOpen: UTType.html).compactMap { Bundle(url: $0)?.bundleIdentifier })
        var seen = Set<String>()
        return urls.compactMap { u in
            guard let b = Bundle(url: u), let id = b.bundleIdentifier, html.contains(id), seen.insert(id).inserted else { return nil }
            let name = (b.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String)
                ?? (b.object(forInfoDictionaryKey: "CFBundleName") as? String)
                ?? u.deletingPathExtension().lastPathComponent
            return (name, id, u)
        }
    }

    /// A named browser for opening a link: a known one, else any installed web handler whose
    /// name matches. Families of unknown browsers are guessed for the tab tools.
    static func pickForOpen(_ name: String) -> Browser? {
        if let b = try? pick(name, requireRunning: false) { return b }
        let q = Fuzzy.normalize(name.replacingOccurrences(of: "browser", with: "", options: .caseInsensitive))
        guard !q.isEmpty else { return nil }
        let hs = webHandlers()
        guard let h = hs.first(where: { Fuzzy.normalize($0.name) == q }) ?? hs.first(where: { Fuzzy.normalize($0.name).hasPrefix(q) }) else { return nil }
        let fam: BrowserFamily = ["zen", "floorp", "librewolf", "waterfox", "mozilla"].contains { h.bundleID.lowercased().contains($0) } ? .firefox : .chromium
        return Browser(name: h.name, bundleID: h.bundleID, family: fam)
    }

    /// The frontmost app when it is a web handler: a link with no browser named opens where
    /// the user already browses, not in the system default (Safari in the 2026-12-20 demo).
    static func frontmostWebHandler() -> Browser? {
        guard let front = AppResolver.frontmost(), let id = front.bundleIdentifier else { return nil }
        if let b = known.first(where: { $0.bundleID == id }) { return b }
        guard let h = webHandlers().first(where: { $0.bundleID == id }) else { return nil }
        return Browser(name: h.name, bundleID: id, family: .chromium)
    }

    static func defaultBrowser() -> Browser? {
        guard let url = NSWorkspace.shared.urlForApplication(toOpen: URL(string: "https://example.com")!),
              let id = Bundle(url: url)?.bundleIdentifier else { return nil }
        return known.first { $0.bundleID == id }
    }

    /// Picks the browser to act on: explicit name, else the frontmost browser, else default if running, else any running.
    static func pick(_ name: String?, requireRunning: Bool = true) throws -> Browser {
        if let name, !name.trimmingCharacters(in: .whitespaces).isEmpty {
            let q = Fuzzy.normalize(name)
            let alias = AppAliases.canonical(name).map(Fuzzy.normalize)
            if let b = known.first(where: { Fuzzy.normalize($0.name) == q || Fuzzy.normalize($0.name) == alias || $0.bundleID.lowercased() == name.lowercased() })
                ?? known.first(where: { Fuzzy.normalize($0.name).hasPrefix(q) }) {
                if requireRunning, !isRunning(b) { throw ToolFailure(.notFound, "\(b.name) is not running") }
                return b
            }
            throw ToolFailure(.notFound, "'\(name)' is not a supported browser", extra: ["browsers": .strings(known.map(\.name))])
        }
        if let front = AppResolver.frontmost()?.bundleIdentifier, let b = known.first(where: { $0.bundleID == front }) { return b }
        if let d = defaultBrowser(), isRunning(d) { return d }
        if let r = known.first(where: isRunning) { return r }
        if !requireRunning, let d = defaultBrowser() { return d }
        throw ToolFailure(.notFound, "no browser is running")
    }

    struct Tab { var index: Int; var title: String; var url: String; var active: Bool }


    static func listTabs(_ b: Browser) async throws -> [Tab] {
        let src: String
        switch b.family {
        case .safari:
            src = """
            tell application id "\(b.bundleID)"
              if (count of windows) is 0 then return ""
              set w to front window
              set ts to name of tabs of w
              set us to URL of tabs of w
              set ai to index of current tab of w
              set out to ""
              repeat with i from 1 to count of ts
                set u to item i of us
                if u is missing value then set u to ""
                set out to out & i & (ASCII character 31) & (item i of ts) & (ASCII character 31) & u & (ASCII character 31) & (i is ai) & (ASCII character 30)
              end repeat
              return out
            end tell
            """
        case .chromium:
            src = """
            tell application id "\(b.bundleID)"
              if (count of windows) is 0 then return ""
              set w to front window
              set ts to title of tabs of w
              set us to URL of tabs of w
              set ai to active tab index of w
              set out to ""
              repeat with i from 1 to count of ts
                set out to out & i & (ASCII character 31) & (item i of ts) & (ASCII character 31) & (item i of us) & (ASCII character 31) & (i is ai) & (ASCII character 30)
              end repeat
              return out
            end tell
            """
        case .firefox:
            throw ToolFailure(.unsupported, "Firefox has no scripting interface for tabs; use ui_key (cmd+1..9, ctrl+tab) instead")
        }
        let raw = try await Script.run(src, target: b.name, bundleID: b.bundleID, timeout: 20)
        return parseTabs(raw)
    }

    static func parseTabs(_ raw: String) -> [Tab] {
        raw.split(separator: "\u{1E}", omittingEmptySubsequences: true).compactMap { rec in
            let f = rec.split(separator: "\u{1F}", maxSplits: 3, omittingEmptySubsequences: false).map(String.init)
            guard f.count == 4, let i = Int(f[0].trimmingCharacters(in: .whitespacesAndNewlines)) else { return nil }
            return Tab(index: i, title: f[1], url: f[2], active: f[3].trimmingCharacters(in: .whitespacesAndNewlines) == "true")
        }
    }

    /// Resolves 1-based (negative from the end) index or a title/url match to tab indexes.
    static func select(_ tabs: [Tab], index: Int?, match: String?) throws -> [Tab] {
        if tabs.isEmpty { throw ToolFailure(.notFound, "the front browser window has no tabs") }
        if let index {
            let i = index > 0 ? index : tabs.count + index + 1
            guard i >= 1, i <= tabs.count else { throw ToolFailure(.notFound, "tab \(index) does not exist; the window has \(tabs.count) tabs") }
            return [tabs[i - 1]]
        }
        guard let m = match, !m.trimmingCharacters(in: .whitespaces).isEmpty else {
            if let a = tabs.first(where: { $0.active }) { return [a] }
            throw ToolFailure(.failed, "no tab specified")
        }
        let q = Fuzzy.normalize(m), raw = m.lowercased()
        let hits = tabs.filter { Fuzzy.normalize($0.title).contains(q) || $0.url.lowercased().contains(raw) }
        if hits.isEmpty { throw ToolFailure(.notFound, "no tab matches '\(m)'", extra: ["tabs": .strings(tabs.map { "\($0.index): \($0.title)" })]) }
        return hits
    }

    /// The tab one step right (next) or left (previous) of the active tab, wrapping at the ends.
    static func relative(_ tabs: [Tab], _ direction: String) throws -> Tab {
        if tabs.isEmpty { throw ToolFailure(.notFound, "the front browser window has no tabs") }
        guard direction == "next" || direction == "previous" else {
            throw ToolFailure(.failed, "relative must be next or previous")
        }
        let pos = tabs.firstIndex(where: { $0.active }) ?? 0
        let step = direction == "next" ? 1 : tabs.count - 1
        return tabs[(pos + step) % tabs.count]
    }

    static func tabValue(_ t: Tab) -> Value {
        .object(["index": .int(t.index), "title": .string(t.title), "url": .string(t.url), "active": .bool(t.active)])
    }

    static func normalizeURL(_ s: String) throws -> URL {
        var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.isEmpty { throw ToolFailure(.failed, "empty URL") }
        let lower = t.lowercased()
        for bad in ["javascript:", "data:", "vbscript:", "blob:"] where lower.hasPrefix(bad) {
            throw ToolFailure(.failed, "refusing to open a \(bad) URL")
        }
        if !t.contains("://"), !t.hasPrefix("about:"), !t.hasPrefix("mailto:") {
            if t.contains(" ") || !(t.contains(".") || t.hasPrefix("localhost")) {
                t = "https://www.google.com/search?q=" + (t.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? t)
            } else { t = "https://" + t }
        }
        guard let u = URL(string: t), let scheme = u.scheme?.lowercased(), ["http", "https", "file", "about", "mailto", "ftp"].contains(scheme) else {
            throw ToolFailure(.failed, "unsupported or invalid URL '\(s)'")
        }
        return u
    }

    static func applescriptString(_ s: String) -> String { Script.quote(s) }
}

extension ToolRegistry {
    func registerBrowser() {
        register("browser_tab_list") { args in
            let b = try BrowserKit.pick(args.string("browser"))
            let tabs = try await BrowserKit.listTabs(b)
            let active = tabs.first(where: { $0.active })
            return ToolOutput("\(tabs.count) tabs in \(b.name)\(active.map { "; active: \($0.title)" } ?? "").",
                              ["browser": .string(b.name), "tabs": .array(tabs.map(BrowserKit.tabValue)), "count": .int(tabs.count)])
        }

        register("browser_tab_switch") { args in
            let given = ["index", "match", "relative"].filter { args.has($0) }
            guard !given.isEmpty else { throw ToolFailure(.failed, "give an index, a match or relative (next or previous)") }
            guard given.count == 1 else { throw ToolFailure(.failed, "give only one of index, match and relative") }
            let b = try BrowserKit.pick(args.string("browser"))
            if b.family == .firefox, let rel = args.string("relative") {
                let chord = rel == "previous" ? "ctrl+shift+tab" : "ctrl+tab"
                if args.dry { return args.wouldDo("press \(chord) in Firefox") }
                try Keyboard.press(chord: chord)
                return ToolOutput("Switched to the \(rel) tab.", ["browser": .string(b.name), "route": .string(chord)])
            }
            if b.family == .firefox {
                guard let i = args.int("index"), i >= 1, i <= 8 else { throw ToolFailure(.unsupported, "Firefox tab switching supports index 1 to 8 only") }
                if args.dry { return args.wouldDo("press cmd+\(i) in Firefox") }
                try Keyboard.press(chord: "cmd+\(i)")
                return ToolOutput("Switched to tab \(i).", ["browser": .string(b.name), "route": .string("cmd+\(i)")])
            }
            let tabs = try await BrowserKit.listTabs(b)
            let hits = try args.string("relative").map { [try BrowserKit.relative(tabs, $0)] }
                ?? BrowserKit.select(tabs, index: args.int("index"), match: args.string("match"))
            var target = hits[0]
            if hits.count > 1 {
                let exact = hits.filter { Fuzzy.normalize($0.title) == Fuzzy.normalize(args.string("match") ?? "") }
                if exact.count == 1 { target = exact[0] } else if let after = hits.first(where: { !$0.active }) { target = after } else {
                    throw ToolFailure(.ambiguous, "'\(args.string("match") ?? "")' matches \(hits.count) tabs", extra: ["candidates": .array(hits.map(BrowserKit.tabValue))])
                }
            }
            if args.dry { return args.wouldDo("switch \(b.name) to tab \(target.index): \(target.title)", ["tab": BrowserKit.tabValue(target)]) }
            let src: String
            switch b.family {
            case .safari:
                src = "tell application id \"\(b.bundleID)\" to tell front window to set current tab to tab \(target.index)"
            default:
                src = "tell application id \"\(b.bundleID)\" to tell front window to set active tab index to \(target.index)"
            }
            _ = try await Script.run(src, target: b.name, bundleID: b.bundleID)
            return ToolOutput("Switched to tab \(target.index): \(target.title).", ["browser": .string(b.name), "tab": BrowserKit.tabValue(target), "candidates": .int(hits.count)])
        }

        register("browser_tab_close") { args in
            let b = try BrowserKit.pick(args.string("browser"))
            if b.family == .firefox {
                if args.dry { return args.wouldDo("press cmd+w in Firefox") }
                guard !args.has("index"), !args.has("match") else { throw ToolFailure(.unsupported, "Firefox can only close the current tab") }
                try Keyboard.press(chord: "cmd+w")
                return ToolOutput("Closed the current tab.", ["browser": .string(b.name), "route": .string("cmd+w")])
            }
            let tabs = try await BrowserKit.listTabs(b)
            let hits = try BrowserKit.select(tabs, index: args.int("index"), match: args.string("match"))
            if hits.count > 5 {
                throw ToolFailure(.ambiguous, "'\(args.string("match") ?? "")' matches \(hits.count) tabs; refusing to close more than 5", extra: ["candidates": .array(hits.map(BrowserKit.tabValue))])
            }
            if args.dry { return args.wouldDo("close \(hits.count) tab(s) in \(b.name): \(hits.map(\.title).joined(separator: ", "))", ["tabs": .array(hits.map(BrowserKit.tabValue))]) }
            var lines: [String] = ["tell application id \"\(b.bundleID)\"", "tell front window"]
            for t in hits.sorted(by: { $0.index > $1.index }) { lines.append("close tab \(t.index)") }
            lines += ["end tell", "end tell"]
            _ = try await Script.run(lines.joined(separator: "\n"), target: b.name, bundleID: b.bundleID)
            return ToolOutput("Closed \(hits.count) tab(s): \(hits.map(\.title).joined(separator: ", ")).", ["browser": .string(b.name), "closed": .array(hits.map(BrowserKit.tabValue))])
        }

        register("browser_tab_new") { args in
            let b = try BrowserKit.pick(args.string("browser"), requireRunning: false)
            let url = try args.string("url").map { try BrowserKit.normalizeURL($0) }
            if args.dry { return args.wouldDo("open a new tab in \(b.name)\(url.map { " at \($0.absoluteString)" } ?? "")", ["browser": .string(b.name)]) }
            if !BrowserKit.isRunning(b) || b.family == .firefox {
                guard let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: b.bundleID) else { throw ToolFailure(.notFound, "\(b.name) is not installed") }
                let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
                _ = try? await NSWorkspace.shared.open([url ?? URL(string: "about:blank")!], withApplicationAt: appURL, configuration: cfg)
                return ToolOutput("Opened a new tab in \(b.name).", ["browser": .string(b.name), "url": .string(url?.absoluteString ?? "")])
            }
            let u = url.map { BrowserKit.applescriptString($0.absoluteString) }
            let src: String
            switch b.family {
            case .safari:
                src = """
                tell application id "\(b.bundleID)"
                  if (count of windows) is 0 then make new document
                  tell front window to set current tab to (make new tab \(u.map { "with properties {URL:\($0)}" } ?? ""))
                  activate
                end tell
                """
            default:
                src = """
                tell application id "\(b.bundleID)"
                  if (count of windows) is 0 then make new window
                  tell front window to make new tab \(u.map { "with properties {URL:\($0)}" } ?? "")
                  activate
                end tell
                """
            }
            _ = try await Script.run(src, target: b.name, bundleID: b.bundleID)
            return ToolOutput("Opened a new tab in \(b.name)\(url.map { " at \($0.host ?? $0.absoluteString)" } ?? "").", ["browser": .string(b.name), "url": .string(url?.absoluteString ?? "")])
        }

        register("browser_open_url") { args in
            let url = try BrowserKit.normalizeURL(try args.requireString("url"))
            let named = args.string("browser").flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 }
            let b: Browser? = named.map { BrowserKit.pickForOpen($0) } ?? BrowserKit.frontmostWebHandler()
            if let name = named, b == nil {
                throw ToolFailure(.notFound, "'\(name)' is not an installed browser", extra: ["browsers": .strings(BrowserKit.webHandlers().map(\.name))])
            }
            if args.dry { return args.wouldDo("open \(url.absoluteString) in \(b?.name ?? "the default browser")", ["url": .string(url.absoluteString)]) }
            let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
            if let b {
                guard let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: b.bundleID) else { throw ToolFailure(.notFound, "\(b.name) is not installed") }
                _ = try await NSWorkspace.shared.open([url], withApplicationAt: appURL, configuration: cfg)
            } else {
                _ = try await NSWorkspace.shared.open(url, configuration: cfg)
            }
            return ToolOutput("Opened \(url.host ?? url.absoluteString) in \(b?.name ?? "the default browser").", ["url": .string(url.absoluteString), "browser": .string(b?.name ?? "default")])
        }

        register("browser_reload") { args in
            let b = try BrowserKit.pick(args.string("browser"))
            if args.dry { return args.wouldDo("reload the current tab in \(b.name)") }
            let src: String
            switch b.family {
            case .safari: src = "tell application id \"\(b.bundleID)\" to tell front window to set URL of current tab to (URL of current tab)"
            case .chromium: src = "tell application id \"\(b.bundleID)\" to tell front window to reload active tab"
            case .firefox:
                try Keyboard.press(chord: "cmd+r")
                return ToolOutput("Reloaded.", ["browser": .string(b.name), "route": .string("cmd+r")])
            }
            _ = try await Script.run(src, target: b.name, bundleID: b.bundleID)
            return ToolOutput("Reloaded the current tab in \(b.name).", ["browser": .string(b.name)])
        }
    }
}
