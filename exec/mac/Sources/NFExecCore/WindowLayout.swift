import ApplicationServices
import CoreGraphics
import Foundation
import MCP

// window_arrange (spec 0.6.0): tile windows of one display by ratio through Accessibility only.
// Nothing is activated or raised; a minimized window is restored in place. The geometry is pure
// (`WindowLayout`) and the engine works on the `ArrangeableWindow` protocol, so tests never touch
// a real window.

enum LayoutKind: String, Sendable {
    case columns, rows, grid
    case mainLeft = "main_left", mainRight = "main_right", mainTop = "main_top", mainBottom = "main_bottom"

    var isLinear: Bool { self == .columns || self == .rows }
    /// The axis the primary shares run along: widths for columns and the left-right layouts, heights otherwise.
    var horizontal: Bool { self != .rows && self != .mainTop && self != .mainBottom }
}

enum LayoutSide: String, Sendable {
    case left, right, top, bottom
    var kind: LayoutKind { self == .left || self == .right ? .columns : .rows }
    /// Goes first (left or top) in an arrangement.
    var isFirst: Bool { self == .left || self == .top }
}

/// Pure frame maths over a screen rectangle. Nothing here touches a window.
enum WindowLayout {
    static let maxWindows = 4
    /// Smallest share a window keeps when another one is made bigger.
    static let floorShare = 0.12

    /// Ratios turned into shares that add up to 1. One ratio for two shares is the first (70 means 70 30).
    static func shares(ratios: [Double]?, count: Int, equal: [Double]? = nil) -> [Double]? {
        guard count >= 1 else { return nil }
        guard var r = ratios, !r.isEmpty else { return equal ?? Array(repeating: 1.0 / Double(count), count: count) }
        if r.contains(where: { !($0 > 0) || !$0.isFinite }) { return nil }
        if r.count == 1, count == 2 {
            guard r[0] < 100 else { return nil }
            r = [r[0], 100 - r[0]]
        }
        guard r.count == count else { return nil }
        let sum = r.reduce(0, +)
        return r.map { $0 / sum }
    }

    /// How many primary shares a layout of `count` windows has.
    static func shareCount(_ kind: LayoutKind, count: Int) -> Int {
        if count <= 1 { return 1 }
        switch kind {
        case .columns, .rows: return count
        case .grid, .mainLeft, .mainRight, .mainTop, .mainBottom: return 2
        }
    }

    /// Primary shares for a request: one per window (columns, rows), or two (grid: left and right column;
    /// main_*: the main window and the rest). Nil when the ratios do not fit.
    static func shares(kind: LayoutKind, ratios: [Double]?, count: Int) -> [Double]? {
        let n = shareCount(kind, count: count)
        let isMain = [LayoutKind.mainLeft, .mainRight, .mainTop, .mainBottom].contains(kind)
        return shares(ratios: ratios, count: n, equal: isMain && n == 2 ? [2.0 / 3, 1.0 / 3] : nil)
    }

    /// Whole-point rectangles side by side (columns) or stacked (rows); the last one takes the remainder.
    static func tile(area: CGRect, shares: [Double], direction: LayoutKind) -> [CGRect] {
        var out: [CGRect] = []
        var used: CGFloat = 0
        let horizontal = direction.horizontal
        let total = horizontal ? area.width : area.height
        for (i, s) in shares.enumerated() {
            let last = i == shares.count - 1
            let len = last ? total - used : (total * CGFloat(s)).rounded()
            out.append(horizontal
                ? CGRect(x: area.minX + used, y: area.minY, width: len, height: area.height)
                : CGRect(x: area.minX, y: area.minY + used, width: area.width, height: len))
            used += len
        }
        return out
    }

    private static func equal(_ n: Int) -> [Double] { Array(repeating: 1.0 / Double(max(1, n)), count: n) }

