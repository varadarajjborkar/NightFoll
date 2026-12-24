import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// A model of a browser window: tabs, a selected tab, shortcuts and a tab strip that can be hidden.
final class FakeBrowser: TabDriver {
    var titles: [String]
    var selected: Int  // 1 based
    var windows = 1
    var stripReadable = true
    var shortcutsWork = true
    var pressWorks = true
    var closeKillsWindow = false
    var pressed: [String] = []
    var typed: [String] = []
    var focused = 0
    var searchPicks: String?
    var closeButtons = false
    /// What "Close Tab" in the menu does: nil is no such command, false is greyed out.
    var closeCommand: Bool?
    /// The tab that comes to the front whichever is pressed.
    var stuckOn: Int?

    func closeTabCommand() -> Bool? {
        guard closeCommand == true else { return closeCommand }
        pressed.append("menu Close Tab")
        titles.remove(at: selected - 1)
        selected = max(1, min(selected, titles.count))
        return true
    }

    init(_ titles: [String], selected: Int = 1) { self.titles = titles; self.selected = selected }

    func focus() async throws { focused += 1 }

    func snapshot() -> TabSnapshot {
        let tabs = stripReadable ? titles.enumerated().map { BrowserKit.Tab(index: $0.offset + 1, title: $0.element, url: "", active: $0.offset + 1 == selected) } : []
        return TabSnapshot(tabs: tabs, windowTitle: titles.isEmpty ? "" : titles[selected - 1], windowCount: windows)
    }

    func press(_ chord: String) throws {
        pressed.append(chord)
        guard shortcutsWork else { return }
        let n = titles.count
        switch chord {
        case "cmd+w":
            if closeKillsWindow || n == 1 { windows -= 1; if n == 1 { titles = [] }; return }
            titles.remove(at: selected - 1)
            selected = min(selected, titles.count)
        case "cmd+t": titles.append("New Tab"); selected = titles.count
        case "cmd+shift+t": titles.append("Reopened"); selected = titles.count
        case "cmd+9": selected = n
        case "cmd+shift+]", "ctrl+tab": selected = selected % n + 1
        case "cmd+shift+[", "ctrl+shift+tab": selected = (selected + n - 2) % n + 1
        case "return":
            if let p = searchPicks, let i = titles.firstIndex(where: { $0.lowercased().contains(p.lowercased()) }) { selected = i + 1 }
        default:
            if chord.hasPrefix("cmd+"), let k = Int(chord.dropFirst(4)), k >= 1, k <= min(8, n) { selected = k }
        }
    }

    func pressTab(_ index: Int) -> Bool {
        pressed.append("press tab \(index)")
        guard pressWorks, index >= 1, index <= titles.count else { return false }
        selected = stuckOn ?? index
        return true
    }

    func closeTab(_ index: Int) -> Bool {
        guard closeButtons, index >= 1, index <= titles.count else { return false }
        pressed.append("close button \(index)")
        titles.remove(at: index - 1)
        if selected > titles.count { selected = max(1, titles.count) }
        return true
    }

    func type(_ text: String) throws { typed.append(text); searchPicks = text }
    /// What an address does: a tab of its own, the empty tab in front filled, or nothing to see yet.
    enum Opens { case tab, blank, unseen }
    var opens = Opens.tab
    var opened = 0

    func openURL(_ url: URL) async throws {
        opened += 1
        switch opens {
        case .tab: titles.append(url.host ?? "page"); selected = titles.count
        case .blank: titles[selected - 1] = url.host ?? "page"
        case .unseen: break
        }
    }
}

final class BrowserTabTests: XCTestCase {
    func kb(_ f: FakeBrowser, _ family: BrowserFamily = .chromium) -> KeyboardTabs {
        KeyboardTabs(browser: Browser(name: "Comet", bundleID: "ai.perplexity.comet", family: family), driver: f, pause: { _ in })
    }

