import Foundation
import MCP

/// A coarse luma picture of the screen: `cols` x `rows` cells of mean luma, row major.
public struct LumaGrid: Sendable, Equatable {
    public let cols: Int
    public let rows: Int
    public var cells: [UInt8]

    public init(cols: Int, rows: Int, cells: [UInt8]) {
        precondition(cells.count == cols * rows, "grid size mismatch")
        self.cols = cols
        self.rows = rows
        self.cells = cells
    }

    public init(cols: Int, rows: Int, fill: UInt8 = 0) {
        self.init(cols: cols, rows: rows, cells: [UInt8](repeating: fill, count: cols * rows))
    }

    public subscript(x: Int, y: Int) -> UInt8 {
        get { cells[y * cols + x] }
        set { cells[y * cols + x] = newValue }
    }

    /// Fill the rectangle of cells `[x0, x1) x [y0, y1)`.
    public mutating func fill(x0: Int, y0: Int, x1: Int, y1: Int, value: UInt8) {
        for y in max(0, y0)..<min(rows, y1) { for x in max(0, x0)..<min(cols, x1) { self[x, y] = value } }
    }
}

/// Tuning of the change detector (docs/design/perception.md, "Change detector").
public struct DetectorConfig: Sendable {
    /// A cell changed when its luma moved by at least this much (noise floor for compression and text smoothing).
    public var cellThreshold = 12
    /// Half life, in frames, of the per-cell change rate.
    public var halfLifeFrames = 8.0
    /// A cell is masked (video, animation, spinner) once its rate is above this for `maskFrames` frames.
    public var maskRate = 0.5
    public var maskFrames = 12
    /// A masked cell is unmasked again once its rate falls below this.
    public var unmaskRate = 0.15
    /// Significance at or above which a settled change is reported.
    public var fireThreshold = 0.25
    /// Quiet time that settles a change, milliseconds.
    public var settleMs = 250
    /// A change that never goes quiet is reported after this long, milliseconds.
    public var capMs = 1500
    /// Changed area (fraction of the unmasked screen) that scores 1.
    public var areaFull = 0.30
    /// Signature distance (pairs of 144) that scores 1.
    public var hashFull = 28.0
    /// Changes smaller than this fraction of the screen never fire (a cursor, a hover, one icon).
    public var minArea = 0.004
    /// A localized change (a banner) fires when its area and hash distance reach these.
    public var regionAreaMin = 0.015
    public var regionHashMin = 3
    public init() {}
}

/// What the detector reports: one settled, significant change.
public struct VisualChange: Sendable, Equatable {
    /// Union of the changed cells, normalised `[x, y, w, h]` in 0...1.
    public var bbox: [Double]
    /// Changed area as a fraction of the unmasked screen, the largest seen while the change lasted.
    public var area: Double
    public var significance: Double
    public var hashDistance: Int
    /// "" or "still_changing" when the cap ended the wait.
    public var detail: String
}

/// Decides, frame by frame, whether the screen changed in a way that matters. Pure: it sees
/// luma grids and times, nothing else. Not thread safe; the sampler feeds it from one queue.
public final class ChangeDetector {
    public let cfg: DetectorConfig
    private var prev: LumaGrid?
    private var keyframe: LumaGrid?
    private var rate: [Double] = []
    private var hot: [Int] = []
    private var masked: [Bool] = []
    private var pending = false
    private var pendingStartMs = 0
    private var lastChangeMs: Int?
    private var unionBox: (x0: Int, y0: Int, x1: Int, y1: Int)?
    private var maxArea = 0.0
    private var decay: Double
    private var lastFrameMs = 0
    /// Nominal gap between frames, milliseconds (the stream's `minimumFrameInterval`).
    public static let frameMs = 100

    public init(_ cfg: DetectorConfig = DetectorConfig()) {
        self.cfg = cfg
        self.decay = pow(0.5, 1.0 / cfg.halfLifeFrames)
    }

