import ApplicationServices
import AppKit
import CoreGraphics
import Foundation
import MCP

struct ShellResult {
    var status: Int32
    var stdout: String
    var stderr: String
    var timedOut: Bool
}

enum Shell {
    /// Runs an executable without a shell; kills it after `timeout` seconds.
    static func run(_ exe: String, _ args: [String] = [], stdin: String? = nil, timeout: TimeInterval = 15) async -> ShellResult {
        await withCheckedContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async {
                cont.resume(returning: runSync(exe, args, stdin: stdin, timeout: timeout))
            }
        }
    }

    static func runSync(_ exe: String, _ args: [String] = [], stdin: String? = nil, timeout: TimeInterval = 15) -> ShellResult {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: exe)
        p.arguments = args
        let out = Pipe(), err = Pipe()
        p.standardOutput = out
        p.standardError = err
        let inPipe = Pipe()
        p.standardInput = stdin == nil ? FileHandle.nullDevice : inPipe
        var outData = Data(), errData = Data()
        let lock = NSLock()
        out.fileHandleForReading.readabilityHandler = { h in
            let d = h.availableData
            lock.lock(); outData.append(d); lock.unlock()
        }
        err.fileHandleForReading.readabilityHandler = { h in
            let d = h.availableData
            lock.lock(); errData.append(d); lock.unlock()
        }
        let done = DispatchSemaphore(value: 0)
        p.terminationHandler = { _ in done.signal() }
        do { try p.run() } catch {
            return ShellResult(status: 127, stdout: "", stderr: "\(error)", timedOut: false)
        }
        if let stdin {
            inPipe.fileHandleForWriting.write(Data(stdin.utf8))
            try? inPipe.fileHandleForWriting.close()
        }
        var timedOut = false
        if done.wait(timeout: .now() + timeout) == .timedOut {
            timedOut = true
            p.terminate()
            if done.wait(timeout: .now() + 2) == .timedOut { kill(p.processIdentifier, SIGKILL) }
        }
        out.fileHandleForReading.readabilityHandler = nil
        err.fileHandleForReading.readabilityHandler = nil
        lock.lock()
        outData.append(out.fileHandleForReading.availableData)
        errData.append(err.fileHandleForReading.availableData)
        let o = String(decoding: outData, as: UTF8.self), e = String(decoding: errData, as: UTF8.self)
        lock.unlock()
        return ShellResult(status: timedOut ? -1 : p.terminationStatus, stdout: o, stderr: e, timedOut: timedOut)
    }
}

enum Script {
    /// Runs AppleScript (default) or JXA through osascript and maps well-known failures to tool errors.
    /// `target` names the app being automated, for a precise permission_denied message.
    static func run(_ source: String, jxa: Bool = false, target: String? = nil, bundleID: String? = nil, timeout: TimeInterval = 15) async throws -> String {
        // Never raise a TCC prompt on our own: the user is asked only through --request-permissions.
        if let bundleID, ProcessInfo.processInfo.environment["NF_EXEC_ALLOW_PROMPT"] != "1" {
            switch PermissionProbe.automationState(bundleID: bundleID) {
            case .denied:
                throw ToolFailure.denied(.automation, "Automation permission was denied for \(target ?? bundleID)", target: target ?? bundleID)
            case .notAsked:
                throw ToolFailure.denied(.automation, "Automation permission for \(target ?? bundleID) has not been granted yet; run nf-exec-mac --request-permissions", target: target ?? bundleID)
            default: break
            }
        }
        var args = jxa ? ["-l", "JavaScript"] : []
        args += ["-e", source]
        let r = await Shell.run("/usr/bin/osascript", args, timeout: timeout)
        if r.timedOut {
            throw ToolFailure(.timeout, "\(target ?? "script") did not answer within \(Int(timeout)) s")
        }
        if r.status != 0 { throw mapError(r.stderr, target: target) }
        return r.stdout.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func mapError(_ stderr: String, target: String?) -> ToolFailure {
        let msg = stderr.trimmingCharacters(in: .whitespacesAndNewlines)
        if msg.contains("-1743") || msg.contains("Not authorized to send Apple events") {
            return .denied(.automation, "Automation permission missing for \(target ?? "the target app")", target: target)
        }
        if msg.contains("-25211") || msg.contains("assistive access") || msg.contains("-1719") {
            return .denied(.accessibility, "Accessibility permission missing", target: nil)
        }
        if msg.contains("(-600)") || msg.contains("isn\u{2019}t running") {
            return ToolFailure(.notFound, "\(target ?? "application") is not running")
        }
        if msg.contains("(-1728)") || msg.contains("(-1719)") {
            return ToolFailure(.notFound, "target not found: \(firstLine(msg))")
        }
        if msg.contains("(-1712)") {
            return ToolFailure(.timeout, "\(target ?? "application") timed out handling the request")
        }
        return ToolFailure(.failed, firstLine(msg))
    }

    static func firstLine(_ s: String) -> String {
        String(s.split(separator: "\n").first ?? "script failed").prefix(300).description
    }

    /// Escapes text for embedding in an AppleScript string literal.
    static func quote(_ s: String) -> String {
        "\"" + s.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"") + "\""
    }