    func testAnAddressGoesIntoTheBlankTabThatWasJustOpened() async throws {
        let f = FakeBrowser(["Inbox"])
        let url = URL(string: "https://www.google.com/search?q=lamps")!
        // No blank tab was opened: nothing is typed.
        BlankTab.note("ai.perplexity.comet", title: "")
        var filled = try await kb(f).fillBlank(with: url)
        XCTAssertFalse(filled)
        _ = try await kb(f).newTab(url: nil)
        XCTAssertEqual(f.titles.count, 2)
        filled = try await kb(f).fillBlank(with: url)
        XCTAssertTrue(filled)
        XCTAssertEqual(f.titles.count, 2, "no third tab")
        XCTAssertEqual(f.typed, ["https://www.google.com/search?q=lamps "])
        XCTAssertEqual(Array(f.pressed.suffix(2)), ["cmd+l", "return"])
        // It is filled once. The next address is a page of its own.
        filled = try await kb(f).fillBlank(with: url)
        XCTAssertFalse(filled)
    }

    func testAnAddressThatFillsAnEmptyTabOrLoadsSlowlyIsNoFailure() async throws {
        for how in [FakeBrowser.Opens.blank, .unseen] {
            let f = FakeBrowser(["New Tab"])
            f.opens = how
            let out = try await kb(f).newTab(url: URL(string: "https://example.com")!)
            XCTAssertEqual(f.opened, 1)
            XCTAssertEqual(f.titles.count, 1)
            XCTAssertTrue(out.summary.contains("example.com"), out.summary)
        }
    }

    func testABlankTabIsForgottenAfterAWhileAndInAnotherBrowser() {
        BlankTab.note("a", title: "New Tab", at: Date(timeIntervalSinceNow: -200))
        XCTAssertFalse(BlankTab.take("a", title: "New Tab"))
        BlankTab.note("a", title: "New Tab")
        XCTAssertFalse(BlankTab.take("b", title: "New Tab"))
        XCTAssertFalse(BlankTab.take("a", title: "Inbox"))
        XCTAssertTrue(BlankTab.take("a", title: "New Tab"))
    }

    func testClosingUsesTheMenuCommandBeforeTheKey() async throws {
        let f = FakeBrowser(["Inbox", "Facebook", "GitHub"], selected: 1)
        f.closeCommand = true
        _ = try await kb(f).close(index: 2, match: nil)
        XCTAssertEqual(f.titles, ["Inbox", "GitHub"])
        XCTAssertFalse(f.pressed.contains("cmd+w"))
    }

    func testAWindowWithoutTabsIsNotClosedInPlaceOfATab() async throws {
        let f = FakeBrowser(["Inbox", "Facebook"], selected: 1)
        f.closeCommand = false
        do { _ = try await kb(f).close(index: 2, match: nil); XCTFail("closed something") } catch {}
        XCTAssertEqual(f.windows, 1)
        XCTAssertEqual(f.titles.count, 2)
    }

    func testNothingIsClosedWhenAnotherTabCameToTheFront() async throws {
        let f = FakeBrowser(["Inbox", "Facebook", "GitHub"], selected: 1)
        f.stuckOn = 3
        do { _ = try await kb(f).close(index: 2, match: nil); XCTFail("closed something") } catch {}
        XCTAssertEqual(f.titles, ["Inbox", "Facebook", "GitHub"])
        XCTAssertFalse(f.pressed.contains("cmd+w"))
    }

    func testClosingATabByTitleUsesItsOwnCloseButtonWithoutSelectingIt() async throws {
        let f = FakeBrowser(["Inbox", "anthropics/rattle", "GitHub - Home"], selected: 2)
        f.closeButtons = true
        let out = try await kb(f).close(index: nil, match: "GitHub")
        XCTAssertEqual(f.titles, ["Inbox", "anthropics/rattle"])
        XCTAssertEqual(f.pressed, ["close button 3"])
        XCTAssertTrue(out.summary.contains("GitHub"), out.summary)
    }

    // MARK: names

