import CoreGraphics
import Foundation
import MCP

/// Which way coordinate input reaches an app (`[cursor] input_route`, env `NIGHTFOLL_INPUT_ROUTE`).
public enum InputRoutePref: String, Sendable, CaseIterable {
    /// Accessibility action first, then events posted to the app's process, then the HID pointer with restore.
    case auto
    /// Same as auto (the accessibility action is already the first choice); kept so a config can say it.
    case ax
    /// Coordinate events to the app's process only (skips the accessibility action and the HID fallback).
    case pid
    /// The HID pointer with the user's pointer put back afterwards.
    case hid
    /// The old behaviour: HID events, no restore, no agent cursor.
    case legacy

    init?(text: String?) {
        guard let t = text?.trimmingCharacters(in: .whitespaces).lowercased(), !t.isEmpty else { return nil }
        self.init(rawValue: t)
    }
}

/// Settings of the agent cursor and the input routes. The agent passes them as environment variables.
public struct CursorConfig: Equatable, Sendable {
    /// Draw the NightFoll cursor and keep the user's pointer where it is. Off restores the old behaviour.
    public var enabled = true
    /// Time the cursor takes to glide to a target, at a long distance. 0 means no glide.
    public var glideMs = 420
    /// The cursor fades out after this long without an action.
    public var idleFadeMs = 4000
    public var route = InputRoutePref.auto
    /// Send events to Chromium and Electron apps by the SkyLight per-process post (needs a live trial).
    /// Off: those apps use the HID route with the pointer restored afterwards.
    public var chromiumPid = false
    /// Send events to windows of an app that is not in front by the per-process post.
    public var backgroundPid = false
    /// Freeze the physical mouse while a HID gesture runs (drags). Off by default.
    public var hidFreeze = false
    /// Draw the short caption under the cursor (`NIGHTFOLL_CURSOR_CAPTION`). Off: captions are ignored.
    public var caption = true
    /// Longest caption in characters (`NIGHTFOLL_CURSOR_CAPTION_CHARS`, 12 to 60).
    public var captionChars = 32

    public init() {}

    static func flag(_ s: String?) -> Bool? {
        guard let v = s?.trimmingCharacters(in: .whitespaces).lowercased(), !v.isEmpty else { return nil }
        if ["1", "true", "on", "yes"].contains(v) { return true }
        if ["0", "false", "off", "no"].contains(v) { return false }
        return nil
    }

    public static func fromEnvironment(_ env: [String: String] = ProcessInfo.processInfo.environment) -> CursorConfig {
        var c = CursorConfig()
        if let b = flag(env["NIGHTFOLL_AGENT_CURSOR"]) { c.enabled = b }
        if let n = env["NIGHTFOLL_CURSOR_MS"].flatMap({ Int($0.trimmingCharacters(in: .whitespaces)) }) { c.glideMs = max(0, min(800, n)) }
        if let n = env["NIGHTFOLL_CURSOR_IDLE_MS"].flatMap({ Int($0.trimmingCharacters(in: .whitespaces)) }) { c.idleFadeMs = max(300, min(30_000, n)) }
        if let r = InputRoutePref(text: env["NIGHTFOLL_INPUT_ROUTE"]) { c.route = r }
        if let b = flag(env["NIGHTFOLL_CURSOR_CHROMIUM_PID"]) { c.chromiumPid = b }
        if let b = flag(env["NIGHTFOLL_CURSOR_BACKGROUND_PID"]) { c.backgroundPid = b }
        if let b = flag(env["NIGHTFOLL_CURSOR_HID_FREEZE"]) { c.hidFreeze = b }
        if let b = flag(env["NIGHTFOLL_CURSOR_CAPTION"]) { c.caption = b }
        if let n = env["NIGHTFOLL_CURSOR_CAPTION_CHARS"].flatMap({ Int($0.trimmingCharacters(in: .whitespaces)) }) { c.captionChars = max(12, min(CaptionText.hardMax, n)) }
        return c
    }

    /// The route preference after the on/off switch: with the cursor off an `auto` preference is the old
    /// behaviour, while an explicit `pid`, `hid` or `legacy` is always honoured.
    var effectiveRoute: InputRoutePref { (!enabled && (route == .auto || route == .ax)) ? .legacy : route }
}

