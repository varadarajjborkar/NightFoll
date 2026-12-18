import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ImageIO
import MCP
import ScreenCaptureKit
import UniformTypeIdentifiers

/// Element refs handed out by ui_tree, valid until the next ui_tree call.
final class ElementStore: @unchecked Sendable {
    static let shared = ElementStore()
    private let lock = NSLock()
    private var elements: [String: AXUIElement] = [:]
    private var next = 1

    func reset() { lock.lock(); elements = [:]; next = 1; lock.unlock() }

    func add(_ el: AXUIElement) -> String {
        lock.lock(); defer { lock.unlock() }
        let ref = "e\(next)"
        next += 1
        elements[ref] = el
        return ref
    }

    func get(_ ref: String) -> AXUIElement? {
        lock.lock(); defer { lock.unlock() }
        return elements[ref]
    }
}

enum UITree {
    static let attrs: [CFString] = [
        kAXRoleAttribute as CFString, kAXTitleAttribute as CFString, kAXDescriptionAttribute as CFString,
        kAXValueAttribute as CFString, kAXPositionAttribute as CFString, kAXSizeAttribute as CFString,
        kAXEnabledAttribute as CFString, kAXFocusedAttribute as CFString, kAXChildrenAttribute as CFString,
        kAXSelectedAttribute as CFString, kAXRoleDescriptionAttribute as CFString, kAXPlaceholderValueAttribute as CFString,
    ]

    /// Layout-only roles that are skipped (their children are still walked) when they carry no label.
    static let passive: Set<String> = ["AXGroup", "AXUnknown", "AXSplitGroup", "AXLayoutArea", "AXLayoutItem", "AXScrollArea", "AXList", "AXOutline", "AXRow", "AXColumn", "AXCell", "AXSplitter"]

    struct Node {
        var role: String, label: String, value: String, frame: CGRect?
        var enabled: Bool, focused: Bool, selected: Bool
        var children: [AXUIElement]
    }

    static func read(_ el: AXUIElement) -> Node {
        var vals: CFArray?
        let st = AXUIElementCopyMultipleAttributeValues(el, attrs as CFArray, [], &vals)
        var role = "", title = "", desc = "", value = "", ph = ""
        var pos: CGPoint?, size: CGSize?
        var enabled = true, focused = false, selected = false
        var children: [AXUIElement] = []
        if st == .success, let arr = vals as? [Any], arr.count == attrs.count {
            func s(_ i: Int) -> String? { arr[i] as? String }
            role = s(0) ?? ""
            title = s(1) ?? ""
            desc = s(2) ?? ""
            if let v = arr[3] as? String { value = v } else if let n = arr[3] as? NSNumber { value = n.stringValue }
            let cf = arr[4] as CFTypeRef
            if CFGetTypeID(cf) == AXValueGetTypeID() { var p = CGPoint.zero; if AXValueGetValue(cf as! AXValue, .cgPoint, &p) { pos = p } }
            let cs = arr[5] as CFTypeRef
            if CFGetTypeID(cs) == AXValueGetTypeID() { var z = CGSize.zero; if AXValueGetValue(cs as! AXValue, .cgSize, &z) { size = z } }
            enabled = (arr[6] as? NSNumber)?.boolValue ?? true
            focused = (arr[7] as? NSNumber)?.boolValue ?? false
            children = (arr[8] as? [AXUIElement]) ?? []
            selected = (arr[9] as? NSNumber)?.boolValue ?? false
            ph = s(11) ?? ""
        }
        let label = !title.isEmpty ? title : (!desc.isEmpty ? desc : ph)
        let frame = (pos != nil && size != nil) ? CGRect(origin: pos!, size: size!) : nil
        return Node(role: role, label: label, value: value, frame: frame, enabled: enabled, focused: focused, selected: selected, children: children)
    }

    static func clip(_ s: String, _ n: Int) -> String {
        let one = s.replacingOccurrences(of: "\n", with: " ")
        return one.count > n ? String(one.prefix(n)) + "..." : one
    }

    static func build(root: AXUIElement, maxDepth: Int, maxNodes: Int) -> (text: String, count: Int, truncated: Bool) {
        var lines: [String] = []
        var count = 0
        var truncated = false
        func walk(_ el: AXUIElement, depth: Int, indent: Int) {
            if count >= maxNodes { truncated = true; return }
            let n = read(el)
            let role = n.role.hasPrefix("AX") ? String(n.role.dropFirst(2)) : n.role
            let hasText = !n.label.isEmpty || !n.value.isEmpty
            let show = !(passive.contains(n.role) && !hasText)
            var nextIndent = indent
            if show {
                let ref = ElementStore.shared.add(el)
                var line = String(repeating: " ", count: indent) + "\(ref) \(role)"
                if !n.label.isEmpty { line += " \"\(clip(n.label, 70))\"" }
                if !n.value.isEmpty, n.value != n.label { line += " =\"\(clip(n.value, 50))\"" }
                if let f = n.frame { line += " @\(Int(f.minX)),\(Int(f.minY)),\(Int(f.width)),\(Int(f.height))" }
                var flags: [String] = []
                if !n.enabled { flags.append("disabled") }
                if n.focused { flags.append("focused") }
                if n.selected { flags.append("selected") }
                if !flags.isEmpty { line += " [\(flags.joined(separator: ","))]" }
                lines.append(line)
                count += 1
                nextIndent += 1
            }
            if depth >= maxDepth { if !n.children.isEmpty { truncated = true }; return }
            for c in n.children { walk(c, depth: depth + 1, indent: nextIndent) }
        }
        walk(root, depth: 0, indent: 0)
        return (lines.joined(separator: "\n"), count, truncated)
    }
}

