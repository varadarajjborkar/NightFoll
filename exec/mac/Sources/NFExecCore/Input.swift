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
        guard AXIsProcessTrusted() || CGPreflightPostEventAccess() else {
            throw ToolFailure.denied(.accessibility, "sending keys and mouse events needs Accessibility permission")
        }
    }

    static func press(chord: String) throws {
        try requirePostAccess()
        let c = try parse(chord: chord)
        let src = CGEventSource(stateID: .hidSystemState)
        let down = CGEvent(keyboardEventSource: src, virtualKey: c.keyCode, keyDown: true)
        let up = CGEvent(keyboardEventSource: src, virtualKey: c.keyCode, keyDown: false)
        down?.flags = c.flags
        up?.flags = c.flags
        down?.post(tap: .cghidEventTap)
        usleep(8_000)
        up?.post(tap: .cghidEventTap)
    }

    /// Types arbitrary Unicode text, layout independent, in small chunks.
    static func type(_ text: String) throws {
        try requirePostAccess()
        let src = CGEventSource(stateID: .hidSystemState)
        var buffer: [UniChar] = []
        func flush() {
            guard !buffer.isEmpty else { return }
            let d = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true)
            let u = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false)
            buffer.withUnsafeBufferPointer { p in
                d?.keyboardSetUnicodeString(stringLength: p.count, unicodeString: p.baseAddress)
                u?.keyboardSetUnicodeString(stringLength: p.count, unicodeString: p.baseAddress)
            }
            d?.post(tap: .cghidEventTap)
            u?.post(tap: .cghidEventTap)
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

    static func click(at p: CGPoint, button: String = "left", count: Int = 1) throws {
        try Keyboard.requirePostAccess()
        let (downType, upType, cgButton): (CGEventType, CGEventType, CGMouseButton) = {
            switch button {
            case "right": return (.rightMouseDown, .rightMouseUp, .right)
            case "middle": return (.otherMouseDown, .otherMouseUp, .center)
            default: return (.leftMouseDown, .leftMouseUp, .left)
            }
        }()
        let src = CGEventSource(stateID: .hidSystemState)
        CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
        usleep(15_000)
        for i in 1...max(1, min(3, count)) {
            let d = CGEvent(mouseEventSource: src, mouseType: downType, mouseCursorPosition: p, mouseButton: cgButton)
            let u = CGEvent(mouseEventSource: src, mouseType: upType, mouseCursorPosition: p, mouseButton: cgButton)
            d?.setIntegerValueField(.mouseEventClickState, value: Int64(i))
            u?.setIntegerValueField(.mouseEventClickState, value: Int64(i))
            d?.post(tap: .cghidEventTap)
            usleep(8_000)
            u?.post(tap: .cghidEventTap)
            usleep(20_000)
        }
    }

    /// Scroll in pixels: positive dy scrolls content up (wheel down), like a trackpad swipe.
    static func scroll(dx: Int, dy: Int, at p: CGPoint?) throws {
        try Keyboard.requirePostAccess()
        let src = CGEventSource(stateID: .hidSystemState)
        if let p {
            CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
            usleep(15_000)
        }
        let ev = CGEvent(scrollWheelEvent2Source: src, units: .pixel, wheelCount: 2, wheel1: Int32(-dy), wheel2: Int32(-dx), wheel3: 0)
        ev?.post(tap: .cghidEventTap)
    }
}
