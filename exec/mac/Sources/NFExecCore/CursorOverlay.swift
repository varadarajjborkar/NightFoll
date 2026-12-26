import AppKit
import CoreGraphics
import Foundation
import QuartzCore
import ScreenCaptureKit

/// The look of the NightFoll cursor: a small round character with a pointed ear that is the tip, a thick black
/// outline and two eyes that look where it points. Drawn as paths, so
/// it is sharp at every scale, into a bitmap a unit test can check without any window.
enum CursorArt {
    /// Logical size of the image and the point of the tip inside it (top-left origin).
    static let size = CGSize(width: 44, height: 41)
    static let tip = CGPoint(x: 6, y: 6)
    /// #0014BB, the deep blue behind the character in the design: the colour of the pill and the rings.
    static let accent = CGColor(srgbRed: 0, green: 20 / 255, blue: 187 / 255, alpha: 1)

    /// Height of the character in points; the design is 353 units high.
    static let arrowHeight: CGFloat = 32
    static let unit: CGFloat = arrowHeight / 353
    /// Where it points, in units of the design: the outermost spot of the ear at the top left.
    static let hot = CGPoint(x: 523.6, y: 376.6)

    /// The outline and the white body in units of the design (y down), measured from the picture.
    private static let outer: [(CGFloat, CGFloat)] = [
        (871.0, 545.0), (863.4, 590.9), (843.9, 632.7), (815.2, 668.2), (778.7, 695.1), (736.7, 711.9), (692.0, 717.5),
        (647.2, 712.2), (604.9, 695.9), (567.5, 669.5), (537.8, 634.0), (518.7, 591.4), (512.7, 545.0), (514.2, 526.3),
        (517.3, 507.9), (520.3, 489.2), (520.3, 464.9), (517.5, 448.3), (514.5, 429.7), (513.0, 410.1), (515.5, 391.6),
        (523.6, 376.6), (537.7, 367.4), (558.5, 367.8), (586.0, 381.8), (607.8, 393.1), (622.0, 394.9), (633.5, 392.5),
        (641.8, 390.4), (658.3, 386.5), (675.0, 383.6), (692.0, 382.0), (734.9, 384.9), (776.8, 398.1), (815.0, 422.0),
        (845.7, 456.3), (865.2, 498.6),
    ]
    private static let inner: [(CGFloat, CGFloat)] = [
        (846.3, 545.0), (838.7, 584.3), (820.4, 619.1), (793.5, 646.5), (761.6, 665.5), (727.1, 676.0), (692.0, 678.4),
        (657.6, 673.5), (625.2, 660.7), (596.4, 640.6), (572.9, 613.8), (557.1, 581.1), (550.5, 545.0), (550.8, 530.2),
        (552.5, 515.3), (554.9, 500.4), (557.3, 482.2), (557.1, 470.2), (555.0, 456.1), (550.6, 438.4), (545.0, 417.3),
        (546.1, 399.1), (567.9, 402.2), (597.3, 419.4), (613.6, 424.2), (624.6, 423.5), (634.0, 420.7), (642.9, 417.1),
        (649.6, 414.6), (663.4, 410.6), (677.6, 407.8), (692.0, 406.3), (728.5, 408.6), (764.5, 419.4), (797.6, 439.4),
        (824.4, 468.5), (841.5, 504.9),
    ]

    /// An eye: the black disc and the light in it, which reaches over its edge.
    struct Eye {
        var centre: CGPoint, radius: CGFloat
        var light: CGPoint, lightRadius: CGFloat
    }
    static let eyes = [
        Eye(centre: CGPoint(x: 688.5, y: 518.2), radius: 35, light: CGPoint(x: 699, y: 548), lightRadius: 12.8),
        Eye(centre: CGPoint(x: 778, y: 513.8), radius: 34.8, light: CGPoint(x: 789.3, y: 543.3), lightRadius: 12.8),
    ]

