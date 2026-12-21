import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import MCP

/// State-bound actions (spec 0.5.0), the macOS side. `ui_tree` and `screen_capture` return a
/// `state_id`. The book keeps an epoch that advances whenever input may have been dispatched, also
/// when the call failed, so an observation made before an action is stale for every later
/// coordinate action. Before such an action runs, a cheap probe (front app pid, focused window
/// frame, session lock; no tree walk) checks that the front app and window are the ones the
/// observation was made in. Refs address live accessibility elements, so they are checked against
/// the front app only: a click on an element cannot land on another screen's control.

/// What one probe saw. `nil` fields were not readable and never make a call stale.
struct MacProbe: Equatable, Sendable {
    var pid: Int32?
    var app: String?
    var frame: CGRect?
    var locked: Bool?

    /// The real probe: a few attribute reads, nothing visible, no focus change.
    static func live() -> MacProbe {
        var p = MacProbe()
        if let front = AppResolver.frontmost() {
            p.pid = front.processIdentifier
            p.app = front.localizedName
            if AXIsProcessTrusted(), let win = AX.focusedWindow(of: front.processIdentifier) {
                let n = UITree.read(win)
                p.frame = n.frame
            }
        }
        if let d = CGSessionCopyCurrentDictionary() as? [String: Any] {
            p.locked = (d["CGSSessionScreenIsLocked"] as? Bool) ?? false
        }
        return p
    }
}

/// A refusal: the observation is not the screen any more.
struct StaleState: Error, Sendable {
    var reason: String
    var message: String
}

final class StateBook: @unchecked Sendable {
    static let shared = StateBook()

    struct Observed: Sendable {
        var id: String
        var epoch: Int
        var at: Date
        var kind: String
        var pid: Int32?
        var frame: CGRect?
    }

    private let lock = NSLock()
    private(set) var epoch = 0
    private var seq = 0
    private let nonce = String(UInt32.random(in: 0..<0x0fff_ffff), radix: 16)
    private var live: [Observed] = []
    private var issued: [Observed] = []
    private var refs: (epoch: Int, id: String)?

    /// Age after which an observation is out of date.
    var ttl: TimeInterval = {
        if let ms = ProcessInfo.processInfo.environment["NF_STATE_TTL_MS"], let v = Double(ms) { return v / 1000 }
        return 45
    }()
    /// Refuse a coordinate action that names no observation.
    var requireState: Bool = {
        let v = ProcessInfo.processInfo.environment["NF_REQUIRE_STATE"]
        return v != nil && v != "0" && v != ""
    }()
    /// Tests: keep the epoch and check state in dry-run mode too (a dry run dispatches nothing).
    var enforceInDryRun = false
    /// Replaced by tests so no real application is read.
    var probeProvider: @Sendable () -> MacProbe = { MacProbe.live() }

    func probe() -> MacProbe { probeProvider() }

    func reset() {
        lock.lock(); defer { lock.unlock() }
        epoch = 0; seq = 0; live = []; issued = []; refs = nil
        enforceInDryRun = false
        ttl = 45
        requireState = false
        probeProvider = { MacProbe.live() }
    }

    /// Record an observation made in the current epoch and return its id.
    func observe(kind: String, probe p: MacProbe? = nil) -> String {
        let pr = p ?? probe()
        lock.lock(); defer { lock.unlock() }
        seq += 1
        let o = Observed(id: "st-\(nonce)-\(seq)", epoch: epoch, at: Date(), kind: kind, pid: pr.pid, frame: pr.frame)
        live.append(o)
        if live.count > 8 { live.removeFirst() }
        issued.append(o)
        if issued.count > 64 { issued.removeFirst() }
        return o.id
    }

    /// The refs of a ui_tree read in this epoch belong to `id`.
    func bindRefs(_ id: String) {
        lock.lock(); defer { lock.unlock() }
        refs = (epoch, id)
    }

    /// Input may have been dispatched: every earlier observation is stale for coordinate actions.
    @discardableResult
    func advance() -> (before: Int, after: Int) {
        lock.lock(); defer { lock.unlock() }
        let b = epoch
        epoch += 1
        live = []
        return (b, epoch)
    }

