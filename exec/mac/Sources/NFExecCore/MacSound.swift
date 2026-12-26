import AVFoundation
import CoreAudio
import Foundation

/// A copy of what the Mac plays, on stdout, for the speech side: it is taken out of what the
/// microphone hears. It only listens. No device, volume or format is changed, and the copy goes
/// through a private device of its own, so headphones keep the quality they have.
///
/// The stream is a row of records, little endian: "NFMS", the number of samples (UInt32), the
/// sample rate (Float64), when the first sample was played and when the record was written (UInt64,
/// nanoseconds of the host clock), then the samples, one channel of Float32.
public enum MacSound {
    public static func run() -> Never {
        guard #available(macOS 14.2, *) else {
            FileHandle.standardError.write(Data("mac sound: needs macOS 14.2\n".utf8))
            exit(1)
        }
        let copy = MacSoundCopy()
        do { try copy.begin() } catch {
            FileHandle.standardError.write(Data("mac sound: \(error.localizedDescription)\n".utf8))
            exit(1)
        }
        // The reader is gone: so is the need.
        DispatchQueue.global().async {
            while true {
                sleep(2)
                if getppid() == 1 { copy.end(); exit(0) }
            }
        }
        dispatchMain()
    }

    static func now() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

    /// One channel from interleaved ones.
    static func mono(_ x: UnsafeBufferPointer<Float>, channels: Int) -> [Float] {
        if channels <= 1 { return Array(x) }
        return stride(from: 0, to: x.count - x.count % channels, by: channels).map { i in
            var sum: Float = 0
            for c in 0..<channels { sum += x[i + c] }
            return sum / Float(channels)
        }
    }

    static func record(_ samples: [Float], rate: Double, first: UInt64, written: UInt64) -> Data {
        var d = Data("NFMS".utf8)
        withUnsafeBytes(of: UInt32(samples.count).littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: rate.bitPattern.littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: first.littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: written.littleEndian) { d.append(contentsOf: $0) }
        samples.withUnsafeBytes { d.append(contentsOf: $0) }
        return d
    }
}

struct MacSoundError: LocalizedError {
    let what: String, status: OSStatus
    var errorDescription: String? { "\(what) (\(status))" }
}

private func check(_ s: OSStatus, _ what: String) throws { if s != noErr { throw MacSoundError(what: what, status: s) } }

private func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
}

/// Keeps a tap alive: a new one when the output changes or the old one went dead.
@available(macOS 14.2, *)
final class MacSoundCopy: @unchecked Sendable {
    private let queue = DispatchQueue(label: "nf.macsound")
    private var tap: MacSoundTap?
    private var timer: DispatchSourceTimer?
    private var sources: [DispatchSourceSignal] = []
    private var silentSince = MacSound.now()
    private var renewed = MacSound.now()
    /// The silence a new tap was already made for: a paused video is silent for as long as it likes.
    private var triedFor: UInt64 = 0
    private var everHeard = false
    private var tries = 0

    func begin() throws {
        try queue.sync { try open() }
        var a = address(kAudioHardwarePropertyDefaultOutputDevice)
        AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &a, queue) { [weak self] _, _ in self?.renew() }
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now() + 2, repeating: 2)
        t.setEventHandler { [weak self] in self?.look() }
        t.resume()
        timer = t
        for sig in [SIGTERM, SIGINT, SIGHUP] {
            signal(sig, SIG_IGN)
            let s = DispatchSource.makeSignalSource(signal: sig, queue: .global())
            s.setEventHandler { self.end(); exit(0) }
            s.resume()
            sources.append(s)
        }
    }

    func end() { queue.sync { tap?.stop(); tap = nil } }

    private func open() throws {
        let t = MacSoundTap(queue: queue) { [weak self] samples, rate, first in
            if samples.contains(where: { $0 != 0 }) {
                self?.silentSince = MacSound.now()
                self?.everHeard = true
            }
            let d = MacSound.record(samples, rate: rate, first: first, written: MacSound.now())
            d.withUnsafeBytes { raw in
                var at = 0
                while at < raw.count {
                    let n = write(1, raw.baseAddress! + at, raw.count - at)
                    if n <= 0 { exit(0) }
                    at += n
                }
            }
        }
        try t.start()
        tap = t
        renewed = MacSound.now()
    }

    private func renew() {
        tap?.stop()
        tap = nil
        try? open()
    }

    /// A tap can go on giving zeros, or nothing, while the Mac is playing: then a new one is made.
    /// One made before the user allowed it stays silent for good. So until something was heard once,
    /// it is tried every few seconds, and after that once for a silence.
    private func look() {
        let now = MacSound.now(), s: UInt64 = 1_000_000_000
        guard tap != nil else { return renew() }
        guard now - silentSince > (everHeard ? 8 : 4) * s, now - renewed > (everHeard ? 20 : 4) * s,
              !everHeard || triedFor != silentSince, Self.somethingPlays() else { return }
        triedFor = silentSince
        tries += 1
        if !everHeard, tries == 5 {
            FileHandle.standardError.write(Data("mac sound: no copy of what is played has come in yet. If something is playing now, allow this terminal in System Settings > Privacy & Security > Screen & System Audio Recording, or a video may be taken for you.\n".utf8))
        }
        renew()
    }

    static func somethingPlays() -> Bool {
        var a = address(kAudioHardwarePropertyProcessObjectList), size: UInt32 = 0
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(system, &a, 0, nil, &size) == noErr else { return false }
        var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &a, 0, nil, &size, &ids) == noErr else { return false }
        return ids.contains { id in
            var a = address(kAudioProcessPropertyIsRunningOutput), on: UInt32 = 0, n = UInt32(MemoryLayout<UInt32>.size)
            return AudioObjectGetPropertyData(id, &a, 0, nil, &n, &on) == noErr && on != 0
        }
    }
}

