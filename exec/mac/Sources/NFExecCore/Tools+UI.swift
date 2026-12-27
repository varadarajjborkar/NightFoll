import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ImageIO
import MCP
import ScreenCaptureKit
import UniformTypeIdentifiers

/// Element refs handed out by ui_tree, valid until the next ui_tree call.
final class ElementStore: @unchecked Sendable {
    static let shared = ElementStore()
    private let lock = NSLock()
    private var elements: [String: AXUIElement] = [:]
    private var next = 1

    func reset() { lock.lock(); elements = [:]; next = 1; lock.unlock() }

    func add(_ el: AXUIElement) -> String {
        lock.lock(); defer { lock.unlock() }
        let ref = "e\(next)"
        next += 1
        elements[ref] = el
        return ref
    }

    func get(_ ref: String) -> AXUIElement? {
        lock.lock(); defer { lock.unlock() }
        return elements[ref]
    }
}

enum UITree {
    /// Apps that were asked once to build their accessibility tree (AXManualAccessibility).
    nonisolated(unsafe) static var requestedManual = Set<pid_t>()

    static let attrs: [CFString] = [
        kAXRoleAttribute as CFString, kAXTitleAttribute as CFString, kAXDescriptionAttribute as CFString,
        kAXValueAttribute as CFString, kAXPositionAttribute as CFString, kAXSizeAttribute as CFString,
        kAXEnabledAttribute as CFString, kAXFocusedAttribute as CFString, kAXChildrenAttribute as CFString,
        kAXSelectedAttribute as CFString, kAXRoleDescriptionAttribute as CFString, kAXPlaceholderValueAttribute as CFString,
    ]

    /// Layout-only roles that are skipped (their children are still walked) when they carry no label.
    static let passive: Set<String> = ["AXGroup", "AXUnknown", "AXSplitGroup", "AXLayoutArea", "AXLayoutItem", "AXScrollArea", "AXList", "AXOutline", "AXRow", "AXColumn", "AXCell", "AXSplitter"]

    struct Node {
        var role: String, label: String, value: String, frame: CGRect?
        var enabled: Bool, focused: Bool, selected: Bool
        var children: [AXUIElement]
    }

    static func read(_ el: AXUIElement) -> Node {
        var vals: CFArray?
        let st = AXUIElementCopyMultipleAttributeValues(el, attrs as CFArray, [], &vals)
        var role = "", title = "", desc = "", value = "", ph = ""
        var pos: CGPoint?, size: CGSize?
        var enabled = true, focused = false, selected = false
        var children: [AXUIElement] = []
        if st == .success, let arr = vals as? [Any], arr.count == attrs.count {
            func s(_ i: Int) -> String? { arr[i] as? String }
            role = s(0) ?? ""
            title = s(1) ?? ""
            desc = s(2) ?? ""
            if let v = arr[3] as? String { value = v } else if let n = arr[3] as? NSNumber { value = n.stringValue }
            let cf = arr[4] as CFTypeRef
            if CFGetTypeID(cf) == AXValueGetTypeID() { var p = CGPoint.zero; if AXValueGetValue(cf as! AXValue, .cgPoint, &p) { pos = p } }
            let cs = arr[5] as CFTypeRef
            if CFGetTypeID(cs) == AXValueGetTypeID() { var z = CGSize.zero; if AXValueGetValue(cs as! AXValue, .cgSize, &z) { size = z } }
            enabled = (arr[6] as? NSNumber)?.boolValue ?? true
            focused = (arr[7] as? NSNumber)?.boolValue ?? false
            children = (arr[8] as? [AXUIElement]) ?? []
            selected = (arr[9] as? NSNumber)?.boolValue ?? false
            ph = s(11) ?? ""
        }
        let label = !title.isEmpty ? title : (!desc.isEmpty ? desc : ph)
        let frame = (pos != nil && size != nil) ? CGRect(origin: pos!, size: size!).sane : nil
        return Node(role: role, label: label, value: value, frame: frame, enabled: enabled, focused: focused, selected: selected, children: children)
    }

    static func clip(_ s: String, _ n: Int) -> String {
        let one = s.replacingOccurrences(of: "\n", with: " ")
        return one.count > n ? String(one.prefix(n)) + "..." : one
    }

    /// Roles whose label is built from the text inside them when they have none (a chat row, a table cell).
    static let aggregating: Set<String> = ["AXRow", "AXCell", "AXGroup"]

