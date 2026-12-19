import Foundation
import MCP

/// Error codes fixed by spec/tools.json.
public enum ErrorCode: String, Sendable {
    case notFound = "not_found"
    case ambiguous
    case permissionDenied = "permission_denied"
    case unsupported
    case timeout
    case failed
}

/// TCC permissions a tool can be blocked on.
public enum Permission: String, Sendable {
    case accessibility
    case screenRecording = "screen_recording"
    case automation
    case postEvent = "post_event"
    case bluetooth
    case location
    case fullDiskAccess = "full_disk_access"
}

public struct ToolFailure: Error, Sendable {
    public var code: ErrorCode
    public var message: String
    public var extra: [String: Value]

    public init(_ code: ErrorCode, _ message: String, extra: [String: Value] = [:]) {
        self.code = code
        self.message = message
        self.extra = extra
    }

    public static func denied(_ permission: Permission, _ message: String, target: String? = nil) -> ToolFailure {
        var extra: [String: Value] = ["permission": .string(permission.rawValue)]
        if let target { extra["target"] = .string(target) }
        extra["how_to_fix"] = .string(permission.fixHint)
        return ToolFailure(.permissionDenied, message, extra: extra)
    }
}

extension Permission {
    var fixHint: String {
        switch self {
        case .accessibility:
            return "System Settings > Privacy & Security > Accessibility: enable the NightFoll agent (or the app that launched it)."
        case .screenRecording:
            return "System Settings > Privacy & Security > Screen & System Audio Recording: enable the NightFoll agent."
        case .automation:
            return "System Settings > Privacy & Security > Automation: allow the NightFoll agent to control the target app."
        case .postEvent:
            return "System Settings > Privacy & Security > Accessibility: enable the NightFoll agent so it can post key and mouse events."
        case .bluetooth:
            return "System Settings > Privacy & Security > Bluetooth: enable the NightFoll agent."
        case .location:
            return "System Settings > Privacy & Security > Location Services: enable the NightFoll agent."
        case .fullDiskAccess:
            return "System Settings > Privacy & Security > Full Disk Access: enable the NightFoll agent."
        }
    }
}

public struct ToolImage: Sendable {
    public var data: Data
    public var mimeType: String
    public init(data: Data, mimeType: String) {
        self.data = data
        self.mimeType = mimeType
    }
}

public struct ToolOutput: Sendable {
    public var summary: String
    public var fields: [String: Value]
    public var images: [ToolImage]

    public init(_ summary: String, _ fields: [String: Value] = [:], images: [ToolImage] = []) {
        self.summary = summary
        self.fields = fields
        self.images = images
    }
}

/// Typed access to tools/call arguments.
public struct Args: Sendable {
    public let raw: [String: Value]
    /// True in dry-run mode: tools resolve and validate for real, then report instead of acting.
    public let dry: Bool
    /// The agent said, out of band (MCP `_meta`, never a tool argument), that this request asked to
    /// enter a password, so typing into a secure field is allowed. See SecureField.swift.
    public let allowSecure: Bool
    public init(_ raw: [String: Value]?, dry: Bool = false, allowSecure: Bool = false) {
        self.raw = raw ?? [:]
        self.dry = dry
        self.allowSecure = allowSecure
    }

    /// Result for a state-changing tool in dry-run mode.
    public func wouldDo(_ what: String, _ fields: [String: Value] = [:]) -> ToolOutput {
        var f = fields
        f["dry_run"] = .bool(true)
        return ToolOutput("Dry run: would \(what).", f)
    }

    public func string(_ key: String) -> String? { raw[key]?.stringValue }
    public func int(_ key: String) -> Int? {
        if let i = raw[key]?.intValue { return i }
        if let d = raw[key]?.doubleValue, d == d.rounded() { return Int(d) }
        return nil
    }
    public func double(_ key: String) -> Double? {
        if let d = raw[key]?.doubleValue { return d }
        if let i = raw[key]?.intValue { return Double(i) }
        return nil
    }
    public func bool(_ key: String) -> Bool? { raw[key]?.boolValue }
    public func has(_ key: String) -> Bool { raw[key] != nil && raw[key] != .null }

    public func requireString(_ key: String) throws -> String {
        guard let s = string(key), !s.trimmingCharacters(in: .whitespaces).isEmpty else {
            throw ToolFailure(.failed, "missing argument: \(key)")
        }
        return s
    }
}

/// Runtime switches shared by all tools.
public struct ExecConfig: Sendable {
    /// When true, destructive system tools (lock, sleep) validate and report but do not act.
    public var dryRun: Bool

    public init(dryRun: Bool = false) { self.dryRun = dryRun }

    public static func fromEnvironment() -> ExecConfig {
        let env = ProcessInfo.processInfo.environment["NF_EXEC_DRY_RUN"]
        return ExecConfig(dryRun: env == "1" || env == "true")
    }
}

func clampPercent(_ v: Double) -> Int { Int(max(0, min(100, v.rounded()))) }

/// Wall-clock milliseconds, for per-call latency in results.
func nowMs() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }

func jsonString(_ v: Value) -> String {
    let enc = JSONEncoder()
    enc.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    guard let d = try? enc.encode(v), let s = String(data: d, encoding: .utf8) else { return "{}" }
    return s
}