    func testSpokenBrowserNamesFindTheInstalledBrowser() {
        let installed: [(name: String, bundleID: String)] = [
            ("Comet", "ai.perplexity.comet"), ("Google Chrome", "com.google.Chrome"), ("Brave Browser", "com.brave.Browser"),
            ("Safari", "com.apple.Safari"), ("Firefox", "org.mozilla.firefox"), ("Microsoft Edge", "com.microsoft.edgemac"),
            ("Arc", "company.thebrowser.Browser"), ("Dia", "company.thebrowser.dia"), ("Opera", "com.operasoftware.Opera"), ("Vivaldi", "com.vivaldi.Vivaldi"),
        ]
        let cases: [(String, String)] = [
            ("Comet Browser", "Comet"), ("the Comet", "Comet"), ("comet", "Comet"), ("Perplexity Comet", "Comet"),
            ("Google Chrome", "Google Chrome"), ("chrome", "Google Chrome"), ("chrome browser", "Google Chrome"), ("the Chrome browser", "Google Chrome"),
            ("Brave browser", "Brave Browser"), ("brave", "Brave Browser"), ("Edge", "Microsoft Edge"), ("microsoft edge", "Microsoft Edge"),
            ("Safari", "Safari"), ("ff", "Firefox"), ("Mozilla Firefox", "Firefox"), ("arc browser", "Arc"), ("Dia", "Dia"),
        ]
        for (spoken, want) in cases {
            XCTAssertEqual(BrowserNames.match(spoken, in: installed)?.name, want, spoken)
        }
        XCTAssertNil(BrowserNames.match("Notepad", in: installed))
    }

    func testGenericNamesMeanTheFrontBrowser() {
        for g in [nil, "", "browser", "the browser", "my browser", "this browser", "default browser", "web browser"] {
            XCTAssertTrue(BrowserNames.isGeneric(g), g ?? "nil")
        }
        XCTAssertFalse(BrowserNames.isGeneric("Comet Browser"))
        XCTAssertFalse(BrowserNames.isGeneric("Zen"))
    }

    func testAnyWebHandlerIsABrowser() {
        let hs = [(name: "Zen", bundleID: "app.zen-browser.zen", url: URL(fileURLWithPath: "/Applications/Zen.app"))]
        let b = BrowserKit.named("the Zen browser", handlers: hs)
        XCTAssertEqual(b?.name, "Zen")
        XCTAssertEqual(b?.family, .firefox)
        XCTAssertEqual(BrowserKit.named("Comet Browser", handlers: [])?.bundleID, "ai.perplexity.comet")
    }

    // MARK: key mapping

    func testIndexShortcuts() {
        XCTAssertEqual(BrowserKeys.index(1, count: 5), "cmd+1")
        XCTAssertEqual(BrowserKeys.index(8, count: 12), "cmd+8")
        XCTAssertNil(BrowserKeys.index(9, count: 12), "cmd+9 is the last tab, not the ninth")
        XCTAssertEqual(BrowserKeys.index(9, count: 9), "cmd+9")
        XCTAssertEqual(BrowserKeys.index(-1, count: nil), "cmd+9")
        XCTAssertEqual(BrowserKeys.index(12, count: 12), "cmd+9")
        XCTAssertNil(BrowserKeys.index(10, count: 12))
        XCTAssertEqual(BrowserKeys.index(-3, count: 5), "cmd+3")
        XCTAssertNil(BrowserKeys.index(0, count: 5))
    }

    func testRelativeShortcuts() {
        XCTAssertEqual(BrowserKeys.relative(next: true, family: .chromium).first, "cmd+shift+]")
        XCTAssertEqual(BrowserKeys.relative(next: false, family: .safari).first, "cmd+shift+[")
        XCTAssertEqual(BrowserKeys.relative(next: true, family: .firefox).first, "ctrl+tab")
        XCTAssertEqual(BrowserKeys.relative(next: false, family: .firefox).first, "ctrl+shift+tab")
        XCTAssertEqual([BrowserKeys.close, BrowserKeys.newTab, BrowserKeys.reopen, BrowserKeys.search], ["cmd+w", "cmd+t", "cmd+shift+t", "cmd+shift+a"])
        for chord in BrowserKeys.relative(next: true, family: .chromium) + BrowserKeys.relative(next: false, family: .firefox) + ["cmd+9", "cmd+shift+t", "cmd+shift+a"] {
            XCTAssertNoThrow(try Keyboard.parse(chord: chord), chord)
        }
    }