    /// "Me | Photos | 09:10": the first few static texts below a row, in reading order. A bare row
    /// has no label of its own, and the planner needs one to choose it ("open the chat named Me").
    static func aggregateLabel(_ node: Node) -> String? {
        if node.role == "AXGroup", let f = node.frame, f.height > 120 || f.width < 100 { return nil }
        var parts: [String] = []
        var visited = 0
        func walk(_ els: [AXUIElement], _ depth: Int) {
            for c in els {
                guard parts.count < 4, visited < 16 else { return }
                visited += 1
                let n = read(c)
                if n.role == "AXStaticText" || n.role == "AXTextField" {
                    let t = !n.value.isEmpty ? n.value : n.label
                    if !t.isEmpty, !parts.contains(t) { parts.append(clip(t, 40)) }
                } else if depth < 2 {
                    walk(n.children, depth + 1)
                }
            }
        }
        walk(node.children, 0)
        return parts.isEmpty ? nil : parts.joined(separator: " | ")
    }

    /// `whole`: a page read to its end and word for word (`page_read`), not what is in view of it.
    static func build(root: AXUIElement, maxDepth: Int, maxNodes: Int, whole: Bool = false) -> (text: String, count: Int, truncated: Bool) {
        var lines: [String] = []
        var walk = TreeWalk(maxDepth: maxDepth, maxNodes: maxNodes)
        func step(_ el: AXUIElement, depth: Int, raw: Int, indent: Int, page: CGRect?, box: CGRect?, named: String) {
            guard walk.enter() else { return }
            var n = read(el)
            // What is scrolled out of the page is not on the screen: it takes no place in the list.
            if !whole, let page, let f = n.frame, TreeWalk.outOfSight(f, page: page) { return }
            // Neither is what a panel of the page clips away: a long side panel took every place of
            // the list, and the results beside it were never read.
            if !whole, let page, let f = n.frame, TreeWalk.clippedAway(f, box: box ?? page, page: page) { return }
            // The text of a link says what the link says.
            if page != nil, n.role == "AXStaticText", !named.isEmpty, n.value == named { return }
            let page = n.role == "AXWebArea" ? (n.frame.map { f in page.map { $0.intersection(f) } ?? f } ?? page) : page
            if !whole, n.label.isEmpty, n.value.isEmpty, aggregating.contains(n.role), let agg = aggregateLabel(n) { n.label = agg }
            let role = n.role.hasPrefix("AX") ? String(n.role.dropFirst(2)) : n.role
            let hasText = !n.label.isEmpty || !n.value.isEmpty
            // What stands together stays together in a whole read, and a table is listed once, by its rows.
            let holds = whole && (n.role == "AXRow" || n.role == "AXCell" || n.role == "AXGroup" && n.children.count > 1)
            let show = !(passive.contains(n.role) && !hasText) || holds
            var nextIndent = indent
            if show {
                let ref = ElementStore.shared.add(el)
                var line = String(repeating: " ", count: indent) + "\(ref) \(role)"
                if !n.label.isEmpty { line += " \"\(clip(n.label, whole ? 400 : 70))\"" }
                if !n.value.isEmpty, n.value != n.label { line += " =\"\(clip(n.value, whole ? 4000 : 50))\"" }
                if let f = n.frame { line += " @\(Int(f.minX)),\(Int(f.minY)),\(Int(f.width)),\(Int(f.height))" }
                var flags: [String] = []
                if !n.enabled { flags.append("disabled") }
                if n.focused { flags.append("focused") }
                if n.selected { flags.append("selected") }
                if !flags.isEmpty { line += " [\(flags.joined(separator: ","))]" }
                lines.append(line)
                walk.count += 1
                nextIndent += 1
            }
            let below = TreeWalk.below(depth, shown: show)
            guard walk.descends(depth: below, raw: raw + 1) else {
                if !n.children.isEmpty { walk.truncated = true }
                return
            }
            let inner = n.frame.flatMap { $0.width > 20 && $0.height > 20 ? $0 : nil } ?? box
            let says = TreeWalk.saysItsText.contains(n.role) ? n.label : ""
            for c in n.children {
                if whole, n.role == "AXTable", let r = AX.string(c, kAXRoleAttribute), r == "AXColumn" || r == "AXGroup" { continue }
                step(c, depth: below, raw: raw + 1, indent: nextIndent, page: page, box: page == nil ? nil : inner, named: says)
            }
        }
        step(root, depth: 0, raw: 0, indent: 0, page: nil, box: nil, named: "")
        return (lines.joined(separator: "\n"), walk.count, walk.truncated)
    }
}

/// How far a walk of the tree goes. The depth asked for counts what is listed: a web page wraps
/// its text in dozens of nameless groups, and when each of them counted, a results page was read
/// down to its header and no further. The walk itself is bounded by visits and time.
struct TreeWalk {
    let maxDepth: Int
    let maxNodes: Int
    var count = 0
    var truncated = false
    private var visits = 0
    private let started = DispatchTime.now()

