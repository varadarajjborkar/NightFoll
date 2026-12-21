import Foundation
import MCP
import XCTest
@testable import NFExecCore

final class SpecTests: XCTestCase {
    func testEmbeddedSpecMatchesRepoSpec() throws {
        let repo = try TestEnv.specJSON()
        let embedded = try JSONDecoder().decode([String: Value].self, from: Data(SpecData.json.utf8))
        XCTAssertEqual(repo, embedded, "SpecData.swift is stale: run exec/mac/scripts/gen_spec.py")
    }

    func testToolsListEqualsSpecExactly() throws {
        let specTools = try TestEnv.macSpecTools()
        let listed = TestEnv.registry().listTools()
        XCTAssertEqual(listed.count, specTools.count)
        for (spec, tool) in zip(specTools, listed) {
            let o = try XCTUnwrap(spec.objectValue)
            XCTAssertEqual(tool.name, o["name"]?.stringValue)
            XCTAssertEqual(tool.description, o["description"]?.stringValue, tool.name)
            XCTAssertEqual(tool.inputSchema, o["input_schema"], "schema differs for \(tool.name)")
            XCTAssertEqual(tool._meta?["risk"]?.stringValue, o["risk"]?.stringValue, tool.name)
            XCTAssertEqual(tool._meta?["idempotent"]?.boolValue, o["idempotent"]?.boolValue, tool.name)
            XCTAssertEqual(tool._meta?["platforms"], o["platforms"], tool.name)
            XCTAssertEqual(tool.annotations.destructiveHint, o["risk"]?.stringValue == "confirm", tool.name)
        }
    }

    func testEveryMacOSToolIsImplemented() throws {
        let repo = try TestEnv.specJSON()
        let reg = TestEnv.registry()
        for t in repo["tools"]?.arrayValue ?? [] {
            guard let o = t.objectValue, let name = o["name"]?.stringValue else { continue }
            if (o["platforms"]?.arrayValue ?? []).contains(.string("macos")) {
                XCTAssertTrue(reg.implemented.contains(name), "\(name) is not implemented")
            }
        }
    }

    func testResultShapeAndErrorCodes() async throws {
        let repo = try TestEnv.specJSON()
        let codes = Set((repo["error_codes"]?.arrayValue ?? []).compactMap(\.stringValue))
        let reg = TestEnv.registry()
        let cases: [(String, [String: Value])] = [
            ("nope_tool", [:]), ("app_open", [:]), ("audio_set_volume", ["percent": .int(500)]),
            ("audio_set_volume", ["percent": .string("loud")]), ("system_toggle", ["feature": .string("lasers"), "enabled": .bool(true)]),
            ("app_open", ["app": .string("zzzz-no-such-app-zzzz")]), ("settings_open", ["pane": .string("zzzz")]),
            ("audio_get_volume", ["bogus": .int(1)]),
        ]
        for (name, args) in cases {
            let r = await TestEnv.call(reg, name, args)
            XCTAssertEqual(r["ok"]?.boolValue, false, "\(name) \(args)")
            XCTAssertNotNil(r["summary"]?.stringValue)
            let code = r["error"]?.objectValue?["code"]?.stringValue ?? ""
            XCTAssertTrue(codes.contains(code), "\(name): bad error code \(code)")
            XCTAssertNotNil(r["error"]?.objectValue?["message"]?.stringValue)
        }
    }

    func testSpecVersionAndNewContract() throws {
        let repo = try TestEnv.specJSON()
        XCTAssertEqual(repo["version"]?.stringValue, "0.6.0")
        XCTAssertEqual(Spec.version, "0.6.0")
        // the file lists the four phone-only tools too; the Mac keeps the 57 it implements
        XCTAssertEqual(repo["tools"]?.arrayValue?.count, 61)
        XCTAssertEqual(Spec.tools.count, 57)
        XCTAssertFalse(Spec.tools.contains { $0.name == "ui_swipe" })
        XCTAssertNotNil(repo["result_shape"]?.objectValue?["dry_run"])
    }