/// Draws the agent cursor. The real one is an AppKit overlay (`CursorOverlay.swift`); tests and dry runs
/// use a headless one that records calls and shows nothing.
protocol CursorRenderer: AnyObject {
    /// Where the cursor was last drawn, if it has been shown.
    var position: CGPoint? { get }
    /// Glides to `p` and returns when it has arrived (blocks for about `durationMs`).
    func glide(to p: CGPoint, durationMs: Int)
    /// Follows a held-button path: moves at once, without waiting.
    func follow(to p: CGPoint)
    /// The button went down at `p` (press look and ripple).
    func press(at p: CGPoint)
    /// The button went up at `p`.
    func release(at p: CGPoint)
    /// Sets off to `p` without waiting for the arrival, and pulses there.
    func lead(to p: CGPoint, durationMs: Int)
    /// A scroll at `p`: a short sweep the way the page goes and back.
    func sweep(at p: CGPoint, dx: Int, dy: Int)
    /// A non-click action at `p` (scroll, accessibility action): a short pulse.
    func pulse(at p: CGPoint)
    /// Starts the idle fade-out timer again with `idleMs`.
    func touch(idleMs: Int)
    func hide()
    /// Shows `text` under the cursor at `p` (the cursor appears there if it is hidden) and keeps it for
    /// about `holdMs`. Never waits and never moves the user's pointer.
    func showCaption(_ text: String, at p: CGPoint, holdMs: Int)
    /// Shows (at `p` when the cursor is hidden) or removes the "working" mark. A glide, a pulse or a
    /// caption removes it too: the first sign of the answer replaces it. Never waits.
    func busy(_ on: Bool, at p: CGPoint)
}

/// The renderer used when no overlay is installed (library default, tests, dry runs).
final class NullCursorRenderer: CursorRenderer {
    private(set) var position: CGPoint?
    func glide(to p: CGPoint, durationMs: Int) { position = p }
    func lead(to p: CGPoint, durationMs: Int) { position = p }
    func sweep(at p: CGPoint, dx: Int, dy: Int) { position = p }
    func follow(to p: CGPoint) { position = p }
    func press(at p: CGPoint) { position = p }
    func release(at p: CGPoint) { position = p }
    func pulse(at p: CGPoint) { position = p }
    func touch(idleMs: Int) {}
    func hide() { position = nil }
    func showCaption(_ text: String, at p: CGPoint, holdMs: Int) { if position == nil { position = p } }
    func busy(_ on: Bool, at p: CGPoint) { if on, position == nil { position = p } }
}

/// Timing of the cursor's motion, pure so it is unit tested.
enum CursorMotion {
    /// Longest glide, however far it goes.
    static let longest = 700

    /// Glide time for a hop of `distance` points: nothing for a hop under 6 points, then `glideMs` scaled
    /// from less than half (short hops) to full (900 points and more). Long enough for the eye to follow: at
    /// a sixth of a second it looked like a jump, as if the cursor had nothing to do with what was done.
    static func glideMs(distance: Double, configured: Int) -> Int {
        guard configured > 0, distance >= 6 else { return 0 }
        let scale = min(1.0, 0.4 + distance / 900.0 * 0.6)
        return min(longest, max(60, Int((Double(configured) * scale).rounded())))
    }

    /// The bend of the way from `a` to `b`: a hand moves in a slight arc, not along a ruler. Nil for a short hop.
    static func bend(_ a: CGPoint, _ b: CGPoint) -> CGPoint? {
        let dx = b.x - a.x, dy = b.y - a.y, d = hypot(dx, dy)
        guard d > 60 else { return nil }
        let off = min(70, d * 0.12)
        // Always to the upper side, so a way there and back is no circle.
        let side: CGFloat = dx >= 0 ? 1 : -1
        return CGPoint(x: (a.x + b.x) / 2 + dy / d * off * side, y: (a.y + b.y) / 2 - dx / d * off * side)
    }

    /// Ease-out curve (cubic) from 0 to 1.
    static func easeOut(_ t: Double) -> Double {
        let u = 1 - max(0, min(1, t))
        return 1 - u * u * u
    }
}

/// The agent cursor as the input layer sees it: one per process, replaceable in tests.
public final class AgentCursor: @unchecked Sendable {
    public static let shared = AgentCursor()

    private let lock = NSLock()
    private var _config = CursorConfig()
    private var _renderer: CursorRenderer = NullCursorRenderer()

    var config: CursorConfig { lock.lock(); defer { lock.unlock() }; return _config }
    var renderer: CursorRenderer { lock.lock(); defer { lock.unlock() }; return _renderer }

    func configure(_ c: CursorConfig, renderer r: CursorRenderer? = nil) {
        lock.lock()
        _config = c
        if let r { _renderer = r }
        lock.unlock()
    }

    /// Glides to the first point of a gesture before any event is posted. Waits for the glide.
    func approach(_ p: CGPoint) {
        let c = config
        guard c.enabled else { return }
        let r = renderer
        let from = r.position ?? Mouse.location()
        let ms = CursorMotion.glideMs(distance: hypot(Double(p.x - from.x), Double(p.y - from.y)), configured: c.glideMs)
        r.glide(to: p, durationMs: ms)
        r.touch(idleMs: c.idleFadeMs)
    }

