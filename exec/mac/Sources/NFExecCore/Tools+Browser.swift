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

    static func family(forBundle id: String) -> BrowserFamily {
        if let b = known.first(where: { $0.bundleID == id }) { return b.family }
        let gecko = ["zen", "floorp", "librewolf", "waterfox", "mozilla", "firefox"]
        return gecko.contains { id.lowercased().contains($0) } ? .firefox : .chromium
    }

    /// A named browser: a known one, else any installed web handler whose name matches
    /// ("Comet Browser", "the Comet", "chrome browser", "Zen"). Nil when nothing matches.
    static func named(_ name: String, handlers: [(name: String, bundleID: String, url: URL)]? = nil) -> Browser? {
        let knownPairs = known.map { (name: $0.name, bundleID: $0.bundleID) }
        let visible = visibleBrowserIDs()
        if let k = BrowserNames.match(name, in: knownPairs, visible: visible), let b = known.first(where: { $0.bundleID == k.bundleID }) { return b }
        let hs = handlers ?? webHandlers()
        guard let h = BrowserNames.match(name, in: hs.map { (name: $0.name, bundleID: $0.bundleID) }, visible: visible) else { return nil }
        return Browser(name: h.name, bundleID: h.bundleID, family: family(forBundle: h.bundleID))
    }

    static func pickForOpen(_ name: String) -> Browser? { BrowserNames.isGeneric(name) ? nil : named(name) }

    /// The frontmost app when it is a web handler: a link with no browser named opens where
    /// the user already browses, not in the system default (Safari in the 2026-12-20 demo).
    static func frontmostWebHandler() -> Browser? {
        guard let front = AppResolver.frontmost(), let id = front.bundleIdentifier else { return nil }
        if let b = known.first(where: { $0.bundleID == id }) { return b }
        guard let h = webHandlers().first(where: { $0.bundleID == id }) else { return nil }
        return Browser(name: h.name, bundleID: id, family: family(forBundle: id))
    }

    /// Bundle ids of the browsers that have a window on screen (not minimised, not hidden).
    static func visibleBrowserIDs() -> Set<String> {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else { return [] }
        let handlerIDs = Set(webHandlers().map(\.bundleID))
        var ids = Set<String>()
        for w in list where (w[kCGWindowLayer as String] as? Int) == 0 {
            guard let pid = w[kCGWindowOwnerPID as String] as? Int32, let id = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier else { continue }
            if known.contains(where: { $0.bundleID == id }) || handlerIDs.contains(id) { ids.insert(id) }
        }
        return ids
    }

    /// The browser with the front-most visible window, when a non-browser app (a terminal, the
    /// voice overlay) is the active app. The z-order of on-screen layer 0 windows decides.
    static func topmostBrowser() -> Browser? {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else { return nil }
        let handlers = webHandlers()
        for w in list where (w[kCGWindowLayer as String] as? Int) == 0 {
            guard let pid = w[kCGWindowOwnerPID as String] as? Int32, let id = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier else { continue }
            if let b = known.first(where: { $0.bundleID == id }) { return b }
            if let h = handlers.first(where: { $0.bundleID == id }) { return Browser(name: h.name, bundleID: id, family: family(forBundle: id)) }
        }
        return nil
    }

    /// The browser last acted on or seen in front, for when none is on screen.
    nonisolated(unsafe) static var lastUsed: Browser?

    /// THE browser the user is looking at, never the system default while another is visible:
    /// the frontmost app if it is a browser, else the browser with the top visible window, else
    /// the browser used last that still runs. A separate attention module may replace this.
    static func frontmostVisibleBrowser() -> Browser? {
        if let b = frontmostWebHandler() ?? topmostBrowser() {
            lastUsed = b
            return b
        }
        if let b = lastUsed, isRunning(b) { return b }
        return nil
    }

    static func defaultBrowser() -> Browser? {
        guard let url = NSWorkspace.shared.urlForApplication(toOpen: URL(string: "https://example.com")!),
              let id = Bundle(url: url)?.bundleIdentifier else { return nil }
        if let b = known.first(where: { $0.bundleID == id }) { return b }
        guard let h = webHandlers().first(where: { $0.bundleID == id }) else { return nil }
        return Browser(name: h.name, bundleID: id, family: family(forBundle: id))
    }

    /// Picks the browser to act on. A name ("Comet Browser", "the Comet", "Google Chrome") picks that
    /// browser among the known ones and every installed web handler; no name, or "the browser",
    /// means the frontmost browser, else the one with the top window, else the default if running,
    /// else any running one.
    static func pick(_ name: String?, requireRunning: Bool = true) throws -> Browser {
        if !BrowserNames.isGeneric(name), let name {
            guard let b = named(name) else {
                throw ToolFailure(.notFound, "'\(name)' is not an installed browser", extra: ["browsers": .strings(webHandlers().map(\.name))])
            }
            if requireRunning, !isRunning(b) { throw ToolFailure(.notFound, "\(b.name) is not running") }
            lastUsed = b
            return b
        }
        if let b = frontmostVisibleBrowser() { return b }
        if let d = defaultBrowser(), isRunning(d) { return d }
        if let r = known.first(where: isRunning) { return r }
        if !requireRunning, let d = defaultBrowser() { return d }
        throw ToolFailure(.notFound, "no browser is running")
    }

    /// Apple Events are used only when the user already granted them for this browser. Never asks.
    nonisolated(unsafe) static var automationGranted: (Browser) -> Bool = { b in
        b.family != .firefox && PermissionProbe.automationState(bundleID: b.bundleID) == .granted
    }

    static func canScript(_ b: Browser) -> Bool { automationGranted(b) }

    struct Tab {
        var index: Int
        /// The page's title without the browser's state decoration (" - Memory usage - 231 MB").
        var title: String
        var url: String
        var active: Bool

        init(index: Int, title: String, url: String, active: Bool) {
            self.index = index
            self.title = TabTitles.clean(title)
            self.url = url
            self.active = active
        }
    }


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
        let hits = tabs.filter { TabTitles.matches(title: $0.title, url: $0.url, spoken: m) || $0.url.lowercased().contains(m.lowercased()) }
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

