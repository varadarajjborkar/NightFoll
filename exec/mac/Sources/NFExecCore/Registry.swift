import Foundation
import MCP

public typealias ToolHandler = @Sendable (Args) async throws -> ToolOutput

/// Maps spec tool names to implementations and turns outcomes into MCP results.
public final class ToolRegistry: @unchecked Sendable {
    public let config: ExecConfig
    private var handlers: [String: ToolHandler] = [:]

    public init(config: ExecConfig = .fromEnvironment()) {
        self.config = config
        registerAll()
    }

    public func register(_ name: String, _ handler: @escaping ToolHandler) {
        precondition(Spec.tools.contains { $0.name == name }, "tool \(name) is not in spec/tools.json")
        handlers[name] = handler
    }

    public var implemented: Set<String> { Set(handlers.keys) }

    public func listTools() -> [Tool] { Spec.tools.map { $0.mcpTool } }

    /// Runs a tool and returns the JSON result object (always has `ok` and `summary`).
    public func run(name: String, arguments: [String: Value]?, allowSecure: Bool = false) async -> (result: Value, images: [ToolImage]) {
        let started = nowMs()
        let dryRun = config.dryRun
        func finish(_ v: [String: Value], _ images: [ToolImage] = []) -> (Value, [ToolImage]) {
            var v = v
            if dryRun { v["dry_run"] = .bool(true) }
            v["elapsed_ms"] = .double((nowMs() - started).rounded())
            return (.object(v), images)
        }
        guard let spec = Spec.tools.first(where: { $0.name == name }) else {
            return finish(Self.failure(ToolFailure(.notFound, "unknown tool '\(name)'")))
        }
        if let problem = SchemaValidator.validate(arguments, against: spec.inputSchema) {
            return finish(Self.failure(ToolFailure(.failed, "invalid arguments: \(problem)")))
        }
        guard let handler = handlers[name] else {
            return finish(Self.failure(ToolFailure(.unsupported, "\(name) is not implemented on macOS")))
        }
        let args = Args(arguments, dry: config.dryRun, allowSecure: allowSecure)
        // State-bound actions (spec 0.5.0): refuse a call whose observation is out of date, before
        // anything is sent. A dry run dispatches nothing, so it skips this unless a test asks.
        let book = StateBook.shared
        // A Dock icon or a file on the desktop is where it is whatever is in front.
        let ofPlace = args.string("ref").map(PlaceStore.isRef) ?? false
        if ofPlace, !dryRun, book.probe().locked == true {
            return finish(Self.failure(ToolFailure(.failed, "the Mac is locked; nothing was sent. Unlock it first")))
        }
        let binds = !ofPlace && StateBinding.bound.contains(name) && (!dryRun || book.enforceInDryRun)
        var boundID: String?
        var place = false
        if binds {
            let t = StateBinding.target(name, args)
            place = t.place
            let probe = book.probe()
            do {
                if probe.locked == true {
                    throw StaleState(reason: "keyguard", message: "the Mac is locked; nothing was sent. Unlock it first")
                }
                boundID = try book.check(explicit: args.string("state_id"), usesRef: t.ref, place: t.place,
                                         continues: args.bool("continues") ?? false, probe: probe)
            } catch let s as StaleState {
                return finish(Self.failure(StateBinding.staleFailure(s, epoch: book.epoch)))
            } catch {
                return finish(Self.failure(ToolFailure(.failed, "\(error)")))
            }
        }
        // From here input may be dispatched: every earlier observation is stale, also if the call fails.
        var epochs = (before: book.epoch, after: book.epoch)
        if StateBinding.advances(name) && (!dryRun || book.enforceInDryRun) { epochs = book.advance() }
        do {
            let out = try await handler(args)
            var obj = out.fields
            obj["ok"] = .bool(true)
            obj["summary"] = .string(out.summary)
            if binds {
                obj["outcome"] = StateBinding.outcome(status: dryRun ? "not_dispatched" : "dispatched", admitted: true,
                                                      grounded: place ? true : nil, dispatched: !dryRun, stateID: boundID,
                                                      before: epochs.before, after: epochs.after)
            }
            return finish(obj, out.images)
        } catch let f as ToolFailure {
            var r = Self.failure(f)
            if binds, r["outcome"] == nil {
                let sent = epochs.after > epochs.before
                r["outcome"] = StateBinding.outcome(status: sent ? "uncertain" : "refused", admitted: true,
                                                    grounded: place ? !sent ? false : true : nil, dispatched: sent ? nil : false,
                                                    stateID: boundID, before: epochs.before, after: epochs.after)
            }
            return finish(r)
        } catch {
            return finish(Self.failure(ToolFailure(.failed, "\(error)")))
        }
    }

