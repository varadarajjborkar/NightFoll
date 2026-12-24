import AppKit
import Foundation
import MCP

/// Spoken browser names to the browser they mean. Pure, so it is unit tested without any app.
enum BrowserNames {
    /// Words that carry no identity: "Comet Browser", "the Comet", "Google Chrome", "Brave browser".
    private static let filler: Set<String> = [
        "the", "my", "a", "an", "this", "that", "browser", "browsers", "web", "app", "application", "internet",
        "google", "microsoft", "mozilla", "perplexity", "tab", "tabs", "window", "in", "on", "of",
    ]

    /// Spoken words that stand for "the browser I am using".
    private static let generic: Set<String> = [
        "", "browser", "web", "web browser", "default", "default browser", "current", "current browser", "this",
        "this browser", "it", "same", "same browser", "front", "front browser", "main", "main browser",
    ]

    private static let synonyms: [String: String] = [
        "ff": "firefox", "fire fox": "firefox", "firefox": "firefox", "crome": "chrome", "chrom": "chrome",
        "edge": "edge", "ms edge": "edge", "msedge": "edge", "comet": "comet", "commit": "comet",
        "bravo": "brave", "brave": "brave", "dia": "dia", "arc": "arc",
    ]

    /// The identity key of a browser name: lower case, no filler words, synonyms folded.
    /// "Comet Browser", "the comet" and "Comet" all give "comet"; "Google Chrome" gives "chrome".
    static func key(_ name: String) -> String {
        let tokens = Fuzzy.normalize(name).split(separator: " ").map(String.init).filter { !filler.contains($0) }
        let joined = tokens.joined(separator: " ")
        return synonyms[joined] ?? joined
    }

    /// True when the name does not pick a browser ("the browser", "this browser", nothing).
    static func isGeneric(_ name: String?) -> Bool {
        guard let name else { return true }
        let n = Fuzzy.normalize(name)
        return generic.contains(n) || key(name).isEmpty
    }

    /// The browser a spoken name picks among `candidates` (name and bundle id), else nil.
    /// Exact key, then bundle id, then a unique prefix either way ("opera" for "Opera GX").
    /// A name that only sounds like one ("Comment" for Comet) matches by sound; when two sound
    /// close, the one in `visible` (bundle ids on screen) wins.
    static func match(_ spoken: String, in candidates: [(name: String, bundleID: String)], visible: Set<String> = []) -> (name: String, bundleID: String)? {
        let q = key(spoken)
        guard !q.isEmpty else { return nil }
        if let hit = candidates.first(where: { key($0.name) == q }) { return hit }
        if let hit = candidates.first(where: { $0.bundleID.lowercased() == spoken.lowercased() }) { return hit }
        let prefixed = candidates.filter { c in
            let k = key(c.name)
            return !k.isEmpty && (k.hasPrefix(q) || (k.count >= 4 && q.hasPrefix(k)))
        }
        if prefixed.count == 1 { return prefixed[0] }
        guard prefixed.isEmpty else { return prefixed.first { visible.contains($0.bundleID) } }
        let sounds = candidates.filter { SoundKey.nearAmong(q, key($0.name)) }
        if sounds.count == 1 { return sounds[0] }
        return sounds.first { visible.contains($0.bundleID) }
    }
}

/// Which keys do what in a browser. Pure, so the mapping is unit tested.
enum BrowserKeys {
    static let close = "cmd+w"
    static let newTab = "cmd+t"
    static let reopen = "cmd+shift+t"
    static let reload = "cmd+r"
    static let address = "cmd+l"
    /// Chromium tab search (Chrome, Comet, Edge, Brave and others).
    static let search = "cmd+shift+a"