    /// The freshness check of a mutating call. Returns the observation id the call is bound to.
    func check(explicit: String?, usesRef: Bool, place: Bool, continues: Bool, probe pr: MacProbe) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        var bound: String?
        if let id = explicit {
            guard let o = live.first(where: { $0.id == id }) ?? issued.first(where: { $0.id == id }) else {
                throw StaleState(reason: "unknown_state", message: "this state_id was not issued by this executor (or is too old to remember); observe again")
            }
            let old = !live.contains { $0.id == id }
            // refs address live elements: an action since the observation does not move them
            if old && !continues && !usesRef {
                throw StaleState(reason: "epoch", message: "an action ran after this observation was made, so it is out of date; observe again")
            }
            try fresh(o, pr, geometry: !usesRef)
            bound = o.id
        }
        if usesRef, let r = refs, let o = (live + issued).first(where: { $0.id == r.id }) {
            if Date().timeIntervalSince(o.at) > ttl {
                throw StaleState(reason: "expired", message: "the tree these refs came from is \(Int(Date().timeIntervalSince(o.at))) s old; call ui_tree again")
            }
            if let a = o.pid, let b = pr.pid, a != b {
                throw StaleState(reason: "app_changed", message: "the front app changed since ui_tree gave this ref; call ui_tree again")
            }
            if bound == nil { bound = o.id }
        }
        if bound == nil && place && !usesRef && requireState {
            throw StaleState(reason: "no_observation", message: "this action names no observation: pass the state_id of the ui_tree or screen_capture it was planned on")
        }
        return bound
    }

    private func fresh(_ o: Observed, _ pr: MacProbe, geometry: Bool) throws {
        let age = Date().timeIntervalSince(o.at)
        if age > ttl {
            throw StaleState(reason: "expired", message: "this observation is \(Int(age)) s old; observe again")
        }
        if let a = o.pid, let b = pr.pid, a != b {
            throw StaleState(reason: "app_changed", message: "the front app changed since this was observed")
        }
        if geometry, let a = o.frame, let b = pr.frame,
           abs(a.minX - b.minX) > 2 || abs(a.minY - b.minY) > 2 || abs(a.width - b.width) > 2 || abs(a.height - b.height) > 2 {
            throw StaleState(reason: "geometry_changed", message: "the front window moved or was resized since this was observed")
        }
    }
}

/// How a tool takes part in state binding.
enum StateBinding {
    /// Tools that accept state_id and report an `outcome`.
    static let bound: Set<String> = ["ui_click", "ui_move", "ui_drag", "ui_scroll", "ui_type", "ui_key"]

    /// (acts on a place, resolves an element ref) for a bound tool.
    static func target(_ name: String, _ a: Args) -> (place: Bool, ref: Bool) {
        switch name {
        case "ui_click", "ui_move": return (true, a.has("ref"))
        case "ui_drag": return (true, a.has("from_ref") || a.has("to_ref"))
        case "ui_scroll": return (a.has("ref") || a.has("x") || a.has("y"), a.has("ref"))
        case "ui_type": return (a.has("ref"), a.has("ref"))
        default: return (false, false)
        }
    }

    /// Whether the tool may change what is on screen (so it advances the epoch).
    static func advances(_ name: String) -> Bool {
        if name.hasPrefix("ui_") { return name != "ui_tree" }
        let readOnly: Set<String> = ["app_list_running", "window_list", "browser_tab_list", "menu_list"]
        if readOnly.contains(name) { return false }
        for p in ["app_", "window_", "browser_", "menu_"] where name.hasPrefix(p) { return true }
        return ["menubar_click", "control_center", "dock_add", "dock_remove", "settings_open", "file_open",
                "file_reveal", "camera_open", "system_lock", "system_sleep", "system_toggle"].contains(name)
    }

    static func outcome(status: String, admitted: Bool, grounded: Bool?, dispatched: Bool?, stateID: String?,
                        before: Int, after: Int, reason: String? = nil) -> Value {
        var o: [String: Value] = [
            "status": .string(status), "admitted": .bool(admitted),
            "grounded": grounded.map { .bool($0) } ?? .null,
            "dispatched": dispatched.map { .bool($0) } ?? .null,
            "verified": .bool(false),
            "state_id": stateID.map { .string($0) } ?? .null,
            "epoch_before": .int(before), "epoch_after": .int(after),
        ]
        if let reason { o["reason"] = .string(reason); o["observe_again"] = .bool(true) }
        return .object(o)
    }

    static func staleFailure(_ s: StaleState, epoch: Int) -> ToolFailure {
        let hint = (s.reason == "keyguard") ? "" : " The action was refused because the screen is not the one it was planned on; observe again."
        return ToolFailure(.failed, "Not run: \(s.message). (stale_state: \(s.reason))\(hint)",
                           extra: [:])
            .withOutcome(outcome(status: "stale_state", admitted: false, grounded: nil, dispatched: false,
                                 stateID: nil, before: epoch, after: epoch, reason: s.reason))
    }
}

extension ToolFailure {
    /// The `outcome` object rides next to `error` at the top of the result (see ToolRegistry.failure).
    func withOutcome(_ o: Value) -> ToolFailure {
        var f = self
        f.extra[ToolFailure.outcomeKey] = o
        return f
    }
    static let outcomeKey = "__outcome"
}
