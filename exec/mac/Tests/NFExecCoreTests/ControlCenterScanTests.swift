import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// The Control Center icon lookup, with mock bars: nothing reads the real menu bar or presses anything.
final class ControlCenterScanTests: XCTestCase {
    override func tearDown() {
        MenuBars.sourcesOverride = nil
        ControlCenterPanel.panelRootsOverride = nil
        MockNode.pressed = []
        super.tearDown()
    }

    func src(_ label: String, _ nodes: [MockNode]) -> MenuBars.ExtrasSource {
        MenuBars.ExtrasSource(label: label, read: { nodes })
    }

    func ccItem() -> MockNode { MockNode("", role: "AXMenuBarItem", detail: "Control Center", id: "com.apple.menuextra.controlcenter") }

    func testTheIconIsFoundInASecondSourceWhenTheFirstIsEmpty() {
        let scan = MenuBars.gather([src("controlcenter AXExtrasMenuBar", []), src("controlcenter AXMenuBar", [MockNode("", role: "AXMenuBarItem", detail: "Wi-Fi", id: "com.apple.menuextra.wifi"), ccItem()])])
        XCTAssertEqual(scan.items.count, 2)
        XCTAssertEqual(ExtrasCatalog.controlCenterItem(in: scan.items), 1)
        XCTAssertEqual(scan.lines, ["controlcenter AXExtrasMenuBar 0", "controlcenter AXMenuBar 2"])
    }

    func testItemsNestedInGroupingWrappersAreFound() {
        let wrapped = MockNode("", role: "AXGroup", kids: [MockNode("", role: "AXGenericElement", kids: [ccItem()])])
        let flat = MenuBars.flattenBar([wrapped, MockNode("", role: "AXMenuBarItem", detail: "Battery", id: "com.apple.menuextra.battery")])
        XCTAssertFalse(flat.incomplete)
        XCTAssertEqual(flat.items.count, 2)
        XCTAssertEqual(ExtrasCatalog.controlCenterItem(in: flat.items), 0)
    }

    func testAScanThatRunsOutOfDepthSaysItIsIncomplete() {
        var node = MockNode("", role: "AXMenuBarItem", detail: "deep")
        for _ in 0..<12 { node = MockNode("", role: "AXGroup", kids: [node]) }
        let flat = MenuBars.flattenBar([node])
        XCTAssertTrue(flat.incomplete)
        XCTAssertTrue(flat.items.isEmpty)
    }

    func testTheItemsOfAnItemAreNeverRead() {
        // Reading a status item's children would open its menu.
        let item = MockNode("", role: "AXMenuBarItem", detail: "Wi-Fi", kids: [MockNode("Turn Wi-Fi Off")])
        XCTAssertEqual(MenuBars.flattenBar([item]).items.count, 1)
    }

    func testLaterSourcesAreSkippedOnceTheIconIsFound() {
        var swept = false
        let scan = MenuBars.gather([src("a", [ccItem()]), MenuBars.ExtrasSource(label: "sweep", read: { swept = true; return [] })],
                                   until: { ExtrasCatalog.controlCenterItem(in: [$0]) != nil })
        XCTAssertFalse(swept)
        XCTAssertEqual(scan.items.count, 1)
    }

    func testTheSameItemFromTwoSourcesCountsOnce() {
        let scan = MenuBars.gather([src("a", [ccItem()]), src("b", [ccItem()])])
        XCTAssertEqual(scan.items.count, 1)
    }

    func testTheIconIsAlsoFoundByItsTextWhenTheIdentifierIsMissing() {
        let items = [MockNode("Clock", role: "AXMenuBarItem"), MockNode("Control Centre", role: "AXMenuBarItem")]
        XCTAssertEqual(ExtrasCatalog.controlCenterItem(in: items), 1)
        XCTAssertNil(ExtrasCatalog.controlCenterItem(in: [MockNode("Clock", role: "AXMenuBarItem")]))
    }

    func testOpenFailureNamesWhatWasSeen() async {
        MenuBars.sourcesOverride = [src("controlcenter pid 647 AXExtrasMenuBar", [MockNode("", role: "AXMenuBarItem", detail: "Clock", id: "com.apple.menuextra.clock")]),
                                    src("controlcenter pid 647 AXMenuBar", [])]
        ControlCenterPanel.panelRootsOverride = { [] }
        do {
            _ = try await ControlCenterPanel.open()
            XCTFail("expected a failure")
        } catch let f as ToolFailure {
            XCTAssertTrue(f.message.contains("Control Center icon was not found"), f.message)
            XCTAssertTrue(f.message.contains("found 1 status item(s) [com.apple.menuextra.clock]"), f.message)
            XCTAssertTrue(f.message.contains("controlcenter pid 647 AXExtrasMenuBar 1"), f.message)
            XCTAssertTrue(f.message.contains("controlcenter pid 647 AXMenuBar 0"), f.message)
        } catch { XCTFail("\(error)") }
    }

