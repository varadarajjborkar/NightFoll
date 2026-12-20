import ApplicationServices
import CoreGraphics
import Foundation

/// Limits shared by every input tool (spec 0.3.0, conventions.holds).
enum InputLimits {
    /// Longest hold, drag duration or dwell, in milliseconds. The schema caps it too; this is the second check.
    static let maxMs = 10_000
    static let maxPathPoints = 200

    static func ms(_ args: Args, _ key: String, default value: Int = 0) throws -> Int {
        guard let v = args.int(key) else { return value }
        guard v >= 0, v <= maxMs else { throw ToolFailure(.failed, "\(key) must be between 0 and \(maxMs) ms (a held input is always released by the end of the call)") }
        return v
    }
}

enum MouseButton: String, Sendable {
    case left, right, middle

    init(name: String?) { self = MouseButton(rawValue: name ?? "left") ?? .left }

    var cg: CGMouseButton {
        switch self {
        case .left: return .left
        case .right: return .right
        case .middle: return .center
        }
    }
    var downType: CGEventType { self == .left ? .leftMouseDown : self == .right ? .rightMouseDown : .otherMouseDown }
    var upType: CGEventType { self == .left ? .leftMouseUp : self == .right ? .rightMouseUp : .otherMouseUp }
    var dragType: CGEventType { self == .left ? .leftMouseDragged : self == .right ? .rightMouseDragged : .otherMouseDragged }
}

/// One synthetic input event, independent of how it is delivered.
enum InputEvent: Equatable {
    case mouseMove(CGPoint, CGEventFlags)
    case mouseDown(MouseButton, CGPoint, CGEventFlags, Int)
    case mouseDrag(MouseButton, CGPoint, CGEventFlags)
    case mouseUp(MouseButton, CGPoint, CGEventFlags, Int)
    case key(CGKeyCode, Bool, CGEventFlags)
    /// Raw pixel wheel values as posted (vertical, horizontal).
    case scroll(dy: Int32, dx: Int32)
}

/// Where events go. The real sink posts CGEvents; tests use a recording sink and never touch the desktop.
protocol EventSink: AnyObject {
    /// True for the sink that posts real events (needs Accessibility, refused under XCTest).
    var isReal: Bool { get }
    func post(_ event: InputEvent)
    func pause(ms: Int)
}

final class SystemSink: EventSink {
    let isReal = true
    private let src = CGEventSource(stateID: .hidSystemState)

    func pause(ms: Int) { if ms > 0 { usleep(UInt32(ms) * 1000) } }

    func post(_ event: InputEvent) {
        switch event {
        case let .mouseMove(p, flags):
            let e = CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)
            e?.flags = flags
            e?.post(tap: .cghidEventTap)
        case let .mouseDown(b, p, flags, state):
            let e = CGEvent(mouseEventSource: src, mouseType: b.downType, mouseCursorPosition: p, mouseButton: b.cg)
            e?.setIntegerValueField(.mouseEventClickState, value: Int64(state))
            e?.flags = flags
            e?.post(tap: .cghidEventTap)
        case let .mouseDrag(b, p, flags):
            let e = CGEvent(mouseEventSource: src, mouseType: b.dragType, mouseCursorPosition: p, mouseButton: b.cg)
            e?.flags = flags
            e?.post(tap: .cghidEventTap)
        case let .mouseUp(b, p, flags, state):
            let e = CGEvent(mouseEventSource: src, mouseType: b.upType, mouseCursorPosition: p, mouseButton: b.cg)
            e?.setIntegerValueField(.mouseEventClickState, value: Int64(state))
            e?.flags = flags
            e?.post(tap: .cghidEventTap)
        case let .key(code, down, flags):
            let e = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: down)
            e?.flags = flags
            e?.post(tap: .cghidEventTap)
        case let .scroll(dy, dx):
            CGEvent(scrollWheelEvent2Source: src, units: .pixel, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)?.post(tap: .cghidEventTap)
        }
    }
}

/// Process-wide input state: the active sink and every session that may still hold something down.
public enum InputSystem {
    nonisolated(unsafe) static var sink: EventSink = SystemSink()
    private static let lock = NSLock()
    nonisolated(unsafe) private static var active: [ObjectIdentifier: InputSession] = [:]

    /// Throws unless real events may be posted (Accessibility) or the sink is a test double.
    static func requireAccess() throws {
        if sink.isReal {
            let env = ProcessInfo.processInfo.environment
            if env["XCTestConfigurationFilePath"] != nil, env["NF_EXEC_LIVE"] != "1" {
                throw ToolFailure(.failed, "refusing to post real input events under XCTest (set NF_EXEC_LIVE=1 for a live trial)")
            }
            guard AXIsProcessTrusted() || CGPreflightPostEventAccess() else {
                throw ToolFailure.denied(.accessibility, "sending keys and mouse events needs Accessibility permission")
            }
        }
    }

