import CoreGraphics
import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// State-bound actions (spec 0.5.0) on macOS. Mocks only: the probe is replaced, every call runs
/// in dry-run mode, nothing is clicked and no application is read or brought forward.
final class StateBindingTests: XCTestCase {
    private let book = StateBook.shared

    private func probe(pid: Int32 = 100, frame: CGRect = CGRect(x: 10, y: 20, width: 800, height: 600),
                       locked: Bool = false) -> MacProbe {
        MacProbe(pid: pid, app: "Notes", frame: frame, locked: locked)
    }

    private func use(_ p: MacProbe) {
        book.probeProvider = { p }
    }

    override func setUp() {
        book.reset()
        book.enforceInDryRun = true
        use(probe())
    }

    override func tearDown() { book.reset() }

    private func outcome(_ r: [String: Value]) -> [String: Value] { r["outcome"]?.objectValue ?? [:] }

    func testAnObservationIsReusableUntilAnActionMayHaveBeenDispatched() async throws {
        let reg = TestEnv.registry()
        let id = book.observe(kind: "screen")
        let r = await TestEnv.call(reg, "ui_click", ["x": .int(50), "y": .int(60), "state_id": .string(id)])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        let o = outcome(r)
        XCTAssertEqual(o["status"]?.stringValue, "not_dispatched", "a dry run sends nothing")
        XCTAssertEqual(o["admitted"]?.boolValue, true)
        XCTAssertEqual(o["grounded"]?.boolValue, true)
        XCTAssertEqual(o["verified"]?.boolValue, false, "native acceptance is not verification")
        XCTAssertEqual(o["state_id"]?.stringValue, id)
        XCTAssertEqual(o["epoch_after"]?.intValue, (o["epoch_before"]?.intValue ?? -9) + 1)
        // the same observation again: an action ran since, so the click is refused
        let again = await TestEnv.call(reg, "ui_click", ["x": .int(50), "y": .int(60), "state_id": .string(id)])
        XCTAssertEqual(again["ok"]?.boolValue, false)
        XCTAssertEqual(again["error"]?.objectValue?["code"]?.stringValue, "failed", "the six spec codes stay")
        XCTAssertEqual(outcome(again)["status"]?.stringValue, "stale_state")
        XCTAssertEqual(outcome(again)["reason"]?.stringValue, "epoch")
        XCTAssertEqual(outcome(again)["observe_again"]?.boolValue, true)
        XCTAssertEqual(outcome(again)["dispatched"]?.boolValue, false)
        XCTAssertTrue(again["summary"]?.stringValue?.contains("stale_state") ?? false)
        // a new look makes the next click legal
        let fresh = book.observe(kind: "tree")
        let ok = await TestEnv.call(reg, "ui_click", ["x": .int(5), "y": .int(6), "state_id": .string(fresh)])
        XCTAssertEqual(ok["ok"]?.boolValue, true, "\(ok)")
        let forged = await TestEnv.call(reg, "ui_click", ["x": .int(5), "y": .int(6), "state_id": .string("st-forged-1")])
        XCTAssertEqual(outcome(forged)["reason"]?.stringValue, "unknown_state")
    }

    func testAFrontAppOrWindowThatChangedRefusesACoordinateAction() async throws {
        let reg = TestEnv.registry()
        let id = book.observe(kind: "screen")
        use(probe(pid: 200))
        var r = await TestEnv.call(reg, "ui_click", ["x": .int(5), "y": .int(6), "state_id": .string(id)])
        XCTAssertEqual(outcome(r)["reason"]?.stringValue, "app_changed", "\(r)")
        use(probe(frame: CGRect(x: 300, y: 20, width: 800, height: 600)))
        r = await TestEnv.call(reg, "ui_scroll", ["x": .int(5), "y": .int(6), "dy": .int(3), "state_id": .string(id)])
        XCTAssertEqual(outcome(r)["reason"]?.stringValue, "geometry_changed", "\(r)")
        // nothing was dispatched, so the epoch did not move
        XCTAssertEqual(book.epoch, 0)
        use(probe())
        r = await TestEnv.call(reg, "ui_click", ["x": .int(5), "y": .int(6), "state_id": .string(id)])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
    }

    func testALockedMacRefusesEveryActingTool() async throws {
        let reg = TestEnv.registry()
        use(probe(locked: true))
        for (name, args) in [("ui_click", ["x": Value.int(1), "y": .int(2)]), ("ui_key", ["chord": .string("enter")]),
                             ("ui_type", ["text": .string("hi")]), ("ui_scroll", ["dy": .int(3)])] {
            let r = await TestEnv.call(reg, name, args)
            XCTAssertEqual(outcome(r)["reason"]?.stringValue, "keyguard", "\(name): \(r)")
            XCTAssertEqual(outcome(r)["dispatched"]?.boolValue, false)
        }
        XCTAssertEqual(book.epoch, 0)
    }

    func testTheNextStepOfAGestureSkipsOnlyTheEpochCheck() async throws {
        let reg = TestEnv.registry()
        let id = book.observe(kind: "screen")
        let first = await TestEnv.call(reg, "ui_click", ["x": .int(1), "y": .int(2), "state_id": .string(id)])
        XCTAssertEqual(first["ok"]?.boolValue, true)
        let second = await TestEnv.call(reg, "ui_click", ["x": .int(3), "y": .int(4), "state_id": .string(id), "continues": .bool(true)])
        XCTAssertEqual(second["ok"]?.boolValue, true, "\(second)")
        use(probe(pid: 300))
        let third = await TestEnv.call(reg, "ui_click", ["x": .int(3), "y": .int(4), "state_id": .string(id), "continues": .bool(true)])
        XCTAssertEqual(outcome(third)["reason"]?.stringValue, "app_changed", "the app check still applies")
    }