    /// The shortcut that selects tab `index` (1 based, -1 = last) in a window of `count` tabs
    /// (nil when unknown). cmd+1 to cmd+8 pick that tab and cmd+9 always picks the LAST tab, so
    /// a ninth or later tab that is not last has no shortcut: nil, the tab strip is used.
    static func index(_ index: Int, count: Int?) -> String? {
        if index == -1 { return "cmd+9" }
        if let count, index < 0, count + index + 1 == count { return "cmd+9" }
        var n = index
        if let count, index < 0 { n = count + index + 1 }
        if (1...8).contains(n) { return "cmd+\(n)" }
        if n == 9, count == 9 { return "cmd+9" }
        if let count, n == count, n > 8 { return "cmd+9" }
        return nil
    }

    /// Shortcuts that move to the next or previous tab, most reliable first.
    static func relative(next: Bool, family: BrowserFamily) -> [String] {
        switch family {
        case .firefox: return next ? ["ctrl+tab", "cmd+alt+right"] : ["ctrl+shift+tab", "cmd+alt+left"]
        case .safari, .chromium:
            return next ? ["cmd+shift+]", "ctrl+tab", "cmd+alt+right"] : ["cmd+shift+[", "ctrl+shift+tab", "cmd+alt+left"]
        }
    }
}

/// A point-in-time view of a browser's front window.
struct TabSnapshot {
    var tabs: [BrowserKit.Tab] = []
    var windowTitle: String = ""
    var windowCount: Int = 1
    /// What the strip finder saw when it found no tabs (roles and counts), for the message.
    var probe: String = ""
    var active: BrowserKit.Tab? { tabs.first { $0.active } }
}

/// What the keyboard route needs from the machine. The real one reads the Accessibility tree and
/// posts key events; tests use a model of a browser.
protocol TabDriver: AnyObject {
    func focus() async throws
    func snapshot() -> TabSnapshot
    func press(_ chord: String) throws
    /// Presses the tab-strip element of this 1-based tab. False when it could not be pressed.
    func pressTab(_ index: Int) -> Bool
    func type(_ text: String) throws
    func openURL(_ url: URL) async throws
    /// Presses the close button inside this 1-based tab, when the browser exposes one.
    func closeTab(_ index: Int) -> Bool
    /// Chooses "Close Tab" in the browser's menu bar. Unlike cmd+w it can not close a window that
    /// has no tabs. Nil when there is no such command, false when it is greyed out.
    func closeTabCommand() -> Bool?
}

extension TabDriver {
    func closeTab(_ index: Int) -> Bool { false }
    func closeTabCommand() -> Bool? { nil }
}

/// The blank tab that was opened last. An address said a moment later belongs into it: opening the address
/// makes another tab, and the blank one would stay beside it.
enum BlankTab {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var last: (bundle: String, title: String, at: Date)?
    /// How long a blank tab waits for its address.
    static let waits: TimeInterval = 90

    static func note(_ bundle: String, title: String, at: Date = Date()) {
        lock.lock(); defer { lock.unlock() }
        last = title.isEmpty ? nil : (bundle, title, at)
    }

    /// Whether the tab in front is still that one. It is asked once: an address fills it.
    static func take(_ bundle: String, title: String, now: Date = Date()) -> Bool {
        lock.lock(); defer { lock.unlock() }
        guard let l = last, l.bundle == bundle, l.title == title, now.timeIntervalSince(l.at) < waits else { return false }
        last = nil
        return true
    }
}

/// Tab control with the keyboard and the tab strip, no Apple Events. Every action focuses the
/// browser, acts, then reads the window again and says what changed.
struct KeyboardTabs {
    let browser: Browser
    let driver: TabDriver
    var pause: @Sendable (Int) async -> Void = { ms in try? await Task.sleep(nanoseconds: UInt64(ms) * 1_000_000) }

    private func fields(_ extra: [String: Value] = [:]) -> [String: Value] {
        var f: [String: Value] = ["browser": .string(browser.name), "route": .string("keyboard")]
        for (k, v) in extra { f[k] = v }
        return f
    }

    /// Polls until `done` holds for a fresh snapshot, up to about 1.4 s.
    private func settle(_ done: (TabSnapshot) -> Bool) async -> TabSnapshot {
        var snap = driver.snapshot()
        var tries = 0
        while !done(snap), tries < 7 {
            await pause(200)
            snap = driver.snapshot()
            tries += 1
        }
        return snap
    }

