import ApplicationServices
import CoreGraphics
import Foundation

/// Safety floor, secure-field guard (docs/design/safety-floor.md, rule 1).
///
/// Typing into a password field is refused unless the agent says, out of band, that the user's
/// request asked to enter a password. The agent sends that as MCP `_meta` (`nightfoll/allow_secure`),
/// not as a tool argument, so spec/tools.json and the planner prompt are unchanged. The typed text
/// is never read, logged or put in a result here.
enum SecureField {
    static let metaKey = "nightfoll/allow_secure"
    static let reasonCode = "floor.secure_field"

    /// A secure text field is role AXTextField with subrole AXSecureTextField (some toolkits report
    /// the role itself).
    static func isSecure(role: String?, subrole: String?) -> Bool {
        role == "AXSecureTextField" || subrole == "AXSecureTextField"
    }

    static func isSecure(_ el: AXUIElement) -> Bool {
        isSecure(role: AX.string(el, kAXRoleAttribute), subrole: AX.string(el, kAXSubroleAttribute))
    }

    /// The system-wide focused element, or nil when it cannot be read.
    static func focusedElement() -> AXUIElement? {
        let sys = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(sys, 1)
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(sys, kAXFocusedUIElementAttribute as CFString, &ref) == .success,
              let r = ref, CFGetTypeID(r) == AXUIElementGetTypeID() else { return nil }
        return (r as! AXUIElement)
    }

    static func refusal() -> ToolFailure {
        ToolFailure(.permissionDenied, "\(reasonCode): the focused field is a password field",
                    extra: ["reason_code": .string(reasonCode)])
    }

    /// Throws the refusal when typing is not allowed and the target (the given element, or the
    /// focused one) is a secure field. An unreadable focus does not block.
    static func guardTyping(element: AXUIElement?, allowed: Bool) throws {
        if allowed { return }
        guard let el = element ?? focusedElement() else { return }
        if isSecure(el) { throw refusal() }
    }

    /// Whether this chord types a character (a letter, digit, punctuation or space, with at most
    /// Shift held), as opposed to a shortcut or a control key.
    static func typesCharacter(_ chord: Keyboard.Chord) -> Bool {
        let blocking: CGEventFlags = [.maskCommand, .maskControl, .maskAlternate, .maskSecondaryFn]
        guard chord.flags.intersection(blocking).isEmpty else { return false }
        return chord.key.count == 1 || chord.key == "space"
    }
}