    /// A smooth closed curve through the points.
    static func curve(_ p: [(CGFloat, CGFloat)]) -> CGPath {
        let path = CGMutablePath()
        let n = p.count
        func far(_ a: (CGFloat, CGFloat), _ b: (CGFloat, CGFloat)) -> CGFloat { hypot(a.0 - b.0, a.1 - b.1) }
        // The direction at a point: the nearer neighbour counts more, so points at uneven distances make no corner.
        func slope(_ a: (CGFloat, CGFloat), _ b: (CGFloat, CGFloat), _ c: (CGFloat, CGFloat)) -> (CGFloat, CGFloat) {
            let l = far(a, b), r = far(b, c)
            func one(_ a: CGFloat, _ b: CGFloat, _ c: CGFloat) -> CGFloat { ((b - a) / l * r + (c - b) / r * l) / (l + r) }
            return (one(a.0, b.0, c.0), one(a.1, b.1, c.1))
        }
        path.move(to: CGPoint(x: p[0].0, y: p[0].1))
        for i in 0..<n {
            let a = p[(i + n - 1) % n], b = p[i], c = p[(i + 1) % n], d = p[(i + 2) % n]
            let third = far(b, c) / 3, out = slope(a, b, c), into = slope(b, c, d)
            path.addCurve(to: CGPoint(x: c.0, y: c.1),
                          control1: CGPoint(x: b.0 + out.0 * third, y: b.1 + out.1 * third),
                          control2: CGPoint(x: c.0 - into.0 * third, y: c.1 - into.1 * third))
        }
        path.closeSubpath()
        return path
    }

    /// A point of the design in the image (top-left origin).
    static func place(_ p: CGPoint) -> CGPoint {
        CGPoint(x: tip.x + (p.x - hot.x) * unit, y: tip.y + (p.y - hot.y) * unit)
    }

    /// Renders the cursor at `scale` pixels per point, with or without its eyes (on the screen they are layers of
    /// their own, so that they can blink). The CGContext is top-left origin inside.
    static func image(scale: CGFloat = 2, eyes withEyes: Bool = true) -> CGImage? {
        let w = Int(size.width * scale), h = Int(size.height * scale)
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        // Flip so (0,0) is the top-left, like screen coordinates.
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)
        var t = CGAffineTransform(translationX: tip.x - hot.x * unit, y: tip.y - hot.y * unit).scaledBy(x: unit, y: unit)
        guard let line = curve(outer).copy(using: &t), let body = curve(inner).copy(using: &t) else { return nil }
        // A slim light edge keeps the black outline visible on a dark page, a soft shadow lifts it off a light one.
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: -1.2), blur: 3, color: CGColor(gray: 0, alpha: 0.35))
        ctx.addPath(line)
        ctx.setStrokeColor(CGColor(gray: 1, alpha: 0.9))
        ctx.setLineWidth(1.2)
        ctx.setLineJoin(.round)
        ctx.strokePath()
        ctx.restoreGState()
        ctx.addPath(line)
        ctx.setFillColor(CGColor(gray: 0, alpha: 1))
        ctx.fillPath()
        ctx.addPath(body)
        ctx.setFillColor(CGColor(gray: 1, alpha: 1))
        ctx.fillPath()
        if withEyes {
            func disc(_ c: CGPoint, _ r: CGFloat, _ colour: CGColor) {
                let p = place(c), r = r * unit
                ctx.setFillColor(colour)
                ctx.fillEllipse(in: CGRect(x: p.x - r, y: p.y - r, width: r * 2, height: r * 2))
            }
            for e in eyes {
                disc(e.centre, e.radius, CGColor(gray: 0, alpha: 1))
                disc(e.light, e.lightRadius, CGColor(gray: 1, alpha: 1))
            }
        }
        return ctx.makeImage()
    }
}

/// What makes the character alive: it blinks now and then, and it hops once when it asks something.
enum CursorLife {
    /// Seconds to the next blink: never at a steady beat.
    static func pause(_ random: Double = .random(in: 0..<1)) -> Double { 1.8 + 4.7 * random }
    /// Now and then it blinks twice.
    static func twice(_ random: Double = .random(in: 0..<1)) -> Bool { random < 0.22 }
    /// One blink.
    static let blink = 0.17
    /// Height of the hop in points: enough to be noticed, not to be in the way.
    static let hop: CGFloat = 7

