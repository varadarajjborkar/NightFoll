import Foundation
import MCP

/// One tool as declared in spec/tools.json.
public struct SpecTool: Sendable {
    public let name: String
    public let description: String
    public let risk: String
    public let platforms: [String]
    public let idempotent: Bool
    public let inputSchema: Value

    public var mcpTool: Tool {
        Tool(
            name: name,
            description: description,
            inputSchema: inputSchema,
            annotations: Tool.Annotations(
                readOnlyHint: nil,
                destructiveHint: risk == "confirm",
                idempotentHint: idempotent,
                openWorldHint: false
            ),
            _meta: Metadata(additionalFields: [
                "risk": .string(risk),
                "platforms": .array(platforms.map { .string($0) }),
                "idempotent": .bool(idempotent),
            ])
        )
    }
}

public enum Spec {
    public static let tools: [SpecTool] = {
        guard let data = SpecData.json.data(using: .utf8),
              let root = try? JSONDecoder().decode([String: Value].self, from: data),
              let list = root["tools"]?.arrayValue
        else { fatalError("embedded spec is invalid") }
        return list.compactMap { entry -> SpecTool? in
            guard let o = entry.objectValue,
                  let name = o["name"]?.stringValue,
                  let schema = o["input_schema"]
            else { return nil }
            let platforms = (o["platforms"]?.arrayValue ?? []).compactMap { $0.stringValue }
            // spec 0.4.0 also lists the phone-only tools; a Mac does not implement them
            guard platforms.contains("macos") else { return nil }
            return SpecTool(
                name: name,
                description: o["description"]?.stringValue ?? "",
                risk: o["risk"]?.stringValue ?? "safe",
                platforms: platforms,
                idempotent: o["idempotent"]?.boolValue ?? false,
                inputSchema: schema
            )
        }
    }()

    public static let version: String = {
        guard let data = SpecData.json.data(using: .utf8),
              let root = try? JSONDecoder().decode([String: Value].self, from: data)
        else { return "unknown" }
        return root["version"]?.stringValue ?? "unknown"
    }()
}

/// Validates arguments against the JSON Schema subset used by spec/tools.json:
/// type, enum, minimum, maximum, required, additionalProperties.
public enum SchemaValidator {
    public static func validate(_ args: [String: Value]?, against schema: Value) -> String? {
        guard let s = schema.objectValue else { return nil }
        let props = s["properties"]?.objectValue ?? [:]
        let args = args ?? [:]
        for req in s["required"]?.arrayValue ?? [] {
            if let k = req.stringValue, args[k] == nil || args[k] == .null {
                return "missing required argument '\(k)'"
            }
        }
        if s["additionalProperties"]?.boolValue == false {
            for k in args.keys.sorted() where props[k] == nil {
                return "unknown argument '\(k)'"
            }
        }
        for (k, v) in args.sorted(by: { $0.key < $1.key }) {
            guard let p = props[k]?.objectValue else { continue }
            if let err = check(v, p, name: k) { return err }
        }
        return nil
    }

    private static func check(_ v: Value, _ p: [String: Value], name: String) -> String? {
        if let type = p["type"]?.stringValue {
            switch type {
            case "string":
                guard v.stringValue != nil else { return "'\(name)' must be a string" }
            case "boolean":
                guard v.boolValue != nil else { return "'\(name)' must be a boolean" }
            case "integer":
                if v.intValue == nil {
                    guard let d = v.doubleValue, d == d.rounded() else { return "'\(name)' must be an integer" }
                }
            case "number":
                guard v.intValue != nil || v.doubleValue != nil else { return "'\(name)' must be a number" }
            case "array":
                guard let items = v.arrayValue else { return "'\(name)' must be an array" }
                if let mx = p["maxItems"]?.intValue, items.count > mx { return "'\(name)' must have at most \(mx) items" }
                if let mn = p["minItems"]?.intValue, items.count < mn { return "'\(name)' must have at least \(mn) items" }
                if let ip = p["items"]?.objectValue {
                    for (i, item) in items.enumerated() {
                        if let err = check(item, ip, name: "\(name)[\(i)]") { return err }
                    }
                }
                return nil
            case "object":
                guard v.objectValue != nil else { return "'\(name)' must be an object" }
                if let err = validate(v.objectValue, against: .object(p)) { return "'\(name)': \(err)" }
                return nil
            default: break
            }
        }
        if let allowed = p["enum"]?.arrayValue, !allowed.contains(v) {
            let names = allowed.compactMap { $0.stringValue }.joined(separator: ", ")
            return "'\(name)' must be one of: \(names)"
        }
        let num = v.intValue.map(Double.init) ?? v.doubleValue
        if let n = num {
            if let lo = p["minimum"].flatMap({ $0.intValue.map(Double.init) ?? $0.doubleValue }), n < lo {
                return "'\(name)' must be >= \(Int(lo))"
            }
            if let hi = p["maximum"].flatMap({ $0.intValue.map(Double.init) ?? $0.doubleValue }), n > hi {
                return "'\(name)' must be <= \(Int(hi))"
            }
        }
        return nil
    }
}
