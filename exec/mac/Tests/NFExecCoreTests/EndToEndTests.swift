import Foundation
import XCTest
@testable import NFExecCore

/// Spawns the real nf-exec-mac and talks MCP over stdio, in dry-run mode so nothing changes.
final class EndToEndTests: XCTestCase {
    func testInitializeListAndCall() throws {
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: TestEnv.serverBinary.path), "build the nf-exec-mac product first")
        let c = try StdioClient(dry: true)
        defer { c.close() }
        let initResp = try c.request("initialize", ["protocolVersion": "2025-06-18", "capabilities": [:],
                                                       "clientInfo": ["name": "test", "version": "0"]])
        let result = try XCTUnwrap(initResp["result"] as? [String: Any])
        XCTAssertNotNil(result["protocolVersion"])
        XCTAssertEqual((result["serverInfo"] as? [String: Any])?["name"] as? String, "nf-exec-mac")
        XCTAssertNotNil((result["capabilities"] as? [String: Any])?["tools"])
        try c.send(["jsonrpc": "2.0", "method": "notifications/initialized"])

        let list = try c.request("tools/list")
        let tools = try XCTUnwrap((list["result"] as? [String: Any])?["tools"] as? [[String: Any]])
        let spec = try TestEnv.macSpecTools()
        // The spec tools in spec order, then the executor extras (perception_*, attention_read), which are outside the spec.
        let names = tools.compactMap { $0["name"] as? String }
        XCTAssertEqual(Array(names.prefix(spec.count)), spec.compactMap { $0.objectValue?["name"]?.stringValue })
        XCTAssertEqual(Array(names.dropFirst(spec.count)), ["perception_poll", "perception_status", "attention_read", "page_read", "browsers_here", "page_find", "places_look", "screen_text", "screen_sharp"])
        let first = try XCTUnwrap(tools.first { ($0["name"] as? String) == "audio_set_volume" })
        let schema = try XCTUnwrap(first["inputSchema"] as? [String: Any])
        XCTAssertEqual(schema["required"] as? [String], ["percent"])

        let call = try c.request("tools/call", ["name": "audio_set_volume", "arguments": ["percent": 25]])
        let cr = try XCTUnwrap(call["result"] as? [String: Any])
        let sc = try XCTUnwrap(cr["structuredContent"] as? [String: Any])
        XCTAssertEqual(sc["ok"] as? Bool, true)
        XCTAssertEqual(sc["dry_run"] as? Bool, true)
        let content = try XCTUnwrap(cr["content"] as? [[String: Any]])
        XCTAssertEqual(content.first?["type"] as? String, "text")

        let bad = try c.request("tools/call", ["name": "audio_set_volume", "arguments": ["percent": 900]])
        let br = try XCTUnwrap(bad["result"] as? [String: Any])
        XCTAssertEqual(br["isError"] as? Bool, true)
        XCTAssertEqual(((br["structuredContent"] as? [String: Any])?["error"] as? [String: Any])?["code"] as? String, "failed")

        let unknown = try c.request("tools/call", ["name": "no_such_tool", "arguments": [:]])
        XCTAssertNotNil(unknown["error"], "unknown tool must be a JSON-RPC error")
    }
}

/// Read-only tools run for real; they change nothing.
final class ReadOnlyIntegrationTests: XCTestCase {
    func testReadOnlyTools() async throws {
        let reg = TestEnv.registry(dry: false)
        let apps = await TestEnv.call(reg, "app_list_running")
        XCTAssertEqual(apps["ok"]?.boolValue, true)
        XCTAssertGreaterThan(apps["apps"]?.arrayValue?.count ?? 0, 0)
        let dock = await TestEnv.call(reg, "dock_list")
        XCTAssertEqual(dock["ok"]?.boolValue, true)
        let vol = await TestEnv.call(reg, "audio_get_volume")
        if vol["ok"]?.boolValue == true {
            let v = vol["volume"]?.intValue ?? -1
            XCTAssertTrue((0...100).contains(v))
        }
        let wins = await TestEnv.call(reg, "window_list")
        XCTAssertEqual(wins["ok"]?.boolValue, true)
        let found = await TestEnv.call(reg, "file_search", ["query": "Notes", "limit": .int(3)])
        XCTAssertEqual(found["ok"]?.boolValue, true)
    }
}