    /// The two eyes as layers of the cursor (layer coordinates, y up).
    static func eyeLayers() -> [CALayer] {
        CursorArt.eyes.map { e in
            let u = CursorArt.unit, r = e.radius * u
            let c = CursorArt.place(e.centre)
            let layer = CALayer()
            layer.bounds = CGRect(x: 0, y: 0, width: r * 2, height: r * 2)
            layer.position = CGPoint(x: c.x, y: CursorArt.size.height - c.y)
            layer.cornerRadius = r
            layer.backgroundColor = CGColor(gray: 0, alpha: 1)
            let l = e.lightRadius * u
            let light = CALayer()
            light.bounds = CGRect(x: 0, y: 0, width: l * 2, height: l * 2)
            light.position = CGPoint(x: r + (e.light.x - e.centre.x) * u, y: r - (e.light.y - e.centre.y) * u)
            light.cornerRadius = l
            light.backgroundColor = CGColor(gray: 1, alpha: 1)
            layer.addSublayer(light)
            return layer
        }
    }

    static func blink(_ eyes: [CALayer], times: Int) {
        for e in eyes {
            let a = CAKeyframeAnimation(keyPath: "transform.scale.y")
            a.values = [1, 0.14, 0.14, 1]
            a.keyTimes = [0, 0.4, 0.55, 1]
            a.duration = blink
            a.repeatCount = Float(times)
            e.add(a, forKey: "blink")
        }
    }

    /// A question that gets no answer hops again after this long, every time.
    static let hopEvery = 18.0

    /// One small hop with a soft landing.
    static func hop(_ layer: CALayer) {
        let a = CAKeyframeAnimation(keyPath: "transform.translation.y")
        a.values = [0, hop, 0, hop * 0.22, 0]
        a.keyTimes = [0, 0.36, 0.7, 0.85, 1]
        a.timingFunctions = [.easeOut, .easeIn, .easeOut, .easeIn].map { CAMediaTimingFunction(name: $0) }
        a.duration = 0.46
        layer.add(a, forKey: "hop")
    }
}

/// A panel that can never become key or main, so showing it takes no focus from anything.
final class OverlayPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    /// The cursor and its status show in screen recordings, so a demo can be filmed. The agent's own
    /// screenshots and change stream leave these windows out by themselves (`OverlayCapture`).
    /// `NIGHTFOLL_CURSOR_IN_RECORDINGS=0` hides them from recordings too.
    static func sharing(_ env: [String: String]) -> NSWindow.SharingType {
        env["NIGHTFOLL_CURSOR_IN_RECORDINGS"] == "0" ? .none : .readOnly
    }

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
        p.sharingType = sharing(ProcessInfo.processInfo.environment)
        p.becomesKeyOnlyIfNeeded = true
        return p
    }
}

/// How the status pill moves: it springs in from a little smaller, new words melt into the old ones, and it
/// is gone quickly. With "Reduce motion" on it only fades.
enum PillMotion {
    static var reduced: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    static func appear(_ layer: CALayer) {
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0
        fade.toValue = 1
        fade.duration = 0.14
        layer.add(fade, forKey: "pillFade")
        guard !reduced else { return }
        let s = CASpringAnimation(keyPath: "transform")
        // Anchored at the corner by the arrow, so it seems to come out of the cursor.
        s.fromValue = CATransform3DMakeScale(0.86, 0.86, 1)
        s.toValue = CATransform3DIdentity
        s.mass = 1
        s.stiffness = 480
        s.damping = 30
        s.duration = s.settlingDuration
        layer.add(s, forKey: "pillSpring")
    }

    static func melt(_ layer: CALayer) {
        let t = CATransition()
        t.type = .fade
        t.duration = 0.2
        t.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        layer.add(t, forKey: "pillMelt")
    }

    static func vanish(_ layer: CALayer) {
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        fade.duration = 0.16
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.add(fade, forKey: "pillFade")
    }
}