    /// The rectangle of every window, in window order, for any layout of 1 to 4 windows.
    static func frames(_ kind: LayoutKind, area: CGRect, shares: [Double], count: Int) -> [CGRect] {
        if count <= 1 { return [area] }
        switch kind {
        case .columns, .rows:
            return tile(area: area, shares: shares, direction: kind)
        case .grid:
            let cols = tile(area: area, shares: shares, direction: .columns)
            if count == 2 { return cols }
            let rows = tile(area: area, shares: [0.5, 0.5], direction: .rows)
            let cell = { (c: Int, r: Int) in CGRect(x: cols[c].minX, y: rows[r].minY, width: cols[c].width, height: rows[r].height) }
            return count == 3
                ? [cell(0, 0), cell(1, 0), CGRect(x: area.minX, y: rows[1].minY, width: area.width, height: rows[1].height)]
                : [cell(0, 0), cell(1, 0), cell(0, 1), cell(1, 1)]
        case .mainLeft, .mainRight, .mainTop, .mainBottom:
            let reversed = kind == .mainRight || kind == .mainBottom
            let parts = tile(area: area, shares: reversed ? [shares[1], shares[0]] : shares, direction: kind.horizontal ? .columns : .rows)
            let (main, side) = reversed ? (parts[1], parts[0]) : (parts[0], parts[1])
            let stack = tile(area: side, shares: equal(count - 1), direction: kind.horizontal ? .rows : .columns)
            return [main] + stack
        }
    }

    /// One window to one half of the display.
    static func half(of area: CGRect, side: LayoutSide) -> CGRect {
        let parts = tile(area: area, shares: [0.5, 0.5], direction: side.kind)
        return side.isFirst ? parts[0] : parts[1]
    }

    /// Primary shares read back from live frames (so a manual resize is respected).
    static func shares(of frames: [CGRect], kind: LayoutKind) -> [Double] {
        func len(_ r: CGRect) -> CGFloat { kind.horizontal ? r.width : r.height }
        let pick: [CGRect]
        if kind.isLinear || frames.count < 2 { pick = frames } else { pick = Array(frames.prefix(2)) }
        let lens = pick.map(len)
        let sum = lens.reduce(0, +)
        guard sum > 0 else { return equal(pick.count) }
        return lens.map { Double($0 / sum) }
    }

    /// Which primary share a window belongs to.
    static func slot(_ kind: LayoutKind, index: Int, count: Int) -> Int {
        if count <= 1 { return 0 }
        switch kind {
        case .columns, .rows: return index
        case .grid: return index % 2
        case .mainLeft, .mainRight, .mainTop, .mainBottom: return index == 0 ? 0 : 1
        }
    }

    /// Sets one share and scales the others to fill the rest. Nobody drops below `floorShare`.
    static func resized(_ shares: [Double], index: Int, to want: Double) -> [Double] {
        guard shares.count >= 2, shares.indices.contains(index) else { return shares }
        let n = Double(shares.count)
        let new = min(max(want, floorShare), 1 - floorShare * (n - 1))
        var out = shares
        out[index] = new
        let others = shares.indices.filter { $0 != index }
        var free = Set(others)
        var room = 1 - new
        // scale the others in proportion; one that would fall under the floor stays at it
        for _ in 0..<shares.count {
            let base = free.map { shares[$0] }.reduce(0, +)
            guard base > 0 else { break }
            var clipped = false
            for i in free where shares[i] / base * room < floorShare - 1e-12 {
                out[i] = floorShare
                room -= floorShare
                free.remove(i)
                clipped = true
            }
            if !clipped { for i in free { out[i] = shares[i] / base * room }; break }
        }
        return out
    }

    /// Moves the share of window `index` by `delta` (a share of the display); the others fill the rest.
    static func shifted(_ shares: [Double], index: Int, delta: Double) -> [Double] {
        guard shares.indices.contains(index) else { return shares }
        return resized(shares, index: index, to: shares[index] + delta)
    }

    /// The order after putting `index` first or last; the result lists original indices.
    static func placed(count: Int, at index: Int, first: Bool) -> [Int] {
        var order = Array(0..<count).filter { $0 != index }
        if first { order.insert(index, at: 0) } else { order.append(index) }
        return order
    }

    /// The window of an arrangement on one side: leftmost, rightmost, topmost or bottommost; the first of a tie.
    static func side(_ frames: [CGRect], _ side: LayoutSide) -> Int? {
        guard !frames.isEmpty else { return nil }
        let key: (CGRect) -> CGFloat = {
            switch side {
            case .left: return -$0.midX
            case .right: return $0.midX
            case .top: return -$0.midY
            case .bottom: return $0.midY
            }
        }
        let best = frames.map(key).max()!
        return frames.firstIndex { key($0) >= best - 2 }
    }

