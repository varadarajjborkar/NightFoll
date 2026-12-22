import AppKit
import CoreGraphics
import Foundation
import QuartzCore
import ScreenCaptureKit

/// The look of the NightFoll cursor: an accent-coloured arrow with a small "NightFoll" pill, nothing like
/// the system arrow. Drawn into a bitmap so a unit test can check it without any window.
enum CursorArt {
    /// Logical size of the image and the point of the arrow tip inside it (top-left origin).
    static let size = CGSize(width: 92, height: 50)
    static let tip = CGPoint(x: 8, y: 8)
    static let accent = CGColor(red: 0.486, green: 0.361, blue: 1.0, alpha: 1.0)

    /// The arrow outline with its tip at the origin, pointing up and to the left like the system arrow.
    static func arrowPath(in ctx: CGContext, origin o: CGPoint) {
        let k: CGFloat = 1.25
        let pts: [(CGFloat, CGFloat)] = [(0, 0), (0, 17), (4.4, 13.4), (7.2, 19.8), (10.0, 18.6), (7.2, 12.4), (12.8, 12.4)]
        ctx.move(to: CGPoint(x: o.x + pts[0].0 * k, y: o.y + pts[0].1 * k))
        for p in pts.dropFirst() { ctx.addLine(to: CGPoint(x: o.x + p.0 * k, y: o.y + p.1 * k)) }
        ctx.closePath()
    }

    /// Renders the cursor at `scale` pixels per point. The CGContext is top-left origin inside.
    static func image(scale: CGFloat = 2) -> CGImage? {
        let w = Int(size.width * scale), h = Int(size.height * scale)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        // Flip so (0,0) is the top-left, like screen coordinates.
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)

        // Arrow with a soft shadow, a white edge and the accent fill.
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: -1.5), blur: 3, color: CGColor(gray: 0, alpha: 0.35))
        arrowPath(in: ctx, origin: tip)
        ctx.setFillColor(accent)
        ctx.setStrokeColor(CGColor(gray: 1, alpha: 1))
        ctx.setLineWidth(1.6)
        ctx.setLineJoin(.round)
        ctx.drawPath(using: .fillStroke)
        ctx.restoreGState()

        // The pill: rounded accent rectangle with the label in white.
        let pill = CGRect(x: tip.x + 14, y: tip.y + 26, width: 64, height: 17)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: -1), blur: 2.5, color: CGColor(gray: 0, alpha: 0.3))
        ctx.addPath(CGPath(roundedRect: pill, cornerWidth: 8.5, cornerHeight: 8.5, transform: nil))
        ctx.setFillColor(accent)
        ctx.fillPath()
        ctx.restoreGState()
        ctx.addPath(CGPath(roundedRect: pill, cornerWidth: 8.5, cornerHeight: 8.5, transform: nil))
        ctx.setStrokeColor(CGColor(gray: 1, alpha: 0.9))
        ctx.setLineWidth(1)
        ctx.strokePath()

        let gc = NSGraphicsContext(cgContext: ctx, flipped: true)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = gc
        let para = NSMutableParagraphStyle()
        para.alignment = .center
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 10.5, weight: .semibold), .foregroundColor: NSColor.white, .paragraphStyle: para,
        ]
        NSAttributedString(string: "NightFoll", attributes: attrs).draw(in: CGRect(x: pill.minX, y: pill.minY + 2, width: pill.width, height: pill.height))
        NSGraphicsContext.restoreGraphicsState()
        return ctx.makeImage()
    }
}

/// A panel that can never become key or main, so showing it takes no focus from anything.
final class OverlayPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    /// Borderless, non-activating, click-through, on every Space, above full-screen windows, without a shadow.
    static func make(frame: CGRect, screen: NSScreen?) -> OverlayPanel {
        let p = OverlayPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true, screen: screen)
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = false
        p.ignoresMouseEvents = true
        p.level = .screenSaver
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        p.isReleasedWhenClosed = false
        p.hidesOnDeactivate = false
        p.isExcludedFromWindowsMenu = true
        p.animationBehavior = .none
        p.sharingType = .none
        p.becomesKeyOnlyIfNeeded = true
        return p
    }
}

/// One display: its panel, the cursor layer and the geometry that maps global points onto it.
final class OverlaySurface {
    let panel: OverlayPanel
    let displayBounds: CGRect  // global top-left points
    let cursorLayer = CALayer()
    /// The caption label, a sublayer of the cursor so it glides and squeezes with it.
    let captionLayer = CALayer()
    /// The "working" mark: the caption pill with three dots that light in turn.
    let busyLayer = CALayer()
    private(set) var captionSize: CGSize = .zero
    let scale: CGFloat