    /// Cells currently ignored as continuously changing.
    public var maskedCount: Int { masked.filter { $0 }.count }

    /// Milliseconds since the last unmasked change (`nil`: none seen yet).
    public func quietMs(at nowMs: Int) -> Int? { lastChangeMs.map { max(0, nowMs - $0) } }

    /// Whether a change is waiting to settle.
    public var isPending: Bool { pending }

    /// Feed one frame taken at `nowMs`. Returns the settled change, if this frame ended one.
    public func ingest(_ grid: LumaGrid, atMs nowMs: Int) -> VisualChange? {
        guard let p = prev, p.cols == grid.cols, p.rows == grid.rows else {
            prev = grid
            keyframe = grid
            let n = grid.cols * grid.rows
            rate = [Double](repeating: 0, count: n)
            hot = [Int](repeating: 0, count: n)
            masked = [Bool](repeating: false, count: n)
            lastFrameMs = nowMs
            return nil
        }
        advanceIdle(to: nowMs)
        lastFrameMs = nowMs
        let n = grid.cols * grid.rows
        var changedCells: [Int] = []
        for i in 0..<n {
            let ch = abs(Int(grid.cells[i]) - Int(p.cells[i])) >= cfg.cellThreshold
            rate[i] = rate[i] * decay + (ch ? 1 - decay : 0)
            hot[i] = ch ? min(hot[i] + 1, 255) : max(hot[i] - 1, 0)
            if masked[i] {
                if rate[i] < cfg.unmaskRate { masked[i] = false; hot[i] = 0 }
            } else if rate[i] > cfg.maskRate && hot[i] >= cfg.maskFrames {
                masked[i] = true
            }
            if ch && !masked[i] { changedCells.append(i) }
        }
        prev = grid
        let live = n - maskedCount
        if !changedCells.isEmpty && live > 0 {
            lastChangeMs = nowMs
            if !pending { pending = true; pendingStartMs = nowMs; unionBox = nil; maxArea = 0 }
            for i in changedCells {
                let x = i % grid.cols, y = i / grid.cols
                if let u = unionBox {
                    unionBox = (min(u.x0, x), min(u.y0, y), max(u.x1, x + 1), max(u.y1, y + 1))
                } else {
                    unionBox = (x, y, x + 1, y + 1)
                }
            }
            maxArea = max(maxArea, Double(changedCells.count) / Double(live))
        }
        guard pending else { return nil }
        let quiet = nowMs - (lastChangeMs ?? nowMs)
        let capped = nowMs - pendingStartMs >= cfg.capMs
        guard quiet >= cfg.settleMs || capped else { return nil }
        return finish(grid, still: quiet < cfg.settleMs)
    }

    /// The stream sends nothing while the screen is still, so quiet has to be noticed by the clock:
    /// call this regularly. It lets rates and masks decay over the frames that did not arrive and
    /// reports a pending change once it has been quiet long enough (or hit the cap).
    public func tick(atMs nowMs: Int) -> VisualChange? {
        guard let g = prev else { return nil }
        advanceIdle(to: nowMs)
        guard pending else { return nil }
        let quiet = nowMs - (lastChangeMs ?? nowMs)
        let capped = nowMs - pendingStartMs >= cfg.capMs
        guard quiet >= cfg.settleMs || capped else { return nil }
        return finish(g, still: quiet < cfg.settleMs)
    }

    /// Account for the frames that did not arrive between the last frame and `nowMs`.
    private func advanceIdle(to nowMs: Int) {
        let missed = (nowMs - lastFrameMs) / Self.frameMs - 1
        guard missed > 0, !rate.isEmpty else { return }
        let f = pow(decay, Double(min(missed, 200)))
        for i in 0..<rate.count {
            rate[i] *= f
            hot[i] = max(0, hot[i] - missed)
            if masked[i] && rate[i] < cfg.unmaskRate { masked[i] = false; hot[i] = 0 }
        }
        lastFrameMs += missed * Self.frameMs
    }

