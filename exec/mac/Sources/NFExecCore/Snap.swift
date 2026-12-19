import ApplicationServices
import CoreGraphics
import Foundation
import MCP

/// Snaps a predicted click point onto a nearby actionable accessibility element.
///
/// A vision grounder often lands a few points outside a small control (a close button, a toolbar
/// icon). If the accessibility tree under the point lists that control, the click is pulled onto its
/// centre. The decision is pure geometry over frames, so it is unit tested without touching the desktop.
///
/// The rule: an enabled control no larger than 160 x 64
/// whose frame is within 4 points of the click. It fixes near misses and never changes the target.
/// To keep that promise only actionable roles are candidates
/// (containers and composite controls are not), a point already inside a control stays where it is
/// (`centreInside` centres it), and when two controls are about equally near the
/// point stays put. On by default; `NIGHTFOLL_SNAP_PX=0` turns it off, a number sets the radius.
struct SnapCandidate: Equatable {
    var role: String
    var label: String
    var frame: CGRect
    var enabled: Bool = true
}

struct SnapConfig: Equatable {
    /// Furthest a point may be from an element's frame and still snap (screen points). 0 turns snapping off.
    var maxDistance: CGFloat = 4
    /// Elements wider or taller than this are containers or canvases: the point stays where it is.
    var maxControlSize = CGSize(width: 160, height: 64)
    /// Move a point that is already inside a control to its centre. Off by default:
    /// a click inside an enabled control already lands on it, and centring can pick a different segment.
    var centreInside = false
    /// A point outside every element snaps only when the runner-up is at least this many times further away.
    var ambiguityRatio: CGFloat = 1.6
    /// Distance allowance never exceeds this share of the smaller side of the element plus `slack`.
    var slack: CGFloat = 6

    static let off = SnapConfig(maxDistance: 0)

    /// From the environment: unset means the defaults (4 points). `NIGHTFOLL_SNAP_PX=0` (or `off`) turns
    /// snapping off; a number up to 64 sets the radius; anything else keeps the default.
    /// `NIGHTFOLL_SNAP_CENTRE_INSIDE=1` also centres points that are already inside a control.
    static func fromEnvironment(_ env: [String: String] = ProcessInfo.processInfo.environment) -> SnapConfig {
        var c = SnapConfig()
        if let v = env["NIGHTFOLL_SNAP_PX"]?.trimmingCharacters(in: .whitespaces).lowercased() {
            if ["0", "off", "false", "no"].contains(v) { return .off }
            if let d = Double(v), d > 0, d <= 64 { c.maxDistance = CGFloat(d) }
        }
        if env["NIGHTFOLL_SNAP_CENTRE_INSIDE"] == "1" { c.centreInside = true }
        return c
    }
}

struct SnapResult: Equatable {
    enum Reason: String { case off, noCandidate, inside, nearest, ambiguous, tooFar }
    var point: CGPoint
    var reason: Reason
    var target: SnapCandidate?
    var moved: CGFloat
}

extension SnapResult {
    /// Result fields for the tool output (spec data is free-form). `snap` is the decision; when the point
    /// moved, the original point and the control role are added so a trial can measure each snap.
    func data(from original: CGPoint) -> [String: Value] {
        guard reason != .off else { return [:] }
        var d: [String: Value] = ["snap": .string(reason.rawValue)]
        if moved > 0, let t = target {
            d["snap_from_x"] = .int(Int(original.x.rounded())); d["snap_from_y"] = .int(Int(original.y.rounded()))
            d["snap_role"] = .string(t.role); d["snap_moved"] = .double(Double(moved))
        }
        return d
    }
}

enum Snap {
    /// Roles that are worth a click. Containers (group, scroll area, window) are never snap targets.
    static let actionableRoles: Set<String> = [
        "AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXComboBox", "AXTextField",
        "AXLink", "AXMenuItem", "AXMenuBarItem", "AXTabButton", "AXSlider", "AXSwitch", "AXDisclosureTriangle",
        "AXIncrementor", "AXColorWell", "AXToolbarButton", "AXDockItem",
    ]

    /// Distance from `p` to the rectangle (0 when inside).
    static func distance(_ p: CGPoint, to r: CGRect) -> CGFloat {
        let dx = max(r.minX - p.x, 0, p.x - r.maxX)
        let dy = max(r.minY - p.y, 0, p.y - r.maxY)
        return (dx * dx + dy * dy).squareRoot()
    }

    static func usable(_ c: SnapCandidate, _ cfg: SnapConfig) -> Bool {
        c.enabled && actionableRoles.contains(c.role) && c.frame.width >= 2 && c.frame.height >= 2
            && c.frame.width <= cfg.maxControlSize.width && c.frame.height <= cfg.maxControlSize.height
    }

