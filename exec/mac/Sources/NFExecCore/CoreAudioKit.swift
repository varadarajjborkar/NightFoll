import CoreAudio
import Foundation

/// kAudioHardwareServiceDeviceProperty_VirtualMainVolume (vmvc); not exported by the current SDK headers.
let kVirtualMainVolume: AudioObjectPropertySelector = 0x766D7663

struct AudioDevice: Sendable {
    var id: AudioObjectID
    var name: String
    var uid: String
    var isOutput: Bool
    var transport: UInt32
}

/// Thin CoreAudio wrappers: default output device, volume, mute, device list and switching.
enum CoreAudioKit {
    static func addr(_ sel: AudioObjectPropertySelector, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal,
                     element: AudioObjectPropertyElement = kAudioObjectPropertyElementMain) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress(mSelector: sel, mScope: scope, mElement: element)
    }

    static func get<T>(_ obj: AudioObjectID, _ a: AudioObjectPropertyAddress, _ zero: T) -> T? {
        var a = a
        guard AudioObjectHasProperty(obj, &a) else { return nil }
        var v = zero
        var size = UInt32(MemoryLayout<T>.size)
        let st = AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &v)
        return st == noErr ? v : nil
    }

    @discardableResult
    static func set<T>(_ obj: AudioObjectID, _ a: AudioObjectPropertyAddress, _ value: T) -> Bool {
        var a = a
        var settable: DarwinBoolean = false
        guard AudioObjectHasProperty(obj, &a), AudioObjectIsPropertySettable(obj, &a, &settable) == noErr, settable.boolValue else { return false }
        var v = value
        return AudioObjectSetPropertyData(obj, &a, 0, nil, UInt32(MemoryLayout<T>.size), &v) == noErr
    }

    static func defaultOutput() -> AudioObjectID? {
        guard let d: AudioObjectID = get(AudioObjectID(kAudioObjectSystemObject), addr(kAudioHardwarePropertyDefaultOutputDevice), 0), d != 0 else { return nil }
        return d
    }

    static func string(_ obj: AudioObjectID, _ sel: AudioObjectPropertySelector) -> String? {
        var a = addr(sel)
        guard AudioObjectHasProperty(obj, &a) else { return nil }
        var cf: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        guard AudioObjectGetPropertyData(obj, &a, 0, nil, &size, &cf) == noErr, let s = cf else { return nil }
        return s.takeRetainedValue() as String
    }

    static func hasOutputStreams(_ obj: AudioObjectID) -> Bool {
        var a = addr(kAudioDevicePropertyStreams, scope: kAudioObjectPropertyScopeOutput)
        var size: UInt32 = 0
        return AudioObjectGetPropertyDataSize(obj, &a, 0, nil, &size) == noErr && size > 0
    }

    static func devices() -> [AudioDevice] {
        var a = addr(kAudioHardwarePropertyDevices)
        var size: UInt32 = 0
        let sys = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(sys, &a, 0, nil, &size) == noErr else { return [] }
        var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(sys, &a, 0, nil, &size, &ids) == noErr else { return [] }
        return ids.map { id in
            AudioDevice(id: id, name: string(id, kAudioObjectPropertyName) ?? "device \(id)",
                        uid: string(id, kAudioDevicePropertyDeviceUID) ?? "",
                        isOutput: hasOutputStreams(id),
                        transport: get(id, addr(kAudioDevicePropertyTransportType), UInt32(0)) ?? 0)
        }
    }

    /// Output volume in 0...1, using the virtual main volume (what the menu bar slider shows).
    static func volume(_ dev: AudioObjectID) -> Float? {
        if let v: Float32 = get(dev, addr(kVirtualMainVolume, scope: kAudioObjectPropertyScopeOutput), 0) { return v }
        if let v: Float32 = get(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 0), 0) { return v }
        let l: Float32? = get(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 1), 0)
        let r: Float32? = get(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 2), 0)
        if let l, let r { return (l + r) / 2 }
        return l ?? r
    }

    @discardableResult
    static func setVolume(_ dev: AudioObjectID, _ v: Float) -> Bool {
        let value = max(0, min(1, v))
        if set(dev, addr(kVirtualMainVolume, scope: kAudioObjectPropertyScopeOutput), Float32(value)) { return true }
        if set(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 0), Float32(value)) { return true }
        let a = set(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 1), Float32(value))
        let b = set(dev, addr(kAudioDevicePropertyVolumeScalar, scope: kAudioObjectPropertyScopeOutput, element: 2), Float32(value))
        return a || b
    }

    static func muted(_ dev: AudioObjectID) -> Bool? {
        for el: AudioObjectPropertyElement in [kAudioObjectPropertyElementMain, 1] {
            if let m: UInt32 = get(dev, addr(kAudioDevicePropertyMute, scope: kAudioObjectPropertyScopeOutput, element: el), 0) { return m != 0 }
        }
        return nil
    }

    @discardableResult
    static func setMuted(_ dev: AudioObjectID, _ on: Bool) -> Bool {
        var ok = false
        for el: AudioObjectPropertyElement in [kAudioObjectPropertyElementMain, 1, 2] {
            if set(dev, addr(kAudioDevicePropertyMute, scope: kAudioObjectPropertyScopeOutput, element: el), UInt32(on ? 1 : 0)) { ok = true }
        }
        return ok
    }

    @discardableResult
    static func setDefaultOutput(_ dev: AudioObjectID) -> Bool {
        let sys = AudioObjectID(kAudioObjectSystemObject)
        let a = set(sys, addr(kAudioHardwarePropertyDefaultOutputDevice), dev)
        let b = set(sys, addr(kAudioHardwarePropertyDefaultSystemOutputDevice), dev)
        return a && b
    }

    static func transportName(_ t: UInt32) -> String {
        switch t {
        case kAudioDeviceTransportTypeBuiltIn: return "built-in"
        case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE: return "bluetooth"
        case kAudioDeviceTransportTypeUSB: return "usb"
        case kAudioDeviceTransportTypeHDMI, kAudioDeviceTransportTypeDisplayPort: return "display"
        case kAudioDeviceTransportTypeAirPlay: return "airplay"
        case kAudioDeviceTransportTypeVirtual, kAudioDeviceTransportTypeAggregate: return "virtual"
        default: return "other"
        }
    }
}