    /// Rectangles corrected after a window refused to shrink to its planned size (a minimum size) in a
    /// columns or rows layout: the windows after it share what is left, in their planned proportions.
    static func repairs(planned: [CGRect], actual: [CGRect], direction: LayoutKind, area: CGRect) -> [Int: CGRect] {
        guard direction.isLinear, planned.count == actual.count, planned.count >= 2 else { return [:] }
        func len(_ r: CGRect) -> CGFloat { direction.horizontal ? r.width : r.height }
        var out: [Int: CGRect] = [:]
        var cursor = direction.horizontal ? area.minX : area.minY
        let end = direction.horizontal ? area.maxX : area.maxY
        var changed = false
        for i in planned.indices {
            let oversized = len(actual[i]) > len(planned[i]) + 2
            if !changed {
                // windows before the first oversized one are where they were planned
                cursor += oversized ? len(actual[i]) : len(planned[i])
                changed = oversized
                continue
            }
            let restPlanned = planned[i...].map(len).reduce(0, +)
            let left = max(0, end - cursor)
            let take = i == planned.count - 1 ? left : (left * len(planned[i]) / max(1, restPlanned)).rounded()
            let length = oversized ? max(take, len(actual[i])) : take
            out[i] = direction.horizontal
                ? CGRect(x: cursor, y: area.minY, width: length, height: area.height)
                : CGRect(x: area.minX, y: cursor, width: area.width, height: length)
            cursor += length
        }
        return out
    }

    /// Display index (1-based) for a spec such as "2", "next", "previous", "main".
    static func display(_ spec: String, current: Int, count: Int) -> Int? {
        guard count >= 1 else { return nil }
        switch spec.lowercased().trimmingCharacters(in: .whitespaces) {
        case "next": return current % count + 1
        case "previous", "prev": return (current - 2 + count) % count + 1
        case "main", "primary": return 1
        case let s: if let n = Int(s), n >= 1, n <= count { return n } else { return nil }
        }
    }

    /// 1-based index of the display whose area holds most of a frame.
    static func displayIndex(of frame: CGRect, areas: [CGRect]) -> Int {
        let c = CGPoint(x: frame.midX, y: frame.midY)
        if let i = areas.firstIndex(where: { $0.contains(c) }) { return i + 1 }
        var best = (1, CGFloat(0))
        for (i, a) in areas.enumerated() {
            let r = a.intersection(frame)
            let area = r.isNull ? 0 : r.width * r.height
            if area > best.1 { best = (i + 1, area) }
        }
        return best.0
    }
}

// MARK: - Windows

/// A window the arranger can read and place. The real one wraps an AX element; tests use a mock.
protocol ArrangeableWindow: AnyObject {
    var app: String { get }
    var title: String { get }
    var frame: CGRect? { get }
    var isMinimized: Bool { get }
    var isFullScreen: Bool { get }
    func restore()
    /// Sets size, position, size again (the position clamps to the old size) and returns the frame read back.
    func place(_ rect: CGRect) -> CGRect?
    func isSame(as other: ArrangeableWindow) -> Bool
}

final class AXArrangeWindow: ArrangeableWindow, @unchecked Sendable {
    let element: AXUIElement
    let app: String
    let title: String
    init(element: AXUIElement, app: String, title: String) {
        self.element = element
        self.app = app
        self.title = title
    }

    var frame: CGRect? { AX.frame(element) }
    var isMinimized: Bool { AX.bool(element, kAXMinimizedAttribute) == true }
    var isFullScreen: Bool { AX.bool(element, "AXFullScreen") == true }

    func restore() { AXUIElementSetAttributeValue(element, kAXMinimizedAttribute as CFString, kCFBooleanFalse) }

    func place(_ rect: CGRect) -> CGRect? {
        AX.setSize(element, rect.size)
        AX.setPoint(element, rect.origin)
        AX.setSize(element, rect.size)
        return AX.frame(element)
    }

