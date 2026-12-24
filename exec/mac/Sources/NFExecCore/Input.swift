import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Synthetic keyboard and mouse input through CGEvent. Needs Accessibility (post events).
enum Keyboard {
    static let keyCodes: [String: CGKeyCode] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13,
        "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25,
        "7": 26, "-": 27, "8": 28, "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35, "l": 37, "j": 38,
        "'": 39, "k": 40, ";": 41, "\\": 42, ",": 43, "/": 44, "n": 45, "m": 46, ".": 47, "`": 50,
        "return": 36, "enter": 36, "tab": 48, "space": 49, "backspace": 51, "delete": 51, "escape": 53, "esc": 53,
        "forwarddelete": 117, "home": 115, "end": 119, "pageup": 116, "pagedown": 121,
        "left": 123, "right": 124, "down": 125, "up": 126,
        "f1": 122, "f2": 120, "f3": 99, "f4": 118, "f5": 96, "f6": 97, "f7": 98, "f8": 100, "f9": 101, "f10": 109,
        "f11": 103, "f12": 111, "f13": 105, "f14": 107, "f15": 113, "f16": 106, "f17": 64, "f18": 79, "f19": 80, "f20": 90,
    ]

    static let aliases: [String: String] = [
        "plus": "=", "minus": "-", "equals": "=", "comma": ",", "period": ".", "dot": ".", "slash": "/",
        "backslash": "\\", "semicolon": ";", "quote": "'", "grave": "`", "backtick": "`", "lbracket": "[", "rbracket": "]",
        "arrowleft": "left", "arrowright": "right", "arrowup": "up", "arrowdown": "down",
        "pgup": "pageup", "pgdn": "pagedown", "pagedn": "pagedown", "bksp": "backspace", "del": "forwarddelete",
        "ret": "return", "spacebar": "space",
    ]

    static let modifierNames: [String: CGEventFlags] = [
        "cmd": .maskCommand, "command": .maskCommand, "meta": .maskCommand, "super": .maskCommand, "win": .maskCommand,
        "ctrl": .maskControl, "control": .maskControl, "ctl": .maskControl,
        "alt": .maskAlternate, "option": .maskAlternate, "opt": .maskAlternate,
        "shift": .maskShift, "fn": .maskSecondaryFn,
    ]

    struct Chord: Equatable {
        var flags: CGEventFlags
        var keyCode: CGKeyCode
        var key: String
    }

    static func parse(chord raw: String) throws -> Chord {
        var text = raw.trimmingCharacters(in: .whitespaces).lowercased()
        let glyphs: [Character: String] = ["\u{2318}": "cmd+", "\u{2303}": "ctrl+", "\u{2325}": "alt+", "\u{21E7}": "shift+"]
        for (g, w) in glyphs { text = text.replacingOccurrences(of: String(g), with: w) }
        if text.hasSuffix("+") && !text.hasSuffix("++") && text.count > 1 { text = String(text.dropLast()) + "+plus" }
        if text.hasSuffix("++") { text = String(text.dropLast(2)) + "+plus" }
        var parts = text.replacingOccurrences(of: " ", with: "+").split(separator: "+", omittingEmptySubsequences: true).map(String.init)
        if parts.count == 1, parts[0].contains("-"), parts[0].count > 1, keyCodes[parts[0]] == nil {
            parts = parts[0].split(separator: "-").map(String.init)
        }
        guard !parts.isEmpty else { throw ToolFailure(.failed, "empty key chord") }
        var flags: CGEventFlags = []
        var key: String?
        for p in parts {
            if let m = modifierNames[p] { flags.insert(m); continue }
            if key != nil { throw ToolFailure(.failed, "chord '\(raw)' has more than one non-modifier key") }
            key = aliases[p] ?? p
        }
        guard let k = key else { throw ToolFailure(.failed, "chord '\(raw)' has no key, only modifiers") }
        guard let code = keyCodes[k] else { throw ToolFailure(.failed, "unknown key '\(k)' in chord '\(raw)'") }
        return Chord(flags: flags, keyCode: code, key: k)
    }

    static func requirePostAccess() throws {
        try InputSystem.requireAccess()
    }

    /// Presses the chord. With `holdMs` the key stays down that long; it is always released before returning.
    static func press(chord: String, holdMs: Int = 0) throws {
        try requirePostAccess()
        let c = try parse(chord: chord)
        InputSystem.withSession { s in Gesture.key(s, code: c.keyCode, flags: c.flags, holdMs: holdMs) }
    }

    /// The two events that type a piece of text. A new event takes over whatever modifiers the
    /// system thinks are held, and text with cmd on it is a shortcut: here none is.
    static func textEvents(_ chars: [UniChar], source: CGEventSource?) -> [CGEvent] {
        [true, false].compactMap { down in
            let e = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down)
            chars.withUnsafeBufferPointer { p in
                e?.keyboardSetUnicodeString(stringLength: p.count, unicodeString: p.baseAddress)
            }
            e?.flags = []
            return e
        }
    }

    /// Types arbitrary Unicode text, layout independent, in small chunks.
    static func type(_ text: String) throws {
        try requirePostAccess()
        let src = CGEventSource(stateID: .hidSystemState)
        var buffer: [UniChar] = []
        func flush() {
            guard !buffer.isEmpty else { return }
            for e in textEvents(buffer, source: src) { e.post(tap: .cghidEventTap) }
            buffer.removeAll()
            usleep(4_000)
        }
        for ch in text {
            if ch == "\n" { flush(); try press(chord: "return"); continue }
            if ch == "\t" { flush(); try press(chord: "tab"); continue }
            buffer.append(contentsOf: Array(String(ch).utf16))
            if buffer.count >= 18 { flush() }
        }
        flush()
    }

    /// Media keys (play/pause, next, previous) as HID system-defined events.
    static func mediaKey(_ keyType: Int32) {
        func post(down: Bool) {
            let flags = NSEvent.ModifierFlags(rawValue: down ? 0xA00 : 0xB00)
            let data1 = Int((keyType << 16) | ((down ? 0xA : 0xB) << 8))
            let ev = NSEvent.otherEvent(with: .systemDefined, location: .zero, modifierFlags: flags, timestamp: 0,
                                        windowNumber: 0, context: nil, subtype: 8, data1: data1, data2: -1)
            ev?.cgEvent?.post(tap: .cghidEventTap)
        }
        post(down: true)
        post(down: false)
    }
}