    func testOpenPressesTheIconOfTheControlCenterProcessAndWaitsForTiles() async throws {
        let icon = ccItem()
        MenuBars.sourcesOverride = [src("controlcenter pid 647 AXMenuBar", [MockNode("", role: "AXMenuBarItem", detail: "Wi-Fi", id: "com.apple.menuextra.wifi"), icon])]
        var open = false
        ControlCenterPanel.panelRootsOverride = {
            open ? [MockNode("", role: "AXGroup", kids: [MockNode("Wi-Fi", role: "AXCheckBox", id: "controlcenter-wifi")])] : []
        }
        icon.title = ""
        let t = Task { try await ControlCenterPanel.open() }
        try await Task.sleep(nanoseconds: 150_000_000)
        XCTAssertEqual(MockNode.pressed, ["Control Center"], "only the Control Center icon was pressed")
        open = true
        _ = try await t.value
    }

    func testMenuBarClickErrorNamesTheSources() async {
        MenuBars.sourcesOverride = [src("controlcenter pid 647 AXExtrasMenuBar", [])]
        let o = await TestEnv.call(TestEnv.registry(dry: false), "menubar_click", ["item": .string("control_center")])
        XCTAssertEqual(o["ok"]?.boolValue, false)
        let msg = o["error"]?.objectValue?["message"]?.stringValue ?? o["summary"]?.stringValue ?? ""
        XCTAssertTrue(msg.contains("found 0 status item(s)"), msg)
    }

    func testControlCenterIsNeverMissionControl() throws {
        let pool = [AppInfo(name: "Mission Control", bundleID: "com.apple.exposelauncher", url: URL(fileURLWithPath: "/System/Applications/Mission Control.app"), pid: nil),
                    AppInfo(name: "Notes", bundleID: "com.apple.Notes", url: URL(fileURLWithPath: "/System/Applications/Notes.app"), pid: nil)]
        XCTAssertThrowsError(try AppResolver.resolve("Control Center", in: pool))
        XCTAssertThrowsError(try AppResolver.resolve("control centre", in: pool))
        XCTAssertEqual(try AppResolver.resolve("Mission Control", in: pool).name, "Mission Control")
        XCTAssertEqual(try AppResolver.resolve("mission", in: pool).name, "Mission Control")
        XCTAssertTrue(ExtrasCatalog.isControlCenterName("Control Center"))
        XCTAssertTrue(ExtrasCatalog.isControlCenterName("command center"))
        XCTAssertFalse(ExtrasCatalog.isControlCenterName("Mission Control"))
    }

    func testAppOpenControlCenterGoesToThePanelNotToAnApp() async {
        let o = await TestEnv.call(TestEnv.registry(), "app_open", ["app": .string("Control Center")])
        XCTAssertEqual(o["ok"]?.boolValue, true)
        let summary = o["summary"]?.stringValue ?? ""
        XCTAssertTrue(summary.lowercased().contains("control center"), summary)
        XCTAssertFalse(summary.contains("Mission"), summary)
    }

    func testTheDiagnosticListsEveryItemAndSaysWhereTheIconIs() {
        MenuBars.sourcesOverride = [src("controlcenter pid 647 AXExtrasMenuBar", [ccItem(), MockNode("", role: "AXMenuBarItem", detail: "Battery", id: "com.apple.menuextra.battery")])]
        let r = MenuBarDiagnostic.report(trusted: true)
        XCTAssertTrue(r.contains("status items: 2"), r)
        XCTAssertTrue(r.contains("id=com.apple.menuextra.controlcenter"), r)
        XCTAssertTrue(r.contains("control_center: item 1 would be pressed"), r)
        XCTAssertTrue(r.contains("battery: item 2"), r)
        MenuBars.sourcesOverride = [src("none", [])]
        XCTAssertTrue(MenuBarDiagnostic.report(trusted: true).contains("control_center: NOT FOUND"))
    }

    func testTheIconsOfMacOS27BelongToTheMenuBarAgent() {
        XCTAssertTrue(MenuBars.systemBundles.contains("com.apple.MenuBarAgent"))
        XCTAssertTrue(MenuBars.isStatusItem(role: "AXButton", ours: true, known: false))
        XCTAssertTrue(MenuBars.isStatusItem(role: "AXGroup", ours: false, known: true))
        XCTAssertFalse(MenuBars.isStatusItem(role: "AXMenuBarItem", ours: false, known: false))
        XCTAssertFalse(MenuBars.isStatusItem(role: "AXStaticText", ours: true, known: false))
    }
}