    func isSame(as other: ArrangeableWindow) -> Bool {
        guard let o = other as? AXArrangeWindow else { return false }
        return CFEqual(element, o.element)
    }
}

/// Stands in for a window when a dry run has no Accessibility permission: only names and planned rectangles.
final class PlannedWindow: ArrangeableWindow, @unchecked Sendable {
    let app: String
    let title: String
    init(app: String, title: String = "") {
        self.app = app
        self.title = title
    }
    var frame: CGRect? { nil }
    var isMinimized: Bool { false }
    var isFullScreen: Bool { false }
    func restore() {}
    func place(_ rect: CGRect) -> CGRect? { nil }
    func isSame(as other: ArrangeableWindow) -> Bool { self === other }
}

/// The last arrangement, so "make the split seventy thirty" and "make Comet bigger" know what to change.
final class LayoutMemory: @unchecked Sendable {
    static let shared = LayoutMemory()
    private let lock = NSLock()
    private var _windows: [ArrangeableWindow] = []
    private var _kind: LayoutKind = .columns
    private var _display = 1

    var windows: [ArrangeableWindow] { lock.withLock { _windows } }
    var kind: LayoutKind { lock.withLock { _kind } }
    var display: Int { lock.withLock { _display } }

    func remember(_ w: [ArrangeableWindow], kind: LayoutKind, display: Int) {
        lock.withLock { _windows = w; _kind = kind; _display = display }
    }

    func reset() { lock.withLock { _windows = [] } }

    /// The windows of the last arrangement that can still be placed.
    var live: [ArrangeableWindow] { windows.filter { $0.frame != nil && !$0.isMinimized } }
}

// MARK: - Engine

struct ArrangeRequest {
    var windows: [(app: String, title: String?)] = []
    var kind: LayoutKind?
    var ratios: [Double]?
    var position: LayoutSide?
    var adjust: String?
    var step: Double = 10
    var percent: Double?
    var which: LayoutSide?
    var display: String?
}

struct ArrangeEnv {
    /// Visible areas of the displays (no menu bar, no Dock), 1-based by position, global top-left points.
    var areas: () -> [CGRect]
    var resolve: (_ app: String, _ title: String?) throws -> ArrangeableWindow
    /// The window "front" or "that one" means (no app named).
    var front: () throws -> ArrangeableWindow
}

struct ArrangeResult {
    var windows: [ArrangeableWindow]
    var planned: [CGRect]
    var actual: [CGRect?]
    var kind: LayoutKind
    var shares: [Double]
    var display: Int
    var mode: String
    var note: String?
    var side: LayoutSide?
}

