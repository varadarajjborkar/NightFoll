import MCP
import XCTest
@testable import NFExecCore

/// In-memory menu tree: pressing records the title, nothing touches the screen.
final class MockNode: MenuNode {
    var role: String
    var title: String
    var detail: String
    var identifier: String
    var enabled = true
    var isOn: Bool?
    var kids: [MockNode]
    var lazyKids: [MockNode] = []
    nonisolated(unsafe) static var pressed: [String] = []

    init(_ title: String, role: String = "AXMenuItem", detail: String = "", id: String = "", on: Bool? = nil, kids: [MockNode] = []) {
        self.title = title; self.role = role; self.detail = detail; self.identifier = id; self.isOn = on; self.kids = kids
    }

    func items() -> [MenuNode] { kids }
    func press() -> Bool {
        MockNode.pressed.append(title.isEmpty ? detail : title)
        if !lazyKids.isEmpty { kids = lazyKids; lazyKids = [] }
        if role == "AXCheckBox" || role == "AXButton", let v = isOn { isOn = !v }
        return enabled
    }
}

final class MenuTests: XCTestCase {
    func bar() -> [MockNode] {
        [
            MockNode("Apple", role: "AXMenuBarItem", kids: [MockNode("About This Mac"), MockNode("System Settings\u{2026}"), MockNode("Shut Down\u{2026}")]),
            MockNode("File", role: "AXMenuBarItem", kids: [MockNode("New Window"), MockNode("Open\u{2026}"), MockNode(""), MockNode("Close Window")]),
            MockNode("Edit", role: "AXMenuBarItem", kids: [
                MockNode("Undo"), MockNode("Copy"),
                MockNode("Find", kids: [MockNode("Find\u{2026}"), MockNode("Find Next"), MockNode("Find Previous")]),
            ]),
            MockNode("View", role: "AXMenuBarItem", kids: [MockNode("Show Sidebar")]),
            MockNode("Window", role: "AXMenuBarItem", kids: [MockNode("Minimize")]),
        ]
    }

    func testTextKeyFoldsDashesEllipsisAndCase() {
        XCTAssertEqual(MenuText.key("Wi\u{2011}Fi"), "wifi")
        XCTAssertEqual(MenuText.key("Find\u{2026}"), "find")
        XCTAssertEqual(MenuText.key("Find..."), "find")
        XCTAssertEqual(MenuText.key("Save As\u{2026}"), "saveas")
    }

    func testMatcherTiers() {
        let nodes: [MenuNode] = bar()
        XCTAssertEqual(MenuMatcher.find("file", in: nodes), .one(1))
        XCTAssertEqual(MenuMatcher.find("the edit", in: nodes), .one(2))
        XCTAssertEqual(MenuMatcher.find("windows", in: nodes), .one(4))
        XCTAssertEqual(MenuMatcher.find("vew", in: nodes), .none)
        XCTAssertEqual(MenuMatcher.find("apple", in: nodes), .one(0))
        XCTAssertEqual(MenuMatcher.find("nonsense", in: nodes), .none)
    }

    func testMatcherAmbiguousAndSameTextCollapse() {
        let a = MockNode("Find Next"), b = MockNode("Find Previous")
        XCTAssertEqual(MenuMatcher.find("find", in: [a, b]), .ambiguous([0, 1]))
        let c = MockNode("Copy"), d = MockNode("Copy")
        XCTAssertEqual(MenuMatcher.find("copy", in: [c, d]), .one(0))
    }

    func testWalkerResolvesPathAndIgnoresEllipsis() throws {
        let chain = try MenuWalker.resolve(path: ["edit", "find", "find"], roots: bar())
        XCTAssertEqual(chain.map(\.title), ["Edit", "Find", "Find\u{2026}"])
        let open = try MenuWalker.resolve(path: ["File", "Open"], roots: bar())
        XCTAssertEqual(open.last?.title, "Open\u{2026}")
    }

    func testWalkerReportsAvailableOnMiss() {
        XCTAssertThrowsError(try MenuWalker.resolve(path: ["File", "Banana"], roots: bar())) { e in
            let f = e as? ToolFailure
            XCTAssertEqual(f?.code, .notFound)
            XCTAssertNotNil(f?.extra["available"])
        }
    }