/// Tab control through Accessibility and the keyboard, for when Apple Events are not available.
enum BrowserAX {
    struct TabElement { var tab: BrowserKit.Tab; var node: StripNode }

    static func isAutomationDenied(_ f: ToolFailure) -> Bool {
        f.code == .permissionDenied && f.extra["permission"] == .string(Permission.automation.rawValue)
    }

    /// The tab strip of the browser's front window, read from its accessibility structure (see
    /// `TabStrip`), with a probe of the roles seen for the message when none is found.
    static func strip(pid: pid_t) -> (tabs: [TabElement], probe: String) {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 2)
        AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
        AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
        guard let win = AX.focusedWindow(of: pid) else { return ([], "no window") }
        let found = TabStrip.find(in: AXStripNode(win))
        let tabs = TabStrip.entries(found)
        return (zip(tabs, found.tabs).map { TabElement(tab: $0, node: $1) }, found.probe)
    }

    static func tabs(pid: pid_t) -> [TabElement] { strip(pid: pid).tabs }

    /// Whether a page or window title holds the spoken text (also without a domain ending).
    static func titleMatches(_ title: String, _ spoken: String) -> Bool {
        (try? select([BrowserKit.Tab(index: 1, title: title, url: "", active: true)], index: nil, match: spoken))?.isEmpty == false
    }

    /// Tabs whose title holds the spoken text. A spoken address ("instagram dot com") is also
    /// tried without its domain ending, because the title of that page is "Instagram".
    static func select(_ tabs: [BrowserKit.Tab], index: Int?, match: String?) throws -> [BrowserKit.Tab] {
        guard index == nil, let m = match, !m.trimmingCharacters(in: .whitespaces).isEmpty else {
            return try BrowserKit.select(tabs, index: index, match: match)
        }
        let hits = tabs.filter { TabTitles.matches(title: $0.title, url: $0.url, spoken: m) }
        if hits.isEmpty { throw ToolFailure(.notFound, "no tab matches '\(m)'", extra: ["tabs": .strings(tabs.map { "\($0.index): \($0.title)" })]) }
        return hits
    }
}