    private func describe(_ tabs: [BrowserKit.Tab]) -> String {
        tabs.map { "\($0.index): \($0.title)\($0.active ? " (selected)" : "")" }.joined(separator: "; ")
    }

    // MARK: list

    func list() -> ToolOutput {
        let s = driver.snapshot()
        guard !s.tabs.isEmpty else {
            return ToolOutput("I cannot read the tab strip of \(browser.name); its front window is titled '\(s.windowTitle)'.",
                              fields(["tabs": .array([]), "count": .int(0), "readable": .bool(false), "window_title": .string(s.windowTitle),
                                      "probe": .string(s.probe),
                                      "hint": .string("Switch by number (tab 1 to 8, last tab) or next and previous tab; those work without reading the strip.")]))
        }
        let a = s.active
        return ToolOutput("\(s.tabs.count) tabs in \(browser.name)\(a.map { "; selected: \($0.title)" } ?? ""). \(describe(s.tabs))",
                          fields(["tabs": .array(s.tabs.map(BrowserKit.tabValue)), "count": .int(s.tabs.count), "readable": .bool(true)]))
    }

    // MARK: switch

    func switchIndex(_ index: Int) async throws -> ToolOutput {
        try await driver.focus()
        let before = driver.snapshot()
        let readable = !before.tabs.isEmpty
        var target = index
        if readable {
            target = index > 0 ? index : before.tabs.count + index + 1
            guard target >= 1, target <= before.tabs.count else {
                throw ToolFailure(.notFound, "tab \(index) does not exist; \(browser.name) has \(before.tabs.count) tab(s) in this window: \(describe(before.tabs))")
            }
            if before.active?.index == target {
                return ToolOutput("Already on tab \(target): \(before.active?.title ?? "").", fields(["verified": .bool(true), "tab": BrowserKit.tabValue(before.active!), "changed": .bool(false)]))
            }
        }
        let changed: (TabSnapshot) -> Bool = { s in
            readable && !s.tabs.isEmpty ? s.active?.index == target : s.windowTitle != before.windowTitle
        }
        var tried: [String] = []
        if let chord = BrowserKeys.index(index, count: readable ? before.tabs.count : nil) {
            try driver.press(chord)
            tried.append(chord)
            let after = await settle(changed)
            if changed(after) { return done(switchedTo: after, keys: chord, readable: readable, before: before) }
        } else if !readable {
            throw ToolFailure(.unsupported, "cannot reach tab \(index) in \(browser.name): its tab strip is not readable and only tabs 1 to 8 and the last tab have shortcuts")
        }
        if readable, driver.pressTab(target) {
            tried.append("clicking the tab")
            let after = await settle(changed)
            if changed(after) { return done(switchedTo: after, keys: "tab strip", readable: true, before: before) }
        }
        if !readable, !tried.isEmpty {
            return ToolOutput("Pressed \(tried[0]) in \(browser.name); I cannot read its tabs to confirm the switch.",
                              fields(["verified": .bool(false), "keys": .string(tried[0])]))
        }
        throw ToolFailure(.failed, "tried \(tried.joined(separator: " and ")) in \(browser.name) but the selected tab is still '\(driver.snapshot().active?.title ?? before.windowTitle)'. Make sure the browser is in the front, or name the tab.")
    }

