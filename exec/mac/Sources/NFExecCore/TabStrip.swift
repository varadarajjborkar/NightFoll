import ApplicationServices
import Foundation

/// A node of a browser window as the tab strip finder sees it. The real one wraps an
/// AXUIElement; tests use an in-memory tree.
protocol StripNode: AnyObject {
    var role: String { get }
    /// AXRoleDescription ("tab" for the tabs of Chrome, Safari, Comet and others).
    var roleDescription: String { get }
    /// AXTitle, else AXDescription, else a string AXValue.
    var label: String { get }
    /// AXValue 1 or AXSelected; nil when the node says nothing.
    var selected: Bool? { get }
    /// AXValue as text (the address field holds the page address here).
    var text: String { get }
    /// AXSubrole ("AXDialog", "AXSystemDialog", "AXStandardWindow").
    var subrole: String { get }
    func kids() -> [StripNode]
    func press() -> Bool
}

extension StripNode {
    var subrole: String { "" }
}

/// Finds the tab strip of any browser window from its accessibility structure, whatever the
/// browser calls the pieces: a group whose children are tabs (role AXTab, a role description of
/// "tab", or radio buttons of an AXTabGroup). Page content (AXWebArea) is never entered, so a
/// tab widget inside a page is not taken for the strip and a huge page cannot use up the budget.
/// Nothing here names a browser. Role names follow the macOS Accessibility API.
enum TabStrip {
    struct Found {
        var tabs: [StripNode] = []
        /// The address field's text (the address of the selected tab), when one was found.
        var address: String?
        /// Counts of the roles seen, for a message when no strip was found.
        var probe: String = ""
    }

    static func isTab(_ n: StripNode, inTabGroup: Bool) -> Bool {
        if n.role == "AXTab" { return true }
        if n.roleDescription.lowercased() == "tab" { return true }
        return inTabGroup && n.role == "AXRadioButton"
    }

    static func isAddressField(_ n: StripNode) -> Bool {
        guard ["AXTextField", "AXComboBox", "AXTextArea"].contains(n.role) else { return false }
        let hay = (n.roleDescription + " " + n.label).lowercased()
        return ["address", "url", "location", "search or enter"].contains { hay.contains($0) }
    }

    static func find(in root: StripNode, maxNodes: Int = 2500, maxDepth: Int = 14) -> Found {
        var groups: [(parent: Int, tabs: [StripNode])] = []
        var address: String?
        var counts: [String: Int] = [:]
        // BFS keeps the toolbar (shallow) ahead of anything deep.
        var queue: [(node: StripNode, depth: Int, inTabGroup: Bool, id: Int)] = [(root, 0, false, 0)]
        var i = 0
        var nextID = 1
        var seen = 0
        while i < queue.count, seen < maxNodes {
            let (node, depth, inGroup, id) = queue[i]; i += 1
            seen += 1
            let role = node.role
            counts[role, default: 0] += 1
            if address == nil, isAddressField(node) { address = node.text }
            if role == "AXWebArea" || depth >= maxDepth { continue }
            let kids = node.kids()
            let childInGroup = inGroup || role == "AXTabGroup"
            let tabs = kids.filter { isTab($0, inTabGroup: childInGroup) }
            if !tabs.isEmpty { groups.append((id, tabs)) }
            for k in kids where !tabs.contains(where: { $0 === k }) {
                queue.append((k, depth + 1, childInGroup, nextID)); nextID += 1
            }
        }
        // The strip is the largest group of tabs; the first one wins a tie (the window's own strip
        // comes before any later one in breadth order).
        var best: [StripNode] = []
        for g in groups where g.tabs.count > best.count { best = g.tabs }
        let probe = counts.sorted { $0.value > $1.value || ($0.value == $1.value && $0.key < $1.key) }
            .prefix(8).map { "\($0.key.hasPrefix("AX") ? String($0.key.dropFirst(2)) : $0.key)=\($0.value)" }.joined(separator: " ")
        return Found(tabs: best, address: address?.isEmpty == true ? nil : address, probe: "\(seen) nodes read: \(probe)")
    }

