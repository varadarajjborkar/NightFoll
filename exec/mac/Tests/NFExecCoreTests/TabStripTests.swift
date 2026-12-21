import XCTest
@testable import NFExecCore

/// In-memory accessibility tree of a browser window (nothing touches a real app).
final class MockStrip: StripNode {
    var role: String
    var roleDescription = ""
    var label = ""
    var selected: Bool?
    var text = ""
    var children: [MockStrip]
    var pressed = 0
    var subrole = ""
    init(_ role: String, _ label: String = "", rd: String = "", sel: Bool? = nil, text: String = "", kids: [MockStrip] = []) {
        self.role = role; self.label = label; self.roleDescription = rd; self.selected = sel; self.text = text; self.children = kids
    }
    func kids() -> [StripNode] { children }
    func press() -> Bool { pressed += 1; return true }
}

final class TabStripTests: XCTestCase {
    func tab(_ t: String, sel: Bool = false, role: String = "AXRadioButton", close: Bool = false) -> MockStrip {
        MockStrip(role, t, rd: "tab", sel: sel, kids: close ? [MockStrip("AXButton", "Close tab", rd: "button")] : [])
    }

    /// Chrome shape: window > toolbar group > tab group > radio buttons; page below.
    func chromeLike() -> MockStrip {
        MockStrip("AXWindow", "w", kids: [
            MockStrip("AXGroup", kids: [
                MockStrip("AXTabGroup", kids: [tab("Inbox"), tab("anthropics/rattle", sel: true), tab("Docs")]),
                MockStrip("AXToolbar", kids: [MockStrip("AXTextField", "Address and search bar", rd: "text field", text: "github.com/anthropics/rattle")]),
            ]),
            MockStrip("AXWebArea", "page", kids: [MockStrip("AXTabGroup", kids: [tab("Overview", role: "AXRadioButton"), tab("Settings")])]),
        ])
    }

    func testFindsTheStripOfAChromiumShapedWindowAndNeverTheOneInThePage() {
        let f = TabStrip.find(in: chromeLike())
        XCTAssertEqual(f.tabs.map(\.label), ["Inbox", "anthropics/rattle", "Docs"])
        let tabs = TabStrip.entries(f)
        XCTAssertEqual(tabs.map(\.index), [1, 2, 3])
        XCTAssertEqual(tabs.first(where: \.active)?.title, "anthropics/rattle")
        XCTAssertEqual(tabs[1].url, "github.com/anthropics/rattle")
        XCTAssertEqual(tabs[0].url, "")
    }

    func testTabsNeedNoTabGroupWhenTheyAnnounceThemselvesAsTabs() {
        // Another browser: plain groups holding buttons that describe themselves as tabs, wrapped deeper.
        let win = MockStrip("AXWindow", kids: [
            MockStrip("AXGroup", kids: [MockStrip("AXGroup", kids: [
                MockStrip("AXButton", "Mail", rd: "tab", sel: true), MockStrip("AXButton", "Maps", rd: "tab"),
            ])]),
        ])
        let f = TabStrip.find(in: win)
        XCTAssertEqual(TabStrip.entries(f).map(\.title), ["Mail", "Maps"])
        XCTAssertTrue(TabStrip.entries(f)[0].active)
    }

    func testASingleTabIsAStrip() {
        let win = MockStrip("AXWindow", kids: [MockStrip("AXTabGroup", kids: [tab("Only", sel: true)])])
        XCTAssertEqual(TabStrip.entries(TabStrip.find(in: win)).count, 1)
    }

    func testRadioButtonsOutsideATabGroupAreNotTabs() {
        let win = MockStrip("AXWindow", kids: [MockStrip("AXGroup", kids: [
            MockStrip("AXRadioButton", "Small"), MockStrip("AXRadioButton", "Large"),
        ])])
        let f = TabStrip.find(in: win)
        XCTAssertTrue(f.tabs.isEmpty)
        XCTAssertTrue(f.probe.contains("RadioButton=2"), f.probe)
    }