extension ToolRegistry {
    func registerUI() {
        register("ui_tree") { args in
            try AX.requireTrusted("reading the accessibility tree")
            let maxDepth = max(1, min(40, args.int("max_depth") ?? 12))
            let maxNodes = max(1, min(3000, args.int("max_nodes") ?? 400))
            guard let front = NSWorkspace.shared.frontmostApplication else { throw ToolFailure(.notFound, "no frontmost application") }
            guard let win = AX.focusedWindow(of: front.processIdentifier) else {
                throw ToolFailure(.notFound, "\(front.localizedName ?? "the front app") has no open window")
            }
            ElementStore.shared.reset()
            let built = UITree.build(root: win, maxDepth: maxDepth, maxNodes: maxNodes)
            let appName = front.localizedName ?? "?"
            let title = AX.string(win, kAXTitleAttribute) ?? ""
            return ToolOutput("\(built.count) elements in \(appName)\(title.isEmpty ? "" : ": \(title)").",
                              ["app": .string(appName), "window": .string(title), "nodes": .int(built.count),
                               "truncated": .bool(built.truncated), "tree": .string(built.text)])
        }

        register("ui_click") { args in
            let button = args.string("button") ?? "left"
            let count = max(1, min(3, args.int("count") ?? 1))
            if args.dry {
                guard args.string("ref") != nil || (args.double("x") != nil && args.double("y") != nil) else {
                    throw ToolFailure(.failed, "ui_click needs a ref or both x and y")
                }
                return args.wouldDo("\(button) click\(count > 1 ? " x\(count)" : "") on \(args.string("ref") ?? "a point")", ["accessibility": .bool(AXIsProcessTrusted())])
            }
            if let ref = args.string("ref") {
                try AX.requireTrusted("clicking an element")
                guard let el = ElementStore.shared.get(ref) else {
                    throw ToolFailure(.notFound, "unknown element ref '\(ref)'; call ui_tree again, refs expire on each ui_tree")
                }
                let frame = AX.frame(el)
                if button == "left", count == 1 {
                    var names: CFArray?
                    AXUIElementCopyActionNames(el, &names)
                    let actions = (names as? [String]) ?? []
                    if actions.contains(kAXPressAction as String), AXUIElementPerformAction(el, kAXPressAction as CFString) == .success {
                        return ToolOutput("Clicked \(ref).", ["ref": .string(ref), "route": .string("AXPress")])
                    }
                }
                if button == "right" {
                    if AXUIElementPerformAction(el, "AXShowMenu" as CFString) == .success {
                        return ToolOutput("Opened the context menu of \(ref).", ["ref": .string(ref), "route": .string("AXShowMenu")])
                    }
                }
                guard let f = frame, f.width > 0 else { throw ToolFailure(.failed, "element \(ref) is not on screen") }
                let p = CGPoint(x: f.midX, y: f.midY)
                try Mouse.click(at: p, button: button, count: count)
                return ToolOutput("Clicked \(ref) at \(Int(p.x)),\(Int(p.y)).", ["ref": .string(ref), "route": .string("cgevent"), "x": .int(Int(p.x)), "y": .int(Int(p.y))])
            }
            guard let x = args.double("x"), let y = args.double("y") else {
                throw ToolFailure(.failed, "ui_click needs a ref or both x and y")
            }
            try Mouse.click(at: CGPoint(x: x, y: y), button: button, count: count)
            return ToolOutput("Clicked at \(Int(x)),\(Int(y)).", ["x": .int(Int(x)), "y": .int(Int(y)), "route": .string("cgevent")])
        }

        register("ui_type") { args in
            guard let text = args.string("text") else { throw ToolFailure(.failed, "missing argument: text") }
            if args.dry { return args.wouldDo("type \(text.count) characters", ["accessibility": .bool(AXIsProcessTrusted())]) }
            try AX.requireTrusted("typing")
            if let ref = args.string("ref") {
                guard let el = ElementStore.shared.get(ref) else {
                    throw ToolFailure(.notFound, "unknown element ref '\(ref)'; call ui_tree again, refs expire on each ui_tree")
                }
                AXUIElementSetAttributeValue(el, kAXFocusedAttribute as CFString, kCFBooleanTrue)
                usleep(40_000)
            }
            try Keyboard.type(text)
            return ToolOutput("Typed \(text.count) characters.", ["characters": .int(text.count)])
        }

        register("ui_key") { args in
            let chord = try args.requireString("chord")
            let parsed = try Keyboard.parse(chord: chord)
            if args.dry { return args.wouldDo("press \(chord)", ["key": .string(parsed.key), "key_code": .int(Int(parsed.keyCode)), "accessibility": .bool(AXIsProcessTrusted())]) }
            try Keyboard.press(chord: chord)
            return ToolOutput("Pressed \(chord).", ["chord": .string(chord)])
        }

        register("ui_scroll") { args in
            func pixels(_ n: Int) -> Int { abs(n) < 50 ? n * 40 : n }
            let dx = pixels(args.int("dx") ?? 0), dy = pixels(args.int("dy") ?? 0)
            guard dx != 0 || dy != 0 else { throw ToolFailure(.failed, "ui_scroll needs a non-zero dx or dy") }
            if args.dry { return args.wouldDo("scroll by \(dx),\(dy) pixels", ["dx": .int(dx), "dy": .int(dy), "accessibility": .bool(AXIsProcessTrusted())]) }
            try Keyboard.requirePostAccess()
            var at: CGPoint?
            if let ref = args.string("ref") {
                guard let el = ElementStore.shared.get(ref) else {
                    throw ToolFailure(.notFound, "unknown element ref '\(ref)'; call ui_tree again, refs expire on each ui_tree")
                }
                if let f = AX.frame(el) { at = CGPoint(x: f.midX, y: f.midY) }
            }
            try Mouse.scroll(dx: dx, dy: dy, at: at)
            return ToolOutput("Scrolled by \(dx),\(dy) pixels.", ["dx": .int(dx), "dy": .int(dy)])
        }

        register("screen_capture") { args in
            let target = args.string("target") ?? "window"
            let maxSide = max(256, min(4096, args.int("max_side") ?? 1280))
            guard CGPreflightScreenCaptureAccess() else {
                throw ToolFailure.denied(.screenRecording, "screen capture needs Screen Recording permission")
            }
            let shot = try await ScreenGrab.capture(window: target == "window", maxSide: maxSide)
            return ToolOutput("Captured the \(shot.kind) (\(shot.pixelWidth)x\(shot.pixelHeight) px).",
                              ["kind": .string(shot.kind), "image_width": .int(shot.pixelWidth), "image_height": .int(shot.pixelHeight),
                               "region": .object(["x": .double(shot.region.minX), "y": .double(shot.region.minY),
                                                  "width": .double(shot.region.width), "height": .double(shot.region.height)]),
                               "scale": .double(shot.scale), "app": .string(shot.app)],
                              images: [ToolImage(data: shot.jpeg, mimeType: "image/jpeg")])
        }
    }
}