enum WindowArranger {
    /// Plans and (unless `dry`) applies one request. Throws a ToolFailure a person can act on.
    static func run(_ req: ArrangeRequest, env: ArrangeEnv, memory: LayoutMemory, dry: Bool) throws -> ArrangeResult {
        let areas = env.areas()
        guard !areas.isEmpty else { throw ToolFailure(.failed, "no displays") }
        guard req.windows.count <= WindowLayout.maxWindows else {
            throw ToolFailure(.failed, "at most \(WindowLayout.maxWindows) windows fit one layout")
        }
        var windows: [ArrangeableWindow] = []
        var shares: [Double]
        var kind = req.kind ?? .columns
        var mode = "tile"
        var note: String?
        var displayIdx: Int?

        for w in req.windows {
            let win = try env.resolve(w.app, w.title)
            if windows.contains(where: { $0.isSame(as: win) }) {
                throw ToolFailure(.ambiguous, "\(w.app) matches a window already in the layout; give a title to tell them apart")
            }
            windows.append(win)
        }

        if req.adjust != nil || req.percent != nil {
            mode = req.percent != nil ? "percent" : "adjust"
            let live = memory.live
            let target: ArrangeableWindow
            if let w = windows.first { target = w }
            else if let side = req.which, let i = WindowLayout.side(live.compactMap(\.frame), side), live.count >= 2 { target = live[i] }
            else { target = try env.front() }
            guard live.count >= 2, let i = live.firstIndex(where: { $0.isSame(as: target) }) else {
                throw ToolFailure(.failed, "there is no split with \(target.app) in it yet; ask to split the windows first")
            }
            windows = live
            kind = memory.kind
            let now = WindowLayout.shares(of: live.compactMap(\.frame), kind: kind)
            let slot = min(WindowLayout.slot(kind, index: i, count: live.count), now.count - 1)
            let want: Double
            if let p = req.percent { want = p / 100 }
            else { want = now[slot] + (req.adjust == "bigger" ? 1.0 : -1.0) * req.step / 100 }
            shares = WindowLayout.resized(now, index: slot, to: want)
            if abs(shares[slot] - want) > 0.005 {
                note = "\(target.app) is limited to \(Int((shares[slot] * 100).rounded())) percent so the others keep at least \(Int(WindowLayout.floorShare * 100)) percent"
            }
            displayIdx = memory.display
        } else if let side = req.position {
            mode = "position"
            if req.windows.count > 1 { throw ToolFailure(.failed, "position takes one window") }
            let target = try req.windows.isEmpty ? env.front() : windows[0]
            let live = memory.live
            let sameAxis = memory.kind.isLinear ? memory.kind == side.kind : true
            if live.count >= 2, sameAxis, let i = live.firstIndex(where: { $0.isSame(as: target) }) {
                // reorder inside the last arrangement
                let order = WindowLayout.placed(count: live.count, at: i, first: side.isFirst)
                let old = WindowLayout.shares(of: live.compactMap(\.frame), kind: memory.kind)
                windows = order.map { live[$0] }
                // linear layouts: every window keeps its own share; the others keep their slot shares
                shares = memory.kind.isLinear ? order.map { old[$0] } : old
                kind = memory.kind
                displayIdx = memory.display
            } else {
                windows = [target]
                kind = side.kind
                shares = [1]
                mode = "half"
            }
        } else {
            if windows.isEmpty {
                // no windows: change the layout or the ratios of the last arrangement
                guard req.ratios != nil || req.kind != nil else {
                    throw ToolFailure(.failed, "name the windows to arrange, or give a layout or ratios for the last split")
                }
                let live = memory.live
                guard live.count >= 2 else { throw ToolFailure(.failed, "there is no split to change yet; say which windows to split") }
                windows = live
                kind = req.kind ?? memory.kind
                displayIdx = memory.display
                mode = "relayout"
            }
            guard let s = WindowLayout.shares(kind: kind, ratios: req.ratios, count: windows.count) else {
                throw ToolFailure(.failed, "\(req.ratios?.count ?? 0) ratios do not fit \(windows.count) windows in \(kind.rawValue)")
            }
            shares = s
        }

        for w in windows where w.isFullScreen {
            throw ToolFailure(.failed, "\(w.app) is full screen; leave full screen first")
        }

        var idx = displayIdx ?? (windows.first?.frame.map { WindowLayout.displayIndex(of: $0, areas: areas) } ?? 1)
        if let spec = req.display, !spec.isEmpty {
            guard let n = WindowLayout.display(spec, current: idx, count: areas.count) else {
                throw ToolFailure(.notFound, "display '\(spec)' not found; \(areas.count) display(s) connected")
            }
            idx = n
        }
        let area = areas[min(max(idx, 1), areas.count) - 1]
        let rects = mode == "half"
            ? [WindowLayout.half(of: area, side: req.position ?? .left)]
            : WindowLayout.frames(kind, area: area, shares: shares, count: windows.count)

        var result = ArrangeResult(windows: windows, planned: rects, actual: windows.map { _ in nil }, kind: kind,
                                   shares: shares, display: idx, mode: mode, note: note,
                                   side: mode == "half" ? req.position : nil)
        if dry { return result }

        for w in windows where w.isMinimized { w.restore() }
        var actual = zip(windows, rects).map { $0.place($1) }
        // a window with a minimum size can stay larger than planned: in a row or column the others take the rest
        if windows.count >= 2 {
            let fixed = WindowLayout.repairs(planned: rects, actual: actual.enumerated().map { $0.element ?? rects[$0.offset] },
                                             direction: kind, area: area)
            for (i, r) in fixed.sorted(by: { $0.key < $1.key }) {
                if let before = actual[i], WindowTools.sameFrame(before, r, tolerance: 2) { continue }
                actual[i] = windows[i].place(r)
            }
            let stubborn = !fixed.isEmpty || (!kind.isLinear && zip(actual, rects).contains { a, r in
                a.map { $0.width > r.width + 2 || $0.height > r.height + 2 } ?? false
            })
            if stubborn {
                result.note = [result.note, "a window would not get as small as planned"].compactMap { $0 }.joined(separator: "; ")
            }
        }
        result.actual = actual
        memory.remember(windows.count >= 2 ? windows : [], kind: kind, display: idx)
        return result
    }
}