/// The living mark at the left of the status pill: a small flower of light that turns slowly and breathes,
/// with a soft glow behind it that swells in the same breath.
final class StatusOrb {
    static let size: CGFloat = 13
    let layer = CALayer()
    private let glow = CAGradientLayer()
    private let body = CALayer()
    private let petals = CALayer()
    private var running = false

    private static let white = CGColor(gray: 1, alpha: 1)
    private static let petal = CGColor(gray: 1, alpha: 0.5)

    init() {
        let d = Self.size
        layer.bounds = CGRect(x: 0, y: 0, width: d, height: d)
        layer.anchorPoint = CGPoint(x: 0.5, y: 0.5)
        layer.opacity = 0
        glow.type = .radial
        glow.colors = [CGColor(gray: 1, alpha: 0.75), CGColor(gray: 1, alpha: 0)]
        glow.startPoint = CGPoint(x: 0.5, y: 0.5)
        glow.endPoint = CGPoint(x: 1, y: 1)
        glow.frame = layer.bounds.insetBy(dx: -4, dy: -4)
        glow.opacity = 0.5
        layer.addSublayer(glow)
        body.frame = layer.bounds
        layer.addSublayer(body)
        petals.frame = body.bounds
        body.addSublayer(petals)
        let p = d * 0.5
        for i in 0..<5 {
            let a = CGFloat(i) * 2 * .pi / 5
            let leaf = CALayer()
            leaf.bounds = CGRect(x: 0, y: 0, width: p, height: p)
            leaf.cornerRadius = p / 2
            leaf.position = CGPoint(x: d / 2 + cos(a) * d * 0.23, y: d / 2 + sin(a) * d * 0.23)
            leaf.backgroundColor = Self.petal
            petals.addSublayer(leaf)
        }
        let core = CALayer()
        core.bounds = CGRect(x: 0, y: 0, width: d * 0.46, height: d * 0.46)
        core.cornerRadius = d * 0.23
        core.position = CGPoint(x: d / 2, y: d / 2)
        core.backgroundColor = Self.white
        body.addSublayer(core)
    }

    /// In the middle of the free space at the left end of a pill image of this height.
    func place(height: CGFloat) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.position = CGPoint(x: CaptionArt.border + CaptionArt.padding + Self.size / 2 - 1, y: height / 2)
        CATransaction.commit()
    }

    func run(_ on: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.opacity = on ? 1 : 0
        CATransaction.commit()
        guard on != running else { return }
        running = on
        for l in [glow, body, petals] { l.removeAllAnimations() }
        guard on, !PillMotion.reduced else { return }
        let turn = CABasicAnimation(keyPath: "transform.rotation.z")
        turn.fromValue = 0
        turn.toValue = -2 * CGFloat.pi
        turn.duration = 7
        turn.repeatCount = .infinity
        petals.add(turn, forKey: "turn")
        func breath(_ l: CALayer, _ key: String, _ a: CGFloat, _ b: CGFloat) {
            let x = CABasicAnimation(keyPath: key)
            x.fromValue = a
            x.toValue = b
            x.duration = 1.25
            x.autoreverses = true
            x.repeatCount = .infinity
            x.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            l.add(x, forKey: key)
        }
        breath(body, "transform.scale", 0.86, 1.1)
        breath(glow, "opacity", 0.25, 0.85)
        breath(glow, "transform.scale", 0.9, 1.25)
    }
}

/// One display: its panel, the cursor layer and the geometry that maps global points onto it.
final class OverlaySurface {
    let panel: OverlayPanel
    let displayBounds: CGRect  // global top-left points
    let cursorLayer = CALayer()
    /// The caption label, a sublayer of the cursor so it glides and squeezes with it.
    let captionLayer = CALayer()
    /// The "working" mark: the status pill with the word for it and the living mark.
    let busyLayer = CALayer()
    /// The character itself: a layer of its own, so that it can hop while the pill beside it stands still.
    let bodyLayer = CALayer()
    let eyes = CursorLife.eyeLayers()
    private(set) var captionSize: CGSize = .zero
    let scale: CGFloat