extension ToolRegistry {
    func registerBrowser() {
        register("browser_tab_list") { args in
            let b = try BrowserKit.pick(args.string("browser"))
            if BrowserKit.canScript(b) {
                do {
                    let tabs = try await BrowserKit.listTabs(b)
                    let active = tabs.first(where: { $0.active })
                    return ToolOutput("\(tabs.count) tabs in \(b.name)\(active.map { "; active: \($0.title)" } ?? "").",
                                      ["browser": .string(b.name), "tabs": .array(tabs.map(BrowserKit.tabValue)), "count": .int(tabs.count), "route": .string("apple_events")])
                } catch let f as ToolFailure where BrowserKit.fallsBack(f) {}
            }
            return try BrowserKit.keyboard(b).list()
        }

        register("browser_tab_switch") { args in
            let given = ["index", "match", "relative"].filter { args.has($0) }
            guard !given.isEmpty else { throw ToolFailure(.failed, "give an index, a match or relative (next or previous)") }
            guard given.count == 1 else { throw ToolFailure(.failed, "give only one of index, match and relative") }
            if let rel = args.string("relative"), rel != "next", rel != "previous" { throw ToolFailure(.failed, "relative must be next or previous") }
            let b = try BrowserKit.pick(args.string("browser"))
            if args.dry {
                let how: String
                if let rel = args.string("relative") { how = BrowserKeys.relative(next: rel == "next", family: b.family)[0] }
                else if let i = args.int("index") { how = BrowserKeys.index(i, count: nil) ?? "the tab strip" }
                else { how = "the tab strip or tab search" }
                return args.wouldDo("switch \(b.name) tabs with \(how)", ["browser": .string(b.name), "keys": .string(how), "route": .string(BrowserKit.canScript(b) ? "apple_events" : "keyboard")])
            }
            if BrowserKit.canScript(b) {
                do { return try await BrowserKit.scriptedSwitch(b, args) } catch let f as ToolFailure where BrowserKit.fallsBack(f) {}
            }
            let kb = try BrowserKit.keyboard(b)
            if let rel = args.string("relative") { return try await kb.switchRelative(next: rel == "next") }
            if let i = args.int("index") { return try await kb.switchIndex(i) }
            return try await kb.switchMatch(try args.requireString("match"))
        }

        register("browser_tab_close") { args in
            let b = try BrowserKit.pick(args.string("browser"))
            if args.dry {
                return args.wouldDo("close \(args.int("index").map { "tab \($0)" } ?? args.string("match").map { "the tab matching '\($0)'" } ?? "the current tab") in \(b.name) with \(BrowserKeys.close)",
                                    ["browser": .string(b.name), "keys": .string(BrowserKeys.close), "route": .string(BrowserKit.canScript(b) ? "apple_events" : "keyboard")])
            }
            if BrowserKit.canScript(b) {
                do { return try await BrowserKit.scriptedClose(b, args) } catch let f as ToolFailure where BrowserKit.fallsBack(f) {}
            }
            return try await BrowserKit.keyboard(b).close(index: args.int("index"), match: args.string("match"))
        }

        register("browser_tab_new") { args in
            let b = try BrowserKit.pick(args.string("browser"), requireRunning: false)
            let url = try args.string("url").map { try BrowserKit.normalizeURL($0) }
            if args.dry { return args.wouldDo("open a new tab in \(b.name)\(url.map { " at \($0.absoluteString)" } ?? "")", ["browser": .string(b.name), "keys": .string(BrowserKeys.newTab)]) }
            // Firefox can not be scripted. A blank tab there is one key; opening a blank page first made two.
            if b.family == .firefox, url == nil, BrowserKit.isRunning(b) { return try await BrowserKit.keyboard(b).newTab(url: nil) }
            if !BrowserKit.isRunning(b) || b.family == .firefox {
                guard let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: b.bundleID) else { throw ToolFailure(.notFound, "\(b.name) is not installed") }
                let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
                _ = try? await NSWorkspace.shared.open([url ?? URL(string: "about:blank")!], withApplicationAt: appURL, configuration: cfg)
                return ToolOutput("Opened a new tab in \(b.name).", ["browser": .string(b.name), "url": .string(url?.absoluteString ?? "")])
            }
            if BrowserKit.canScript(b) {
                do {
                    let done = try await BrowserKit.scriptedNew(b, url)
                    if url == nil {
                        try? await Task.sleep(nanoseconds: 250_000_000)
                        if let strip = try? BrowserKit.keyboard(b) { BlankTab.note(b.bundleID, title: strip.driver.snapshot().windowTitle) }
                    }
                    return done
                } catch let f as ToolFailure where BrowserKit.fallsBack(f) {}
            }
            return try await BrowserKit.keyboard(b).newTab(url: url)
        }

        register("browser_open_url") { args in
            let url = try BrowserKit.normalizeURL(try args.requireString("url"))
            let named = args.string("browser").flatMap { BrowserNames.isGeneric($0) ? nil : $0 }
            let b: Browser? = named.map { BrowserKit.pickForOpen($0) } ?? BrowserKit.frontmostVisibleBrowser()
            if let name = named, b == nil {
                throw ToolFailure(.notFound, "'\(name)' is not an installed browser", extra: ["browsers": .strings(BrowserKit.webHandlers().map(\.name))])
            }
            if args.dry { return args.wouldDo("open \(url.absoluteString) in \(b?.name ?? "the default browser")", ["url": .string(url.absoluteString)]) }
            if let b, BrowserKit.isRunning(b), let strip = try? BrowserKit.keyboard(b), (try? await strip.fillBlank(with: url)) == true {
                return ToolOutput("Opened \(url.host ?? url.absoluteString) in \(b.name).",
                                  ["url": .string(url.absoluteString), "browser": .string(b.name), "tab": .string("the blank one")])
            }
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
            if BrowserKit.canScript(b), b.family != .firefox {
                let src: String
                switch b.family {
                case .safari: src = "tell application id \"\(b.bundleID)\" to tell front window to set URL of current tab to (URL of current tab)"
                default: src = "tell application id \"\(b.bundleID)\" to tell front window to reload active tab"
                }
                do {
                    _ = try await Script.run(src, target: b.name, bundleID: b.bundleID)
                    return ToolOutput("Reloaded the current tab in \(b.name).", ["browser": .string(b.name)])
                } catch let f as ToolFailure where BrowserKit.fallsBack(f) {}
            }
            return try await BrowserKit.keyboard(b).reload()
        }
    }
}

