import AppKit
import CoreGraphics
import Foundation
import MCP

/// Private-framework shims, resolved at runtime so a missing symbol degrades to `unsupported`.
enum PrivateAPI {
    private static let displayServices = dlopen("/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices", RTLD_NOW)
    private static let skyLight = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_NOW)
    private static let coreBrightness = dlopen("/System/Library/PrivateFrameworks/CoreBrightness.framework/CoreBrightness", RTLD_NOW)
    private static let ioBluetooth = dlopen("/System/Library/Frameworks/IOBluetooth.framework/IOBluetooth", RTLD_NOW)

    private typealias GetBrightness = @convention(c) (UInt32, UnsafeMutablePointer<Float>) -> Int32
    private typealias SetBrightness = @convention(c) (UInt32, Float) -> Int32

    static func brightness(display: CGDirectDisplayID = CGMainDisplayID()) -> Float? {
        guard let h = displayServices, let s = dlsym(h, "DisplayServicesGetBrightness") else { return nil }
        var b: Float = 0
        return unsafeBitCast(s, to: GetBrightness.self)(display, &b) == 0 ? b : nil
    }

    @discardableResult
    static func setBrightness(_ v: Float, display: CGDirectDisplayID = CGMainDisplayID()) -> Bool {
        guard let h = displayServices, let s = dlsym(h, "DisplayServicesSetBrightness") else { return false }
        return unsafeBitCast(s, to: SetBrightness.self)(display, max(0, min(1, v))) == 0
    }

    static func darkModeLegacy() -> Bool? {
        guard let h = skyLight, let s = dlsym(h, "SLSGetAppearanceThemeLegacy") else { return nil }
        return unsafeBitCast(s, to: (@convention(c) () -> Bool).self)()
    }

    @discardableResult
    static func setDarkModeLegacy(_ on: Bool) -> Bool {
        guard let h = skyLight, let s = dlsym(h, "SLSSetAppearanceThemeLegacy") else { return false }
        unsafeBitCast(s, to: (@convention(c) (Bool) -> Void).self)(on)
        return true
    }

    private static func blueLightClient() -> NSObject? {
        _ = coreBrightness
        guard let cls = NSClassFromString("CBBlueLightClient") as? NSObject.Type else { return nil }
        return cls.init()
    }

    /// Night Shift state: (enabled-now, available). nil when the private class is missing.
    static func nightShift() -> (enabled: Bool, active: Bool)? {
        guard let c = blueLightClient() else { return nil }
        let sel = NSSelectorFromString("getBlueLightStatus:")
        guard c.responds(to: sel), let imp = class_getMethodImplementation(type(of: c), sel) as IMP? else { return nil }
        let buf = UnsafeMutableRawPointer.allocate(byteCount: 128, alignment: 8)
        defer { buf.deallocate() }
        memset(buf, 0, 128)
        typealias F = @convention(c) (AnyObject, Selector, UnsafeMutableRawPointer) -> Bool
        guard unsafeBitCast(imp, to: F.self)(c, sel, buf) else { return nil }
        let bytes = buf.assumingMemoryBound(to: UInt8.self)
        return (enabled: bytes[1] != 0, active: bytes[0] != 0)
    }

    @discardableResult
    static func setNightShift(_ on: Bool) -> Bool {
        guard let c = blueLightClient() else { return false }
        let sel = NSSelectorFromString("setEnabled:")
        guard c.responds(to: sel), let imp = class_getMethodImplementation(type(of: c), sel) as IMP? else { return false }
        typealias F = @convention(c) (AnyObject, Selector, Bool) -> Bool
        return unsafeBitCast(imp, to: F.self)(c, sel, on)
    }

    static func bluetoothPower() -> Bool? {
        guard let h = ioBluetooth, let s = dlsym(h, "IOBluetoothPreferenceGetControllerPowerState") else { return nil }
        return unsafeBitCast(s, to: (@convention(c) () -> Int32).self)() != 0
    }

    @discardableResult
    static func setBluetoothPower(_ on: Bool) -> Bool {
        guard let h = ioBluetooth, let s = dlsym(h, "IOBluetoothPreferenceSetControllerPowerState") else { return false }
        unsafeBitCast(s, to: (@convention(c) (Int32) -> Void).self)(on ? 1 : 0)
        return true
    }
}

enum DarkMode {
    /// Reads the effective appearance from the preference the system itself writes.
    static func isDark() -> Bool {
        if let v = PrivateAPI.darkModeLegacy() { return v }
        return UserDefaults.standard.string(forKey: "AppleInterfaceStyle") == "Dark"
    }
}