// MARK: - Tool

extension ToolRegistry {
    func registerWindowLayout() {
        register("window_arrange") { args in
            var req = ArrangeRequest()
            for v in args.raw["windows"]?.arrayValue ?? [] {
                guard let o = v.objectValue, let app = o["app"]?.stringValue else { continue }
                req.windows.append((app, o["title"]?.stringValue))
            }
            req.kind = args.string("direction").flatMap(LayoutKind.init(rawValue:))
            req.ratios = args.raw["ratios"]?.arrayValue?.compactMap { $0.doubleValue ?? $0.intValue.map(Double.init) }
            req.position = args.string("position").flatMap(LayoutSide.init(rawValue:))
            req.adjust = args.string("adjust")
            req.step = args.double("step") ?? 10
            req.percent = args.double("percent")
            req.which = args.string("which").flatMap(LayoutSide.init(rawValue:))
            req.display = args.string("display")

            let trusted = AXIsProcessTrusted()
            if !trusted && !args.dry { try AX.requireTrusted("window layout") }
            let env = ArrangeEnv(
                areas: { WindowKit.displays().map { WindowTools.visibleFrame(of: $0.bounds) } },
                resolve: { app, title in
                    guard trusted else { return PlannedWindow(app: app, title: title ?? "") }
                    let t = try WindowTools.resolve(app: app, title: title)
                    return AXArrangeWindow(element: t.window, app: t.app.name, title: t.title)
                },
                front: {
                    guard trusted else { return PlannedWindow(app: "the front window") }
                    guard let t = WindowTools.frontVisible() else { throw ToolFailure(.notFound, "no window is in front") }
                    return AXArrangeWindow(element: t.window, app: t.app.name, title: t.title)
                })
            let r = try WindowArranger.run(req, env: env, memory: .shared, dry: args.dry)
            return Self.layoutOutput(r, dry: args.dry, planned: !trusted, args: args)
        }
    }

    static func layoutOutput(_ r: ArrangeResult, dry: Bool, planned: Bool, args: Args) -> ToolOutput {
        let names = r.windows.map(\.app)
        let pct = r.shares.map { Int(($0 * 100).rounded()) }
        let list: [Value] = r.windows.enumerated().map { i, w in
            let f = r.actual[i] ?? r.planned[i]
            return .object(["app": .string(w.app), "title": .string(w.title), "x": .int(Int(f.minX)), "y": .int(Int(f.minY)),
                            "width": .int(Int(f.width)), "height": .int(Int(f.height))])
        }
        var fields: [String: Value] = ["windows": .array(list), "direction": .string(r.kind.rawValue), "display": .int(r.display),
                                       "mode": .string(r.mode), "ratios": .array(pct.map { .int($0) })]
        if let n = r.note { fields["note"] = .string(n) }
        let split = pct.map(String.init).joined(separator: "/")
        let joined = names.joined(separator: " and ")
        let what: String
        switch (r.mode, r.kind) {
        case ("half", _): what = "put \(names[0]) on the \(r.side?.rawValue ?? "left") half"
        case ("adjust", _), ("percent", _): what = "resize \(joined) to \(split)"
        case (_, .grid): what = "arrange \(joined) in a grid"
        case (_, .rows): what = "stack \(joined) at \(split)"
        case (_, .columns): what = "tile \(joined) side by side at \(split)"
        default: what = "arrange \(joined) with \(names[0]) as the main window at \(split)"
        }
        if dry {
            if planned { fields["note"] = .string("planned without Accessibility; windows were not read") }
            return args.wouldDo(what, fields)
        }
        return ToolOutput(what.prefix(1).uppercased() + what.dropFirst() + ".", fields)
    }
}