    // MARK: keyboard route against the model

    func testSwitchByIndexPressesTheShortcutAndVerifies() async throws {
        let f = FakeBrowser(["A", "B", "C", "D"], selected: 3)
        let out = try await kb(f).switchIndex(1)
        XCTAssertEqual(f.pressed, ["cmd+1"])
        XCTAssertEqual(f.selected, 1)
        XCTAssertEqual(out.fields["verified"], .bool(true))
        XCTAssertEqual(f.focused, 1)
    }

    func testSwitchToLastAndOutOfRange() async throws {
        let f = FakeBrowser(["A", "B", "C"], selected: 1)
        _ = try await kb(f).switchIndex(-1)
        XCTAssertEqual(f.selected, 3)
        do { _ = try await kb(f).switchIndex(7); XCTFail("expected failure") } catch let e as ToolFailure {
            XCTAssertEqual(e.code, .notFound)
            XCTAssertTrue(e.message.contains("3 tab"))
        }
    }

    func testSwitchAlreadyThereDoesNotPress() async throws {
        let f = FakeBrowser(["A", "B"], selected: 1)
        let out = try await kb(f).switchIndex(1)
        XCTAssertTrue(f.pressed.isEmpty)
        XCTAssertEqual(out.fields["changed"], .bool(false))
    }

    func testShortcutIgnoredFallsBackToTheTabStrip() async throws {
        let f = FakeBrowser(["A", "B", "C"], selected: 1)
        f.shortcutsWork = false
        var pressTab = false
        // The shortcut does nothing; pressing the tab element works.
        let driver = ShortcutlessBrowser(f)
        let out = try await KeyboardTabs(browser: Browser(name: "Comet", bundleID: "x", family: .chromium), driver: driver, pause: { _ in }).switchIndex(2)
        pressTab = f.pressed.contains("press tab 2")
        XCTAssertTrue(pressTab)
        XCTAssertEqual(f.selected, 2)
        XCTAssertEqual(out.fields["keys"], .string("tab strip"))
    }

    func testNothingWorksReportsFailure() async {
        let f = FakeBrowser(["A", "B"], selected: 1)
        f.shortcutsWork = false
        f.pressWorks = false
        do { _ = try await kb(f).switchIndex(2); XCTFail("expected failure") } catch let e as ToolFailure {
            XCTAssertEqual(e.code, .failed)
            XCTAssertTrue(e.message.contains("still"))
        } catch { XCTFail("\(error)") }
    }

    func testUnreadableStripIsReportedAsUnverified() async throws {
        let f = FakeBrowser(["Mail", "News", "Maps"], selected: 1)
        f.stripReadable = false
        let moved = try await kb(f).switchIndex(2)
        XCTAssertEqual(moved.fields["verified"], .bool(true), "window title changed")
        f.shortcutsWork = false
        let stuck = try await kb(f).switchIndex(3)
        XCTAssertEqual(stuck.fields["verified"], .bool(false))
        XCTAssertTrue(stuck.summary.contains("cannot read"))
    }

    func testNextAndPreviousWrap() async throws {
        let f = FakeBrowser(["A", "B", "C"], selected: 3)
        _ = try await kb(f).switchRelative(next: true)
        XCTAssertEqual(f.selected, 1)
        _ = try await kb(f).switchRelative(next: false)
        XCTAssertEqual(f.selected, 3)
        let ff = FakeBrowser(["A", "B"], selected: 1)
        _ = try await kb(ff, .firefox).switchRelative(next: true)
        XCTAssertEqual(ff.pressed.first, "ctrl+tab")
    }