    /// Runs `body` with a session and releases anything still held when it ends, however it ends.
    static func withSession<T>(_ body: (InputSession) throws -> T) rethrows -> T {
        let s = InputSession(sink: sink)
        lock.lock(); active[ObjectIdentifier(s)] = s; lock.unlock()
        defer {
            s.releaseAll()
            lock.lock(); active[ObjectIdentifier(s)] = nil; lock.unlock()
        }
        return try body(s)
    }

    /// Called from the SIGTERM and SIGINT handlers so a stopped executor leaves nothing pressed.
    public static func releaseAllActive() {
        lock.lock(); let all = Array(active.values); lock.unlock()
        for s in all { s.releaseAll() }
    }
}

/// Tracks what a gesture has pressed so it can be released.
final class InputSession: @unchecked Sendable {
    let sink: EventSink
    private let lock = NSLock()
    private var buttons: [(button: MouseButton, flags: CGEventFlags, state: Int)] = []
    private var keys: [(code: CGKeyCode, flags: CGEventFlags)] = []
    private(set) var position: CGPoint

    init(sink: EventSink) {
        self.sink = sink
        position = CGPoint.zero
    }

    var heldButtons: Int { lock.lock(); defer { lock.unlock() }; return buttons.count }
    var heldKeys: Int { lock.lock(); defer { lock.unlock() }; return keys.count }

    func send(_ e: InputEvent) {
        lock.lock()
        switch e {
        case let .mouseMove(p, _), let .mouseDrag(_, p, _): position = p
        case let .mouseDown(b, p, f, st): position = p; buttons.append((b, f, st))
        case let .mouseUp(b, p, _, _):
            // Already released (for example by the stop-signal handler): do not release twice.
            guard buttons.contains(where: { $0.button == b }) else { lock.unlock(); return }
            position = p; buttons.removeAll { $0.button == b }
        case let .key(code, down, f):
            if down { keys.append((code, f)) } else {
                guard keys.contains(where: { $0.code == code }) else { lock.unlock(); return }
                keys.removeAll { $0.code == code }
            }
        case .scroll: break
        }
        lock.unlock()
        sink.post(e)
    }

    func pause(_ ms: Int) { if ms > 0 { sink.pause(ms: ms) } }

    /// Releases every button and key still down: buttons at the last pointer position, keys in reverse order.
    func releaseAll() {
        lock.lock()
        let b = buttons, k = keys, p = position
        buttons = []; keys = []
        lock.unlock()
        for x in b.reversed() { sink.post(.mouseUp(x.button, p, x.flags, x.state)) }
        for x in k.reversed() { sink.post(.key(x.code, false, x.flags)) }
    }
}

/// Screen geometry checks for explicit points.
enum Displays {
    /// Test hook: replaces the real display list.
    nonisolated(unsafe) static var overrideBounds: [CGRect]?

    static func bounds() -> [CGRect] {
        if let o = overrideBounds { return o }
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        var n: UInt32 = 0
        CGGetActiveDisplayList(16, &ids, &n)
        return ids.prefix(Int(n)).map { CGDisplayBounds($0) }
    }

    static func contains(_ p: CGPoint) -> Bool { bounds().contains { $0.contains(p) } }

    static func require(_ p: CGPoint, _ what: String) throws {
        guard contains(p) else { throw ToolFailure(.failed, "\(what) point \(Int(p.x)),\(Int(p.y)) is outside every display") }
    }
}

enum Gesture {
    /// Modifier names (spec conventions.modifiers) to CGEvent flags: cmd, win and super are Command on macOS.
    static func flags(_ names: [String]) throws -> CGEventFlags {
        var f: CGEventFlags = []
        for n in names {
            switch n.lowercased() {
            case "cmd", "command", "win", "super", "meta": f.insert(.maskCommand)
            case "ctrl", "control": f.insert(.maskControl)
            case "alt", "option", "opt": f.insert(.maskAlternate)
            case "shift": f.insert(.maskShift)
            default: throw ToolFailure(.failed, "unknown modifier '\(n)' (use cmd, shift, option, alt, ctrl, win or super)")
            }
        }
        return f
    }

    static func flags(_ args: Args) throws -> CGEventFlags {
        let names = (args.raw["modifiers"]?.arrayValue ?? []).compactMap { $0.stringValue }
        return try flags(names)
    }

    /// Points visited from `from` to `to` through `path`, `steps` moves in total (waypoints are always hit).
    static func route(from: CGPoint, to: CGPoint, path: [CGPoint], steps: Int) -> [CGPoint] {
        let way = [from] + path + [to]
        let segs = way.count - 1
        let total = max(steps, segs)
        func dist(_ a: CGPoint, _ b: CGPoint) -> Double { hypot(Double(b.x - a.x), Double(b.y - a.y)) }
        let lengths = (0..<segs).map { dist(way[$0], way[$0 + 1]) }
        let sum = lengths.reduce(0, +)
        var counts = lengths.map { sum > 0 ? max(1, Int((Double(total) * $0 / sum).rounded())) : 1 }
        if sum == 0 { counts = Array(repeating: max(1, total / segs), count: segs) }
        var out: [CGPoint] = []
        for i in 0..<segs {
            for k in 1...counts[i] {
                let t = Double(k) / Double(counts[i])
                out.append(CGPoint(x: way[i].x + (way[i + 1].x - way[i].x) * t, y: way[i].y + (way[i + 1].y - way[i].y) * t))
            }
        }
        return out
    }