    private func finish(_ grid: LumaGrid, still: Bool) -> VisualChange? {
        pending = false
        defer { unionBox = nil; maxArea = 0 }
        guard let key = keyframe, let u = unionBox else { return nil }
        let distance = Self.hashDistance(key, grid, mask: masked)
        let areaScore = min(1, maxArea / cfg.areaFull)
        let hashScore = min(1, Double(distance) / cfg.hashFull)
        var sig = max(areaScore, hashScore)
        if maxArea >= cfg.regionAreaMin && distance >= cfg.regionHashMin { sig = max(sig, 0.5) }
        guard maxArea >= cfg.minArea, sig >= cfg.fireThreshold else { return nil }
        keyframe = grid
        let w = Double(grid.cols), h = Double(grid.rows)
        return VisualChange(
            bbox: [Double(u.x0) / w, Double(u.y0) / h, Double(u.x1 - u.x0) / w, Double(u.y1 - u.y0) / h],
            area: maxArea, significance: sig, hashDistance: distance, detail: still ? "still_changing" : "")
    }

    /// Perceptual signature distance: the grid is averaged to 9 x 9 blocks (masked cells count as
    /// mid grey in both pictures) and every horizontal and vertical neighbour pair becomes one of
    /// brighter, darker or alike (within 4 luma). The distance is the number of pairs that differ,
    /// out of 144. It follows structure, not overall brightness, and a flat page gives all "alike"
    /// so a new dark region on it changes the pairs around its edge.
    public static func hashDistance(_ a: LumaGrid, _ b: LumaGrid, mask: [Bool]) -> Int {
        let x = signature(a, mask), y = signature(b, mask)
        var d = 0
        for i in 0..<min(x.count, y.count) where x[i] != y[i] { d += 1 }
        return d
    }

    static func signature(_ g: LumaGrid, _ mask: [Bool]) -> [Int8] {
        var blocks = [Double](repeating: 0, count: 81)
        for by in 0..<9 {
            for bx in 0..<9 {
                let x0 = bx * g.cols / 9, x1 = max(x0 + 1, (bx + 1) * g.cols / 9)
                let y0 = by * g.rows / 9, y1 = max(y0 + 1, (by + 1) * g.rows / 9)
                var sum = 0.0, count = 0.0
                for y in y0..<min(y1, g.rows) {
                    for x in x0..<min(x1, g.cols) {
                        let i = y * g.cols + x
                        sum += (i < mask.count && mask[i]) ? 128 : Double(g.cells[i])
                        count += 1
                    }
                }
                blocks[by * 9 + bx] = count > 0 ? sum / count : 128
            }
        }
        func sign(_ p: Double, _ q: Double) -> Int8 { p > q + 4 ? 1 : (p < q - 4 ? -1 : 0) }
        var out: [Int8] = []
        for by in 0..<9 { for bx in 0..<8 { out.append(sign(blocks[by * 9 + bx], blocks[by * 9 + bx + 1])) } }
        for by in 0..<8 { for bx in 0..<9 { out.append(sign(blocks[by * 9 + bx], blocks[(by + 1) * 9 + bx])) } }
        return out
    }
}

/// One entry of the change stream (what `perception_poll` returns).
public struct PerceptionEvent: Sendable, Equatable {
    public var seq: Int
    public var tMs: Int
    public var kind: String
    public var app: String
    public var title: String
    public var bbox: [Double]?
    public var area: Double
    public var significance: Double
    public var detail: String

    public var value: Value {
        var o: [String: Value] = [
            "seq": .int(seq), "t_ms": .int(tMs), "kind": .string(kind), "app": .string(app),
            "title": .string(title), "area": .double(area), "significance": .double(significance),
        ]
        if let b = bbox { o["bbox"] = .array(b.map { .double($0) }) }
        if !detail.isEmpty { o["detail"] = .string(detail) }
        return .object(o)
    }
}