    init(displayID: CGDirectDisplayID, screen: NSScreen, image: CGImage?) {
        displayBounds = CGDisplayBounds(displayID)
        scale = screen.backingScaleFactor
        panel = OverlayPanel.make(frame: screen.frame, screen: screen)
        let view = NSView(frame: CGRect(origin: .zero, size: screen.frame.size))
        view.wantsLayer = true
        panel.contentView = view
        cursorLayer.contents = image
        cursorLayer.contentsScale = scale
        cursorLayer.bounds = CGRect(origin: .zero, size: CursorArt.size)
        // The anchor is the arrow tip, so `position` is where the tip is. Layer y grows upward.
        cursorLayer.anchorPoint = CGPoint(x: CursorArt.tip.x / CursorArt.size.width, y: 1 - CursorArt.tip.y / CursorArt.size.height)
        cursorLayer.opacity = 0
        view.layer?.addSublayer(cursorLayer)
        captionLayer.anchorPoint = .zero
        captionLayer.contentsScale = 2  // CaptionArt renders at 2 pixels per point
        captionLayer.opacity = 0
        cursorLayer.addSublayer(captionLayer)
        buildBusy()
    }

    private static let busySize = CGSize(width: 36 + 2 * CaptionArt.border, height: CaptionArt.height + 2 * CaptionArt.border)

    private func buildBusy() {
        busyLayer.anchorPoint = .zero
        busyLayer.bounds = CGRect(origin: .zero, size: Self.busySize)
        busyLayer.opacity = 0
        let pill = CALayer()
        pill.frame = busyLayer.bounds.insetBy(dx: CaptionArt.border, dy: CaptionArt.border)
        pill.cornerRadius = CaptionArt.height / 2
        pill.backgroundColor = CaptionArt.fill
        pill.borderColor = CaptionArt.edge
        pill.borderWidth = 1
        busyLayer.addSublayer(pill)
        for i in 0..<3 {
            let dot = CALayer()
            dot.frame = CGRect(x: 8 + CGFloat(i) * 8, y: CaptionArt.height / 2 - 2.5, width: 5, height: 5)
            dot.cornerRadius = 2.5
            dot.backgroundColor = CGColor(gray: 1, alpha: 1)
            dot.opacity = 0.25
            pill.addSublayer(dot)
        }
        cursorLayer.addSublayer(busyLayer)
    }

    func setBusy(_ on: Bool) {
        let dots = busyLayer.sublayers?.first?.sublayers ?? []
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        busyLayer.opacity = on ? 1 : 0
        busyLayer.position = CaptionPlacement.origin(tip: cursorLayer.position, label: Self.busySize, screen: displayBounds.size)
        for (i, dot) in dots.enumerated() {
            dot.removeAllAnimations()
            guard on else { continue }
            let a = CAKeyframeAnimation(keyPath: "opacity")
            a.values = [0.25, 1.0, 0.25, 0.25]
            a.keyTimes = [0, 0.25, 0.5, 1]
            a.duration = 0.9
            a.repeatCount = .infinity
            a.timeOffset = 0.9 - Double(i) * 0.18
            dot.add(a, forKey: "busy")
        }
        CATransaction.commit()
    }

    /// Puts a rendered label under the cursor (or removes it with nil).
    func setCaption(_ image: CGImage?, size: CGSize, animated: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        captionLayer.contents = image
        captionSize = image == nil ? .zero : size
        captionLayer.bounds = CGRect(origin: .zero, size: captionSize)
        captionLayer.opacity = image == nil ? 0 : 1
        placeCaption()
        if animated, image != nil {
            let a = CABasicAnimation(keyPath: "opacity")
            a.fromValue = 0
            a.toValue = 1
            a.duration = 0.12
            captionLayer.add(a, forKey: "captionIn")
        }
        CATransaction.commit()
    }

    /// Keeps the label on this display: below the pill, above the arrow near the bottom, pulled in at the sides.
    func placeCaption() {
        guard captionSize != .zero else { return }
        captionLayer.position = CaptionPlacement.origin(tip: cursorLayer.position, label: captionSize, screen: displayBounds.size)
    }

    func contains(_ p: CGPoint) -> Bool { displayBounds.contains(p) }

    /// Layer position of a global point (top-left origin) on this display.
    func local(_ p: CGPoint) -> CGPoint {
        CGPoint(x: p.x - displayBounds.minX, y: displayBounds.height - (p.y - displayBounds.minY))
    }
}

/// The agent cursor drawn on screen. All drawing happens on the main thread; callers on other threads only
/// record the target and wait out the glide.
final class CursorOverlay: CursorRenderer {
    private let lock = NSLock()
    private var _position: CGPoint?
    private var surfaces: [OverlaySurface] = []
    private var visible = false
    private var fadeWork: DispatchWorkItem?
    private var captionText: String?
    private var screenObserver: NSObjectProtocol?