extension BrowserKit {
    /// Failures of the Apple Events route after which the keyboard route is tried.
    static func fallsBack(_ f: ToolFailure) -> Bool {
        [.permissionDenied, .timeout, .unsupported].contains(f.code) || f.extra["script"] != nil
    }

    /// Keyboard and tab-strip control of a running browser.
    static func keyboard(_ b: Browser) throws -> KeyboardTabs {
        guard let run = AppResolver.fresh(bundleID: b.bundleID).first else { throw ToolFailure(.notFound, "\(b.name) is not running") }
        return KeyboardTabs(browser: b, driver: AXTabDriver(browser: b, app: run))
    }

    private static func script(_ src: String, _ b: Browser) async throws -> String {
        do { return try await Script.run(src, target: b.name, bundleID: b.bundleID) } catch var f as ToolFailure {
            f.extra["script"] = .bool(true)
            throw f
        }
    }

    static func scriptedSwitch(_ b: Browser, _ args: Args) async throws -> ToolOutput {
        let tabs: [Tab]
        do { tabs = try await listTabs(b) } catch var f as ToolFailure {
            f.extra["script"] = .bool(true)
            throw f
        }
        let hits = try args.string("relative").map { [try relative(tabs, $0)] }
            ?? select(tabs, index: args.int("index"), match: args.string("match"))
        var target = hits[0]
        if hits.count > 1 {
            let exact = hits.filter { TabTitles.key($0.title) == TabTitles.key(args.string("match") ?? "") }
            if exact.count == 1 { target = exact[0] } else if let after = hits.first(where: { !$0.active }) { target = after } else {
                throw ToolFailure(.ambiguous, "'\(args.string("match") ?? "")' matches \(hits.count) tabs", extra: ["candidates": .array(hits.map(tabValue))])
            }
        }
        let src = b.family == .safari
            ? "tell application id \"\(b.bundleID)\" to tell front window to set current tab to tab \(target.index)"
            : "tell application id \"\(b.bundleID)\" to tell front window to set active tab index to \(target.index)"
        _ = try await script(src, b)
        return ToolOutput("Switched to tab \(target.index): \(target.title).", ["browser": .string(b.name), "tab": tabValue(target), "candidates": .int(hits.count), "route": .string("apple_events")])
    }

    static func scriptedClose(_ b: Browser, _ args: Args) async throws -> ToolOutput {
        let tabs: [Tab]
        do { tabs = try await listTabs(b) } catch var f as ToolFailure {
            f.extra["script"] = .bool(true)
            throw f
        }
        let hits = try select(tabs, index: args.int("index"), match: args.string("match"))
        if hits.count > 5 {
            throw ToolFailure(.ambiguous, "'\(args.string("match") ?? "")' matches \(hits.count) tabs; refusing to close more than 5", extra: ["candidates": .array(hits.map(tabValue))])
        }
        var lines: [String] = ["tell application id \"\(b.bundleID)\"", "tell front window"]
        for t in hits.sorted(by: { $0.index > $1.index }) { lines.append("close tab \(t.index)") }
        lines += ["end tell", "end tell"]
        _ = try await script(lines.joined(separator: "\n"), b)
        return ToolOutput("Closed \(hits.count) tab(s): \(hits.map(\.title).joined(separator: ", ")).", ["browser": .string(b.name), "closed": .array(hits.map(tabValue)), "route": .string("apple_events")])
    }

    static func scriptedNew(_ b: Browser, _ url: URL?) async throws -> ToolOutput {
        let u = url.map { applescriptString($0.absoluteString) }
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
        _ = try await script(src, b)
        return ToolOutput("Opened a new tab in \(b.name)\(url.map { " at \($0.host ?? $0.absoluteString)" } ?? "").", ["browser": .string(b.name), "url": .string(url?.absoluteString ?? ""), "route": .string("apple_events")])
    }
}