/// A bounded, thread-safe log of events with increasing sequence numbers.
public final class EventLog: @unchecked Sendable {
    private let lock = NSLock()
    private var events: [PerceptionEvent] = []
    private var next = 1
    private let capacity: Int
    private let clock: () -> Int

    public init(capacity: Int = 256, clock: @escaping () -> Int = { Int(DispatchTime.now().uptimeNanoseconds / 1_000_000) }) {
        self.capacity = capacity
        self.clock = clock
    }

    /// Time of the log's clock, milliseconds.
    public func now() -> Int { clock() }

    /// Sequence number of the newest event (0 when empty and nothing was ever added).
    public var latest: Int { lock.lock(); defer { lock.unlock() }; return next - 1 }

    @discardableResult
    public func add(kind: String, app: String = "", title: String = "", bbox: [Double]? = nil,
                    area: Double = 0, significance: Double = 0.5, detail: String = "") -> Int {
        lock.lock(); defer { lock.unlock() }
        let e = PerceptionEvent(seq: next, tMs: clock(), kind: kind, app: app, title: title, bbox: bbox,
                                area: area, significance: significance, detail: detail)
        next += 1
        events.append(e)
        if events.count > capacity { events.removeFirst(events.count - capacity) }
        return e.seq
    }

    /// Events with `seq > since`, oldest first, at most `limit`.
    public func since(_ since: Int, limit: Int = 64) -> [PerceptionEvent] {
        lock.lock(); defer { lock.unlock() }
        return Array(events.filter { $0.seq > since }.prefix(max(1, limit)))
    }

    /// Whether an event of this kind, app and title was added in the last `ms` milliseconds.
    public func recentlyAdded(kind: String, app: String, title: String, withinMs ms: Int) -> Bool {
        lock.lock(); defer { lock.unlock() }
        let t = clock()
        return events.contains { $0.kind == kind && $0.app == app && $0.title == title && t - $0.tMs <= ms }
    }
}

/// Which windows of a window-list snapshot are new, gone or retitled since the previous one.
public struct ScreenWindow: Sendable, Equatable {
    public var id: Int
    public var owner: String
    public var title: String
    public var layer: Int
    public var bounds: [Double]   // x, y, w, h
    public var pid: Int32 = 0
}

public enum WindowDiff {
    public struct Delta: Equatable {
        public var opened: [ScreenWindow] = []
        public var closed: [ScreenWindow] = []
    }

    /// Owners whose windows are never reported (the window server, cursors, the dock's overlays).
    static let ignoredOwners: Set<String> = ["Window Server", "Dock", "SystemUIServer", "loginwindow", "nf-exec-mac"]

    /// Windows worth watching: big enough to be a window, on a normal layer or a notification banner.
    public static func relevant(_ w: ScreenWindow) -> Bool {
        if isBanner(w) { return w.bounds.count == 4 && w.bounds[2] >= 100 && w.bounds[3] >= 30 }
        guard !ignoredOwners.contains(w.owner), w.bounds.count == 4 else { return false }
        return w.layer >= 0 && w.layer < 100 && w.bounds[2] >= 50 && w.bounds[3] >= 30
    }

    public static func isBanner(_ w: ScreenWindow) -> Bool {
        (w.owner == "NotificationCenter" || w.owner == "Notification Center" || w.owner == "usernoted") && w.layer > 0
    }

    public static func diff(old: [Int: ScreenWindow], new: [ScreenWindow]) -> Delta {
        var d = Delta()
        let ids = Set(new.map(\.id))
        for w in new where relevant(w) && old[w.id] == nil { d.opened.append(w) }
        for (id, w) in old where !ids.contains(id) && relevant(w) { d.closed.append(w) }
        d.closed.sort { $0.id < $1.id }
        return d
    }
}