    func switchRelative(next: Bool) async throws -> ToolOutput {
        try await driver.focus()
        let before = driver.snapshot()
        let readable = !before.tabs.isEmpty
        if readable, before.tabs.count == 1 {
            return ToolOutput("\(browser.name) has only one tab in this window.", fields(["verified": .bool(true), "changed": .bool(false)]))
        }
        var target: Int?
        if readable, let a = before.active {
            let n = before.tabs.count
            target = next ? a.index % n + 1 : (a.index + n - 2) % n + 1
        }
        let changed: (TabSnapshot) -> Bool = { s in
            readable && !s.tabs.isEmpty ? s.active?.index == target : s.windowTitle != before.windowTitle
        }
        var tried: [String] = []
        for chord in BrowserKeys.relative(next: next, family: browser.family).prefix(readable ? 3 : 1) {
            try driver.press(chord)
            tried.append(chord)
            let after = await settle(changed)
            if changed(after) { return done(switchedTo: after, keys: chord, readable: readable, before: before) }
        }
        if readable, let target, driver.pressTab(target) {
            let after = await settle(changed)
            if changed(after) { return done(switchedTo: after, keys: "tab strip", readable: true, before: before) }
        }
        if !readable {
            return ToolOutput("Pressed \(tried.first ?? "the next-tab shortcut") in \(browser.name); I cannot read its tabs to confirm the switch.",
                              fields(["verified": .bool(false), "keys": .string(tried.first ?? "")]))
        }
        throw ToolFailure(.failed, "pressed \(tried.joined(separator: ", ")) in \(browser.name) but the selected tab did not change")
    }

    func switchMatch(_ text: String) async throws -> ToolOutput {
        try await driver.focus()
        let before = driver.snapshot()
        guard !before.tabs.isEmpty else {
            guard browser.family == .chromium else {
                throw ToolFailure(.unsupported, "cannot read the tabs of \(browser.name) to find '\(text)'; say the tab number instead")
            }
            if BrowserAX.titleMatches(before.windowTitle, text) {
                return ToolOutput("'\(text)' is already the selected tab in \(browser.name).", fields(["verified": .bool(true), "changed": .bool(false)]))
            }
            try driver.press(BrowserKeys.search)
            await pause(350)
            try driver.type(text)
            await pause(350)
            try driver.press("return")
            let after = await settle { $0.windowTitle != before.windowTitle }
            if BrowserAX.titleMatches(after.windowTitle, text) {
                return ToolOutput("Switched to the tab '\(after.windowTitle)' in \(browser.name) with tab search.", fields(["verified": .bool(true), "keys": .string(BrowserKeys.search), "window_title": .string(after.windowTitle)]))
            }
            throw ToolFailure(.failed, "searched the tabs of \(browser.name) for '\(text)' but the window title is '\(after.windowTitle)'; say the tab number instead")
        }
        let hits = try BrowserAX.select(before.tabs, index: nil, match: text)
        var target = hits[0]
        if hits.count > 1 {
            let exact = hits.filter { TabTitles.key($0.title) == TabTitles.key(text) }
            if exact.count == 1 { target = exact[0] } else if let other = hits.first(where: { !$0.active }) { target = other } else {
                throw ToolFailure(.ambiguous, "'\(text)' matches \(hits.count) tabs", extra: ["candidates": .array(hits.map(BrowserKit.tabValue))])
            }
        }
        if target.active {
            return ToolOutput("'\(target.title)' is already the selected tab.", fields(["verified": .bool(true), "changed": .bool(false), "tab": BrowserKit.tabValue(target)]))
        }
        let changed: (TabSnapshot) -> Bool = { $0.active?.index == target.index }
        var keys = "tab strip"
        if !driver.pressTab(target.index) {
            guard let chord = BrowserKeys.index(target.index, count: before.tabs.count) else {
                throw ToolFailure(.failed, "could not select the tab '\(target.title)' in \(browser.name)")
            }
            try driver.press(chord)
            keys = chord
        }
        var after = await settle(changed)
        if !changed(after), let chord = BrowserKeys.index(target.index, count: before.tabs.count), keys == "tab strip" {
            try driver.press(chord)
            keys = chord
            after = await settle(changed)
        }
        guard changed(after) else {
            throw ToolFailure(.failed, "tried to select '\(target.title)' in \(browser.name) but the selected tab is still '\(after.active?.title ?? "")'")
        }
        return done(switchedTo: after, keys: keys, readable: true, before: before, candidates: hits.count)
    }