    var position: CGPoint? { lock.lock(); defer { lock.unlock() }; return _position }

    init() {
        DispatchQueue.main.async { [weak self] in
            self?.screenObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
                self?.rebuild()
            }
        }
    }

    deinit { if let o = screenObserver { NotificationCenter.default.removeObserver(o) } }

    /// Turns the process into a background-only app (no Dock icon, never frontmost) and installs the overlay
    /// as the agent cursor. Call once on the main thread, before the run loop starts.
    static func install(config: CursorConfig) {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        app.finishLaunching()
        AgentCursor.shared.configure(config, renderer: CursorOverlay())
    }

    // MARK: main-thread drawing

    private func rebuild() {
        for s in surfaces { s.panel.orderOut(nil) }
        let image = CursorArt.image(scale: 2)
        surfaces = NSScreen.screens.compactMap { sc in
            guard let n = sc.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return nil }
            return OverlaySurface(displayID: CGDirectDisplayID(n.uint32Value), screen: sc, image: image)
        }
        visible = false
    }

    private func ensureSurfaces() { if surfaces.isEmpty { rebuild() } }

    private func show(near points: [CGPoint]) {
        for s in surfaces {
            if points.contains(where: s.contains) {
                if !s.panel.isVisible { s.panel.orderFrontRegardless() }
            } else if s.panel.isVisible, !visible {
                s.panel.orderOut(nil)
            }
        }
    }

    private func move(from: CGPoint?, to: CGPoint, duration: Double, timing: CAMediaTimingFunction) {
        fadeWork?.cancel()  // an action in flight keeps the cursor on screen
        ensureSurfaces()
        for s in surfaces { s.setBusy(false) }
        let start = from ?? to
        show(near: [start, to])
        for s in surfaces where s.panel.isVisible {
            let layer = s.cursorLayer
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if !visible || layer.opacity < 1 {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = layer.presentation()?.opacity ?? 0
                fade.toValue = 1
                fade.duration = 0.1
                layer.add(fade, forKey: "fade")
                layer.opacity = 1
                if !visible { layer.position = s.local(start) }
            }
            let a = CABasicAnimation(keyPath: "position")
            a.fromValue = NSValue(point: layer.presentation()?.position ?? layer.position)
            a.toValue = NSValue(point: s.local(to))
            a.duration = duration
            a.timingFunction = timing
            layer.add(a, forKey: "move")
            layer.position = s.local(to)
            s.placeCaption()
            CATransaction.commit()
        }
        if !visible {
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(60)) {
                NotificationCenter.default.post(name: .nfOverlayWindowsChanged, object: nil)
            }
        }
        visible = true
    }

    private func ring(at p: CGPoint, radius: CGFloat, duration: Double) {
        ensureSurfaces()
        for s in surfaces where s.contains(p) && s.panel.isVisible {
            let r = CAShapeLayer()
            r.path = CGPath(ellipseIn: CGRect(x: -radius, y: -radius, width: radius * 2, height: radius * 2), transform: nil)
            r.fillColor = CursorArt.accent.copy(alpha: 0.18)
            r.strokeColor = CursorArt.accent
            r.lineWidth = 2
            r.position = s.local(p)
            r.opacity = 0
            s.panel.contentView?.layer?.addSublayer(r)
            CATransaction.begin()
            CATransaction.setCompletionBlock { r.removeFromSuperlayer() }
            let grow = CABasicAnimation(keyPath: "transform.scale")
            grow.fromValue = 0.3
            grow.toValue = 1.5
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = 0.95
            fade.toValue = 0
            let group = CAAnimationGroup()
            group.animations = [grow, fade]
            group.duration = duration
            group.timingFunction = CAMediaTimingFunction(name: .easeOut)
            r.add(group, forKey: "ring")
            CATransaction.commit()
        }
    }

    private func squeeze(_ down: Bool) {
        for s in surfaces where s.panel.isVisible {
            let a = CABasicAnimation(keyPath: "transform.scale")
            a.fromValue = s.cursorLayer.presentation()?.value(forKeyPath: "transform.scale") ?? 1
            a.toValue = down ? 0.84 : 1.0
            a.duration = 0.07
            s.cursorLayer.add(a, forKey: "squeeze")
            s.cursorLayer.setValue(down ? 0.84 : 1.0, forKeyPath: "transform.scale")
        }
    }

    private func fadeOut() {
        for s in surfaces {
            s.setBusy(false)
            let layer = s.cursorLayer
            CATransaction.begin()
            CATransaction.setCompletionBlock { [weak self, weak s] in
                s?.panel.orderOut(nil)
                // a caption never outlives its cursor: the next show starts clean
                if self?.visible == false { s?.setCaption(nil, size: .zero, animated: false); self?.captionText = nil }
            }
            let a = CABasicAnimation(keyPath: "opacity")
            a.fromValue = layer.presentation()?.opacity ?? 1
            a.toValue = 0
            a.duration = 0.25
            layer.add(a, forKey: "fadeout")
            layer.opacity = 0
            CATransaction.commit()
        }
        visible = false
    }

    // MARK: CursorRenderer

    private func swapPosition(_ p: CGPoint) -> CGPoint? {
        lock.lock(); defer { lock.unlock() }
        let old = _position
        _position = p
        return old
    }

    func glide(to p: CGPoint, durationMs: Int) {
        let old = swapPosition(p) ?? Mouse.location()
        let d = Double(durationMs) / 1000
        DispatchQueue.main.async { [self] in
            move(from: old, to: p, duration: d, timing: CAMediaTimingFunction(controlPoints: 0.16, 1.0, 0.3, 1.0))
        }
        if durationMs > 0 { usleep(UInt32(durationMs) * 1000) }
    }

    func follow(to p: CGPoint) {
        let old = swapPosition(p)
        DispatchQueue.main.async { [self] in move(from: old, to: p, duration: 0.05, timing: CAMediaTimingFunction(name: .linear)) }
    }

    func press(at p: CGPoint) {
        _ = swapPosition(p)
        DispatchQueue.main.async { [self] in squeeze(true); ring(at: p, radius: 16, duration: 0.45) }
    }

    func release(at p: CGPoint) {
        _ = swapPosition(p)
        DispatchQueue.main.async { [self] in squeeze(false) }
    }

    func pulse(at p: CGPoint) {
        _ = swapPosition(p)
        DispatchQueue.main.async { [self] in ring(at: p, radius: 12, duration: 0.4) }
    }

    func touch(idleMs: Int) {
        DispatchQueue.main.async { [self] in scheduleFade(idleMs) }
    }

    private func scheduleFade(_ idleMs: Int) {
        fadeWork?.cancel()
        let w = DispatchWorkItem { [weak self] in self?.fadeOut() }
        fadeWork = w
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(idleMs), execute: w)
    }

    func showCaption(_ text: String, at p: CGPoint, holdMs: Int) {
        let old = swapPosition(p)
        DispatchQueue.main.async { [self] in
            ensureSurfaces()
            if captionText != text, let art = CaptionArt.image(text: text, scale: 2) {
                captionText = text
                for s in surfaces { s.setCaption(art.image, size: art.size, animated: true) }
            }
            // The cursor appears (or stays) where it is; the user's own pointer is never touched.
            move(from: old ?? p, to: p, duration: 0.01, timing: CAMediaTimingFunction(name: .linear))
            scheduleFade(holdMs)
        }
    }

    func busy(_ on: Bool, at p: CGPoint) {
        let old = swapPosition(p)
        DispatchQueue.main.async { [self] in
            ensureSurfaces()
            guard on else {
                let marked = surfaces.contains { $0.busyLayer.opacity > 0 }
                for s in surfaces { s.setBusy(false) }
                if marked { scheduleFade(600) }
                return
            }
            // the last reply's text would cover the mark
            captionText = nil
            for s in surfaces { s.setCaption(nil, size: .zero, animated: false) }
            move(from: old ?? p, to: p, duration: 0.01, timing: CAMediaTimingFunction(name: .linear))
            for s in surfaces where s.panel.isVisible { s.setBusy(true) }
            scheduleFade(AgentCursor.busyMs)
        }
    }

    func hide() {
        DispatchQueue.main.async { [self] in fadeWork?.cancel(); fadeOut() }
    }
}

extension Notification.Name {
    /// Posted (main thread) after the overlay windows were created or rebuilt, so screen streams can exclude them.
    static let nfOverlayWindowsChanged = Notification.Name("nightfoll.overlayWindowsChanged")
}

/// Keeps the agent cursor out of the screenshots and the change stream the agent itself reads.
enum OverlayCapture {
    static func ownWindows(_ content: SCShareableContent) -> [SCWindow] {
        content.windows.filter { $0.owningApplication?.processID == getpid() }
    }

    static func filter(display: SCDisplay, content: SCShareableContent) -> SCContentFilter {
        let host = HostWindows.shared.hidden()
        let terminal = content.windows.filter { $0.owningApplication?.processID == host }
        return SCContentFilter(display: display, excludingWindows: ownWindows(content) + terminal)
    }
}