    static func failure(_ f: ToolFailure) -> [String: Value] {
        var err: [String: Value] = ["code": .string(f.code.rawValue), "message": .string(f.message)]
        var top: [String: Value] = [:]
        for (k, v) in f.extra {
            if k == ToolFailure.outcomeKey { top["outcome"] = v } else { err[k] = v }
        }
        var r: [String: Value] = ["ok": .bool(false), "summary": .string(f.message), "error": .object(err)]
        for (k, v) in top { r[k] = v }
        return r
    }

    /// MCP-shaped result for tools/call.
    public func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let allowSecure = params._meta?[SecureField.metaKey]?.boolValue ?? false
        // The agent's one-line caption for this action, shown under the agent cursor. It rides on this
        // message, is drawn on the main thread without waiting, and is ignored when absent.
        if let text = params._meta?[CaptionText.metaKey]?.stringValue { AgentCursor.shared.caption(text) }
        if !config.dryRun { AgentCursor.shared.before(params.name, params.arguments ?? [:]) }
        let (value, images) = await run(name: params.name, arguments: params.arguments, allowSecure: allowSecure)
        var content: [Tool.Content] = [.text(text: jsonString(value), annotations: nil, _meta: nil)]
        for img in images {
            content.append(.image(data: img.data.base64EncodedString(), mimeType: img.mimeType, annotations: nil, _meta: nil))
        }
        let ok = value.objectValue?["ok"]?.boolValue ?? false
        // "Wi-Fi was already on": the result already says nothing changed, so the caption can too.
        if ok, params._meta?[CaptionText.metaKey] != nil,
           let again = CaptionText.already(from: value.objectValue?["summary"]?.stringValue) {
            AgentCursor.shared.caption(again)
        }
        return CallTool.Result(content: content, structuredContent: Optional<Value>.some(value), isError: ok ? nil : true)
    }
}

public enum ExecServer {
    public static let serverName = "nf-exec-mac"
    public static let serverVersion = "0.1.0"

    /// Starts the MCP server on stdio and returns when the client disconnects.
    public static func runStdio(registry: ToolRegistry) async throws {
        TextReader.shared.warmUp()
        let server = Server(
            name: serverName,
            version: serverVersion,
            instructions: "NightFoll macOS executor. Tools follow spec/tools.json v\(Spec.version).",
            capabilities: .init(tools: .init(listChanged: false))
        )
        await server.withMethodHandler(ListTools.self) { _ in
            .init(tools: registry.listTools() + PerceptionTools.tools + AttentionTools.tools + PageTools.tools + PlaceTools.tools + TextTools.tools + SharpLook.tools)
        }
        await server.withMethodHandler(CallTool.self) { params in
            if PageTools.names.contains(params.name) {
                return await PageTools.call(params)
            }
            if SharpLook.names.contains(params.name) {
                return await SharpLook.call(params)
            }
            if TextTools.names.contains(params.name) {
                return await TextTools.call(params)
            }
            if PlaceTools.names.contains(params.name) {
                return await PlaceTools.call(params)
            }
            if AttentionTools.names.contains(params.name) {
                return await AttentionTools.call(params)
            }
            if PerceptionTools.names.contains(params.name) {
                return await PerceptionTools.call(params)
            }
            if !Spec.tools.contains(where: { $0.name == params.name }) {
                throw MCPError.invalidParams("Unknown tool: \(params.name)")
            }
            return await registry.call(params)
        }
        // A short reply with no action arrives as one notification nobody waits for.
        await server.onNotification(CaptionNotification.self) { message in
            AgentCursor.shared.caption(message.params.text, reply: true)
        }
        await server.onNotification(BusyNotification.self) { message in
            AgentCursor.shared.busy(message.params.on)
        }
        await server.onNotification(HostNotification.self) { message in
            HostWindows.shared.show(message.params.visible)
        }
        try await server.start(transport: StdioTransport())
        await server.waitUntilCompleted()
    }
}