extension ToolRegistry {
    func registerDisplay() {
        register("display_set_brightness") { args in
            guard let pct = args.int("percent") else { throw ToolFailure(.failed, "missing argument: percent") }
            guard PrivateAPI.brightness() != nil else {
                throw ToolFailure(.unsupported, "this display has no software brightness control (external monitor or desktop Mac)")
            }
            // A target of 0 would black out the screen; keep a floor so the user can still see it.
            let target = max(1, pct)
            if args.dry { return args.wouldDo("set brightness to \(target)%", ["brightness": .int(target)]) }
            guard PrivateAPI.setBrightness(Float(target) / 100) else { throw ToolFailure(.failed, "could not set brightness") }
            try? await Task.sleep(nanoseconds: 60_000_000)
            let now = clampPercent(Double(PrivateAPI.brightness() ?? 0) * 100)
            return ToolOutput("Brightness set to \(now)%.", ["brightness": .int(now), "floor_applied": .bool(pct < 1)])
        }

        register("display_change_brightness") { args in
            guard let delta = args.int("delta") else { throw ToolFailure(.failed, "missing argument: delta") }
            guard let cur = PrivateAPI.brightness() else {
                throw ToolFailure(.unsupported, "this display has no software brightness control (external monitor or desktop Mac)")
            }
            let before = clampPercent(Double(cur) * 100)
            let target = max(1, min(100, before + delta))
            if args.dry { return args.wouldDo("change brightness from \(before)% to \(target)%", ["brightness": .int(target), "previous": .int(before)]) }
            guard PrivateAPI.setBrightness(Float(target) / 100) else { throw ToolFailure(.failed, "could not set brightness") }
            try? await Task.sleep(nanoseconds: 60_000_000)
            let now = clampPercent(Double(PrivateAPI.brightness() ?? 0) * 100)
            return ToolOutput("Brightness \(delta >= 0 ? "up" : "down") from \(before)% to \(now)%.",
                              ["brightness": .int(now), "previous": .int(before)])
        }

        register("display_get_brightness") { _ in
            guard let cur = PrivateAPI.brightness() else {
                throw ToolFailure(.unsupported, "this display has no software brightness control (external monitor or desktop Mac)")
            }
            let pct = clampPercent(Double(cur) * 100)
            return ToolOutput("Brightness is \(pct)%.", ["brightness": .int(pct)])
        }

        register("display_get_dark_mode") { _ in
            let on = DarkMode.isDark()
            return ToolOutput("Dark mode is \(on ? "on" : "off").", ["dark_mode": .bool(on)])
        }

        register("display_set_dark_mode") { args in
            guard let enabled = args.bool("enabled") else { throw ToolFailure(.failed, "missing argument: enabled") }
            let was = DarkMode.isDark()
            if was == enabled { return ToolOutput("Dark mode was already \(enabled ? "on" : "off").", ["dark_mode": .bool(enabled), "changed": .bool(false)]) }
            if args.dry { return args.wouldDo("turn dark mode \(enabled ? "on" : "off")", ["dark_mode": .bool(enabled), "changed": .bool(true)]) }
            var used = "skylight"
            if !PrivateAPI.setDarkModeLegacy(enabled) {
                used = "system_events"
                _ = try await Script.run("tell application \"System Events\" to tell appearance preferences to set dark mode to \(enabled)", target: "System Events")
            }
            for _ in 0..<20 {
                if DarkMode.isDark() == enabled { break }
                try? await Task.sleep(nanoseconds: 50_000_000)
            }
            if DarkMode.isDark() != enabled && used == "skylight" {
                _ = try await Script.run("tell application \"System Events\" to tell appearance preferences to set dark mode to \(enabled)", target: "System Events")
                used = "system_events"
            }
            let now = DarkMode.isDark()
            guard now == enabled else { throw ToolFailure(.failed, "appearance did not change") }
            return ToolOutput("Dark mode turned \(enabled ? "on" : "off").", ["dark_mode": .bool(now), "changed": .bool(true), "route": .string(used)])
        }

        register("display_set_night_light") { args in
            guard let enabled = args.bool("enabled") else { throw ToolFailure(.failed, "missing argument: enabled") }
            guard let st = PrivateAPI.nightShift() else { throw ToolFailure(.unsupported, "Night Shift is not available on this Mac") }
            if st.enabled == enabled { return ToolOutput("Night Shift was already \(enabled ? "on" : "off").", ["night_shift": .bool(enabled), "changed": .bool(false)]) }
            if args.dry { return args.wouldDo("turn Night Shift \(enabled ? "on" : "off")", ["night_shift": .bool(enabled), "changed": .bool(true)]) }
            guard PrivateAPI.setNightShift(enabled) else { throw ToolFailure(.failed, "could not change Night Shift") }
            try? await Task.sleep(nanoseconds: 150_000_000)
            let now = PrivateAPI.nightShift()?.enabled ?? enabled
            return ToolOutput("Night Shift turned \(now ? "on" : "off").", ["night_shift": .bool(now), "changed": .bool(true)])
        }
    }
}