    /// The tabs as the tool reports them: 1-based, the selected one marked, the address on it.
    static func entries(_ f: Found) -> [BrowserKit.Tab] {
        var picked = f.tabs.map { $0.selected == true }
        // A strip that marks nothing selected leaves the choice to the window title (the caller).
        if !picked.contains(true) { picked = picked.map { _ in false } }
        return f.tabs.enumerated().map { n, t in
            BrowserKit.Tab(index: n + 1, title: t.label, url: picked[n] ? (f.address ?? "") : "", active: picked[n])
        }
    }

    /// The close button inside a tab (a child button named "close"), when the browser exposes one.
    static func closeButton(of tab: StripNode) -> StripNode? {
        tab.kids().first { $0.role == "AXButton" && ($0.label.lowercased().contains("close") || $0.roleDescription.lowercased().contains("close")) }
    }
}

final class AXStripNode: StripNode {
    let el: AXUIElement
    init(_ el: AXUIElement) { self.el = el }
    var role: String { AX.string(el, kAXRoleAttribute) ?? "" }
    var roleDescription: String { AX.string(el, kAXRoleDescriptionAttribute) ?? "" }
    var label: String {
        for k in [kAXTitleAttribute, kAXDescriptionAttribute] {
            if let s = AX.string(el, k), !s.isEmpty { return s }
        }
        return (AX.attr(el, kAXValueAttribute) as? String) ?? ""
    }
    var selected: Bool? {
        if let n = AX.attr(el, kAXValueAttribute) as? NSNumber { return n.intValue == 1 }
        return AX.bool(el, kAXSelectedAttribute)
    }
    var text: String { (AX.attr(el, kAXValueAttribute) as? String) ?? "" }
    var subrole: String { AX.string(el, kAXSubroleAttribute) ?? "" }
    func kids() -> [StripNode] { AX.children(el).map { AXStripNode($0) } }
    func press() -> Bool { AXUIElementPerformAction(el, kAXPressAction as CFString) == .success }
}

/// `nf-exec-mac --diagnose-tabs [browser]`: what the tab strip finder sees in the front window of a
/// running browser (read only, nothing is pressed or focused). For the user's Terminal, which has
/// the Accessibility permission this process lacks when a coding agent starts it.
public enum TabStripDiagnostic {
    static func outline(_ root: StripNode, maxDepth: Int = 4, maxLines: Int = 60) -> [String] {
        var lines: [String] = []
        func walk(_ n: StripNode, _ d: Int) {
            guard lines.count < maxLines else { return }
            let kids = n.kids()
            var l = String(repeating: "  ", count: d) + n.role
            if !n.subrole.isEmpty { l += "/" + n.subrole }
            if !n.roleDescription.isEmpty { l += " (\(n.roleDescription))" }
            if !n.label.isEmpty { l += " \"\(n.label.prefix(40))\"" }
            if !kids.isEmpty { l += " [\(kids.count)]" }
            lines.append(l)
            if d < maxDepth, n.role != "AXWebArea" { for k in kids { walk(k, d + 1) } }
        }
        walk(root, 0)
        return lines
    }

    public static func report(browser name: String?, trusted: Bool = AXIsProcessTrusted()) -> String {
        var out = ["nf-exec-mac tab strip diagnostic", "Accessibility trusted: \(trusted)"]
        guard trusted else {
            out.append("Accessibility is not granted to this process (or to the Terminal that started it).")
            return out.joined(separator: "\n") + "\n"
        }
        let b: Browser
        do { b = try BrowserKit.pick(name) } catch {
            out.append("no browser: \(error)")
            return out.joined(separator: "\n") + "\n"
        }
        guard let run = AppResolver.fresh(bundleID: b.bundleID).first else {
            out.append("\(b.name) is not running")
            return out.joined(separator: "\n") + "\n"
        }
        out.append("browser: \(b.name) (\(b.bundleID)) pid \(run.processIdentifier)")
        let read = BrowserAX.strip(pid: run.processIdentifier)
        out.append("probe: \(read.probe)")
        out.append("tabs found: \(read.tabs.count)")
        for t in read.tabs.map(\.tab) { out.append("  \(t.index). \(t.title)\(t.active ? " (selected)" : "")\(t.url.isEmpty ? "" : " [\(t.url)]")") }
        if let win = AX.focusedWindow(of: run.processIdentifier) {
            out.append("window outline (first 4 levels, page content not entered):")
            out.append(contentsOf: outline(AXStripNode(win)).map { "  " + $0 })
        } else {
            out.append("no front window")
        }
        return out.joined(separator: "\n") + "\n"
    }
}