    func testNewToolsAndDefaultsInDryRun() async throws {
        let reg = TestEnv.registry()
        let pane = await TestEnv.call(reg, "settings_open")
        XCTAssertEqual(pane["ok"]?.boolValue, true)
        XCTAssertEqual(pane["pane"]?.stringValue, "general")
        XCTAssertEqual(pane["dry_run"]?.boolValue, true)

        let dark = await TestEnv.call(reg, "display_get_dark_mode")
        XCTAssertEqual(dark["ok"]?.boolValue, true)
        XCTAssertNotNil(dark["dark_mode"]?.boolValue)

        let all = await TestEnv.call(reg, "system_get_toggle")
        XCTAssertEqual(all["ok"]?.boolValue, true)
        XCTAssertEqual(Set(all["toggles"]?.objectValue?.keys.map { $0 } ?? []), Set(ToggleState.features))

        let bad = await TestEnv.call(reg, "system_get_toggle", ["feature": .string("lasers")])
        XCTAssertEqual(bad["ok"]?.boolValue, false)

        let both = await TestEnv.call(reg, "browser_tab_switch", ["index": .int(1), "relative": .string("next")])
        XCTAssertEqual(both["ok"]?.boolValue, false)
        let badRel = await TestEnv.call(reg, "browser_tab_switch", ["relative": .string("sideways")])
        XCTAssertEqual(badRel["ok"]?.boolValue, false)

        let live = TestEnv.registry(dry: false)
        let r = await TestEnv.call(live, "display_get_dark_mode")
        XCTAssertNil(r["dry_run"], "dry_run only appears in dry-run mode")
    }

    func testPermissionDeniedNamesThePermission() async throws {
        let reg = TestEnv.registry(dry: false)
        if !PermissionProbe.accessibility {
            let r = await TestEnv.call(reg, "ui_tree")
            XCTAssertEqual(r["error"]?.objectValue?["code"]?.stringValue, "permission_denied")
            XCTAssertEqual(r["error"]?.objectValue?["permission"]?.stringValue, "accessibility")
        }
        if !PermissionProbe.screenRecording {
            let r = await TestEnv.call(reg, "screen_capture")
            XCTAssertEqual(r["error"]?.objectValue?["code"]?.stringValue, "permission_denied")
            XCTAssertEqual(r["error"]?.objectValue?["permission"]?.stringValue, "screen_recording")
        }
    }
}

final class SchemaValidatorTests: XCTestCase {
    let schema: Value = .object([
        "type": "object",
        "properties": .object([
            "percent": .object(["type": "integer", "minimum": 0, "maximum": 100]),
            "mode": .object(["type": "string", "enum": ["a", "b"]]),
            "flag": .object(["type": "boolean"]),
        ]),
        "required": ["percent"],
        "additionalProperties": false,
    ])

    func testValid() { XCTAssertNil(SchemaValidator.validate(["percent": .int(10), "mode": "a", "flag": true], against: schema)) }
    func testMissingRequired() { XCTAssertNotNil(SchemaValidator.validate([:], against: schema)) }
    func testRange() {
        XCTAssertNotNil(SchemaValidator.validate(["percent": .int(101)], against: schema))
        XCTAssertNotNil(SchemaValidator.validate(["percent": .int(-1)], against: schema))
        XCTAssertNil(SchemaValidator.validate(["percent": .int(0)], against: schema))
    }
    func testTypes() {
        XCTAssertNotNil(SchemaValidator.validate(["percent": "5"], against: schema))
        XCTAssertNotNil(SchemaValidator.validate(["percent": .double(5.5)], against: schema))
        XCTAssertNil(SchemaValidator.validate(["percent": .double(5.0)], against: schema))
        XCTAssertNotNil(SchemaValidator.validate(["percent": .int(1), "flag": "yes"], against: schema))
    }
    func testEnumAndExtra() {
        XCTAssertNotNil(SchemaValidator.validate(["percent": .int(1), "mode": "z"], against: schema))
        XCTAssertNotNil(SchemaValidator.validate(["percent": .int(1), "extra": .int(1)], against: schema))
    }
}
