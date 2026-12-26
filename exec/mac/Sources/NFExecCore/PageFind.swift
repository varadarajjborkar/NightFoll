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

/// The executor extra `page_find`, outside the spec like `attention_read`.
public enum PageTools {
    public static let names: Set<String> = ["page_find", "browsers_here"]

    public static var tools: [Tool] {
        let open: Value = .object(["type": .string("object"), "properties": .object([
            "texts": .object(["type": .string("array"), "items": .object(["type": .string("string")])]),
            "show": .object(["type": .string("string")]),
        ]), "additionalProperties": .bool(true)])
        let none: Value = .object(["type": .string("object"), "properties": .object([:]), "additionalProperties": .bool(true)])
        return [Tool(name: "browsers_here", description: "Executor extra: the installed apps that open both web links and HTML files.", inputSchema: none),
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
