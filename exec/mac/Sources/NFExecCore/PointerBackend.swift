import ApplicationServices
import CoreGraphics
import Foundation

/// Everything that touches the real pointer or the event system, behind one protocol so the routing
/// logic is tested with a mock that never posts anything.
protocol PointerBackend: AnyObject {
    /// True for the backend that posts real events (needs Accessibility, refused under XCTest).
    var isReal: Bool { get }
    /// Delivers `event` to the process `pid` only. The system pointer does not move.
    /// `skylight` uses the SkyLight SPI (`SLEventPostToPid`) when it can be resolved.
    func post(_ event: CGEvent, toPid pid: pid_t, skylight: Bool)
    /// Posts `event` into the HID stream: it moves the real pointer, like a physical mouse.
    func postHID(_ event: CGEvent)
    /// Where the real pointer is now.
    func pointerLocation() -> CGPoint
    /// Moves the real pointer without generating a click or drag.
    func warp(to p: CGPoint)
    /// Whether physical mouse movement drives the pointer (false freezes it for a while).
    func associateMouseAndCursor(_ on: Bool)
    /// Seconds since the user last moved the mouse or dragged. Includes this process's own HID events.
    func secondsSinceUserMouse() -> Double
    /// Monotonic seconds, for comparing with `secondsSinceUserMouse`.
    func now() -> Double
    func sleep(ms: Int)
}

/// The real thing: CGEvent posting, CGWarpMouseCursorPosition and the idle clock.
final class SystemBackend: PointerBackend {
    let isReal = true

    func post(_ event: CGEvent, toPid pid: pid_t, skylight: Bool) {
        if skylight, let f = SkyLight.postToPid { f(pid, event); return }
        event.postToPid(pid)
    }

    func postHID(_ event: CGEvent) {
        event.post(tap: .cghidEventTap)
    }

    func pointerLocation() -> CGPoint { CGEvent(source: nil)?.location ?? .zero }

    func warp(to p: CGPoint) {
        CGWarpMouseCursorPosition(p)
    }

    func associateMouseAndCursor(_ on: Bool) { CGAssociateMouseAndMouseCursorPosition(on ? 1 : 0) }

    func secondsSinceUserMouse() -> Double {
        let kinds: [CGEventType] = [.mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]
        return kinds.map { CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: $0) }.min() ?? .infinity
    }

    func now() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000_000 }

    func sleep(ms: Int) { if ms > 0 { usleep(UInt32(ms) * 1000) } }
}

/// SkyLight's per-process event post (private SPI, resolved at run time, absent on some systems).
/// Chromium treats `CGEvent.postToPid` mouse events as untrusted and drops them; events that travel
/// through this call are accepted. Used only for the pid route to Chromium
/// and Electron apps, and only when the user turned `chromium_pid` on.
enum SkyLight {
    typealias PostToPid = @convention(c) (pid_t, CGEvent) -> Void

    static let postToPid: PostToPid? = {
        guard let h = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY),
              let s = dlsym(h, "SLEventPostToPid") else { return nil }
        return unsafeBitCast(s, to: PostToPid.self)
    }()

    typealias SetWindowLocation = @convention(c) (CGEvent, Double, Double) -> Void
    typealias SetIntField = @convention(c) (CGEvent, UInt32, Int64) -> Void

    private static func symbol(_ name: String) -> UnsafeMutableRawPointer? {
        _ = postToPid  // makes sure SkyLight is loaded
        return dlsym(UnsafeMutableRawPointer(bitPattern: -2), name)  // RTLD_DEFAULT
    }

    /// `CGEventSetWindowLocation`: stamps the point a real click carries in its target window's own
    /// coordinates, so WindowServer's hit test finds a window that is not in front.
    static let setWindowLocation: SetWindowLocation? = symbol("CGEventSetWindowLocation").map { unsafeBitCast($0, to: SetWindowLocation.self) }
    static let setIntField: SetIntField? = symbol("SLEventSetIntegerValueField").map { unsafeBitCast($0, to: SetIntField.self) }
}

/// The user-is-moving-the-mouse check that guards the HID fallback.
enum UserActivity {
    /// The user counts as moving when a mouse event arrived within `threshold` seconds that this process
    /// did not post itself. `sinceOurPost` is the time since our own last HID event: when the last
    /// mouse event is that one (within `tolerance`), it was not the user.
    static func isMoving(secondsSinceMouse: Double, sinceOurPost: Double?, threshold: Double = 0.3, tolerance: Double = 0.05) -> Bool {
        guard secondsSinceMouse < threshold else { return false }
        if let ours = sinceOurPost, secondsSinceMouse >= ours - tolerance { return false }
        return true
    }

    /// Waits up to `maxMs` for the user to stop moving the mouse, polling every `pollMs`. Returns the time
    /// waited and whether the user was still moving when the wait ended.
    @discardableResult
    static func waitUntilIdle(backend: PointerBackend, sinceOurPost: () -> Double?, maxMs: Int = 400, pollMs: Int = 25) -> (waitedMs: Int, stillMoving: Bool) {
        var waited = 0
        while UserActivity.isMoving(secondsSinceMouse: backend.secondsSinceUserMouse(), sinceOurPost: sinceOurPost()) {
            if waited >= maxMs { return (waited, true) }
            backend.sleep(ms: pollMs)
            waited += pollMs
        }
        return (waited, false)
    }
}

/// Runs a gesture that must use the real HID pointer and puts the user's pointer back afterwards.
enum HIDRestore {
    struct Report: Equatable {
        var restoredTo: CGPoint
        var waitedMs: Int
        var userStillMoving: Bool
    }

    /// Remembers the pointer position, waits briefly while the user is moving the mouse, runs `body`, then
    /// warps the pointer back and sends one `mouseMoved` there so apps under it update their hover state.
    /// `freeze` stops physical mouse movement from fighting the gesture while it runs (long drags).
    static func run<T>(backend: PointerBackend, sinceOurPost: () -> Double?, freeze: Bool = false, _ body: () throws -> T) rethrows -> (T, Report) {
        let idle = UserActivity.waitUntilIdle(backend: backend, sinceOurPost: sinceOurPost)
        let saved = backend.pointerLocation()
        if freeze { backend.associateMouseAndCursor(false) }
        defer {
            backend.warp(to: saved)
            if freeze { backend.associateMouseAndCursor(true) }
            if let e = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: saved, mouseButton: .left) {
                backend.postHID(e)
            }
        }
        let value = try body()
        return (value, Report(restoredTo: saved, waitedMs: idle.waitedMs, userStillMoving: idle.stillMoving))
    }
}