    static let maxRaw = 90
    static let maxVisits = 6000
    static let maxSeconds = 1.2

    init(maxDepth: Int, maxNodes: Int) {
        self.maxDepth = maxDepth
        self.maxNodes = maxNodes
    }

    /// Whether one more element is read; `false` marks the tree as cut.
    mutating func enter() -> Bool {
        visits += 1
        let seconds = Double(DispatchTime.now().uptimeNanoseconds - started.uptimeNanoseconds) / 1e9
        if count >= maxNodes || visits > Self.maxVisits || seconds > Self.maxSeconds {
            truncated = true
            return false
        }
        return true
    }

    /// The listed depth of the children: a wrapper that is not listed adds none.
    static func below(_ depth: Int, shown: Bool) -> Int { shown ? depth + 1 : depth }

    func descends(depth: Int, raw: Int) -> Bool { depth <= maxDepth && raw <= Self.maxRaw }

    /// An element of a page with a size that lies wholly outside of what the window shows of it.
    static func outOfSight(_ f: CGRect, page: CGRect) -> Bool {
        f.width > 0 && f.height > 0 && !f.intersects(page)
    }

    static let takesText: Set<String> = ["AXTextField", "AXTextArea", "AXComboBox", "AXSearchField"]

    /// Roles whose label is the text inside them.
    static let saysItsText: Set<String> = ["AXLink", "AXButton", "AXHeading"]

    /// What a scrolling panel hides: the browser gives it no height at the lower edge of the panel
    /// or no width at its right edge, and a line or two at the top of the page. A wrapper without a
    /// size stands at the start of its parent, so it is still walked through.
    static func clippedAway(_ f: CGRect, box: CGRect, page: CGRect) -> Bool {
        let below = f.height < 1 && f.minY >= box.maxY - 1
        let beside = f.width < 1 && f.height >= 1 && f.minX >= box.maxX - 1
        let above = f.height > 0 && f.height < 4 && f.maxY <= page.minY + 4
        return below || beside || above
    }
}

/// The unit of a scroll amount, written down once: a magnitude under 50 is lines (40 pixels each),
/// 50 or more is pixels (the tool contract). Results always report pixels and say which unit was asked.
enum ScrollUnits {
    static let linePixels = 40
    static func pixels(_ n: Int) -> Int { abs(n) < 50 ? n * linePixels : n }
    static func describe(_ dx: Int, _ dy: Int) -> String {
        var parts: [String] = []
        for (axis, v) in [("dx", dx), ("dy", dy)] where v != 0 && abs(v) < 50 { parts.append("\(axis) \(v) is lines at \(linePixels) pixels each") }
        return parts.joined(separator: ", ")
    }
}