@available(macOS 14.2, *)
final class MacSoundTap: @unchecked Sendable {
    private var tap = AudioObjectID(kAudioObjectUnknown)
    private var device = AudioObjectID(kAudioObjectUnknown)
    private var proc: AudioDeviceIOProcID?
    private let queue: DispatchQueue
    private let give: ([Float], Double, UInt64) -> Void

    init(queue: DispatchQueue, give: @escaping ([Float], Double, UInt64) -> Void) {
        self.queue = queue
        self.give = give
    }

    func start() throws {
        do { try open() } catch { stop(); throw error }
    }

    private func open() throws {
        let d = CATapDescription(stereoGlobalTapButExcludeProcesses: [])
        d.name = "NightFoll listens for what the Mac says"
        d.isPrivate = true
        d.muteBehavior = .unmuted
        try check(AudioHardwareCreateProcessTap(d, &tap), "macOS did not allow a copy of the sound")
        var format = AudioStreamBasicDescription()
        var size = UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
        var a = address(kAudioTapPropertyFormat)
        try check(AudioObjectGetPropertyData(tap, &a, 0, nil, &size, &format), "no format")
        let settings: [String: Any] = [
            kAudioAggregateDeviceNameKey: "NightFoll copy", kAudioAggregateDeviceUIDKey: "nightfoll.copy.\(UUID().uuidString)",
            kAudioAggregateDeviceIsPrivateKey: true, kAudioAggregateDeviceIsStackedKey: false, kAudioAggregateDeviceTapAutoStartKey: true,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapUIDKey: d.uuid.uuidString, kAudioSubTapDriftCompensationKey: true]],
        ]
        try check(AudioHardwareCreateAggregateDevice(settings as CFDictionary, &device), "no private device")
        let separate = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        let channels = separate ? 1 : Int(format.mChannelsPerFrame), rate = format.mSampleRate, give = give
        try check(AudioDeviceCreateIOProcIDWithBlock(&proc, device, queue) { now, input, time, _, _ in
            let list = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
            guard let b = list.first, let p = b.mData else { return }
            let x = UnsafeBufferPointer(start: p.assumingMemoryBound(to: Float.self), count: Int(b.mDataByteSize) / 4)
            let t = time.pointee.mFlags.contains(.hostTimeValid) ? time.pointee.mHostTime : now.pointee.mHostTime
            give(MacSound.mono(x, channels: channels), rate, AudioConvertHostTimeToNanos(t))
        }, "no reader")
        try check(AudioDeviceStart(device, proc), "the copy did not start")
    }

    func stop() {
        if let proc { AudioDeviceStop(device, proc); AudioDeviceDestroyIOProcID(device, proc) }
        if device != kAudioObjectUnknown { AudioHardwareDestroyAggregateDevice(device) }
        if tap != kAudioObjectUnknown { AudioHardwareDestroyProcessTap(tap) }
        proc = nil
        device = AudioObjectID(kAudioObjectUnknown)
        tap = AudioObjectID(kAudioObjectUnknown)
    }
}