    init(displayID: CGDirectDisplayID, screen: NSScreen, image: CGImage?) {
        displayBounds = CGDisplayBounds(displayID)
        scale = screen.backingScaleFactor
        panel = OverlayPanel.make(frame: screen.frame, screen: screen)
        let view = NSView(frame: CGRect(origin: .zero, size: screen.frame.size))
        view.wantsLayer = true
        panel.contentView = view
        bodyLayer.contents = image
        bodyLayer.contentsScale = 3
        bodyLayer.frame = CGRect(origin: .zero, size: CursorArt.size)
        cursorLayer.bounds = CGRect(origin: .zero, size: CursorArt.size)
        // The anchor is the arrow tip, so `position` is where the tip is. Layer y grows upward.
        cursorLayer.anchorPoint = CGPoint(x: CursorArt.tip.x / CursorArt.size.width, y: 1 - CursorArt.tip.y / CursorArt.size.height)
        cursorLayer.opacity = 0
        for e in eyes {
            e.contentsScale = scale
            bodyLayer.addSublayer(e)
        }
        cursorLayer.addSublayer(bodyLayer)
        view.layer?.addSublayer(cursorLayer)
        captionLayer.anchorPoint = .zero
        captionLayer.contentsScale = 2  // CaptionArt renders at 2 pixels per point
        captionLayer.opacity = 0
        cursorLayer.addSublayer(captionLayer)
        buildBusy()
    }

    /// The words of the pill while the agent works out what to do.
    static let busyText = "Thinking"
    private let busyOrb = StatusOrb()
    private let captionOrb = StatusOrb()
    private var busySize: CGSize = .zero

    private func buildBusy() {
        if let (img, size) = CaptionArt.image(text: Self.busyText) {
            busyLayer.contents = img
            busySize = size
        }
        busyLayer.contentsScale = 2
        busyLayer.anchorPoint = .zero
        busyLayer.bounds = CGRect(origin: .zero, size: busySize)
        busyLayer.opacity = 0
        busyLayer.addSublayer(busyOrb.layer)
        captionLayer.addSublayer(captionOrb.layer)
        busyOrb.place(height: busySize.height)
        cursorLayer.addSublayer(busyLayer)
    }

    func setBusy(_ on: Bool) {
        let was = busyLayer.opacity > 0
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        busyLayer.opacity = on ? 1 : 0
        busyLayer.position = CaptionPlacement.origin(tip: cursorLayer.position, label: busySize, screen: displayBounds.size)
        CATransaction.commit()
        busyOrb.run(on)
        if on, !was { PillMotion.appear(busyLayer) }
        if !on, was { PillMotion.vanish(busyLayer) }
    }

    /// Puts a rendered label under the cursor (or removes it with nil).
    func setCaption(_ image: CGImage?, size: CGSize, animated: Bool) {
        let was = captionLayer.opacity > 0 && captionLayer.contents != nil
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        captionLayer.contents = image
        captionSize = image == nil ? .zero : size
        captionLayer.bounds = CGRect(origin: .zero, size: captionSize)
        captionLayer.opacity = image == nil ? 0 : 1
        captionOrb.place(height: size.height)
        placeCaption()
        CATransaction.commit()
        captionOrb.run(image != nil)
        guard animated, image != nil else { return }
        // New words in a pill that is there melt into the old ones; a new pill springs in.
        if was { PillMotion.melt(captionLayer) } else { PillMotion.appear(captionLayer) }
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
    private var blinkWork: DispatchWorkItem?
    private var hopWork: DispatchWorkItem?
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
        let image = CursorArt.image(scale: 3, eyes: false)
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
            let here = layer.presentation()?.position ?? layer.position, there = s.local(to)
            let a: CAPropertyAnimation & CAMediaTiming
            if duration > 0.1, let c = CursorMotion.bend(here, there) {
                let k = CAKeyframeAnimation(keyPath: "position")
                let way = CGMutablePath()
                way.move(to: here)
                way.addQuadCurve(to: there, control: c)
                k.path = way
                k.calculationMode = .paced
                a = k
            } else {
                let b = CABasicAnimation(keyPath: "position")
                b.fromValue = NSValue(point: here)
                b.toValue = NSValue(point: there)
                a = b
            }
            a.duration = duration
            (a as CAAnimation).timingFunction = timing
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
        keepBlinking()
    }

