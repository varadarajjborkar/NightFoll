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
      --diagnose-menubar     print the menu bar status items this build can see (read only, no clicks) and exit
      --diagnose-tabs [name] print the tab strip of a running browser as this build reads it (read only) and exit
    """)
    exit(0)
}
if args.contains("--mac-sound") {
    signal(SIGPIPE, SIG_IGN)
    MacSound.run()
}
if args.contains("--list-implemented") {
    let reg = ToolRegistry(config: config)
    let missing = Spec.tools.map(\.name).filter { !reg.implemented.contains($0) }
    print("implemented \(reg.implemented.count)/\(Spec.tools.count)")
    if !missing.isEmpty { print("missing: \(missing.joined(separator: ", "))") }
    exit(0)
}
if let i = args.firstIndex(of: "--diagnose-tabs") {
    let name = args.dropFirst(i + 1).first.flatMap { $0.hasPrefix("--") ? nil : $0 }
    print(TabStripDiagnostic.report(browser: name), terminator: "")
    exit(0)
}
if args.contains("--diagnose-menubar") {
    print(MenuBarDiagnostic.report(), terminator: "")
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

// The agent cursor: a second, click-through pointer drawn by this process. Not in dry-run mode, where
// nothing may appear on screen. NIGHTFOLL_AGENT_CURSOR=0 turns it off (and restores the old input route).
AgentCursorSetup.start(dryRun: config.dryRun)

let registry = ToolRegistry(config: config)
Task.detached {  // off the main actor: the main thread must stay free to run the run loop below
    do {
        try await ExecServer.runStdio(registry: registry)
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("nf-exec-mac: fatal: \(error)\n".utf8))
        exit(1)
    }
}
// Run the main run loop rather than dispatchMain() so main-thread run loop sources work. This alone
// did not refresh NSWorkspace's cached app state in this process (live demo 2026-12-20), so app
// state is read fresh through AppResolver (freshRunning, frontmost, isActive, alive) instead.
// The main dispatch queue is still drained by the run loop. The timer keeps the loop running.
let keepAlive = Timer(timeInterval: 86_400, repeats: true) { _ in }
RunLoop.main.add(keepAlive, forMode: .default)
RunLoop.main.run()
