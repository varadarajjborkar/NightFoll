import AppKit
import ApplicationServices
import CoreMedia
import CoreVideo
import Foundation
import MCP
import ScreenCaptureKit

// Live perception for the Mac executor (docs/design/perception.md). Passive only: it reads the
// screen at low resolution, watches windows and accessibility notifications, and keeps a small
// log of change events. It never posts input, never brings anything to the front and never plays
// a sound. Frames exist as a luma grid and one pixel buffer in memory; nothing is written to disk
// and no window text or pixel is logged.

/// Reads ScreenCaptureKit frames of the main display at up to 10 fps and turns them into luma grids.
final class ScreenSampler: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    static let cols = 48, rows = 27
    private var stream: SCStream?
    private let queue = DispatchQueue(label: "nightfoll.perception.frames", qos: .utility)
    var onGrid: (@Sendable (LumaGrid) -> Void)?
    var onStopped: (@Sendable () -> Void)?
    /// The newest frame, in memory only (a settled keyframe for later use; never written anywhere).
    private let lock = NSLock()
    private var latestFrame: CVPixelBuffer?
    var keyframe: CVPixelBuffer? { lock.lock(); defer { lock.unlock() }; return latestFrame }

    func start() async throws {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let d = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first else {
            throw ToolFailure(.notFound, "no display to watch")
        }
        let cfg = SCStreamConfiguration()
        cfg.width = 640
        cfg.height = max(36, Int((640.0 * Double(d.height) / Double(max(1, d.width))).rounded()))
        cfg.minimumFrameInterval = CMTime(value: 1, timescale: 10)   // a ceiling: ScreenCaptureKit sends frames only on change
        cfg.queueDepth = 3
        cfg.showsCursor = false
        cfg.capturesAudio = false
        cfg.pixelFormat = kCVPixelFormatType_32BGRA
        // The agent cursor overlay is not part of what the user sees change: leave our own windows out.
        let s = SCStream(filter: OverlayCapture.filter(display: d, content: content), configuration: cfg, delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        try await s.startCapture()
        stream = s
        overlayObserver = NotificationCenter.default.addObserver(forName: .nfOverlayWindowsChanged, object: nil, queue: nil) { [weak self] _ in
            Task { await self?.refreshExclusions(display: d) }
        }
    }

    private var overlayObserver: NSObjectProtocol?

    /// The overlay windows were created or rebuilt: exclude the new ones from the stream too.
    private func refreshExclusions(display d: SCDisplay) async {
        guard let s = stream, let content = try? await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true) else { return }
        try? await s.updateContentFilter(OverlayCapture.filter(display: d, content: content))
    }

    func stop() async {
        let s = stream
        stream = nil
        if let o = overlayObserver { NotificationCenter.default.removeObserver(o); overlayObserver = nil }
        try? await s?.stopCapture()
        lock.withLock { latestFrame = nil }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, sb.isValid,
              let list = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let info = list.first,
              let raw = info[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
              let pb = CMSampleBufferGetImageBuffer(sb) else { return }
        // An empty dirty-rect list means nothing moved on screen.
        if let dirty = info[.dirtyRects] as? [Any], dirty.isEmpty { return }
        lock.lock(); latestFrame = pb; lock.unlock()
        onGrid?(Self.grid(from: pb))
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) { onStopped?() }

    /// Mean luma per cell, sampled on a sparse 4 x 4 lattice inside each cell.
    static func grid(from pb: CVPixelBuffer) -> LumaGrid {
        CVPixelBufferLockBaseAddress(pb, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
        let w = CVPixelBufferGetWidth(pb), h = CVPixelBufferGetHeight(pb)
        let stride = CVPixelBufferGetBytesPerRow(pb)
        var out = LumaGrid(cols: cols, rows: rows)
        guard let base = CVPixelBufferGetBaseAddress(pb)?.assumingMemoryBound(to: UInt8.self), w > 0, h > 0 else { return out }
        for cy in 0..<rows {
            for cx in 0..<cols {
                let x0 = cx * w / cols, x1 = max(x0 + 1, (cx + 1) * w / cols)
                let y0 = cy * h / rows, y1 = max(y0 + 1, (cy + 1) * h / rows)
                var sum = 0, n = 0
                for sy in 0..<4 {
                    let y = min(h - 1, y0 + (y1 - y0) * (2 * sy + 1) / 8)
                    for sx in 0..<4 {
                        let x = min(w - 1, x0 + (x1 - x0) * (2 * sx + 1) / 8)
                        let p = base + y * stride + x * 4   // BGRA
                        sum += (Int(p[2]) * 77 + Int(p[1]) * 150 + Int(p[0]) * 29) >> 8
                        n += 1
                    }
                }
                out[cx, cy] = UInt8(min(255, sum / max(1, n)))
            }
        }
        return out
    }
}

/// Accessibility notifications of the front application, delivered on a thread with its own run loop.
final class AXWatcher: @unchecked Sendable {
    private var thread: Thread?
    private var runLoop: CFRunLoop?
    private let ready = DispatchSemaphore(value: 0)
    private var observer: AXObserver?
    private var observedPid: pid_t = 0
    var onEvent: (@Sendable (_ notification: String, _ pid: pid_t) -> Void)?

    static let notifications = [
        kAXFocusedWindowChangedNotification, kAXMainWindowChangedNotification, kAXTitleChangedNotification,
        kAXSheetCreatedNotification, kAXWindowCreatedNotification,
    ]

    init() {
        let t = Thread { [unowned self] in
            self.runLoop = CFRunLoopGetCurrent()
            // A source keeps the run loop alive while no observer is attached.
            var ctx = CFRunLoopSourceContext()
            let keep = CFRunLoopSourceCreate(nil, 0, &ctx)
            CFRunLoopAddSource(CFRunLoopGetCurrent(), keep, .defaultMode)
            self.ready.signal()
            CFRunLoopRun()
        }
        t.name = "nightfoll.perception.ax"
        t.qualityOfService = .utility
        thread = t
        t.start()
        ready.wait()
    }

    /// Watch `pid` (the new front app); the previous app is released.
    func attach(pid: pid_t) {
        guard AXIsProcessTrusted(), let rl = runLoop, pid != observedPid else { return }
        CFRunLoopPerformBlock(rl, CFRunLoopMode.defaultMode.rawValue) { [self] in
            detach()
            var obs: AXObserver?
            let cb: AXObserverCallback = { _, _, note, refcon in
                guard let refcon else { return }
                let me = Unmanaged<AXWatcher>.fromOpaque(refcon).takeUnretainedValue()
                me.onEvent?(note as String, me.observedPid)
            }
            guard AXObserverCreate(pid, cb, &obs) == .success, let obs else { return }
            let app = AXUIElementCreateApplication(pid)
            let me = Unmanaged.passUnretained(self).toOpaque()
            for n in Self.notifications { _ = AXObserverAddNotification(obs, app, n as CFString, me) }
            CFRunLoopAddSource(CFRunLoopGetCurrent(), AXObserverGetRunLoopSource(obs), .defaultMode)
            observer = obs
            observedPid = pid
        }
        CFRunLoopWakeUp(rl)
    }

    private func detach() {
        if let obs = observer { CFRunLoopRemoveSource(CFRunLoopGetCurrent(), AXObserverGetRunLoopSource(obs), .defaultMode) }
        observer = nil
        observedPid = 0
    }

    func stop() {
        guard let rl = runLoop else { return }
        CFRunLoopPerformBlock(rl, CFRunLoopMode.defaultMode.rawValue) { [self] in detach() }
        CFRunLoopWakeUp(rl)
    }
}

/// The perception stream: starts on the first poll, stops after ten quiet minutes.
public final class PerceptionHub: @unchecked Sendable {
    public static let shared = PerceptionHub()

    public let log = EventLog()
    private let detector = ChangeDetector()
    private let lock = NSLock()           // guards detector, flags and window snapshot
    private let sampler = ScreenSampler()
    private let ax = AXWatcher()
    private var timer: DispatchSourceTimer?
    private var started = false
    private var streaming = false
    private var lastPoll = Date.distantPast
    private var windows: [Int: ScreenWindow] = [:]
    private var haveSnapshot = false
    private var frontPid: pid_t = 0
    private var frontTitle = ""
    private var tickCount = 0
    private let idleStopSeconds = 600.0
    private let work = DispatchQueue(label: "nightfoll.perception.work", qos: .utility)

    // MARK: lifecycle

    /// Start watching if not already. Safe to call on every poll.
    func ensureStarted() async {
        let alreadyStarted: Bool = lock.withLock {
            lastPoll = Date()
            if started { return true }
            started = true
            return false
        }
        if alreadyStarted { return }
        ax.onEvent = { [weak self] note, pid in self?.axEvent(note, pid) }
        sampler.onGrid = { [weak self] grid in self?.frame(grid) }
        sampler.onStopped = { [weak self] in self?.lock.withLock { self?.streaming = false } }
        if CGPreflightScreenCaptureAccess() {
            do {
                try await sampler.start()
                lock.withLock { streaming = true }
            } catch {
                FileHandle.standardError.write(Data("perception: screen stream not started: \(error.localizedDescription)\n".utf8))
            }
        }
        let t = DispatchSource.makeTimerSource(queue: work)
        t.schedule(deadline: .now() + .milliseconds(100), repeating: .milliseconds(100))
        t.setEventHandler { [weak self] in self?.tick() }
        t.resume()
        lock.withLock { timer = t }
        // Take the first window snapshot now, so a window that opens right after the first
        // action is a new window and not part of the baseline.
        watchWindows()
        watchFront()
    }

    func stopIfIdle() {
        lock.lock()
        guard started, Date().timeIntervalSince(lastPoll) > idleStopSeconds else { lock.unlock(); return }
        started = false
        streaming = false
        let t = timer
        timer = nil
        haveSnapshot = false
        lock.unlock()
        t?.cancel()
        ax.stop()
        Task { await sampler.stop() }
    }

    // MARK: frames

    private func frame(_ grid: LumaGrid) {
        lock.lock()
        let change = detector.ingest(grid, atMs: log.now())
        lock.unlock()
        if let c = change { emit(c) }
    }

    private func emit(_ c: VisualChange) {
        let d = CGDisplayBounds(CGMainDisplayID())
        let box = [d.minX + c.bbox[0] * d.width, d.minY + c.bbox[1] * d.height, c.bbox[2] * d.width, c.bbox[3] * d.height]
        log.add(kind: "visual_change", app: AppResolver.frontmost()?.localizedName ?? "", bbox: box,
                area: c.area, significance: c.significance, detail: c.detail)
    }

    // MARK: ticks: settle, windows, front app

    private func tick() {
        lock.lock()
        let change = detector.tick(atMs: log.now())
        tickCount += 1
        let doWindows = tickCount % 3 == 0     // every 300 ms
        lock.unlock()
        if let c = change { emit(c) }
        if tickCount % 20 == 0 { stopIfIdle() }
        if doWindows { watchWindows(); watchFront() }
    }

    private func snapshotWindows() -> [ScreenWindow] {
        guard let arr = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return [] }
        return arr.compactMap { d in
            guard let id = d[kCGWindowNumber as String] as? Int, let owner = d[kCGWindowOwnerName as String] as? String,
                  let b = d[kCGWindowBounds as String] as? [String: Double] else { return nil }
            let alpha = (d[kCGWindowAlpha as String] as? Double) ?? 1
            guard alpha > 0.05 else { return nil }
            return ScreenWindow(id: id, owner: owner, title: (d[kCGWindowName as String] as? String) ?? "",
                                layer: (d[kCGWindowLayer as String] as? Int) ?? 0,
                                bounds: [b["X"] ?? 0, b["Y"] ?? 0, b["Width"] ?? 0, b["Height"] ?? 0],
                                pid: (d[kCGWindowOwnerPID as String] as? Int).map { Int32($0) } ?? 0)
        }
    }

    private func watchWindows() {
        let now = snapshotWindows()
        lock.lock()
        let old = windows
        let first = !haveSnapshot
        windows = Dictionary(now.filter { WindowDiff.relevant($0) }.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        haveSnapshot = true
        lock.unlock()
        if first { return }
        let delta = WindowDiff.diff(old: old, new: now)
        for w in delta.opened {
            let box = w.bounds
            let screen = CGDisplayBounds(CGMainDisplayID())
            let area = min(1, (box[2] * box[3]) / max(1, screen.width * screen.height))
            if WindowDiff.isBanner(w) {
                let text = AXText.bannerText(pid: w.pid) ?? w.title
                log.add(kind: "banner", app: w.owner, title: text, bbox: box, area: area, significance: 0.7)
            } else {
                let title = w.title.isEmpty ? (AXText.title(pid: w.pid, bounds: box) ?? "") : w.title
                let kind = AXText.isDialog(pid: w.pid, bounds: box) ? "dialog" : "window_opened"
                if !log.recentlyAdded(kind: kind, app: w.owner, title: title, withinMs: 600) {
                    log.add(kind: kind, app: w.owner, title: title, bbox: box, area: area, significance: kind == "dialog" ? 0.9 : 0.7)
                }
            }
        }
        for w in delta.closed where !WindowDiff.isBanner(w) {
            log.add(kind: "window_closed", app: w.owner, title: w.title, bbox: w.bounds, significance: 0.4)
        }
    }

    private func watchFront() {
        guard let app = AppResolver.frontmost() else { return }
        let pid = app.processIdentifier
        let name = app.localizedName ?? ""
        let title = AXText.focusedTitle(pid: pid)
        lock.lock()
        let changedApp = pid != frontPid
        let changedTitle = !changedApp && title != frontTitle
        frontPid = pid
        frontTitle = title
        lock.unlock()
        if changedApp {
            ax.attach(pid: pid)
            log.add(kind: "app_activated", app: name, title: title, significance: 0.6)
        } else if changedTitle {
            if !log.recentlyAdded(kind: "title_changed", app: name, title: title, withinMs: 400) {
                log.add(kind: "title_changed", app: name, title: title, significance: 0.3)
            }
        }
    }

    private func axEvent(_ note: String, _ pid: pid_t) {
        let name = NSRunningApplication(processIdentifier: pid)?.localizedName ?? ""
        let title = AXText.focusedTitle(pid: pid)
        switch note {
        case kAXFocusedWindowChangedNotification, kAXMainWindowChangedNotification:
            if !log.recentlyAdded(kind: "focus_changed", app: name, title: title, withinMs: 400) {
                log.add(kind: "focus_changed", app: name, title: title, significance: 0.5)
            }
        case kAXTitleChangedNotification:
            if !log.recentlyAdded(kind: "title_changed", app: name, title: title, withinMs: 400) {
                log.add(kind: "title_changed", app: name, title: title, significance: 0.3)
            }
        case kAXSheetCreatedNotification:
            if !log.recentlyAdded(kind: "dialog", app: name, title: title, withinMs: 600) {
                log.add(kind: "dialog", app: name, title: title, significance: 0.9, detail: "sheet")
            }
        default:
            break   // window creation is reported by the window diff
        }
    }

    // MARK: poll

    /// Events after `since`, waiting up to `waitMs` for the first one.
    public func poll(since: Int, waitMs: Int, limit: Int) async -> ToolOutput {
        await ensureStarted()
        var events = log.since(since, limit: limit)
        var waited = 0
        while events.isEmpty, waited < min(400, max(0, waitMs)) {
            try? await Task.sleep(nanoseconds: 20_000_000)
            waited += 20
            events = log.since(since, limit: limit)
        }
        let (quiet, pending, masked, live) = lock.withLock {
            (detector.quietMs(at: log.now()) ?? 60_000, detector.isPending, detector.maskedCount, streaming)
        }
        let app = AppResolver.frontmost()
        let settled = !pending && quiet >= 250
        let fields: [String: Value] = [
            "seq": .int(log.latest),
            "events": .array(events.map(\.value)),
            "state": .object([
                "front_app": .string(app?.localizedName ?? ""),
                "window_title": .string(app.map { AXText.focusedTitle(pid: $0.processIdentifier) } ?? ""),
                "quiet_ms": .int(quiet), "settled": .bool(settled), "masked_cells": .int(masked),
                "streaming": .bool(live),
            ]),
        ]
        return ToolOutput("\(events.count) events", fields)
    }

    public func status() -> ToolOutput {
        let (live, on) = lock.withLock { (streaming, started) }
        return ToolOutput(on ? "perception running" : "perception idle", [
            "running": .bool(on), "streaming": .bool(live),
            "accessibility": .bool(AXIsProcessTrusted()), "screen_recording": .bool(CGPreflightScreenCaptureAccess()),
            "max_fps": .int(10),
            "browser_automation": .array(PermissionProbe.browserAutomation()),
        ])
    }
}

/// Reads of accessibility text for the perception stream. Read-only.
enum AXText {
    static func focusedTitle(pid: pid_t) -> String {
        guard AXIsProcessTrusted(), let w = AX.focusedWindow(of: pid) else { return "" }
        return AX.string(w, kAXTitleAttribute) ?? ""
    }

    private static func match(pid: pid_t, bounds: [Double]) -> AXUIElement? {
        guard AXIsProcessTrusted(), bounds.count == 4 else { return nil }
        return AX.windows(of: pid).first { el in
            guard let f = AX.frame(el) else { return false }
            return abs(f.minX - bounds[0]) < 3 && abs(f.minY - bounds[1]) < 3 && abs(f.width - bounds[2]) < 3
        }
    }

    static func title(pid: pid_t, bounds: [Double]) -> String? { match(pid: pid, bounds: bounds).flatMap { AX.string($0, kAXTitleAttribute) } }

    /// A dialog, system dialog or sheet window.
    static func isDialog(pid: pid_t, bounds: [Double]) -> Bool {
        guard let w = match(pid: pid, bounds: bounds) else { return false }
        let sub = AX.string(w, kAXSubroleAttribute) ?? ""
        return sub == "AXDialog" || sub == "AXSystemDialog" || sub == "AXSheet" || (AX.string(w, kAXRoleAttribute) ?? "") == "AXSheet"
    }

    /// The first few text lines of a notification banner (title and message), best effort.
    static func bannerText(pid: pid_t) -> String? {
        guard AXIsProcessTrusted(), pid > 0 else { return nil }
        var lines: [String] = []
        func walk(_ el: AXUIElement, _ depth: Int) {
            guard depth < 8, lines.count < 3 else { return }
            if (AX.string(el, kAXRoleAttribute) ?? "") == "AXStaticText", let v = AX.string(el, kAXValueAttribute) ?? AX.string(el, kAXDescriptionAttribute), !v.isEmpty {
                lines.append(v)
            }
            for c in AX.children(el) { walk(c, depth + 1) }
        }
        for w in AX.windows(of: pid) { walk(w, 0) }
        return lines.isEmpty ? nil : lines.joined(separator: ": ")
    }
}

/// The executor extras `perception_poll` and `perception_status`. They are not spec tools: the
/// agent treats unknown executor tools as extras and never shows them to the planner.
public enum PerceptionTools {
    public static let names: Set<String> = ["perception_poll", "perception_status"]

    public static var tools: [Tool] {
        let open: Value = .object(["type": .string("object"), "properties": .object([
            "since": .object(["type": .string("integer")]), "wait_ms": .object(["type": .string("integer")]),
            "max": .object(["type": .string("integer")]),
        ]), "additionalProperties": .bool(true)])
        return [
            Tool(name: "perception_poll", description: "Executor extra: screen change events after a sequence number, with the live screen state.", inputSchema: open),
            Tool(name: "perception_status", description: "Executor extra: whether the screen change stream runs and which permissions it has.", inputSchema: .object(["type": .string("object")])),
        ]
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let a = Args(params.arguments)
        let out: ToolOutput
        if params.name == "perception_poll" {
            out = await PerceptionHub.shared.poll(since: a.int("since") ?? 0, waitMs: a.int("wait_ms") ?? 0, limit: a.int("max") ?? 64)
        } else {
            out = PerceptionHub.shared.status()
        }
        var obj = out.fields
        obj["ok"] = .bool(true)
        obj["summary"] = .string(out.summary)
        let v = Value.object(obj)
        return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
    }
}