    /// Escapes text for embedding in a JavaScript string literal (JXA).
    static func jsString(_ s: String) -> String {
        guard let d = try? JSONSerialization.data(withJSONObject: [s]),
              var str = String(data: d, encoding: .utf8) else { return "\"\"" }
        str.removeFirst(); str.removeLast()
        return str
    }
}

public enum PermissionProbe {
    public static var accessibility: Bool { AXIsProcessTrusted() }
    public static var screenRecording: Bool { CGPreflightScreenCaptureAccess() }
    public static var postEvent: Bool { CGPreflightPostEventAccess() }

    public enum AutomationState { case granted, denied, notAsked, notRunning }

    /// Automation consent for one app. With `ask` false this never shows a prompt.
    public static func automationState(bundleID: String, ask: Bool = false) -> AutomationState {
        var addr = AEAddressDesc()
        let id = Array(bundleID.utf8)
        guard AECreateDesc(DescType(typeApplicationBundleID), id, id.count, &addr) == noErr else { return .notRunning }
        defer { AEDisposeDesc(&addr) }
        let st = AEDeterminePermissionToAutomateTarget(&addr, AEEventClass(typeWildCard), AEEventID(typeWildCard), ask)
        if st == noErr { return .granted }
        if st == OSStatus(errAEEventNotPermitted) { return .denied }
        if st == -1744 { return .notAsked }
        return .notRunning
    }

    /// Granted / denied / unknown for status reports; nil when the app is not running.
    public static func automation(bundleID: String) -> Bool? {
        switch automationState(bundleID: bundleID) {
        case .granted: return true
        case .denied: return false
        default: return nil
        }
    }

    /// Automation consent for every installed browser, read without a prompt. A browser that is not
    /// running cannot be asked, so its state is "not_running" (unknown).
    public static func browserAutomation() -> [Value] {
        BrowserKit.known.compactMap { b in
            guard NSWorkspace.shared.urlForApplication(withBundleIdentifier: b.bundleID) != nil else { return nil }
            let state: String
            switch automationState(bundleID: b.bundleID) {
            case .granted: state = "granted"
            case .denied: state = "denied"
            case .notAsked: state = "not_asked"
            case .notRunning: state = "not_running"
            }
            return .object(["name": .string(b.name), "bundle_id": .string(b.bundleID), "state": .string(state)])
        }
    }

    /// User-initiated only (the --request-permissions flag): raises the system consent prompts.
    public static func requestAll() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        _ = CGRequestScreenCaptureAccess()
        _ = CGRequestPostEventAccess()
        // Every browser that is running now (Comet, Brave, Arc ... too, not only Safari and Chrome).
        let browsers = BrowserKit.known.map(\.bundleID)
        for id in ["com.apple.systemevents", "com.apple.finder", "com.apple.Music"] + browsers {
            _ = automationState(bundleID: id, ask: true)
        }
    }

    public static func statusJSON() -> String {
        var o: [String: Value] = [
            "accessibility": .bool(accessibility),
            "screen_recording": .bool(screenRecording),
            "post_event": .bool(postEvent),
        ]
        var auto: [String: Value] = [:]
        for id in ["com.apple.systemevents", "com.apple.finder", "com.apple.Safari", "com.google.Chrome", "com.apple.Music", "com.apple.shortcuts.events"] {
            if let ok = automation(bundleID: id) { auto[id] = .bool(ok) } else { auto[id] = .null }
        }
        o["automation"] = .object(auto)
        o["browser_automation"] = .array(browserAutomation())
        return jsonString(.object(o))
    }
}

extension Value {
    static func strings(_ a: [String]) -> Value { .array(a.map { .string($0) }) }
}
