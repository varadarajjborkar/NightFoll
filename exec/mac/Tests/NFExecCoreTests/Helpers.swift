import Foundation
import MCP
import XCTest
@testable import NFExecCore

enum TestEnv {
    /// Repo root, found from this file's path (exec/mac/Tests/NFExecCoreTests/Helpers.swift).
    static let repoRoot: URL = {
        var u = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { u.deleteLastPathComponent() }
        return u
    }()

    static var live: Bool { ProcessInfo.processInfo.environment["NF_EXEC_LIVE"] == "1" }

    static func specJSON() throws -> [String: Value] {
        let data = try Data(contentsOf: repoRoot.appendingPathComponent("spec/tools.json"))
        return try JSONDecoder().decode([String: Value].self, from: data)
    }

    /// The spec tools of a Mac: spec 0.4.0 also lists the phone-only tools.
    static func macSpecTools() throws -> [Value] {
        (try specJSON()["tools"]?.arrayValue ?? []).filter {
            ($0.objectValue?["platforms"]?.arrayValue ?? []).contains { $0.stringValue == "macos" }
        }
    }

    static func registry(dry: Bool = true) -> ToolRegistry { ToolRegistry(config: ExecConfig(dryRun: dry)) }

    static func call(_ r: ToolRegistry, _ name: String, _ args: [String: Value] = [:]) async -> [String: Value] {
        let (v, _) = await r.run(name: name, arguments: args)
        return v.objectValue ?? [:]
    }

    /// Path of the built nf-exec-mac next to the test bundle.
    static var serverBinary: URL {
        let bundle = Bundle(for: SpecTests.self).bundleURL
        return bundle.deletingLastPathComponent().appendingPathComponent("nf-exec-mac")
    }
}

/// Minimal newline-delimited JSON-RPC client over a child process, for end-to-end tests.
final class StdioClient {
    let proc = Process()
    let inPipe = Pipe(), outPipe = Pipe()
    private var buffer = Data()
    private var nextID = 1

    init(dry: Bool = true) throws {
        proc.executableURL = TestEnv.serverBinary
        proc.standardInput = inPipe
        proc.standardOutput = outPipe
        proc.standardError = FileHandle.nullDevice
        var env = ProcessInfo.processInfo.environment
        env["NF_EXEC_DRY_RUN"] = dry ? "1" : "0"
        proc.environment = env
        try proc.run()
    }

    func send(_ obj: [String: Any]) throws {
        var d = try JSONSerialization.data(withJSONObject: obj)
        d.append(0x0A)
        inPipe.fileHandleForWriting.write(d)
    }

    func readLine(timeout: TimeInterval = 15) -> [String: Any]? {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if let nl = buffer.firstIndex(of: 0x0A) {
                let line = buffer.prefix(upTo: nl)
                buffer.removeSubrange(buffer.startIndex...nl)
                return (try? JSONSerialization.jsonObject(with: line)) as? [String: Any]
            }
            let chunk = outPipe.fileHandleForReading.availableData
            if chunk.isEmpty { return nil }
            buffer.append(chunk)
        }
        return nil
    }

    func request(_ method: String, _ params: [String: Any] = [:]) throws -> [String: Any] {
        let id = nextID
        nextID += 1
        try send(["jsonrpc": "2.0", "id": id, "method": method, "params": params])
        while let msg = readLine() {
            if (msg["id"] as? Int) == id { return msg }
        }
        XCTFail("no response to \(method)")
        return [:]
    }

    func close() {
        try? inPipe.fileHandleForWriting.close()
        proc.waitUntilExit()
    }
}