enum Mouse {
    static func location() -> CGPoint { CGEvent(source: nil)?.location ?? .zero }

    /// Clicks at `p`. The route (accessibility, per-process or HID with restore) is chosen by `InputSystem`.
    @discardableResult
    static func click(at p: CGPoint, button: String = "left", count: Int = 1, flags: CGEventFlags = [], holdMs: Int = 0,
                      forceRoute: InputRoute? = nil) throws -> RouteReport {
        try Keyboard.requirePostAccess()
        return InputSystem.withPointerSession(firstPoint: p, forceRoute: forceRoute) { s in
            Gesture.click(s, at: p, button: MouseButton(name: button), count: count, flags: flags, holdMs: holdMs)
        }
    }

    @discardableResult
    static func move(to p: CGPoint, flags: CGEventFlags = [], holdMs: Int = 0) throws -> RouteReport {
        try Keyboard.requirePostAccess()
        // With the agent cursor the glide has already brought the cursor to `p`: hovering needs no run-up.
        let from = AgentCursor.shared.config.enabled ? p : location()
        return InputSystem.withPointerSession(firstPoint: p) { s in Gesture.move(s, from: from, to: p, flags: flags, holdMs: holdMs) }
    }

    @discardableResult
    static func drag(from: CGPoint, to: CGPoint, path: [CGPoint], button: String, flags: CGEventFlags, durationMs: Int, holdMs: Int) throws -> RouteReport {
        try Keyboard.requirePostAccess()
        return InputSystem.withPointerSession(firstPoint: from, long: true) { s in
            Gesture.drag(s, from: from, to: to, path: path, button: MouseButton(name: button), flags: flags, durationMs: durationMs, holdMs: holdMs)
        }
    }

    /// Scroll in pixels: positive dy scrolls content up (wheel down), like a trackpad swipe.
    @discardableResult
    static func scroll(dx: Int, dy: Int, at p: CGPoint?, forceRoute: InputRoute? = nil) throws -> RouteReport {
        try Keyboard.requirePostAccess()
        // A per-process wheel event needs a position; with no target it goes where the cursor (or pointer) is.
        let q = p ?? (AgentCursor.shared.config.enabled ? AgentCursor.shared.startPoint() : nil)
        return InputSystem.withPointerSession(firstPoint: q ?? location(), forceRoute: forceRoute) { s in Gesture.scroll(s, dx: dx, dy: dy, at: q) }
    }
}
