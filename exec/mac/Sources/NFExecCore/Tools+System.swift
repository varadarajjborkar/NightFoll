import AppKit
import CoreGraphics
import CoreWLAN
import Foundation
import MCP

enum SystemState {
    static func wifiPower() -> Bool? { CWWiFiClient.shared().interface()?.powerOn() }

    static func setWifi(_ on: Bool) throws {
        guard let iface = CWWiFiClient.shared().interface() else { throw ToolFailure(.unsupported, "no Wi-Fi interface on this Mac") }
        do { try iface.setPower(on) } catch {
            throw ToolFailure(.failed, "could not turn Wi-Fi \(on ? "on" : "off"): \(error.localizedDescription)")
        }
    }

    static func screenshotDirectory() -> String {
        if let loc = UserDefaults(suiteName: "com.apple.screencapture")?.string(forKey: "location") {
            let p = (loc as NSString).expandingTildeInPath
            if FileManager.default.fileExists(atPath: p) { return p }
        }
        return NSHomeDirectory() + "/Desktop"
    }
}

/// Focus / Do Not Disturb has no public API and its XPC service rejects unsigned callers.
/// Routes, in order: a user Shortcut named "NightFoll DND On/Off" (or "Do Not Disturb On/Off"),
/// then the Control Center Focus tile through Accessibility.
enum FocusControl {
    static func shortcutNames(enabled: Bool) -> [String] {
        let s = enabled ? "On" : "Off"
        return ["NightFoll DND \(s)", "Do Not Disturb \(s)", "DND \(s)"]
    }

    static func installedShortcuts() async -> Set<String> {
        let r = await Shell.run("/usr/bin/shortcuts", ["list"], timeout: 8)
        return Set(r.stdout.split(separator: "\n").map { String($0).trimmingCharacters(in: .whitespaces) })
    }

    static func set(_ enabled: Bool) async throws -> String {
        let have = await installedShortcuts()
        for name in shortcutNames(enabled: enabled) where have.contains(name) {
            let r = await Shell.run("/usr/bin/shortcuts", ["run", name], timeout: 15)
            if r.status == 0 { return "shortcut:\(name)" }
        }
        return try await viaControlCenter(enabled)
    }

    /// Opens Control Center and toggles the Focus tile. Needs Accessibility consent.
    static func viaControlCenter(_ enabled: Bool) async throws -> String {
        guard AXIsProcessTrusted() else {
            throw ToolFailure.denied(.accessibility,
                "Do Not Disturb has no direct API; it needs Accessibility consent, or a Shortcut named 'NightFoll DND \(enabled ? "On" : "Off")' that runs Set Focus",
                target: "Control Center")
        }
        let script = """
        tell application "System Events"
          tell process "ControlCenter"
            click (first menu bar item of menu bar 1 whose description contains "Focus" or description contains "Control Center")
            delay 0.5
            set found to ""
            repeat with e in (entire contents of window 1)
              try
                if (class of e is checkbox or class of e is button) and (description of e contains "Do Not Disturb" or title of e contains "Do Not Disturb" or description of e contains "Focus") then
                  set found to e
                  exit repeat
                end if
              end try
            end repeat
            if found is not "" then
              set v to value of found
              if (v is 1) is not \(enabled) then click found
            end if
            key code 53
          end tell
        end tell
        """
        _ = try await Script.run(script, target: "System Events", timeout: 20)
        return "control_center"
    }
}

/// Read-only state of the features system_toggle controls. nil means the state cannot be read here.
enum ToggleState {
    static let features = ["wifi", "bluetooth", "do_not_disturb", "airplane_mode"]
    static let airplaneKey = "nightfoll.airplane.restore"

    /// Parses ~/Library/DoNotDisturb/DB/Assertions.json: Focus is on while any store assertion record exists.
    static func parseFocusAssertions(_ data: Data) -> Bool? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let entries = root["data"] as? [[String: Any]] else { return nil }
        return entries.contains { !(($0["storeAssertionRecords"] as? [Any]) ?? []).isEmpty }
    }

    static func focusEnabled() -> Bool? {
        let url = URL(fileURLWithPath: NSHomeDirectory() + "/Library/DoNotDisturb/DB/Assertions.json")
        guard let data = try? Data(contentsOf: url) else { return nil }
        return parseFocusAssertions(data)
    }

    /// Airplane mode is emulated on macOS: on when we turned the radios off, or both radios are off.
    static func airplane(wifi: Bool?, bluetooth: Bool?, restorePending: Bool) -> Bool? {
        if restorePending { return true }
        guard let wifi, let bluetooth else { return nil }
        return !wifi && !bluetooth
    }

    static func read(_ feature: String) -> Bool? {
        switch feature {
        case "wifi": return SystemState.wifiPower()
        case "bluetooth": return PrivateAPI.bluetoothPower()
        case "do_not_disturb": return focusEnabled()
        case "airplane_mode":
            return airplane(wifi: SystemState.wifiPower(), bluetooth: PrivateAPI.bluetoothPower(),
                            restorePending: UserDefaults.standard.dictionary(forKey: airplaneKey) != nil)
        default: return nil
        }
    }
}