    func testAHugePageCannotUseUpTheBudgetBeforeTheStrip() {
        // 5000 links inside the page: the web area is never entered.
        let page = MockStrip("AXWebArea", kids: (0..<5000).map { MockStrip("AXLink", "l\($0)") })
        let win = MockStrip("AXWindow", kids: [page, MockStrip("AXTabGroup", kids: [tab("A", sel: true), tab("B")])])
        XCTAssertEqual(TabStrip.entries(TabStrip.find(in: win)).count, 2)
    }

    func testTheTabsOwnCloseButtonIsFoundAndPressed() {
        let t = tab("Docs", close: true)
        let b = TabStrip.closeButton(of: t)
        XCTAssertNotNil(b)
        XCTAssertTrue(b!.press())
        XCTAssertNil(TabStrip.closeButton(of: tab("Docs")))
    }

    func testAnUnmarkedStripReportsNoSelectedTab() {
        let win = MockStrip("AXWindow", kids: [MockStrip("AXTabGroup", kids: [tab("A"), tab("B")])])
        XCTAssertTrue(TabStrip.entries(TabStrip.find(in: win)).allSatisfy { !$0.active })
    }
}

final class ScrollUnitsTests: XCTestCase {
    func testALineIsFortyPixelsAndFiftyOrMoreIsPixels() {
        XCTAssertEqual(ScrollUnits.pixels(5), 200)
        XCTAssertEqual(ScrollUnits.pixels(-5), -200)
        XCTAssertEqual(ScrollUnits.pixels(49), 1960)
        XCTAssertEqual(ScrollUnits.pixels(50), 50)
        XCTAssertEqual(ScrollUnits.pixels(-400), -400)
    }

    func testTheReportSaysWhenAnAmountWasLines() {
        XCTAssertTrue(ScrollUnits.describe(0, 5).contains("dy 5 is lines at 40 pixels each"))
        XCTAssertEqual(ScrollUnits.describe(0, 500), "")
    }
}

final class AppDialogTests: XCTestCase {
    func win(_ title: String, sub: String = "AXStandardWindow", kids: [MockStrip] = []) -> MockStrip {
        let w = MockStrip("AXWindow", title, kids: kids); w.subrole = sub; return w
    }

    func testASheetOnTheMainWindowIsReadWithItsTextAndButtons() {
        let sheet = MockStrip("AXSheet", kids: [
            MockStrip("AXStaticText", "Do you want to save the changes?"), MockStrip("AXStaticText", "Your changes will be lost."),
            MockStrip("AXButton", "Save"), MockStrip("AXButton", "Cancel"), MockStrip("AXButton", "Don't Save"),
        ])
        let d = AppDialog.find(windows: [win("Untitled", kids: [sheet])])
        XCTAssertEqual(d?.buttons, ["Save", "Cancel", "Don't Save"])
        XCTAssertTrue(d?.sentence.contains("Do you want to save") == true, d?.sentence ?? "")
    }

    func testADialogWindowAndAnAlertShapedWindowOfAnotherApp() {
        let dlg = win("Quit?", sub: "AXDialog", kids: [MockStrip("AXStaticText", "A download is running."), MockStrip("AXButton", "Quit anyway")])
        XCTAssertEqual(AppDialog.find(windows: [win("Main", kids: [MockStrip("AXWebArea")]), dlg])?.title, "Quit?")
        let alert = win("", kids: [MockStrip("AXStaticText", "Sync in progress"), MockStrip("AXButton", "Wait"), MockStrip("AXButton", "Quit")])
        XCTAssertEqual(AppDialog.find(windows: [win("Main", kids: [MockStrip("AXWebArea")]), alert])?.buttons, ["Wait", "Quit"])
    }

    func testAnOrdinaryWindowIsNotADialog() {
        XCTAssertNil(AppDialog.find(windows: [win("Main", kids: [MockStrip("AXTextField", "q"), MockStrip("AXButton", "Go")])]))
        // one window with text and a button is just a window
        XCTAssertNil(AppDialog.find(windows: [win("Main", kids: [MockStrip("AXStaticText", "hi"), MockStrip("AXButton", "Go")])]))
    }
}