    private func done(switchedTo after: TabSnapshot, keys: String, readable: Bool, before: TabSnapshot, candidates: Int = 1) -> ToolOutput {
        if readable, let a = after.active {
            return ToolOutput("Switched to tab \(a.index): \(a.title).", fields(["verified": .bool(true), "tab": BrowserKit.tabValue(a), "keys": .string(keys), "candidates": .int(candidates), "count": .int(after.tabs.count)]))
        }
        return ToolOutput("Switched tab in \(browser.name); the window is now '\(after.windowTitle)'.", fields(["verified": .bool(true), "keys": .string(keys), "window_title": .string(after.windowTitle)]))
    }

    // MARK: close

    /// Close the tab that is selected now, and never a window in its place. `expected` is the tab
    /// that was just selected; when another window or tab came to the front, nothing is closed.
    private func closeSelected(expected: BrowserKit.Tab?, of count: Int) throws {
        if let t = expected {
            let now = driver.snapshot()
            guard now.tabs.count == count, now.active?.index == t.index else {
                throw ToolFailure(.failed, "could not bring the tab '\(t.title)' to the front in \(browser.name), so I closed nothing")
            }
        }
        switch driver.closeTabCommand() {
        case true?: return
        case false?: throw ToolFailure(.failed, "the window of \(browser.name) in front has no tab to close, so I closed nothing")
        case nil: try driver.press(BrowserKeys.close)
        }
    }

    func close(index: Int?, match: String?) async throws -> ToolOutput {
        try await driver.focus()
        let before = driver.snapshot()
        let readable = !before.tabs.isEmpty
        var targets: [BrowserKit.Tab] = []
        if index != nil || match != nil {
            if readable {
                let hits = try BrowserAX.select(before.tabs, index: index, match: match)
                if hits.count > 5 { throw ToolFailure(.ambiguous, "'\(match ?? "")' matches \(hits.count) tabs; refusing to close more than 5") }
                targets = hits.sorted { $0.index > $1.index }
            } else {
                // The strip is unreadable: only the selected tab is known, by the window title.
                guard index == nil, let m = match, BrowserAX.titleMatches(before.windowTitle, m) else {
                    throw ToolFailure(.unsupported, "cannot read the tabs of \(browser.name) to pick one; the selected tab is '\(before.windowTitle)'. Switch to it first, then close it.")
                }
            }
        }
        var closed: [String] = []
        if targets.isEmpty {
            // The tab's own close button: the key goes to whichever window or panel has the keyboard,
            // and once closed a whole window.
            if let a = before.active, before.tabs.count > 1, driver.closeTab(a.index) {
                await pause(220)
            } else {
                try closeSelected(expected: nil, of: before.tabs.count)
            }
            closed = [before.active?.title ?? (before.windowTitle.isEmpty ? "the current tab" : before.windowTitle)]
        } else {
            for t in targets {
                // The tab's own close button when the browser exposes one: it needs no selection.
                if driver.closeTab(t.index) {
                    await pause(220)
                    closed.append(t.title)
                    continue
                }
                guard driver.pressTab(t.index) else {
                    throw ToolFailure(.failed, "could not select the tab '\(t.title)' in \(browser.name) to close it")
                }
                await pause(180)
                try closeSelected(expected: t, of: before.tabs.count - closed.count)
                await pause(220)
                closed.append(t.title)
            }
        }
        let gone = closed.count
        let finished: (TabSnapshot) -> Bool = { s in
            readable ? (s.windowCount < before.windowCount || s.tabs.count <= before.tabs.count - gone) : (s.windowTitle != before.windowTitle || s.windowCount < before.windowCount)
        }
        let after = await settle(finished)
        var f = fields(["closed": .strings(closed), "keys": .string(BrowserKeys.close)])
        if readable {
            f["tabs_before"] = .int(before.tabs.count)
            f["tabs_after"] = .int(after.tabs.count)
        }
        let windowGone = after.windowCount < before.windowCount
        if windowGone, !readable || before.tabs.count <= gone {
            f["verified"] = .bool(true)
            return ToolOutput("Closed \(closed.joined(separator: ", ")); it was the last tab, so the \(browser.name) window closed too.", f)
        }
        if windowGone {
            f["verified"] = .bool(false)
            throw ToolFailure(.failed, "pressed cmd+w in \(browser.name) but a whole window closed instead of one tab; the front window was not the tab window I read", extra: ["window_closed": .bool(true)])
        }
        guard finished(after) else {
            if readable { throw ToolFailure(.failed, "pressed cmd+w in \(browser.name) but the tab is still there (\(after.tabs.count) tabs); the page may have asked to confirm closing") }
            f["verified"] = .bool(false)
            return ToolOutput("Pressed cmd+w in \(browser.name); I cannot read its tabs and the window title is unchanged, so I cannot confirm the tab closed.", f)
        }
        f["verified"] = .bool(true)
        return ToolOutput("Closed \(closed.count) tab(s) in \(browser.name): \(closed.joined(separator: ", ")).", f)
    }