    /// Decide where to click. Never moves a point that already sits inside a usable element unless `centreInside` is set.
    static func apply(_ p: CGPoint, candidates: [SnapCandidate], config cfg: SnapConfig) -> SnapResult {
        guard cfg.maxDistance > 0 else { return SnapResult(point: p, reason: .off, target: nil, moved: 0) }
        let pool = candidates.filter { usable($0, cfg) }
        guard !pool.isEmpty else { return SnapResult(point: p, reason: .noCandidate, target: nil, moved: 0) }

        // 1. Inside one or more elements: the smallest one is the target. The point stays unless `centreInside`.
        let containing = pool.filter { $0.frame.contains(p) }.sorted { area($0) < area($1) }
        if let c = containing.first {
            let c0 = CGPoint(x: c.frame.midX, y: c.frame.midY)
            if cfg.centreInside {
                return SnapResult(point: c0, reason: .inside, target: c, moved: hypot(c0.x - p.x, c0.y - p.y))
            }
            return SnapResult(point: p, reason: .inside, target: c, moved: 0)
        }

        // 2. Outside every element: nearest frame within its own allowance, unless the runner-up is about as near.
        let ranked = pool.map { (c: $0, d: distance(p, to: $0.frame)) }.sorted { $0.d < $1.d }
        let best = ranked[0]
        let allowance = min(cfg.maxDistance, min(best.c.frame.width, best.c.frame.height) * 0.5 + cfg.slack)
        guard best.d <= allowance else { return SnapResult(point: p, reason: .tooFar, target: nil, moved: 0) }
        if ranked.count > 1, ranked[1].d < best.d * cfg.ambiguityRatio, ranked[1].d <= cfg.maxDistance {
            return SnapResult(point: p, reason: .ambiguous, target: nil, moved: 0)
        }
        let c0 = CGPoint(x: best.c.frame.midX, y: best.c.frame.midY)
        return SnapResult(point: c0, reason: .nearest, target: best.c, moved: hypot(c0.x - p.x, c0.y - p.y))
    }

    static func area(_ c: SnapCandidate) -> CGFloat { c.frame.width * c.frame.height }
}

/// Reads candidates from the front window. Read-only: no input, no focus change.
enum AXSnap {
    /// Walks the focused window (breadth first, bounded) and keeps actionable elements whose frame is within
    /// `radius` points of `p`. Bounded by node count and depth so a huge web view cannot stall a click.
    static func candidates(near p: CGPoint, radius: CGFloat, maxNodes: Int = 1500, maxDepth: Int = 14) -> [SnapCandidate] {
        guard AXIsProcessTrusted() else { return [] }
        let near = CGRect(x: p.x - radius, y: p.y - radius, width: radius * 2, height: radius * 2)
        // The window under the point is found through the system-wide element so a click is judged against
        // the window it will land in, not against whichever app is active.
        var out: [SnapCandidate] = []
        var hit: AXUIElement?
        let sys = AXUIElementCreateSystemWide()
        var el: AXUIElement?
        if AXUIElementCopyElementAtPosition(sys, Float(p.x), Float(p.y), &el) == .success, let e = el { hit = e }
        guard let start = hit, let win = enclosingWindow(of: start) else { return [] }
        var queue: [(AXUIElement, Int)] = [(win, 0)]
        var visited = 0
        var i = 0
        while i < queue.count, visited < maxNodes {
            let (node, depth) = queue[i]; i += 1; visited += 1
            let n = UITree.read(node)
            if let f = n.frame, f.width > 0, f.height > 0 {
                if !f.intersects(near) { continue }  // a child cannot be outside its parent's frame: prune
                if Snap.actionableRoles.contains(n.role) {
                    out.append(SnapCandidate(role: n.role, label: n.label, frame: f, enabled: n.enabled))
                }
            }
            if depth < maxDepth { for c in n.children { queue.append((c, depth + 1)) } }
        }
        return out
    }

    static func enclosingWindow(of el: AXUIElement) -> AXUIElement? {
        var cur: AXUIElement? = el
        for _ in 0..<40 {
            guard let c = cur else { return nil }
            if AX.string(c, kAXRoleAttribute) == "AXWindow" { return c }
            cur = AX.attr(c, kAXParentAttribute).map { $0 as! AXUIElement }
        }
        return nil
    }

    /// Snap a click point using the live tree. Returns the input point unchanged when snapping is off or unavailable.
    static func snap(_ p: CGPoint, config: SnapConfig = .fromEnvironment()) -> SnapResult {
        guard config.maxDistance > 0 else { return SnapResult(point: p, reason: .off, target: nil, moved: 0) }
        return Snap.apply(p, candidates: candidates(near: p, radius: config.maxDistance + 2), config: config)
    }
}
