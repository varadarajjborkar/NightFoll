import AppKit
import ApplicationServices
import CoreGraphics
import Darwin
import Foundation

/// The terminal the agent runs in prints what the user said, so its windows are never part of what
/// the agent looks at: they are left out of screenshots, and a click on something seen behind them
/// raises that window first. The agent shows them again for a request that names the terminal.
/// An editor that hosts the agent (VS Code) is not hidden: the user works in it.
final class HostWindows: @unchecked Sendable {
    static let shared = HostWindows()

    static let terminals: Set<String> = [
        "com.apple.Terminal", "com.googlecode.iterm2", "com.github.wez.wezterm", "com.mitchellh.ghostty",
        "net.kovidgoyal.kitty", "org.alacritty", "io.alacritty", "co.zeit.hyper", "dev.warp.Warp-Stable",
    ]

    private let lock = NSLock()
    private var shown = false
    private lazy var found: pid_t? = Self.find(
        from: getpid(), parent: Self.parent,
        bundle: { NSRunningApplication(processIdentifier: $0)?.bundleIdentifier },
        inherited: ProcessInfo.processInfo.environment["__CFBundleIdentifier"],
        running: { NSRunningApplication.runningApplications(withBundleIdentifier: $0).first?.processIdentifier })

    /// Whether the request in hand names the terminal, so its windows are looked at after all.
    func show(_ visible: Bool) {
        lock.lock(); shown = visible; lock.unlock()
    }

    /// The process whose windows are hidden now; nil when there is none or they were asked for.
    func hidden() -> pid_t? {
        lock.lock(); defer { lock.unlock() }
        return shown ? nil : found
    }

    /// The first terminal on the parent chain; else the terminal the environment names (a
    /// multiplexer's server is not a child of the terminal that shows it).
    static func find(from start: pid_t, parent: (pid_t) -> pid_t?, bundle: (pid_t) -> String?,
                     inherited: String?, running: (String) -> pid_t?) -> pid_t? {
        var pid = start
        for _ in 0..<24 {
            guard let up = parent(pid), up > 1 else { break }
            if let id = bundle(up), terminals.contains(id) { return up }
            pid = up
        }
        guard let id = inherited, terminals.contains(id) else { return nil }
        return running(id)
    }

    static func parent(_ pid: pid_t) -> pid_t? {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid]
        guard sysctl(&mib, 4, &info, &size, nil, 0) == 0, size > 0 else { return nil }
        return info.kp_eproc.e_ppid
    }

    /// The process whose window is seen at `point` once the windows of `host` are left out; nil
    /// when the host does not lie over the point or nothing is under it. `windows` front to back.
    static func underneath(point: CGPoint, host: pid_t, windows: [WindowInfo]) -> pid_t? {
        let there = windows.filter { $0.bounds.contains(point) }
        guard there.first?.pid == host else { return nil }
        return there.first { $0.pid != host }?.pid
    }

    /// Bring forward the window seen at `point` in the screenshots, when the hidden terminal lies
    /// over it. Throws when it cannot be raised, so no click lands in the terminal.
    func uncover(_ point: CGPoint) async throws {
        guard let host = hidden() else { return }
        for attempt in 0..<2 {
            let windows = WindowKit.list(onScreenOnly: true).filter {
                $0.onScreen && NSRunningApplication(processIdentifier: $0.pid)?.activationPolicy == .regular
            }
            guard let pid = Self.underneath(point: point, host: host, windows: windows) else { return }
            if attempt == 1 {
                throw ToolFailure(.failed, "the terminal is over that place and the window behind it did not come forward")
            }
            NSRunningApplication(processIdentifier: pid)?.activate()
            AXUIElementSetAttributeValue(AXUIElementCreateApplication(pid), kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            try? await Task.sleep(nanoseconds: 200_000_000)
        }
    }
}