    // MARK: new, reopen, reload

    func newTab(url: URL?) async throws -> ToolOutput {
        let before = driver.snapshot()
        var keys = BrowserKeys.newTab
        if let url {
            try await driver.openURL(url)
            keys = "open url"
        } else {
            try await driver.focus()
            try driver.press(BrowserKeys.newTab)
        }
        let done = try await verifyAdded(before: before, keys: keys, what: "Opened a new tab", url: url)
        if url == nil { BlankTab.note(browser.bundleID, title: driver.snapshot().windowTitle) }
        return done
    }

    /// Leads the blank tab in front to `url` through its address field. False when no blank tab is in front.
    func fillBlank(with url: URL) async throws -> Bool {
        let before = driver.snapshot().windowTitle
        guard BlankTab.take(browser.bundleID, title: before) else { return false }
        try await driver.focus()
        try driver.press(BrowserKeys.address)
        await pause(120)
        // The space at the end keeps the browser from completing the address with one it knows.
        try driver.type(url.absoluteString + " ")
        await pause(60)
        try driver.press("return")
        // A slow page keeps the old title for a while. It is on its way all the same: opening it once more
        // would make the second tab this is here to avoid.
        _ = await settle { $0.windowTitle != before }
        return true
    }

    func reopenClosed() async throws -> ToolOutput {
        try await driver.focus()
        let before = driver.snapshot()
        try driver.press(BrowserKeys.reopen)
        return try await verifyAdded(before: before, keys: BrowserKeys.reopen, what: "Reopened the last closed tab", url: nil)
    }

    private func verifyAdded(before: TabSnapshot, keys: String, what: String, url: URL?) async throws -> ToolOutput {
        let grew: (TabSnapshot) -> Bool = { s in
            // An empty tab that is in front is filled by the address: no tab more, and another title.
            if url != nil, !s.windowTitle.isEmpty, s.windowTitle != before.windowTitle { return true }
            return !before.tabs.isEmpty && !s.tabs.isEmpty ? s.tabs.count > before.tabs.count : s.windowTitle != before.windowTitle
        }
        let after = await settle(grew)
        var f = fields(["keys": .string(keys)])
        if let url { f["url"] = .string(url.absoluteString) }
        if !after.tabs.isEmpty { f["count"] = .int(after.tabs.count) }
        if grew(after) {
            f["verified"] = .bool(true)
            return ToolOutput("\(what) in \(browser.name)\(url.map { " at \($0.host ?? $0.absoluteString)" } ?? "").", f)
        }
        if before.tabs.isEmpty {
            f["verified"] = .bool(false)
            return ToolOutput("\(what) in \(browser.name) (\(keys)); I cannot read its tabs to confirm.", f)
        }
        // The browser took the address and the page is slow. Called a failure, it would be opened once more, and there would be two.
        if let url {
            f["verified"] = .bool(false)
            return ToolOutput("Opened \(url.host ?? url.absoluteString) in \(browser.name).", f)
        }
        throw ToolFailure(.failed, "pressed \(keys) in \(browser.name) but the tab count stayed at \(after.tabs.count)")
    }