    func testSwitchByTitlePressesTheTabAndSearchesWhenStripIsHidden() async throws {
        let f = FakeBrowser(["Inbox", "Chess.com", "Instagram"], selected: 1)
        let out = try await kb(f).switchMatch("instagram dot com")
        XCTAssertEqual(f.selected, 3)
        XCTAssertEqual(out.fields["verified"], .bool(true))

        let g = FakeBrowser(["Inbox", "Chess.com", "Instagram"], selected: 1)
        g.stripReadable = false
        let s = try await kb(g).switchMatch("chess")
        XCTAssertEqual(g.pressed, ["cmd+shift+a", "return"])
        XCTAssertEqual(g.typed, ["chess"])
        XCTAssertEqual(g.selected, 2)
        XCTAssertEqual(s.fields["verified"], .bool(true))

        do { _ = try await kb(f).switchMatch("zzz"); XCTFail("expected failure") } catch let e as ToolFailure { XCTAssertEqual(e.code, .notFound) }
        let sf = FakeBrowser(["a", "b"]); sf.stripReadable = false
        do { _ = try await kb(sf, .safari).switchMatch("b"); XCTFail("expected failure") } catch let e as ToolFailure { XCTAssertEqual(e.code, .unsupported) }
    }

    func testCloseCurrentClosesATabNotTheWindow() async throws {
        let f = FakeBrowser(["A", "B", "C"], selected: 2)
        let out = try await kb(f).close(index: nil, match: nil)
        XCTAssertEqual(f.pressed, ["cmd+w"])
        XCTAssertEqual(f.titles, ["A", "C"])
        XCTAssertEqual(f.windows, 1)
        XCTAssertEqual(out.fields["verified"], .bool(true))
        XCTAssertEqual(out.fields["tabs_before"], .int(3))
        XCTAssertEqual(out.fields["tabs_after"], .int(2))
    }

    func testTheCurrentTabIsClosedByItsOwnButtonWhenAnotherPanelHasTheKeyboard() async throws {
        let f = FakeBrowser(["A", "B", "C"], selected: 2)
        f.closeButtons = true
        f.closeKillsWindow = true
        f.windows = 2
        _ = try await kb(f).close(index: nil, match: nil)
        XCTAssertEqual(f.pressed, ["close button 2"])
        XCTAssertEqual(f.titles, ["A", "C"])
        XCTAssertEqual(f.windows, 2)
    }

    func testCloseByTitleSelectsThenCloses() async throws {
        let f = FakeBrowser(["Inbox", "Chess.com", "Instagram"], selected: 1)
        let out = try await kb(f).close(index: nil, match: "chess")
        XCTAssertEqual(f.titles, ["Inbox", "Instagram"])
        XCTAssertEqual(out.fields["closed"], .strings(["Chess.com"]))
        let g = FakeBrowser(["a", "b", "c"], selected: 1)
        _ = try await kb(g).close(index: 3, match: nil)
        XCTAssertEqual(g.titles, ["a", "b"])
    }

    func testCloseLastTabSaysTheWindowClosed() async throws {
        let f = FakeBrowser(["Only"], selected: 1)
        let out = try await kb(f).close(index: nil, match: nil)
        XCTAssertTrue(out.summary.contains("window"))
    }

    func testCloseThatClosesAWindowInsteadIsAFailure() async {
        let f = FakeBrowser(["A", "B", "C"], selected: 1)
        f.closeKillsWindow = true
        f.windows = 2
        do { _ = try await kb(f).close(index: nil, match: nil); XCTFail("expected failure") } catch let e as ToolFailure {
            XCTAssertTrue(e.message.contains("window"))
        } catch { XCTFail("\(error)") }
    }

    func testCloseThatDoesNothingIsAFailure() async {
        let f = FakeBrowser(["A", "B"], selected: 1)
        f.shortcutsWork = false
        do { _ = try await kb(f).close(index: nil, match: nil); XCTFail("expected failure") } catch let e as ToolFailure {
            XCTAssertEqual(e.code, .failed)
        } catch { XCTFail("\(error)") }
    }

