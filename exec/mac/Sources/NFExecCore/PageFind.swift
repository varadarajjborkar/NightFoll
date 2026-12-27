import ApplicationServices
import Foundation
import MCP

/// Links and buttons of the page in front by a word of their name, wherever they are on the page. `ui_tree`
/// reads what is in view and leaves the rest out, so the control that turns a long page is not in it.
/// The page is asked with the search VoiceOver uses, which moves nothing.
enum PageFind {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var last: [AXUIElement] = []

    /// The web area of the focused window.
    static func webArea(_ root: AXUIElement) -> AXUIElement? {
        var queue: [(AXUIElement, Int)] = [(root, 0)]
        var seen = 0
        while !queue.isEmpty, seen < 600 {
            let (el, d) = queue.removeFirst()
            seen += 1
            if AX.string(el, kAXRoleAttribute) == "AXWebArea" { return el }
            if d < 10 { for c in AX.children(el) { queue.append((c, d + 1)) } }
        }
        return nil
    }

    static func search(_ page: AXUIElement, _ text: String, limit: Int) -> [AXUIElement] {
        let ask: [String: Any] = [
            "AXSearchKey": ["AXLinkSearchKey", "AXButtonSearchKey"], "AXSearchText": text, "AXDirection": "AXDirectionNext",
            "AXResultsLimit": limit, "AXImmediateDescendantsOnly": false, "AXVisibleOnly": false,
        ]
        var out: CFTypeRef?
        guard AXUIElementCopyParameterizedAttributeValue(page, "AXUIElementsForSearchPredicate" as CFString, ask as CFDictionary, &out) == .success
        else { return [] }
        return (out as? [AXUIElement]) ?? []
    }

    /// One element as `ui_tree` writes it.
    static func line(_ i: Int, role: String, label: String, frame: CGRect?, enabled: Bool) -> String {
        let name = label.replacingOccurrences(of: "\"", with: "'").replacingOccurrences(of: "\n", with: " ")
        var s = "e\(i) \(role.hasPrefix("AX") ? String(role.dropFirst(2)) : role) \"\(UITree.clip(name, 70))\""
        if let f = frame { s += " @\(Int(f.minX)),\(Int(f.minY)),\(Int(f.width)),\(Int(f.height))" }
        return enabled ? s : s + " [disabled]"
    }

    static func find(_ texts: [String]) throws -> ToolOutput {
        try AX.requireTrusted("looking for a link on the page")
        guard let front = AppResolver.frontmost(), let win = AX.focusedWindow(of: front.processIdentifier), let page = webArea(win) else {
            throw ToolFailure(.notFound, "no page is in front")
        }
        AXUIElementSetMessagingTimeout(page, 1.5)
        var found: [AXUIElement] = []
        for t in texts.prefix(12) where !t.isEmpty {
            for el in search(page, t, limit: 40) where !found.contains(where: { CFEqual($0, el) }) { found.append(el) }
        }
        let lines = found.enumerated().map { i, el -> String in
            var n = UITree.read(el)
            if n.label.isEmpty, let whole = UITree.aggregateLabel(n) { n.label = whole }
            return line(i + 1, role: n.role, label: n.label, frame: n.frame, enabled: n.enabled)
        }
        lock.lock(); last = found; lock.unlock()
        return ToolOutput("\(found.count) found on the page.", ["tree": .string(lines.joined(separator: "\n")), "count": .int(found.count)])
    }

    /// Brings one of the last found into view.
    static func show(_ ref: String) throws -> ToolOutput {
        lock.lock(); let all = last; lock.unlock()
        guard let i = Int(ref.dropFirst()), i >= 1, i <= all.count else { throw ToolFailure(.notFound, "'\(ref)' was not found on the page") }
        guard AXUIElementPerformAction(all[i - 1], "AXScrollToVisible" as CFString) == .success else {
            throw ToolFailure(.failed, "the page did not bring it into view")
        }
        return ToolOutput("Brought it into view.", ["ref": .string(ref)])
    }
}

/// The page in front (or the window, when it holds no page) read to its end and word for word, with refs
/// that work like those of `ui_tree`. `menu`: the choices of the menu that is open; the refs of the page
/// stay good beside them.
enum PageRead {
    static func menu(_ root: AXUIElement) -> AXUIElement? {
        var queue: [(AXUIElement, Int)] = [(root, 0)]
        var seen = 0
        while !queue.isEmpty, seen < 900 {
            let (el, d) = queue.removeFirst()
            seen += 1
            let role = AX.string(el, kAXRoleAttribute)
            if role == "AXMenu" { return el }
            if role != "AXWebArea" || d < 3, role != "AXMenuBar", d < 9 { for c in AX.children(el) { queue.append((c, d + 1)) } }
        }
        return nil
    }