    func reload() async throws -> ToolOutput {
        try await driver.focus()
        try driver.press(BrowserKeys.reload)
        return ToolOutput("Reloaded the current tab in \(browser.name).", fields(["keys": .string(BrowserKeys.reload), "verified": .bool(false)]))
    }
}

/// The real driver: Accessibility for the tab strip, key events for the shortcuts.
final class AXTabDriver: TabDriver {
    let browser: Browser
    let info: AppInfo
    let pid: pid_t

    init(browser: Browser, app: NSRunningApplication) {
        self.browser = browser
        pid = app.processIdentifier
        info = AppInfo(name: browser.name, bundleID: browser.bundleID, url: app.bundleURL, pid: app.processIdentifier)
    }

    func focus() async throws {
        try AX.requireTrusted("tab control through the keyboard")
        try await AppControl.activate(info)
        guard let run = AppResolver.fresh(bundleID: browser.bundleID).first, AppResolver.isActive(run) else {
            throw ToolFailure(.failed, "could not bring \(browser.name) to the front, so I did not press anything")
        }
    }

    private var strip: [BrowserAX.TabElement] = []
    private var asked = false

    func snapshot() -> TabSnapshot {
        guard AXIsProcessTrusted() else { return TabSnapshot() }
        var read = BrowserAX.strip(pid: pid)
        // The first read after the accessibility switch may come before the browser built its tree.
        if read.tabs.isEmpty, !asked {
            asked = true
            usleep(400_000)
            read = BrowserAX.strip(pid: pid)
        }
        strip = read.tabs
        let win = AX.focusedWindow(of: pid)
        var tabs = strip.map(\.tab)
        let title = win.flatMap { AX.string($0, kAXTitleAttribute) } ?? ""
        // A strip that marks no tab selected: the window title says which one is (the page title
        // is the tab title with the browser's name added).
        if !tabs.isEmpty, !tabs.contains(where: { $0.active }) {
            let hits = tabs.indices.filter { !tabs[$0].title.isEmpty && title.hasPrefix(tabs[$0].title) }
            if hits.count == 1 { tabs[hits[0]].active = true }
        }
        return TabSnapshot(tabs: tabs, windowTitle: TabTitles.clean(title), windowCount: max(1, AX.windows(of: pid).count), probe: read.probe)
    }

    func press(_ chord: String) throws { try Keyboard.press(chord: chord) }

    func pressTab(_ index: Int) -> Bool {
        if strip.isEmpty { _ = snapshot() }
        guard let el = strip.first(where: { $0.tab.index == index }) else { return false }
        return el.node.press()
    }

    func closeTab(_ index: Int) -> Bool {
        if strip.isEmpty { _ = snapshot() }
        guard let el = strip.first(where: { $0.tab.index == index }), let b = TabStrip.closeButton(of: el.node) else { return false }
        return b.press()
    }

    func closeTabCommand() -> Bool? {
        guard let bar = try? MenuBars.appBar(pid: pid) else { return nil }
        // Only the exact command: "Close Tabs to the Right" and "Close Window" are others.
        guard let step = try? MenuWalker.resolve(path: ["File", "Close Tab"], roots: bar).last, step.title.lowercased().hasPrefix("close tab"),
              !step.title.lowercased().hasPrefix("close tabs") else { return nil }
        guard step.node.enabled else { return false }
        return step.node.press() ? true : nil
    }

    func type(_ text: String) throws { try Keyboard.type(text) }

    func openURL(_ url: URL) async throws {
        guard let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: browser.bundleID) else {
            throw ToolFailure(.notFound, "\(browser.name) is not installed")
        }
        let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
        _ = try await NSWorkspace.shared.open([url], withApplicationAt: appURL, configuration: cfg)
    }
}