    func testWalkerOpensLazyMenuOnce() throws {
        MockNode.pressed = []
        let lazy = MockNode("Share", kids: [])
        lazy.lazyKids = [MockNode("Mail"), MockNode("Messages")]
        let root = MockNode("File", role: "AXMenuBarItem", kids: [lazy])
        let chain = try MenuWalker.resolve(path: ["File", "Share", "Messages"], roots: [root], settle: {})
        XCTAssertEqual(chain.last?.title, "Messages")
        XCTAssertEqual(MockNode.pressed, ["Share"])
    }

    func testATitleThatSwitchesIsReadAgainFromTheOpenMenu() throws {
        MockNode.pressed = []
        let view = MockNode("View", role: "AXMenuBarItem", kids: [MockNode("Hide Sidebar")])
        view.lazyKids = [MockNode("Show Sidebar")]
        let chain = try MenuWalker.resolve(path: ["View", "Show Sidebar"], roots: [view], refresh: true, settle: {})
        XCTAssertEqual(chain.last?.title, "Show Sidebar")
        XCTAssertEqual(MockNode.pressed, ["View"])
        // still shown: nothing is chosen, and other misses open nothing
        MockNode.pressed = []
        let shown = MockNode("View", role: "AXMenuBarItem", kids: [MockNode("Hide Sidebar")])
        XCTAssertThrowsError(try MenuWalker.resolve(path: ["View", "Show Sidebar"], roots: [shown], refresh: true, settle: {})) { e in
            XCTAssertEqual((e as? ToolFailure)?.extra["already"], .bool(true))
        }
        XCTAssertThrowsError(try MenuWalker.resolve(path: ["View", "Banana"], roots: [shown], refresh: true, settle: {}))
        XCTAssertEqual(MockNode.pressed, ["View"])
    }

    func testResolveDoesNotPressTheLastItem() throws {
        MockNode.pressed = []
        _ = try MenuWalker.resolve(path: ["Edit", "Copy"], roots: bar(), settle: {})
        XCTAssertEqual(MockNode.pressed, [])
    }

    // MARK: status items

    func extras() -> [MockNode] {
        [
            MockNode("", role: "AXMenuBarItem", detail: "Control Center", id: "com.apple.menuextra.controlcenter"),
            MockNode("", role: "AXMenuBarItem", detail: "Wi\u{2011}Fi", id: "com.apple.menuextra.wifi"),
            MockNode("", role: "AXMenuBarItem", detail: "Bluetooth", id: "com.apple.menuextra.bluetooth"),
            MockNode("", role: "AXMenuBarItem", detail: "Battery, 81%", id: "com.apple.menuextra.battery"),
            MockNode("", role: "AXMenuBarItem", detail: "Sound", id: "com.apple.menuextra.sound"),
            MockNode("", role: "AXMenuBarItem", detail: "Clock", id: "com.apple.menuextra.clock"),
        ]
    }

    func testControlCenterNamesAllLandOnTheIcon() {
        let items: [MenuNode] = extras()
        for spoken in ["control center", "control centre", "command center", "command centre", "Control Centre", "control_center", "controll center", "quick settings"] {
            XCTAssertEqual(ExtrasCatalog.pick(spoken, from: items), .one(0), spoken)
        }
    }

    func testStatusItemsByNameIdentifierAndText() {
        let items: [MenuNode] = extras()
        XCTAssertEqual(ExtrasCatalog.pick("wifi", from: items), .one(1))
        XCTAssertEqual(ExtrasCatalog.pick("wi fi", from: items), .one(1))
        XCTAssertEqual(ExtrasCatalog.pick("blue tooth", from: items), .one(2))
        XCTAssertEqual(ExtrasCatalog.pick("battery", from: items), .one(3))
        XCTAssertEqual(ExtrasCatalog.pick("charge", from: items), .one(3))
        XCTAssertEqual(ExtrasCatalog.pick("volume", from: items), .one(4))
        XCTAssertEqual(ExtrasCatalog.pick("time", from: items), .one(5))
        XCTAssertEqual(ExtrasCatalog.pick("vpn", from: items), .none)
    }

    // MARK: Control Center tiles