    func testRefsAreCheckedAgainstTheFrontAppNotTheEpoch() throws {
        let id = book.observe(kind: "tree")
        book.bindRefs(id)
        book.advance()
        // an element ref addresses the live element: an earlier action does not move it
        XCTAssertEqual(try book.check(explicit: nil, usesRef: true, place: true, continues: false, probe: probe()), id)
        XCTAssertEqual(try book.check(explicit: id, usesRef: true, place: true, continues: false, probe: probe()), id)
        // but another front app means these refs belong to a window that is not in front
        XCTAssertThrowsError(try book.check(explicit: nil, usesRef: true, place: true, continues: false, probe: probe(pid: 999))) {
            XCTAssertEqual(($0 as? StaleState)?.reason, "app_changed")
        }
        // an age beyond the limit
        book.ttl = 0
        Thread.sleep(forTimeInterval: 0.01)
        XCTAssertThrowsError(try book.check(explicit: nil, usesRef: true, place: true, continues: false, probe: probe())) {
            XCTAssertEqual(($0 as? StaleState)?.reason, "expired")
        }
    }

    func testRefsFromAnAttentionReadAreBoundToThatReadNotAnOlderTree() throws {
        // an old ui_tree, past the age limit
        let old = book.observe(kind: "tree")
        book.bindRefs(old)
        book.ttl = 0.05
        Thread.sleep(forTimeInterval: 0.1)
        XCTAssertThrowsError(try book.check(explicit: nil, usesRef: true, place: true, continues: false, probe: probe())) {
            XCTAssertEqual(($0 as? StaleState)?.reason, "expired")
        }
        // attention_read hands out new refs: they belong to that read and are fresh
        let id = AttentionTools.bindRefs(probe: probe())
        XCTAssertNotEqual(id, old)
        XCTAssertEqual(try book.check(explicit: nil, usesRef: true, place: true, continues: false, probe: probe()), id)
    }

    func testACoordinateWithoutAStatePassesUnlessTheStateIsRequired() async throws {
        let reg = TestEnv.registry()
        let r = await TestEnv.call(reg, "ui_click", ["x": .int(1), "y": .int(2)])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        book.requireState = true
        let refused = await TestEnv.call(reg, "ui_click", ["x": .int(1), "y": .int(2)])
        XCTAssertEqual(outcome(refused)["reason"]?.stringValue, "no_observation")
        // a key press names no place: never needs one
        let key = await TestEnv.call(reg, "ui_key", ["chord": .string("enter")])
        XCTAssertEqual(key["ok"]?.boolValue, true, "\(key)")
        book.requireState = false
    }

    func testWhichToolsAdvanceTheEpoch() {
        for n in ["ui_click", "ui_key", "ui_type", "ui_scroll", "ui_drag", "app_open", "app_quit", "window_close",
                  "browser_tab_close", "menu_select", "menubar_click", "dock_remove", "system_lock"] {
            XCTAssertTrue(StateBinding.advances(n), n)
        }
        for n in ["ui_tree", "screen_capture", "audio_set_volume", "audio_get_volume", "app_list_running", "window_list",
                  "browser_tab_list", "menu_list", "display_set_brightness", "media_next"] {
            XCTAssertFalse(StateBinding.advances(n), n)
        }
    }

    func testTheDryRunDefaultIsUntouchedWhenStateIsNotEnforced() async throws {
        book.enforceInDryRun = false
        let reg = TestEnv.registry()
        let r = await TestEnv.call(reg, "ui_click", ["x": .int(1), "y": .int(2), "state_id": .string("st-anything")])
        XCTAssertEqual(r["ok"]?.boolValue, true, "dry runs do not check state unless a test asks: \(r)")
        XCTAssertEqual(book.epoch, 0)
    }
}

/// A stale refusal happens before the routed input: it posts no event and neither moves nor draws
/// the agent cursor. The registry runs for real (not a dry run); the backend is a mock.
final class StateBindingCursorTests: RoutedInputTestCase {
    func testAStaleRefusalMovesNothingAndDrawsNothing() async throws {
        let book = StateBook.shared
        book.reset()
        book.probeProvider = { MacProbe(pid: 100, app: "Notes", frame: CGRect(x: 0, y: 0, width: 800, height: 600), locked: false) }
        defer { book.reset() }
        let reg = TestEnv.registry(dry: false)
        let id = book.observe(kind: "screen")
        book.advance()  // an action ran since the look
        let before = backend.pointer
        for (name, args) in [("ui_click", ["x": Value.int(120), "y": .int(340), "state_id": .string(id)]),
                             ("ui_drag", ["from_x": .int(1), "from_y": .int(2), "to_x": .int(30), "to_y": .int(40), "state_id": .string(id)]),
                             ("ui_scroll", ["x": .int(5), "y": .int(6), "dy": .int(3), "state_id": .string(id)])] {
            let r = await TestEnv.call(reg, name, args)
            XCTAssertEqual(r["ok"]?.boolValue, false, "\(name): \(r)")
            XCTAssertEqual(r["outcome"]?.objectValue?["status"]?.stringValue, "stale_state", name)
        }
        XCTAssertTrue(backend.pidPosts.isEmpty && backend.hidPosts.isEmpty && backend.warps.isEmpty)
        XCTAssertTrue(cursor.ops.isEmpty, "the agent cursor must not move or draw: \(cursor.ops)")
        XCTAssertEqual(backend.pointer, before)
    }
}