extension ToolRegistry {
    func registerSystem() {
        let cfg = config
        register("system_get_toggle") { args in
            if let feature = args.string("feature") {
                guard let on = ToggleState.read(feature) else {
                    throw ToolFailure(.unsupported, "the state of \(feature.replacingOccurrences(of: "_", with: " ")) cannot be read on this Mac")
                }
                return ToolOutput("\(feature.replacingOccurrences(of: "_", with: " ").capitalizedFirst) is \(on ? "on" : "off").",
                                  ["feature": .string(feature), "enabled": .bool(on), "toggles": .object([feature: .bool(on)])])
            }
            var toggles: [String: Value] = [:]
            var parts: [String] = []
            for f in ToggleState.features {
                let v = ToggleState.read(f)
                toggles[f] = v.map { .bool($0) } ?? .null
                parts.append("\(f.replacingOccurrences(of: "_", with: " ")) \(v.map { $0 ? "on" : "off" } ?? "unknown")")
            }
            return ToolOutput(parts.joined(separator: ", ").capitalizedFirst + ".", ["toggles": .object(toggles)])
        }

        register("system_toggle") { args in
            let feature = try args.requireString("feature")
            guard let enabled = args.bool("enabled") else { throw ToolFailure(.failed, "missing argument: enabled") }
            if args.dry {
                var route = "direct"
                if feature == "do_not_disturb" {
                    let have = await FocusControl.installedShortcuts()
                    route = FocusControl.shortcutNames(enabled: enabled).first(where: { have.contains($0) }).map { "shortcut:\($0)" }
                        ?? (AXIsProcessTrusted() ? "control_center" : "unavailable_needs_accessibility_or_shortcut")
                }
                let current: Value = feature == "wifi" ? (SystemState.wifiPower().map { .bool($0) } ?? .null)
                    : feature == "bluetooth" ? (PrivateAPI.bluetoothPower().map { .bool($0) } ?? .null) : .null
                return args.wouldDo("turn \(feature.replacingOccurrences(of: "_", with: " ")) \(enabled ? "on" : "off")",
                                    ["feature": .string(feature), "enabled": .bool(enabled), "route": .string(route), "current": current])
            }
            switch feature {
            case "wifi":
                let was = SystemState.wifiPower()
                if was == enabled { return ToolOutput("Wi-Fi was already \(enabled ? "on" : "off").", ["feature": .string(feature), "enabled": .bool(enabled), "changed": .bool(false)]) }
                try SystemState.setWifi(enabled)
                for _ in 0..<20 { if SystemState.wifiPower() == enabled { break }; try? await Task.sleep(nanoseconds: 100_000_000) }
                return ToolOutput("Wi-Fi turned \(enabled ? "on" : "off").", ["feature": .string(feature), "enabled": .bool(enabled), "changed": .bool(true)])
            case "bluetooth":
                guard let was = PrivateAPI.bluetoothPower() else { throw ToolFailure(.unsupported, "Bluetooth control is not available") }
                if was == enabled { return ToolOutput("Bluetooth was already \(enabled ? "on" : "off").", ["feature": .string(feature), "enabled": .bool(enabled), "changed": .bool(false)]) }
                PrivateAPI.setBluetoothPower(enabled)
                for _ in 0..<30 { if PrivateAPI.bluetoothPower() == enabled { break }; try? await Task.sleep(nanoseconds: 100_000_000) }
                guard PrivateAPI.bluetoothPower() == enabled else { throw ToolFailure(.failed, "Bluetooth did not change state") }
                return ToolOutput("Bluetooth turned \(enabled ? "on" : "off").", ["feature": .string(feature), "enabled": .bool(enabled), "changed": .bool(true)])
            case "airplane_mode":
                // macOS has no airplane mode. Emulate it: radios off, remembering what was on.
                let key = ToggleState.airplaneKey
                let ud = UserDefaults.standard
                if enabled {
                    let wasWifi = SystemState.wifiPower() ?? false
                    let wasBT = PrivateAPI.bluetoothPower() ?? false
                    if wasWifi || wasBT { ud.set(["wifi": wasWifi, "bluetooth": wasBT], forKey: key) }
                    if wasWifi { try SystemState.setWifi(false) }
                    if wasBT { PrivateAPI.setBluetoothPower(false) }
                    return ToolOutput("Airplane mode on: Wi-Fi and Bluetooth are off.", ["feature": .string(feature), "enabled": .bool(true), "emulated": .bool(true)])
                }
                let saved = ud.dictionary(forKey: key) as? [String: Bool]
                if saved?["wifi"] ?? true { try SystemState.setWifi(true) }
                if saved?["bluetooth"] ?? true { PrivateAPI.setBluetoothPower(true) }
                ud.removeObject(forKey: key)
                return ToolOutput("Airplane mode off: Wi-Fi and Bluetooth restored.", ["feature": .string(feature), "enabled": .bool(false), "emulated": .bool(true)])
            case "do_not_disturb":
                let route = try await FocusControl.set(enabled)
                return ToolOutput("Do Not Disturb turned \(enabled ? "on" : "off").", ["feature": .string(feature), "enabled": .bool(enabled), "route": .string(route)])
            default:
                throw ToolFailure(.failed, "unknown feature '\(feature)'")
            }
        }

        register("system_lock") { _ in
            if cfg.dryRun { return ToolOutput("Dry run: would lock the screen.", ["dry_run": .bool(true)]) }
            if let h = dlopen("/System/Library/PrivateFrameworks/login.framework/login", RTLD_NOW), let s = dlsym(h, "SACLockScreenImmediate") {
                unsafeBitCast(s, to: (@convention(c) () -> Int32).self)()
                return ToolOutput("Screen locked.", ["route": .string("login.SACLockScreenImmediate")])
            }
            guard CGPreflightPostEventAccess() || AXIsProcessTrusted() else {
                throw ToolFailure.denied(.accessibility, "locking needs Accessibility to send ctrl+cmd+q")
            }
            try Keyboard.press(chord: "ctrl+cmd+q")
            return ToolOutput("Screen locked.", ["route": .string("ctrl+cmd+q")])
        }

        register("system_sleep") { _ in
            if cfg.dryRun { return ToolOutput("Dry run: would put the Mac to sleep.", ["dry_run": .bool(true)]) }
            let r = await Shell.run("/usr/bin/pmset", ["sleepnow"], timeout: 10)
            if r.status != 0 { throw ToolFailure(.failed, "pmset sleepnow failed: \(r.stderr.trimmingCharacters(in: .whitespacesAndNewlines))") }
            return ToolOutput("Going to sleep.", ["route": .string("pmset")])
        }

        register("system_screenshot") { args in
            let target = args.string("target") ?? "screen"
            if args.dry { return args.wouldDo("save a \(target) screenshot to \(SystemState.screenshotDirectory())", ["target": .string(target)]) }
            guard CGPreflightScreenCaptureAccess() else {
                throw ToolFailure.denied(.screenRecording, "screenshots need Screen Recording permission")
            }
            let df = DateFormatter()
            df.locale = Locale(identifier: "en_US_POSIX")
            df.dateFormat = "yyyy-MM-dd 'at' h.mm.ss a"
            let path = SystemState.screenshotDirectory() + "/Screenshot \(df.string(from: Date())).png"
            var cmd = ["-x", "-t", "png"]
            if target == "window" {
                guard let wid = WindowKit.frontWindowID() else { throw ToolFailure(.notFound, "no front window to capture") }
                cmd += ["-l", String(wid), "-o"]
            }
            cmd.append(path)
            let r = await Shell.run("/usr/sbin/screencapture", cmd, timeout: 15)
            guard r.status == 0, FileManager.default.fileExists(atPath: path) else {
                throw ToolFailure(.failed, "screencapture failed: \(r.stderr.trimmingCharacters(in: .whitespacesAndNewlines))")
            }
            return ToolOutput("Saved a screenshot to \((path as NSString).lastPathComponent).", ["path": .string(path), "target": .string(target)])
        }
    }
}

extension String {
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}