    func panel() -> [MockNode] {
        let wifi = MockNode("Wi\u{2011}Fi", role: "AXCheckBox", id: "controlcenter-wifi", on: true)
        let wifiMore = MockNode("Wi\u{2011}Fi settings", role: "AXButton", id: "controlcenter-wifi-more")
        let bt = MockNode("Bluetooth", role: "AXCheckBox", id: "controlcenter-bluetooth", on: false)
        let air = MockNode("AirDrop", role: "AXCheckBox", id: "controlcenter-airdrop", on: false)
        let focus = MockNode("Focus", role: "AXCheckBox", id: "controlcenter-focus-modes-compact-2", on: false)
        let stage = MockNode("Stage Manager", role: "AXCheckBox", id: "com.apple.controlcenter.stagemanager", on: false)
        let dark = MockNode("Dark Mode", role: "AXCheckBox", id: "display-setting-dark-mode", on: false)
        let slider = MockNode("Display", role: "AXSlider", id: "controlcenter-display-brightness-slider")
        let win = MockNode("Control Center", role: "AXWindow", kids: [MockNode("", role: "AXGroup", kids: [wifiMore, wifi, bt, air, focus, stage, dark, slider])])
        return [win]
    }

    func testTilesFoundByIdentifierThenText() {
        let nodes = ControlCenterTiles.flatten(panel())
        func title(_ spoken: String) -> String? {
            if case .one(let k) = ControlCenterTiles.find(spoken, in: nodes) { return nodes[k].title }
            return nil
        }
        XCTAssertEqual(title("wifi"), "Wi\u{2011}Fi")
        XCTAssertEqual(title("Wi-Fi"), "Wi\u{2011}Fi")
        XCTAssertEqual(title("bluetooth"), "Bluetooth")
        XCTAssertEqual(title("air drop"), "AirDrop")
        XCTAssertEqual(title("do not disturb"), "Focus")
        XCTAssertEqual(title("focus"), "Focus")
        XCTAssertEqual(title("stage manager"), "Stage Manager")
        XCTAssertEqual(title("dark mode"), "Dark Mode")
        XCTAssertEqual(title("theme"), "Dark Mode")
        XCTAssertNil(title("teleporter"))
    }

    func testSliderIsNotATile() {
        let nodes = ControlCenterTiles.flatten(panel())
        if case .one(let k) = ControlCenterTiles.find("display", in: nodes) { XCTFail("picked \(nodes[k].title)") }
    }

    func testTileNamesSoundAlikes() {
        XCTAssertEqual(ControlCenterTiles.canonical("blutooth")?.canonical, "bluetooth")
        XCTAssertEqual(ControlCenterTiles.canonical("air drop")?.canonical, "airdrop")
        XCTAssertEqual(ControlCenterTiles.canonical("stage manger")?.canonical, "stage_manager")
        XCTAssertNil(ControlCenterTiles.canonical("banana"))
    }

    // MARK: settings panes

    func testNewPanesResolve() {
        let cases: [(String, String)] = [
            ("battery", "battery"), ("battery settings", "battery"), ("privacy screen recording", "privacy_screen_recording"),
            ("screen recording permission", "privacy_screen_recording"), ("wi-fi", "wifi"), ("wifi settings", "wifi"),
            ("blutooth", "bluetooth"), ("notifikations", "notifications"), ("airpods", "headphones"),
            ("reduce motion", "accessibility_display"), ("app limits", "screen_time_app_limits"), ("family sharing", "family"),
            ("login items", "login_items"), ("go to wallpaper", "wallpaper"), ("filevault", "filevault"),
        ]
        for (spoken, id) in cases { XCTAssertEqual(SettingsPanes.resolve(spoken), id, spoken) }
        XCTAssertNil(SettingsPanes.resolve("quantum entanglement"))
    }

    func testEveryPaneIDIsAnInstalledExtensionOrKnownAlias() throws {
        let installed = SettingsPanes.scanInstalled()
        try XCTSkipIf(installed.isEmpty, "no ExtensionKit settings extensions on this Mac")
        let legacy: Set<String> = ["com.apple.systempreferences.AppleIDSettings", "com.apple.systempreferences.GeneralSettings",
                                   "com.apple.SystemProfiler.AboutExtension", "com.apple.WalletSettingsExtension"]
        for (pane, target) in SettingsPanes.map {
            let id = String(target.split(separator: "?")[0])
            XCTAssertTrue(installed.contains(id) || legacy.contains(id), "\(pane) -> \(id) is not installed on this Mac")
        }
    }

