import AppKit
import ApplicationServices
import Foundation
import MCP

/// Leads the agent cursor to where an action takes place when the action itself needs no pointer: the tab that is
/// switched to, the menu that is opened, the box that is typed in, the button that closes a window, the icon in the
/// Dock. Clicks and scrolls bring it there by themselves. It only looks and draws: nothing is pressed here.
enum CursorGuide {
    /// Longest any single question to an app may take, so that a slow app never holds up an action.
    static let patience: Float = 0.12

    /// The place for a tool call, or nil when it has none on the screen.
    static func place(_ tool: String, _ a: [String: Value]) -> CGPoint? {
        guard AXIsProcessTrusted() else { return nil }
        switch tool {
        case "browser_tab_switch", "browser_tab_close": return tab(a, close: tool == "browser_tab_close")
        case "browser_tab_new": return inFront(roles: ["AXButton"], named: ["new tab", "open a new tab"])
        case "browser_open_url": return inFront(roles: ["AXTextField", "AXComboBox"], named: ["address", "search or enter", "url"])
        case "menu_select": return menu(a["path"]?.arrayValue?.first?.stringValue)
        case "ui_type": return box(a["ref"]?.stringValue)
        case "window_minimize": return windowButton(kAXMinimizeButtonAttribute, a)
        case "window_close": return windowButton(kAXCloseButtonAttribute, a)
        case "window_maximize", "window_fullscreen": return windowButton(kAXZoomButtonAttribute, a)
        case "app_open", "app_focus", "app_quit", "app_hide", "dock_add", "dock_remove": return dock(a["app"]?.stringValue)
        case "settings_open": return dock("System Settings")
        case "audio_set_volume", "audio_change_volume", "audio_mute", "display_set_brightness", "display_change_brightness",
             "display_set_dark_mode", "display_set_night_light", "system_toggle", "control_center":
            return statusIcon(tool.hasPrefix("audio") ? ["com.apple.menuextra.sound", "com.apple.menuextra.volume"] : []) ?? cornerOfTheMenuBar()
        default: return nil
        }
    }

    /// Tools whose own events already move the cursor.
    static func movesByItself(_ tool: String) -> Bool { ["ui_click", "ui_move", "ui_drag", "ui_scroll"].contains(tool) }

    private static func front() -> AXUIElement? {
        guard let app = AppResolver.frontmost(), let w = AX.focusedWindow(of: app.processIdentifier) else { return nil }
        AXUIElementSetMessagingTimeout(w, patience)
        return w
    }

    private static func middle(_ el: AXUIElement) -> CGPoint? {
        guard let f = AX.frame(el), f.width > 2, f.height > 2 else { return nil }
        let p = CGPoint(x: f.midX, y: f.midY)
        return Displays.contains(p) ? p : nil
    }

    private static func tab(_ a: [String: Value], close: Bool) -> CGPoint? {
        let said = a["browser"]?.stringValue.flatMap { BrowserKit.named($0) }.flatMap { AppResolver.fresh(bundleID: $0.bundleID).first }
        guard let app = said ?? AppResolver.frontmost() else { return nil }
        let tabs = BrowserAX.tabs(pid: app.processIdentifier)
        let plain = tabs.map(\.tab)
        let one: BrowserKit.Tab?
        if a["index"] == nil, a["match"] == nil, let r = a["relative"]?.stringValue { one = try? BrowserKit.relative(plain, r) }
        else if a["index"] == nil, a["match"] == nil { one = plain.first { $0.active } }
        else { one = try? BrowserKit.select(plain, index: a["index"]?.intValue, match: a["match"]?.stringValue).first }
        guard let one, let node = tabs.first(where: { $0.tab.index == one.index })?.node as? AXStripNode, let f = AX.frame(node.el), f.width > 2 else { return nil }
        // The cross stands at the right end of a tab.
        let p = CGPoint(x: close ? f.maxX - min(18, f.width / 4) : f.midX, y: f.midY)
        return Displays.contains(p) ? p : nil
    }