    static func click(_ s: InputSession, at p: CGPoint, button: MouseButton, count: Int, flags: CGEventFlags, holdMs: Int) {
        s.send(.mouseMove(p, flags))
        s.pause(15)
        for i in 1...max(1, min(3, count)) {
            s.send(.mouseDown(button, p, flags, i))
            s.pause(holdMs > 0 ? holdMs : 8)
            s.send(.mouseUp(button, p, flags, i))
            s.pause(20)
        }
    }

    /// Smooth move from the current pointer position, then dwell.
    static func move(_ s: InputSession, from: CGPoint, to p: CGPoint, flags: CGEventFlags, holdMs: Int) {
        for q in route(from: from, to: p, path: [], steps: 6) {
            s.send(.mouseMove(q, flags))
            s.pause(8)
        }
        s.pause(holdMs)
    }

    /// Timing of a drag. Many apps (Chess.app, game boards, sliders with a drag threshold) ignore a drag
    /// that teleports: they need the pointer to rest on the item, the press to register, a first small
    /// movement that crosses the drag threshold, a steady stream of drag events and a short rest over the
    /// drop target before the release. Every part is a parameter so tests pin it and trials tune it.
    struct DragTiming: Equatable {
        /// Rest after moving the pointer to the start, before pressing (hover registers).
        var settleMs = 60
        /// Rest after the press, before the first drag event (the `hold_ms` argument when given).
        var pressMs = 60
        /// Time spent between the first drag event and the last (the `duration_ms` argument).
        var durationMs = 400
        /// Target time between two drag events; with `durationMs` it sets how many events are posted.
        var stepMs = 10
        /// Fewest drag events, however short the drag.
        var minSteps = 12
        /// Distance of the first drag event from the start (crosses the drag threshold); 0 turns it off.
        var slopPx = 6.0
        /// Rest after the first drag event, so the app starts the drag before the move proper.
        var slopRestMs = 25
        /// Rest over the drop target after the last drag event, before the release.
        var dropMs = 80

        init(durationMs: Int = 400, holdMs: Int = 0) {
            self.durationMs = durationMs
            if holdMs > 0 { pressMs = holdMs }
        }

        /// Number of drag events of the move proper for a route of `legs` segments.
        func steps(legs: Int) -> Int {
            max(legs, minSteps, min(400, durationMs / max(1, stepMs)))
        }
    }

    static func drag(_ s: InputSession, from: CGPoint, to: CGPoint, path: [CGPoint], button: MouseButton,
                     flags: CGEventFlags, durationMs: Int, holdMs: Int) {
        drag(s, from: from, to: to, path: path, button: button, flags: flags, timing: DragTiming(durationMs: durationMs, holdMs: holdMs))
    }

    static func drag(_ s: InputSession, from: CGPoint, to: CGPoint, path: [CGPoint], button: MouseButton,
                     flags: CGEventFlags, timing t: DragTiming) {
        s.send(.mouseMove(from, flags))
        s.pause(t.settleMs)
        s.send(.mouseDown(button, from, flags, 1))
        s.pause(t.pressMs)
        // The first drag event: a few points along the way, so the drag threshold is crossed at once.
        let first = path.first ?? to
        let len = hypot(Double(first.x - from.x), Double(first.y - from.y))
        if t.slopPx > 0, len > t.slopPx * 2 {
            let k = t.slopPx / len
            s.send(.mouseDrag(button, CGPoint(x: from.x + (first.x - from.x) * k, y: from.y + (first.y - from.y) * k), flags))
            s.pause(t.slopRestMs)
        }
        let pts = route(from: from, to: to, path: path, steps: t.steps(legs: path.count + 1))
        let per = t.durationMs > 0 ? max(1, t.durationMs / max(1, pts.count)) : 0
        for q in pts {
            s.send(.mouseDrag(button, q, flags))
            s.pause(per)
        }
        s.pause(t.dropMs)
        s.send(.mouseUp(button, to, flags, 1))
    }

    static func key(_ s: InputSession, code: CGKeyCode, flags: CGEventFlags, holdMs: Int) {
        s.send(.key(code, true, flags))
        s.pause(holdMs > 0 ? holdMs : 8)
        s.send(.key(code, false, flags))
    }

    /// Scroll in pixels at an optional point.
    static func scroll(_ s: InputSession, dx: Int, dy: Int, at p: CGPoint?) {
        if let p {
            s.send(.mouseMove(p, []))
            s.pause(15)
        }
        s.send(.scroll(dy: Int32(-dy), dx: Int32(-dx)))
    }
}