    func testURLUsesAlternateWhenMainIDIsMissing() {
        let old: Set<String> = ["com.apple.Wi-Fi-Settings.extension"]
        XCTAssertEqual(SettingsPanes.url(for: "wifi", installed: old)?.absoluteString, "x-apple.systempreferences:com.apple.Wi-Fi-Settings.extension")
        let new: Set<String> = ["com.apple.wifi-settings-extension"]
        XCTAssertEqual(SettingsPanes.url(for: "wifi", installed: new)?.absoluteString, "x-apple.systempreferences:com.apple.wifi-settings-extension")
        XCTAssertEqual(SettingsPanes.url(for: "privacy_camera", installed: ["x"])?.absoluteString,
                       "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Camera")
    }

    // MARK: tools in dry run and without permission

    func testSettingsOpenDryRunNewPane() async {
        let o = await TestEnv.call(TestEnv.registry(), "settings_open", ["pane": .string("privacy screen recording")])
        XCTAssertEqual(o["ok"]?.boolValue, true)
        XCTAssertEqual(o["pane"]?.stringValue, "privacy_screen_recording")
        XCTAssertTrue(o["url"]?.stringValue?.hasSuffix("?Privacy_ScreenCapture") ?? false)
    }

    func testControlCenterDryRunChangesNothing() async {
        let r = TestEnv.registry()
        for args: [String: Value] in [["action": .string("open")], ["action": .string("close")], ["action": .string("list")],
                                      ["action": .string("toggle"), "item": .string("airdrop")]] {
            let o = await TestEnv.call(r, "control_center", args)
            XCTAssertEqual(o["ok"]?.boolValue, true, "\(args)")
            XCTAssertEqual(o["dry_run"]?.boolValue, true)
        }
    }

    func testControlCenterWifiGoesThroughTheApiInDryRun() async {
        let o = await TestEnv.call(TestEnv.registry(), "control_center", ["action": .string("toggle"), "item": .string("wi fi"), "enabled": .bool(true)])
        XCTAssertEqual(o["ok"]?.boolValue, true)
        XCTAssertEqual(o["dry_run"]?.boolValue, true)
        XCTAssertEqual(o["feature"]?.stringValue, "wifi")
    }

    func testToggleNeedsItem() async {
        let o = await TestEnv.call(TestEnv.registry(), "control_center", ["action": .string("toggle")])
        XCTAssertEqual(o["ok"]?.boolValue, false)
    }

    func testMenuToolsValidateArguments() async {
        let r = TestEnv.registry()
        var o = await TestEnv.call(r, "menu_select", ["path": .array([])])
        XCTAssertEqual(o["ok"]?.boolValue, false)
        o = await TestEnv.call(r, "menu_select", [:])
        XCTAssertEqual(o["ok"]?.boolValue, false)
        o = await TestEnv.call(r, "menubar_click", ["item": .string("wifi"), "extra": .bool(true)])
        XCTAssertEqual(o["ok"]?.boolValue, false)
    }

    func testMenuToolsNeedAccessibilityOrWork() async {
        // without Accessibility the answer is permission_denied with a fix hint; with it, a normal result
        let o = await TestEnv.call(TestEnv.registry(), "menu_list", ["scope": .string("extras")])
        if o["ok"]?.boolValue == true {
            XCTAssertNotNil(o["items"])
        } else {
            XCTAssertEqual(o["error"]?.objectValue?["code"]?.stringValue, "permission_denied")
        }
    }

    func testNewToolsAreImplementedAndDeclaredMacOnly() throws {
        let impl = TestEnv.registry().implemented
        for n in ["menu_select", "menu_list", "menubar_click", "control_center"] {
            XCTAssertTrue(impl.contains(n), n)
            XCTAssertEqual(Spec.tools.first { $0.name == n }?.platforms, ["macos"], n)
        }
    }
}