    /// The first control with one of these names near the top of the front window.
    private static func inFront(roles: Set<String>, named: [String]) -> CGPoint? {
        guard let w = front() else { return nil }
        var queue: [(AXUIElement, Int)] = [(w, 0)]
        var seen = 0
        let until = Date().addingTimeInterval(0.15)
        while !queue.isEmpty, seen < 260, Date() < until {
            let (el, d) = queue.removeFirst()
            seen += 1
            let role = AX.string(el, kAXRoleAttribute) ?? ""
            if role == "AXWebArea" { continue }
            if roles.contains(role) {
                let name = [kAXTitleAttribute, kAXDescriptionAttribute, "AXHelp"].compactMap { AX.string(el, $0) }.joined(separator: " ").lowercased()
                if named.contains(where: name.contains), let p = middle(el) { return p }
            }
            if d < 9 { for c in AX.children(el) { queue.append((c, d + 1)) } }
        }
        return nil
    }

    private static func menu(_ title: String?) -> CGPoint? {
        guard let title, let app = AppResolver.frontmost(), let bar = try? MenuBars.appBar(pid: app.processIdentifier) else { return nil }
        let want = GuideText.plain(title)
        return bar.first { GuideText.plain($0.title) == want }?.center
    }

    private static func box(_ ref: String?) -> CGPoint? {
        let el = ref.flatMap { ElementStore.shared.get($0) } ?? SecureField.focusedElement()
        guard let el, let f = AX.frame(el), f.width > 8, f.height > 8 else { return nil }
        // Where a person would click to write: near the start, not in the middle of a long box.
        let p = CGPoint(x: f.minX + min(f.width / 2, 90), y: f.height > 80 ? f.minY + 30 : f.midY)
        return Displays.contains(p) ? p : nil
    }

    private static func windowButton(_ name: String, _ a: [String: Value]) -> CGPoint? {
        let said = a["app"]?.stringValue.flatMap { try? AppResolver.resolve($0, runningOnly: true) }.flatMap { AppResolver.runningApp($0) }
        let app = said ?? AppResolver.frontmost()
        guard let app, let w = AX.focusedWindow(of: app.processIdentifier), let b = AX.attr(w, name), CFGetTypeID(b) == AXUIElementGetTypeID() else { return nil }
        return middle(b as! AXUIElement)
    }

    /// The icon of the app in the Dock, when the Dock is in view.
    private static func dock(_ name: String?) -> CGPoint? {
        guard let name, let d = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first else { return nil }
        let el = AXUIElementCreateApplication(d.processIdentifier)
        AXUIElementSetMessagingTimeout(el, patience)
        let want = name.lowercased()
        for list in AX.children(el) {
            for icon in AX.children(list) {
                guard let t = AX.string(icon, kAXTitleAttribute)?.lowercased(), !t.isEmpty else { continue }
                if t == want || t.hasSuffix(" " + want) || want.hasSuffix(" " + t) { return middle(icon) }
            }
        }
        return nil
    }

    /// The icon in the menu bar with one of these identifiers, or else the one of Control Center.
    private static func statusIcon(_ wanted: [String]) -> CGPoint? {
        guard let cc = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.controlcenter").first else { return nil }
        let app = AXUIElementCreateApplication(cc.processIdentifier)
        AXUIElementSetMessagingTimeout(app, patience)
        for bar in ["AXExtrasMenuBar", kAXMenuBarAttribute as String] {
            guard let b = AX.attr(app, bar), CFGetTypeID(b) == AXUIElementGetTypeID() else { continue }
            let icons = AX.children(b as! AXUIElement).map { (AX.string($0, "AXIdentifier")?.lowercased() ?? "", $0) }
            for id in wanted + ["com.apple.menuextra.controlcenter"] {
                if let hit = icons.first(where: { $0.0 == id }), let p = middle(hit.1) { return p }
            }
        }
        return nil
    }

    /// Where sound, light and the like live when their icon can not be read: the right end of the menu bar.
    private static func cornerOfTheMenuBar() -> CGPoint? {
        Displays.bounds().first.map { CGPoint(x: $0.maxX - 150, y: $0.minY + 14) }
    }
}

enum GuideText {
    /// A menu title as it is compared: some apps put marks that are not seen around it.
    static func plain(_ s: String) -> String {
        s.unicodeScalars.filter { !(0x200B...0x200F).contains($0.value) && !(0x202A...0x202E).contains($0.value) }
            .map(String.init).joined().trimmingCharacters(in: .whitespaces).lowercased()
    }
}