    func testNewReopenAndList() async throws {
        let f = FakeBrowser(["A", "B"], selected: 1)
        let n = try await kb(f).newTab(url: nil)
        XCTAssertEqual(f.pressed, ["cmd+t"])
        XCTAssertEqual(n.fields["verified"], .bool(true))
        _ = try await kb(f).reopenClosed()
        XCTAssertEqual(f.pressed.last, "cmd+shift+t")
        let u = try await kb(f).newTab(url: URL(string: "https://example.com")!)
        XCTAssertEqual(u.fields["verified"], .bool(true))
        let l = kb(f).list()
        XCTAssertEqual(l.fields["count"], .int(5))
        XCTAssertEqual(l.fields["readable"], .bool(true))
        f.stripReadable = false
        XCTAssertEqual(kb(f).list().fields["readable"], .bool(false))
    }

    // MARK: tool level

    func testSwitchToolValidatesBeforeLookingForABrowser() async {
        let reg = TestEnv.registry()
        let r = await TestEnv.call(reg, "browser_tab_switch", ["relative": .string("sideways"), "browser": .string("Comet Browser")])
        XCTAssertEqual(r["ok"]?.boolValue, false)
        let unknown = await TestEnv.call(reg, "browser_tab_close", ["browser": .string("Zork Surfer 9000")])
        XCTAssertEqual(unknown["ok"]?.boolValue, false)
        XCTAssertTrue((unknown["error"]?.objectValue?["message"]?.stringValue ?? "").contains("not an installed browser"), "\(unknown)")
    }
}

/// Shortcuts do nothing, tab presses work: the case of a browser that remaps cmd+number.
final class ShortcutlessBrowser: TabDriver {
    let inner: FakeBrowser
    init(_ b: FakeBrowser) { inner = b; b.shortcutsWork = false }
    func focus() async throws { try await inner.focus() }
    func snapshot() -> TabSnapshot { inner.snapshot() }
    func press(_ chord: String) throws { try inner.press(chord) }
    func pressTab(_ index: Int) -> Bool { inner.pressTab(index) }
    func type(_ text: String) throws { try inner.type(text) }
    func openURL(_ url: URL) async throws { try await inner.openURL(url) }
}

final class BrowserSoundTests: XCTestCase {
    let installed: [(name: String, bundleID: String)] = [
        ("Comet", "ai.perplexity.comet"), ("Google Chrome", "com.google.Chrome"), ("Safari", "com.apple.Safari"),
        ("Brave Browser", "com.brave.Browser"), ("Arc", "company.thebrowser.Browser"), ("Dia", "company.thebrowser.dia"),
    ]

    func testSpeechNearMissesFindTheBrowser() {
        for said in ["Comment", "Comment Browser", "the comment browser", "Comit", "Chrom", "Crome", "Bravo browser", "Safary"] {
            XCTAssertNotNil(BrowserNames.match(said, in: installed), said)
        }
        XCTAssertEqual(BrowserNames.match("Comment Browser", in: installed)?.name, "Comet")
        XCTAssertEqual(BrowserNames.match("Safary", in: installed)?.name, "Safari")
        for said in ["Notes", "Mail", "Terminal", "Xcode", "Spotify"] {
            XCTAssertNil(BrowserNames.match(said, in: installed), said)
        }
    }

    func testTwoCloseCandidatesPreferTheVisibleOne() {
        let two = [("Comet", "a.comet"), ("Comit", "b.comit")]
        XCTAssertNil(BrowserNames.match("Comat", in: two))
        XCTAssertEqual(BrowserNames.match("Comat", in: two, visible: ["b.comit"])?.name, "Comit")
    }

    func testSoundKeyPort() {
        XCTAssertEqual(SoundKey.key("Comment"), "coment")
        XCTAssertTrue(SoundKey.near("vs code", "VSCode"))
        XCTAssertFalse(SoundKey.near("not", "notes"))
        XCTAssertFalse(SoundKey.near("map", "maps"), "under four letters never fuzzy")
    }

    func testAppResolverFindsCometFromAWordThatSoundsLikeIt() throws {
        let pool = [AppInfo(name: "Comet", bundleID: "ai.perplexity.comet", url: nil, pid: 1), AppInfo(name: "Notes", bundleID: "com.apple.Notes", url: nil, pid: 2)]
        XCTAssertEqual(try AppResolver.resolve("Comment", in: pool).name, "Comet")
    }
}