    /// The next blink, at no steady beat, for as long as the cursor is on screen.
    private func keepBlinking() {
        guard blinkWork == nil, !PillMotion.reduced else { return }
        let w = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.blinkWork = nil
            guard self.visible else { return }
            let times = CursorLife.twice() ? 2 : 1
            for s in self.surfaces where s.panel.isVisible { CursorLife.blink(s.eyes, times: times) }
            self.keepBlinking()
        }
        blinkWork = w
        DispatchQueue.main.asyncAfter(deadline: .now() + CursorLife.pause(), execute: w)
    }

    /// The character hops once when a question comes up, so that it is seen, and again at a steady, long
    /// interval for as long as that question stands. New words or an answer end it.
    private func keepHopping(for question: String) {
        guard visible, captionText == question, !PillMotion.reduced else { return }
        for s in surfaces where s.panel.isVisible { CursorLife.hop(s.bodyLayer) }
        let w = DispatchWorkItem { [weak self] in self?.keepHopping(for: question) }
        hopWork = w
        DispatchQueue.main.asyncAfter(deadline: .now() + CursorLife.hopEvery, execute: w)
    }

    private func ring(at p: CGPoint, radius: CGFloat, duration: Double) {
        ensureSurfaces()
        for s in surfaces where s.contains(p) && s.panel.isVisible {
            let r = CAShapeLayer()
            r.path = CGPath(ellipseIn: CGRect(x: -radius, y: -radius, width: radius * 2, height: radius * 2), transform: nil)
            r.fillColor = CursorArt.accent.copy(alpha: 0.18)
            r.strokeColor = CursorArt.accent
            r.lineWidth = 2
            // A light rim, or the deep blue is lost on a dark page.
            r.shadowColor = CGColor(gray: 1, alpha: 1)
            r.shadowOpacity = 0.9
            r.shadowRadius = 1.5
            r.shadowOffset = .zero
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
            move(from: old, to: p, duration: d, timing: Self.hand)
        }
        if durationMs > 0 { usleep(UInt32(durationMs) * 1000) }
    }

    /// Sets off gently, is quick on the way and slows down before it arrives.
    static let hand = CAMediaTimingFunction(controlPoints: 0.4, 0.05, 0.2, 1.0)

    func lead(to p: CGPoint, durationMs: Int) {
        let old = swapPosition(p) ?? Mouse.location()
        let d = Double(durationMs) / 1000
        DispatchQueue.main.async { [self] in
            move(from: old, to: p, duration: max(d, 0.01), timing: Self.hand)
            DispatchQueue.main.asyncAfter(deadline: .now() + d) { [weak self] in self?.ring(at: p, radius: 12, duration: 0.4) }
        }
    }

    func sweep(at p: CGPoint, dx: Int, dy: Int) {
        _ = swapPosition(p)
        let far: CGFloat = 44
        let by = CGPoint(x: dx == 0 ? 0 : (dx > 0 ? far : -far), y: dy == 0 ? 0 : (dy > 0 ? far : -far))
        DispatchQueue.main.async { [self] in
            for s in surfaces where s.panel.isVisible {
                let home = s.local(p), out = s.local(CGPoint(x: p.x + by.x, y: p.y + by.y))
                let k = CAKeyframeAnimation(keyPath: "position")
                k.values = [home, out, home].map { NSValue(point: $0) }
                k.keyTimes = [0, 0.45, 1]
                k.duration = 0.55
                k.timingFunctions = [CAMediaTimingFunction(name: .easeOut), CAMediaTimingFunction(name: .easeInEaseOut)]
                s.cursorLayer.add(k, forKey: "move")
            }
        }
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
            hopWork?.cancel()
            hopWork = nil
            if text.hasSuffix("?") { keepHopping(for: text) }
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
                // Words that came while the mark was up keep the time they were given.
                if marked, captionText == nil { scheduleFade(600) }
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