extension ToolRegistry {
    func registerUI() {
        register("ui_tree") { args in
            try AX.requireTrusted("reading the accessibility tree")
            let maxDepth = max(1, min(40, args.int("max_depth") ?? 12))
            let maxNodes = max(1, min(3000, args.int("max_nodes") ?? 400))
            guard let front = AppResolver.frontmost() else { throw ToolFailure(.notFound, "no frontmost application") }
            guard var win = AX.focusedWindow(of: front.processIdentifier) else {
                throw ToolFailure(.notFound, "\(front.localizedName ?? "the front app") has no open window")
            }
            // Chromium and Electron apps build their page accessibility tree only when asked once
            // per run (AXManualAccessibility); a page then shows its links and buttons. The ask
            // changes nothing visible and takes no focus.
            if WebAccess.ensure(front) {
                usleep(350_000)
                win = AX.focusedWindow(of: front.processIdentifier) ?? win
            }
            // the probe comes first: a screen that changes during the walk is then caught at action time
            let probe = StateBook.shared.probe()
            ElementStore.shared.reset()
            var built = UITree.build(root: win, maxDepth: maxDepth, maxNodes: maxNodes)
            // Other toolkits (Firefox) answer to the older switch when the tree stayed nearly empty.
            if built.count < 8 || WebAccess.pageMissing(bundleID: front.bundleIdentifier ?? "", tree: built.text),
               UITree.requestedManual.insert(front.processIdentifier).inserted {
                WebAccess.enhanced(front.processIdentifier)
                let appEl = AXUIElementCreateApplication(front.processIdentifier)
                _ = AXUIElementSetAttributeValue(appEl, "AXManualAccessibility" as CFString, kCFBooleanTrue)
                // The page's tree is built after the ask, and not at once: the first read of a
                // Chrome page held only the browser's own bars, so wait for the page briefly.
                for _ in 0..<14 {
                    usleep(250_000)
                    ElementStore.shared.reset()
                    built = UITree.build(root: AX.focusedWindow(of: front.processIdentifier) ?? win, maxDepth: maxDepth, maxNodes: maxNodes)
                    if !WebAccess.pageMissing(bundleID: front.bundleIdentifier ?? "", tree: built.text) { break }
                }
            }
            let appName = front.localizedName ?? "?"
            let title = AX.string(win, kAXTitleAttribute) ?? ""
            let stateID = StateBook.shared.observe(kind: "tree", probe: probe)
            StateBook.shared.bindRefs(stateID)
            return ToolOutput("\(built.count) elements in \(appName)\(title.isEmpty ? "" : ": \(title)").",
                              ["app": .string(appName), "window": .string(title), "nodes": .int(built.count),
                               "truncated": .bool(built.truncated), "tree": .string(built.text),
                               "state_id": .string(stateID)])
        }

        register("ui_click") { args in
            let button = args.string("button") ?? "left"
            let count = max(1, min(3, args.int("count") ?? 1))
            let flags = try Gesture.flags(args)
            let holdMs = try InputLimits.ms(args, "hold_ms")
            if holdMs > 0, count > 1 { throw ToolFailure(.failed, "hold_ms needs count 1") }
            guard args.string("ref") != nil || (args.double("x") != nil && args.double("y") != nil) else {
                throw ToolFailure(.failed, "ui_click needs a ref or both x and y")
            }
            // A plain click may use the accessibility action; modifiers and holds need a real press.
            let plain = flags.isEmpty && holdMs == 0
            // The accessibility action moves no pointer; a forced pid, hid or legacy route skips it.
            let axAllowed = AgentCursor.shared.config.effectiveRoute.allowsAX
            // A ref has always been pressed through accessibility; only a forced pid or hid route skips that.
            let refAX = ![InputRoutePref.pid, .hid].contains(AgentCursor.shared.config.effectiveRoute)
            let note = PointerTarget.describe(args, count: count, button: button, holdMs: holdMs)
            // An item of the Dock, the menu bar, the desktop and so on: opened where it is.
            if let ref = args.string("ref"), PlaceStore.isRef(ref) {
                return try await PlaceKit.act(ref, menu: button == "right", dry: args.dry)
            }
            if args.dry {
                _ = try PointerTarget.resolve(args, label: "click")
                return args.wouldDo(note, ["accessibility": .bool(AXIsProcessTrusted())])
            }
            if let ref = args.string("ref") {
                try AX.requireTrusted("clicking an element")
                guard let el = ElementStore.shared.get(ref) else {
                    throw ToolFailure(.notFound, "unknown element ref '\(ref)'; call ui_tree again, refs expire on each ui_tree")
                }
                var frame = AX.shownFrame(el)
                // A row half out of its list: pressed or selected through accessibility, which
                // needs no place on the screen, or else scrolled into view.
                if let f = frame, f.width > 0, let w = CoverCheck.window(of: el), CoverCheck.isCutOff(f, by: w) {
                    if plain, button == "left", count == 1, refAX, let route = CoverCheck.pressBehind(el) {
                        AgentCursor.shared.showAction(at: CGPoint(x: f.midX, y: f.minY + 2))
                        return ToolOutput("Clicked \(ref).", ["ref": .string(ref), "route": .string(route), "input_route": .string(InputRoute.ax.rawValue)])
                    }
                    if let moved = try await CoverCheck.scrollClear(el) { frame = moved }
                }
                var owner: pid_t = 0
                if let f = frame, AXUIElementGetPid(el, &owner) == .success, owner != HostWindows.shared.hidden() {
                    try await HostWindows.shared.uncover(CGPoint(x: f.midX, y: f.midY))
                }
                var names: CFArray?
                AXUIElementCopyActionNames(el, &names)
                let presses = ((names as? [String]) ?? []).contains(kAXPressAction as String)
                let canPress = refAX && presses && plain && button == "left" && count == 1
                let cover = frame.flatMap { CoverCheck.coveringApp(el, at: CGPoint(x: $0.midX, y: $0.midY)) }
                let hidden = { (app: String) in ToolFailure(.failed, "element \(ref) is covered by a window of \(app); look at the screen again") }
                if let cover, !(cover.bubble && canPress) { throw hidden(cover.app) }
                if plain, button == "left", count == 1 {
                    if canPress, let f = frame { AgentCursor.shared.showAction(at: CGPoint(x: f.midX, y: f.midY)) }
                    if canPress, AXUIElementPerformAction(el, kAXPressAction as CFString) == .success {
                        // A press through accessibility does not put the cursor in a box, a click does.
                        var data: [String: Value] = ["ref": .string(ref), "route": .string("AXPress"), "input_route": .string(InputRoute.ax.rawValue)]
                        if TreeWalk.takesText.contains(AX.string(el, kAXRoleAttribute) ?? "") {
                            data["has_keyboard"] = .bool(await TextFocus.ensure(el))
                        }
                        return ToolOutput("Clicked \(ref).", data)
                    }
                    if let cover { throw hidden(cover.app) }
                }
                if plain, button == "right", refAX {
                    if let f = frame { AgentCursor.shared.showAction(at: CGPoint(x: f.midX, y: f.midY)) }
                    if AXUIElementPerformAction(el, "AXShowMenu" as CFString) == .success {
                        return ToolOutput("Opened the context menu of \(ref).", ["ref": .string(ref), "route": .string("AXShowMenu"), "input_route": .string(InputRoute.ax.rawValue)])
                    }
                }
                guard var f = frame, f.width > 0 else { throw ToolFailure(.failed, "element \(ref) is not on screen") }
                // The pointer lands on whatever is on top: under the Dock or another app it is
                // pressed through accessibility or scrolled clear, and never clicked there.
                if let cover = CoverCheck.blocking(el, at: CGPoint(x: f.midX, y: f.midY)) {
                    if plain, button == "left", count == 1, refAX, let route = CoverCheck.pressBehind(el) {
                        return ToolOutput("Clicked \(ref).", ["ref": .string(ref), "route": .string(route), "input_route": .string(InputRoute.ax.rawValue),
                                                            "covered_by": .string(cover)])
                    }
                    guard let moved = try await CoverCheck.scrollClear(el) else {
                        throw ToolFailure(.failed, "it is under \(cover), so I did not click it")
                    }
                    f = moved
                }
                let p = CGPoint(x: f.midX, y: f.midY)
                let (report, check) = try await ActionVerify.click(at: p, button: button, count: count, flags: flags, holdMs: holdMs)
                var data: [String: Value] = ["ref": .string(ref), "route": .string("cgevent"), "x": .int(Int(p.x)), "y": .int(Int(p.y))]
                data.merge(report.fields) { _, new in new }
                if let check { data.merge(ActionVerify.fields(check)) { _, new in new } }
                if plain, button == "left", count == 1, TreeWalk.takesText.contains(AX.string(el, kAXRoleAttribute) ?? "") {
                    data["has_keyboard"] = .bool(await TextFocus.ensure(el))
                }
                return ToolOutput("Clicked \(ref) at \(Int(p.x)),\(Int(p.y)).\(ActionVerify.sentence(check))", data)
            }
            guard let target = try PointerTarget.resolve(args, label: "click")?.point else {
                throw ToolFailure(.failed, "ui_click needs a ref or both x and y")
            }
            // Near-miss snap onto an actionable control within 4 points (NIGHTFOLL_SNAP_PX=0 turns it off).
            let snap = AXSnap.snap(target)
            let at = snap.point
            try await HostWindows.shared.uncover(at)
            // A point read off a picture of one window is that window's: the Dock or another app
            // over it at that place is not what was pointed at.
            if let shot = ScreenGrab.lastWindow, shot.region.contains(at),
               let cover = CoverCheck.blocker(hit: CoverCheck.owner(at: at), target: shot.pid) {
                throw ToolFailure(.failed, "that place is under \(cover), so I did not click it")
            }
            var data: [String: Value] = ["x": .int(Int(at.x)), "y": .int(Int(at.y))]
            data.merge(snap.data(from: target)) { _, new in new }
            // A pressable control under the point answers to AXPress: no pointer event at all.
            if plain, button == "left", count == 1, axAllowed {
                AgentCursor.shared.approach(at)
                if let role = AXRoute.press(at: at) {
                    AgentCursor.shared.renderer.pulse(at: at)
                    data["route"] = .string("AXPress")
                    data["ax_role"] = .string(role)
                    data["input_route"] = .string(InputRoute.ax.rawValue)
                    return ToolOutput("Clicked at \(Int(at.x)),\(Int(at.y)) (\(role)).", data)
                }
            }
            let (report, check) = try await ActionVerify.click(at: at, button: button, count: count, flags: flags, holdMs: holdMs)
            data["route"] = .string("cgevent")
            data.merge(report.fields) { _, new in new }
            if let check { data.merge(ActionVerify.fields(check)) { _, new in new } }
            return ToolOutput("Clicked at \(Int(at.x)),\(Int(at.y)).\(ActionVerify.sentence(check))", data)
        }

        register("ui_move") { args in
            let flags = try Gesture.flags(args)
            let holdMs = try InputLimits.ms(args, "hold_ms")
            guard args.has("ref") || args.has("x") || args.has("y") else { throw ToolFailure(.failed, "ui_move needs a ref or both x and y") }
            let target = try PointerTarget.resolve(args, label: "move")
            if args.dry { return args.wouldDo("move the pointer to \(args.string("ref") ?? "a point")\(holdMs > 0 ? " and wait \(holdMs) ms" : "")", ["accessibility": .bool(AXIsProcessTrusted())]) }
            guard let p = target?.point else { throw ToolFailure(.failed, "ui_move needs a ref or both x and y") }
            let report = try Mouse.move(to: p, flags: flags, holdMs: holdMs)
            var data: [String: Value] = ["x": .int(Int(p.x)), "y": .int(Int(p.y)), "hold_ms": .int(holdMs)]
            data.merge(report.fields) { _, new in new }
            return ToolOutput("Moved the pointer to \(Int(p.x)),\(Int(p.y))\(holdMs > 0 ? " and held \(holdMs) ms" : "").", data)
        }

        register("ui_drag") { args in
            let flags = try Gesture.flags(args)
            let holdMs = try InputLimits.ms(args, "hold_ms")
            let durationMs = try InputLimits.ms(args, "duration_ms", default: 400)
            let button = args.string("button") ?? "left"
            let path = try PointerTarget.path(args)
            let from = try PointerTarget.resolve(args, ref: "from_ref", x: "from_x", y: "from_y", label: "drag start")
            let to = try PointerTarget.resolve(args, ref: "to_ref", x: "to_x", y: "to_y", label: "drag end")
            guard args.has("from_ref") || args.has("from_x"), args.has("to_ref") || args.has("to_x") else {
                throw ToolFailure(.failed, "ui_drag needs a start (from_ref or from_x and from_y) and an end (to_ref or to_x and to_y)")
            }
            if args.dry {
                return args.wouldDo("drag with the \(button) button from \(args.string("from_ref") ?? "a point") to \(args.string("to_ref") ?? "a point") over \(durationMs) ms\(path.isEmpty ? "" : " through \(path.count) waypoints")", ["accessibility": .bool(AXIsProcessTrusted())])
            }
            guard let a = from?.point, let b = to?.point else { throw ToolFailure(.failed, "could not resolve the drag start or end") }
            let report = try Mouse.drag(from: a, to: b, path: path, button: button, flags: flags, durationMs: durationMs, holdMs: holdMs)
            var data: [String: Value] = ["from_x": .int(Int(a.x)), "from_y": .int(Int(a.y)), "to_x": .int(Int(b.x)), "to_y": .int(Int(b.y)),
                                         "waypoints": .int(path.count), "duration_ms": .int(durationMs)]
            data.merge(report.fields) { _, new in new }
            return ToolOutput("Dragged from \(Int(a.x)),\(Int(a.y)) to \(Int(b.x)),\(Int(b.y)) and released the button.", data)
        }

        register("ui_type") { args in
            guard let text = args.string("text") else { throw ToolFailure(.failed, "missing argument: text") }
            if args.dry { return args.wouldDo("type \(text.count) characters", ["accessibility": .bool(AXIsProcessTrusted())]) }
            try AX.requireTrusted("typing")
            var box: AXUIElement?
            if let ref = args.string("ref") {
                guard let el = ElementStore.shared.get(ref) else {
                    throw ToolFailure(.notFound, "unknown element ref '\(ref)'; call ui_tree again, refs expire on each ui_tree")
                }
                try SecureField.guardTyping(element: el, allowed: args.allowSecure)
                _ = await TextFocus.ensure(el)
                box = el
            }
            try SecureField.guardTyping(element: nil, allowed: args.allowSecure)
            var check = try await ActionVerify.typeChecked(intended: text) { try Keyboard.type(text) }
            // Nothing arrived and the box does not have the keyboard: put it there, and type once more.
            if check.changed == false, let el = box, !TextFocus.holds(el), await TextFocus.ensure(el) {
                try SecureField.guardTyping(element: nil, allowed: args.allowSecure)
                check = try await ActionVerify.typeChecked(intended: text) { try Keyboard.type(text) }
            }
            var data: [String: Value] = ["characters": .int(text.count)]
            if let changed = check.changed { data["value_changed"] = .bool(changed) }
            if let holds = check.holds { data["value_holds_text"] = .bool(holds) }
            return ToolOutput("Typed \(text.count) characters.", data)
        }

        register("ui_key") { args in
            let chord = try args.requireString("chord")
            let parsed = try Keyboard.parse(chord: chord)
            let holdMs = try InputLimits.ms(args, "hold_ms")
            if args.dry { return args.wouldDo("press \(chord)\(holdMs > 0 ? " and hold it \(holdMs) ms" : "")", ["key": .string(parsed.key), "key_code": .int(Int(parsed.keyCode)), "accessibility": .bool(AXIsProcessTrusted())]) }
            if SecureField.typesCharacter(parsed) { try SecureField.guardTyping(element: nil, allowed: args.allowSecure) }
            try Keyboard.press(chord: chord, holdMs: holdMs)
            return ToolOutput(holdMs > 0 ? "Held \(chord) for \(holdMs) ms." : "Pressed \(chord).", ["chord": .string(chord), "hold_ms": .int(holdMs)])
        }

        register("ui_scroll") { args in
            let asked = (args.int("dx") ?? 0, args.int("dy") ?? 0)
            let dx = ScrollUnits.pixels(asked.0), dy = ScrollUnits.pixels(asked.1)
            guard dx != 0 || dy != 0 else { throw ToolFailure(.failed, "ui_scroll needs a non-zero dx or dy") }
            // ref wins over x and y; a lone x or y is an error.
            let target = try PointerTarget.resolve(args, label: "scroll")
            if args.dry { return args.wouldDo("scroll by \(dx),\(dy) pixels\(args.has("x") ? " at a point" : "")", ["dx": .int(dx), "dy": .int(dy), "accessibility": .bool(AXIsProcessTrusted())]) }
            try Keyboard.requirePostAccess()
            // With no target the wheel goes to the centre of the window in front, not to wherever the
            // mouse happens to be (demo v3: the user saw nothing move).
            var at = target?.point
            var inApp = ""
            if at == nil, AXIsProcessTrusted(), let w = WindowTools.frontVisible(), let f = AX.frame(w.window) {
                at = CGPoint(x: f.midX, y: f.midY)
                inApp = " in \(w.app.name)"
            }
            let (report, outcome) = try await ActionVerify.scroll(dx: dx, dy: dy, at: at)
            var data: [String: Value] = ["dx": .int(dx), "dy": .int(dy), "unit": .string("pixels")]
            data.merge(report.fields) { _, new in new }
            data.merge(ActionVerify.fields(outcome)) { _, new in new }
            let said = ScrollUnits.describe(asked.0, asked.1)
            return ToolOutput("Scrolled by \(dx),\(dy) pixels\(said.isEmpty ? "" : " (\(said))")\(at.map { " at \(Int($0.x)),\(Int($0.y))" } ?? "")\(inApp).\(ActionVerify.sentence(outcome))", data)
        }

        register("screen_capture") { args in
            let target = args.string("target") ?? "window"
            let maxSide = max(256, min(4096, args.int("max_side") ?? 1280))
            guard CGPreflightScreenCaptureAccess() else {
                throw ToolFailure.denied(.screenRecording, "screen capture needs Screen Recording permission")
            }
            let probe = StateBook.shared.probe()
            let shot = try await ScreenGrab.capture(window: target == "window", maxSide: maxSide)
            let stateID = StateBook.shared.observe(kind: "screen", probe: probe)
            return ToolOutput("Captured the \(shot.kind) (\(shot.pixelWidth)x\(shot.pixelHeight) px).",
                              ["kind": .string(shot.kind), "image_width": .int(shot.pixelWidth), "image_height": .int(shot.pixelHeight),
                               "region": .object(["x": .double(shot.region.minX), "y": .double(shot.region.minY),
                                                  "width": .double(shot.region.width), "height": .double(shot.region.height)]),
                               "scale": .double(shot.scale), "app": .string(shot.app),
                               "origin_x": .double(shot.region.minX), "origin_y": .double(shot.region.minY),
                               "screen_per_pixel": .double(shot.scale > 0 ? 1.0 / shot.scale : 1.0),
                               "state_id": .string(stateID)],
                              images: [ToolImage(data: shot.jpeg, mimeType: "image/jpeg")])
        }
    }
}