enum ScreenGrab {
    struct Shot { var jpeg: Data; var pixelWidth: Int; var pixelHeight: Int; var region: CGRect; var scale: Double; var kind: String; var app: String }

    static func capture(window: Bool, maxSide: Int) async throws -> Shot {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier
        let frontName = NSWorkspace.shared.frontmostApplication?.localizedName ?? ""
        var filter: SCContentFilter
        var region: CGRect
        var kind = "screen"
        if window, let w = content.windows
            .filter({ $0.owningApplication?.processID == frontPID && $0.windowLayer == 0 && $0.isOnScreen && $0.frame.width > 80 })
            .max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) {
            filter = SCContentFilter(desktopIndependentWindow: w)
            region = w.frame
            kind = "window"
        } else {
            guard let d = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first else {
                throw ToolFailure(.notFound, "no display to capture")
            }
            filter = SCContentFilter(display: d, excludingWindows: [])
            region = CGRect(x: d.frame.minX, y: d.frame.minY, width: CGFloat(d.width), height: CGFloat(d.height))
        }
        let longest = max(region.width, region.height)
        let scale = min(1.0, Double(maxSide) / Double(longest))
        let cfg = SCStreamConfiguration()
        cfg.width = max(1, Int((region.width * scale).rounded()))
        cfg.height = max(1, Int((region.height * scale).rounded()))
        cfg.showsCursor = false
        cfg.capturesAudio = false
        let image: CGImage
        do {
            image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
        } catch {
            throw ToolFailure(.failed, "capture failed: \(error.localizedDescription)")
        }
        let data = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil) else {
            throw ToolFailure(.failed, "cannot encode the image")
        }
        CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { throw ToolFailure(.failed, "cannot encode the image") }
        return Shot(jpeg: data as Data, pixelWidth: image.width, pixelHeight: image.height, region: region, scale: scale, kind: kind, app: frontName)
    }
}
