import Foundation
import NFExecCore

var config = ExecConfig.fromEnvironment()
var args = Array(CommandLine.arguments.dropFirst())
if args.contains("--dry-run") { config.dryRun = true }
if args.contains("--version") {
    print("nf-exec-mac \(ExecServer.serverVersion) spec \(Spec.version)")
    exit(0)
}
if args.contains("--help") || args.contains("-h") {
    print("""
    nf-exec-mac: NightFoll macOS executor, an MCP server on stdio.
    usage: nf-exec-mac [--dry-run] [--version] [--permissions] [--request-permissions] [--list-implemented]
      --dry-run              every state-changing tool resolves and validates, then reports without acting
      --permissions          print TCC permission status as JSON and exit (never prompts)
      --request-permissions  ask macOS for Accessibility, Screen Recording and Automation consent (shows prompts)
      --list-implemented     print the tools this build implements and exit
    """)
    exit(0)
}
if args.contains("--list-implemented") {
    let reg = ToolRegistry(config: config)
    let missing = Spec.tools.map(\.name).filter { !reg.implemented.contains($0) }
    print("implemented \(reg.implemented.count)/\(Spec.tools.count)")
    if !missing.isEmpty { print("missing: \(missing.joined(separator: ", "))") }
    exit(0)
}
if args.contains("--permissions") {
    print(PermissionProbe.statusJSON())
    exit(0)
}

if args.contains("--request-permissions") {
    PermissionProbe.requestAll()
    print(PermissionProbe.statusJSON())
    exit(0)
}

// A stopped executor must not leave a key or mouse button pressed (spec conventions.holds).
var signalSources: [DispatchSourceSignal] = []
for sig in [SIGTERM, SIGINT, SIGHUP] {
    signal(sig, SIG_IGN)
    let src = DispatchSource.makeSignalSource(signal: sig, queue: .global(qos: .userInitiated))
    src.setEventHandler {
        InputSystem.releaseAllActive()
        exit(0)
    }
    src.resume()
    signalSources.append(src)
}

let registry = ToolRegistry(config: config)
Task {
    do {
        try await ExecServer.runStdio(registry: registry)
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("nf-exec-mac: fatal: \(error)\n".utf8))
        exit(1)
    }
}
dispatchMain()