enum ScreenGrab {
    /// The window the latest picture was of and where it is; nil after a picture of the screen.
    nonisolated(unsafe) static var lastWindow: (pid: pid_t, region: CGRect)?

    struct Shot { var jpeg: Data; var pixelWidth: Int; var pixelHeight: Int; var region: CGRect; var scale: Double; var kind: String; var app: String }

    struct Picture { var image: CGImage; var region: CGRect; var scale: Double; var kind: String; var app: String }

    static func capture(window: Bool, maxSide: Int) async throws -> Shot {
        let p = try await image(window: window, maxSide: maxSide)
        return Shot(jpeg: try jpeg(p.image), pixelWidth: p.image.width, pixelHeight: p.image.height, region: p.region, scale: p.scale, kind: p.kind, app: p.app)
    }

    static func jpeg(_ image: CGImage) throws -> Data {
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else {
            throw ToolFailure(.failed, "cannot encode the image")
        }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ToolFailure(.failed, "cannot encode the image") }
        return data as Data
    }

    /// `sharp`: up to two pixels for a point, so that small print can be read.
    static func image(window: Bool, maxSide: Int, sharp: Bool = false) async throws -> Picture {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        var front = AppResolver.frontmost()
        // A window capture of the app in front never means the hidden terminal: the next one.
        if let host = HostWindows.shared.hidden(), front?.processIdentifier == host,
           let next = WindowKit.list(onScreenOnly: true).first(where: {
               $0.pid != host && NSRunningApplication(processIdentifier: $0.pid)?.activationPolicy == .regular
           }) {
            front = NSRunningApplication(processIdentifier: next.pid)
        }
        let frontPID = front?.processIdentifier
        let frontName = front?.localizedName ?? ""
        var filter: SCContentFilter
        var region: CGRect
        var kind = "screen"
        if window, let w = content.windows
            .filter({ $0.owningApplication?.processID == frontPID && $0.windowLayer == 0 && $0.isOnScreen && $0.frame.width > 80 })
            .max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) {
            filter = SCContentFilter(desktopIndependentWindow: w)
            region = w.frame
            kind = "window"
        } else {
            guard let d = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first else {
                throw ToolFailure(.notFound, "no display to capture")
            }
            filter = OverlayCapture.filter(display: d, content: content)
            region = CGRect(x: d.frame.minX, y: d.frame.minY, width: CGFloat(d.width), height: CGFloat(d.height))
        }
        let longest = max(region.width, region.height)
        let scale = min(sharp ? 2.0 : 1.0, Double(maxSide) / Double(longest))
        let cfg = SCStreamConfiguration()
        cfg.width = max(1, Int((region.width * scale).rounded()))
        cfg.height = max(1, Int((region.height * scale).rounded()))
        cfg.showsCursor = false
        cfg.capturesAudio = false
        let image: CGImage
        do {
            image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
        } catch {
            throw ToolFailure(.failed, "capture failed: \(error.localizedDescription)")
        }
        lastWindow = kind == "window" ? frontPID.map { ($0, region) } : nil
        return Picture(image: image, region: region, scale: scale, kind: kind, app: frontName)
    }
}