    /// Brings one of the elements of the last read into view: a menu opens only where it can be seen.
    static func show(_ ref: String) throws -> ToolOutput {
        guard let el = ElementStore.shared.get(ref) else { throw ToolFailure(.notFound, "unknown element ref '\(ref)'") }
        guard AXUIElementPerformAction(el, "AXScrollToVisible" as CFString) == .success else {
            throw ToolFailure(.failed, "the page did not bring it into view")
        }
        return ToolOutput("Brought it into view.", ["ref": .string(ref)])
    }

    static func read(menu wantsMenu: Bool) throws -> ToolOutput {
        try AX.requireTrusted("reading the page")
        guard let front = AppResolver.frontmost(), var win = AX.focusedWindow(of: front.processIdentifier) else {
            throw ToolFailure(.notFound, "no window is in front")
        }
        let pid = front.processIdentifier
        if !wantsMenu, WebAccess.ensure(front) { usleep(350_000) }
        let probe = StateBook.shared.probe()
        let built: (text: String, count: Int, truncated: Bool)
        var page = false
        if wantsMenu {
            guard let m = menu(win) ?? menu(AXUIElementCreateApplication(pid)) else { throw ToolFailure(.notFound, "no menu is open") }
            built = UITree.build(root: m, maxDepth: 6, maxNodes: 600, whole: true)
        } else {
            var area = PageFind.webArea(win)
            // A browser that was just brought forward shows its own bars first: they are not the page.
            let id = front.bundleIdentifier ?? ""
            if area == nil, WebAccess.pageMissing(bundleID: id, tree: "") {
                WebAccess.enhanced(pid)
                _ = AXUIElementSetAttributeValue(AXUIElementCreateApplication(pid), "AXManualAccessibility" as CFString, kCFBooleanTrue)
                for _ in 0..<14 where area == nil {
                    usleep(250_000)
                    win = AX.focusedWindow(of: pid) ?? win
                    area = PageFind.webArea(win)
                }
                guard area != nil else { throw ToolFailure(.notFound, "the browser has not given its page yet") }
            }
            page = area != nil
            ElementStore.shared.reset()
            built = UITree.build(root: area ?? win, maxDepth: 60, maxNodes: 2500, whole: true)
        }
        StateBook.shared.bindRefs(StateBook.shared.observe(kind: "tree", probe: probe))
        return ToolOutput("\(built.count) elements.", ["tree": .string(built.text), "nodes": .int(built.count), "truncated": .bool(built.truncated), "page": .bool(page)])
    }
}

/// The executor extra `page_find`, outside the spec like `attention_read`.
public enum PageTools {
    public static let names: Set<String> = ["page_find", "page_read", "browsers_here"]

    public static var tools: [Tool] {
        let open: Value = .object(["type": .string("object"), "properties": .object([
            "texts": .object(["type": .string("array"), "items": .object(["type": .string("string")])]),
            "show": .object(["type": .string("string")]),
        ]), "additionalProperties": .bool(true)])
        let none: Value = .object(["type": .string("object"), "properties": .object([:]), "additionalProperties": .bool(true)])
        return [Tool(name: "page_read", description: "Executor extra: the page in front to its end and word for word, or the open menu.", inputSchema: none),
                Tool(name: "browsers_here", description: "Executor extra: the installed apps that open both web links and HTML files.", inputSchema: none),
                Tool(name: "page_find", description: "Executor extra: links and buttons anywhere on the page in front whose name holds one of the texts; `show` brings one of them into view.", inputSchema: open)]
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let a = Args(params.arguments)
        var obj: [String: Value]
        do {
            let out: ToolOutput
            if params.name == "browsers_here" {
                let names = BrowserKit.webHandlers().map(\.name)
                out = ToolOutput("\(names.count) browsers.", ["browsers": .strings(names)])
            } else if params.name == "page_read" {
                if let ref = a.string("show") {
                    out = try PageRead.show(ref)
                } else {
                    out = try PageRead.read(menu: params.arguments?["menu"]?.boolValue ?? false)
                }
            } else if let ref = a.string("show") {
                out = try PageFind.show(ref)
            } else {
                out = try PageFind.find((params.arguments?["texts"]?.arrayValue ?? []).compactMap(\.stringValue))
            }
            obj = out.fields
            obj["ok"] = .bool(true)
            obj["summary"] = .string(out.summary)
        } catch {
            let said = (error as? ToolFailure)?.message ?? "\(error)"
            obj = ["ok": .bool(false), "summary": .string(said)]
        }
        let v = Value.object(obj)
        return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
    }
}
