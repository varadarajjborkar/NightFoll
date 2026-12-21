import Foundation
import XCTest
@testable import NFExecCore

final class TabTitleTests: XCTestCase {
    func testStateDecorationIsStrippedFromAnyBrowsersTitle() {
        XCTAssertEqual(TabTitles.clean("Kaggle: The World's AI Proving Ground - Memory usage - 231 MB"), "Kaggle: The World's AI Proving Ground")
        XCTAssertEqual(TabTitles.clean("YouTube Music - High memory usage - 1.2 GB"), "YouTube Music")
        XCTAssertEqual(TabTitles.clean("Lo-fi beats - YouTube - Audio playing"), "Lo-fi beats - YouTube")
        XCTAssertEqual(TabTitles.clean("Meet - Camera recording"), "Meet")
        XCTAssertEqual(TabTitles.clean("GitHub - Home"), "GitHub - Home")
        XCTAssertEqual(TabTitles.clean("Docs | Pinned"), "Docs")
        XCTAssertEqual(TabTitles.clean("Plain"), "Plain")
    }

    func testTabsKeepTheirCleanTitleSoEverythingDownstreamReportsIt() {
        let t = BrowserKit.Tab(index: 1, title: "Reddit - The heart of the internet - Memory usage - 120 MB", url: "", active: false)
        XCTAssertEqual(t.title, "Reddit - The heart of the internet")
    }

    func testSpaceAndCaseInsensitiveMatching() throws {
        let tabs = ["Inbox", "ChatGPT", "Kaggle: Home - Memory usage - 159 MB"].enumerated().map {
            BrowserKit.Tab(index: $0.offset + 1, title: $0.element, url: "", active: false)
        }
        for spoken in ["chat GPT", "Chat GPT", "chatgpt", "CHAT gpt"] {
            XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: spoken).map(\.index), [2], spoken)
            XCTAssertEqual(try BrowserAX.select(tabs, index: nil, match: spoken).map(\.index), [2], spoken)
        }
        // another app's word: a decoration word in the title never matches
        XCTAssertThrowsError(try BrowserKit.select(tabs, index: nil, match: "memory usage"))
        XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: "kag gle").map(\.index), [3])
        XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: "Kaggle").map(\.index), [3])
    }

    func testNewTabMatchesABlankPageWhateverItsCalled() throws {
        let cases: [(String, String)] = [("", ""), ("New Tab", "chrome://newtab/"), ("Start Page", "favorites://"), ("", "about:blank"),
                                         ("Untitled", ""), ("Comet", "comet://newtab")]
        for (title, url) in cases {
            let tabs = [BrowserKit.Tab(index: 1, title: "Inbox", url: "https://mail.example.com", active: false),
                        BrowserKit.Tab(index: 2, title: title, url: url, active: true)]
            for spoken in ["new tab", "New Tab", "newtab", "the empty tab"] {
                let hits = try BrowserKit.select(tabs, index: nil, match: spoken)
                XCTAssertEqual(hits.map(\.index), [2], "\(title)|\(url)|\(spoken)")
            }
        }
        // a real page is never a blank tab, in any browser
        let real = [BrowserKit.Tab(index: 1, title: "Inbox", url: "https://mail.example.com", active: true)]
        XCTAssertThrowsError(try BrowserKit.select(real, index: nil, match: "new tab"))
    }

    func testBrowserNamedBlankPage() {
        XCTAssertTrue(TabTitles.isBlankPage(title: "Comet", url: "", browserName: "Comet"))
        XCTAssertFalse(TabTitles.isBlankPage(title: "Comet", url: "https://comet.example/docs", browserName: "Comet"))
    }

    func testClosingByASpokenTitleThroughTheKeyboardDriver() async throws {
        let f = FakeBrowser(["Inbox", "ChatGPT - Memory usage - 80 MB", "Docs"], selected: 1)
        f.closeButtons = true
        let b = KeyboardTabs(browser: Browser(name: "Arc", bundleID: "company.thebrowser.browser", family: .chromium), driver: f, pause: { _ in })
        let out = try await b.close(index: nil, match: "chat GPT")
        XCTAssertEqual(f.titles, ["Inbox", "Docs"])
        XCTAssertTrue(out.summary.contains("ChatGPT"), out.summary)
        XCTAssertFalse(out.summary.contains("Memory usage"), out.summary)
    }
}