/// Resolves the pointer arguments shared by ui_click, ui_move, ui_drag and ui_scroll.
enum PointerTarget {
    struct Resolved { var point: CGPoint?; var label: String }

    /// `ref` wins over `x`,`y`. Returns nil when neither is given. In dry-run mode a ref is checked
    /// against the store but its frame is only read when Accessibility is granted.
    static func resolve(_ args: Args, ref: String = "ref", x: String = "x", y: String = "y", label: String) throws -> Resolved? {
        if let r = args.string(ref) {
            guard let el = ElementStore.shared.get(r) else {
                throw ToolFailure(.notFound, "unknown element ref '\(r)'; call ui_tree again, refs expire on each ui_tree")
            }
            if args.dry, !AXIsProcessTrusted() { return Resolved(point: nil, label: r) }
            try AX.requireTrusted("moving to an element")
            guard let f = AX.frame(el), f.width > 0 else { throw ToolFailure(.failed, "element \(r) is not on screen") }
            let p = CGPoint(x: f.midX, y: f.midY)
            return Resolved(point: p, label: r)
        }
        let hx = args.double(x), hy = args.double(y)
        if hx == nil, hy == nil { return nil }
        guard let px = hx, let py = hy else { throw ToolFailure(.failed, "\(label) needs both \(x) and \(y)") }
        let p = CGPoint(x: px, y: py)
        try Displays.require(p, label)
        return Resolved(point: p, label: "\(Int(px)),\(Int(py))")
    }

    static func path(_ args: Args) throws -> [CGPoint] {
        guard let arr = args.raw["path"]?.arrayValue else { return [] }
        guard arr.count <= InputLimits.maxPathPoints else { throw ToolFailure(.failed, "path has \(arr.count) points, the limit is \(InputLimits.maxPathPoints)") }
        return try arr.map { v in
            guard let o = v.objectValue, let x = o["x"]?.doubleValue ?? o["x"]?.intValue.map(Double.init),
                  let y = o["y"]?.doubleValue ?? o["y"]?.intValue.map(Double.init) else {
                throw ToolFailure(.failed, "every path point needs x and y")
            }
            let p = CGPoint(x: x, y: y)
            try Displays.require(p, "path")
            return p
        }
    }

    static func describe(_ args: Args, count: Int, button: String, holdMs: Int) -> String {
        var s = "\(button) click\(count > 1 ? " x\(count)" : "") on \(args.string("ref") ?? "a point")"
        if let m = args.raw["modifiers"]?.arrayValue, !m.isEmpty { s += " with " + m.compactMap { $0.stringValue }.joined(separator: "+") }
        if holdMs > 0 { s += " held \(holdMs) ms" }
        return s
    }
}