    /// Goes to where an action without a pointer takes place, and lets the action run when it is half way: what is
    /// done and the cursor meet there. The whole way would make every tab and key wait for it.
    func lead(to p: CGPoint) {
        let c = config
        guard c.enabled else { return }
        let r = renderer
        let from = r.position ?? Mouse.location()
        let ms = CursorMotion.glideMs(distance: hypot(Double(p.x - from.x), Double(p.y - from.y)), configured: c.glideMs)
        r.lead(to: p, durationMs: ms)
        r.touch(idleMs: c.idleFadeMs)
        if ms > 0 { usleep(UInt32(ms / 2) * 1000) }
    }

    /// Before a tool runs: the cursor sets off to where it acts. Only with the overlay on the screen.
    func before(_ tool: String, _ arguments: [String: Value]) {
        guard config.enabled, renderer is CursorOverlay, !CursorGuide.movesByItself(tool) else { return }
        if let p = CursorGuide.place(tool, arguments) {
            lead(to: p)
        } else if tool == "ui_key", let p = renderer.position {
            renderer.pulse(at: p)
            renderer.touch(idleMs: config.idleFadeMs)
        }
    }

    /// Shows an action that posts no pointer event at all (an accessibility action): glide, then a pulse.
    func showAction(at p: CGPoint) {
        guard config.enabled else { return }
        approach(p)
        renderer.pulse(at: p)
    }

    /// Shows a caption under the cursor: the text the agent sent with an action or as a short reply.
    /// Draws on the main thread and returns at once, so it adds nothing to the action's time. Without
    /// the overlay (tests, dry runs) nothing is drawn.
    ///
    /// A reply or a question is shown whole and stays long enough to be read and answered.
    func caption(_ raw: String?, reply: Bool = false) {
        let c = config
        guard c.enabled, c.caption else { return }
        let text = CaptionText.clip(raw, max: c.captionChars, reply: reply)
        guard !text.isEmpty else { return }
        let r = renderer
        let hold = reply ? CaptionText.replyHoldMs(text) : 2600
        r.showCaption(text, at: r.position ?? Mouse.location(), holdMs: max(c.idleFadeMs, hold))
    }

    /// Longest the "working" mark stays with nothing else said.
    static let busyMs = 30_000

    /// Something loading under the cursor while what was said is being worked on. Follows the cursor
    /// setting, not the caption one: with no caption there is all the more need for it.
    func busy(_ on: Bool) {
        guard config.enabled else { return }
        let r = renderer
        r.busy(on, at: r.position ?? Mouse.location())
    }

    /// Where the pointer of a gesture starts: the agent cursor when it has been shown, else the real pointer.
    func startPoint() -> CGPoint { renderer.position ?? Mouse.location() }
}

/// Mirrors the mouse events of a gesture onto the agent cursor, then passes them to the real sink.
final class CursorSink: EventSink {
    let base: EventSink
    let renderer: CursorRenderer
    let idleMs: Int
    var isReal: Bool { base.isReal }

    init(base: EventSink, renderer: CursorRenderer, idleMs: Int) {
        self.base = base
        self.renderer = renderer
        self.idleMs = idleMs
    }

    func pause(ms: Int) { base.pause(ms: ms) }

    func post(_ event: InputEvent) {
        switch event {
        case let .mouseMove(p, _), let .mouseDrag(_, p, _): renderer.follow(to: p)
        case let .mouseDown(_, p, _, _): renderer.press(at: p)
        case let .mouseUp(_, p, _, _): renderer.release(at: p); renderer.touch(idleMs: idleMs)
        case let .scroll(dy, dx): if let p = renderer.position { renderer.sweep(at: p, dx: Int(-dx), dy: Int(-dy)) }
        case .key: break
        }
        base.post(event)
    }
}

/// Entry point for the executor binary.
public enum AgentCursorSetup {
    /// Reads the cursor settings from the environment and, unless this is a dry run, starts the overlay.
    /// Call once on the main thread before the run loop. Returns whether the overlay is installed.
    @discardableResult
    public static func start(dryRun: Bool, environment: [String: String] = ProcessInfo.processInfo.environment) -> Bool {
        let c = CursorConfig.fromEnvironment(environment)
        AgentCursor.shared.configure(c)
        guard c.enabled, !dryRun, environment["XCTestConfigurationFilePath"] == nil else { return false }
        CursorOverlay.install(config: c)
        return true
    }
}
