import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// Safety floor rule 1 (secure-field guard). Nothing here reads the real focus or posts input.
final class SecureFieldTests: XCTestCase {
    func testSecureRoleAndSubrole() {
        XCTAssertTrue(SecureField.isSecure(role: "AXTextField", subrole: "AXSecureTextField"))
        XCTAssertTrue(SecureField.isSecure(role: "AXSecureTextField", subrole: nil))
        XCTAssertFalse(SecureField.isSecure(role: "AXTextField", subrole: nil))
        XCTAssertFalse(SecureField.isSecure(role: "AXTextArea", subrole: "AXSearchField"))
        XCTAssertFalse(SecureField.isSecure(role: nil, subrole: nil))
    }

    func testRefusalCarriesTheReasonCodeAndNoText() {
        let f = SecureField.refusal()
        XCTAssertEqual(f.code, .permissionDenied)
        XCTAssertTrue(f.message.hasPrefix("floor.secure_field:"))
        XCTAssertEqual(f.extra["reason_code"]?.stringValue, "floor.secure_field")
    }

    func testAllowedTypingNeverLooksAtTheFocus() throws {
        // allowed: returns without any accessibility call, so it is safe to run anywhere
        XCTAssertNoThrow(try SecureField.guardTyping(element: nil, allowed: true))
    }

    func testOnlyPlainCharacterChordsAreGuarded() throws {
        for c in ["a", "7", "shift+a", "space", ";"] {
            XCTAssertTrue(SecureField.typesCharacter(try Keyboard.parse(chord: c)), c)
        }
        for c in ["cmd+a", "ctrl+c", "return", "tab", "escape", "left", "f5", "alt+x", "cmd+shift+4"] {
            XCTAssertFalse(SecureField.typesCharacter(try Keyboard.parse(chord: c)), c)
        }
    }

    func testMetaFlagReachesTheTool() async throws {
        let json = """
        {"name":"ui_type","arguments":{"text":"x"},"_meta":{"nightfoll/allow_secure":true}}
        """.data(using: .utf8)!
        let p = try JSONDecoder().decode(CallTool.Parameters.self, from: json)
        XCTAssertEqual(p._meta?[SecureField.metaKey]?.boolValue, true)
        let none = try JSONDecoder().decode(CallTool.Parameters.self, from: #"{"name":"ui_type","arguments":{"text":"x"}}"#.data(using: .utf8)!)
        XCTAssertNil(none._meta?[SecureField.metaKey])
    }

    func testArgsDefaultToNotAllowed() {
        XCTAssertFalse(Args([:]).allowSecure)
        XCTAssertTrue(Args([:], allowSecure: true).allowSecure)
    }

    func testDryRunTypingStillReportsWithoutTouchingTheFocus() async {
        let r = TestEnv.registry(dry: true)
        let out = await TestEnv.call(r, "ui_type", ["text": .string("hello")])
        XCTAssertEqual(out["ok"]?.boolValue, true)
        XCTAssertEqual(out["dry_run"]?.boolValue, true)
    }
}
