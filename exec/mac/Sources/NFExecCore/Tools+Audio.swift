import CoreAudio
import Foundation
import MCP

private let noVolumeMessage = "the current output device has no software volume (for example an HDMI or digital output)"

extension ToolRegistry {
    func registerAudio() {
        @Sendable func state() throws -> (AudioObjectID, Int, Bool, String) {
            guard let dev = CoreAudioKit.defaultOutput() else { throw ToolFailure(.notFound, "no audio output device") }
            guard let v = CoreAudioKit.volume(dev) else { throw ToolFailure(.unsupported, noVolumeMessage) }
            let name = CoreAudioKit.string(dev, kAudioObjectPropertyName) ?? "output"
            return (dev, clampPercent(Double(v) * 100), CoreAudioKit.muted(dev) ?? false, name)
        }

        register("audio_get_volume") { _ in
            let (_, pct, muted, name) = try state()
            return ToolOutput("Volume is \(pct)%\(muted ? " (muted)" : "") on \(name).",
                              ["volume": .int(pct), "muted": .bool(muted), "device": .string(name)])
        }

        register("audio_set_volume") { args in
            guard let pct = args.int("percent") else { throw ToolFailure(.failed, "missing argument: percent") }
            let (dev, _, _, name) = try state()
            if args.dry { return args.wouldDo("set volume to \(pct)% on \(name)", ["volume": .int(pct), "device": .string(name)]) }
            guard CoreAudioKit.setVolume(dev, Float(pct) / 100) else { throw ToolFailure(.unsupported, noVolumeMessage) }
            // Raising the volume above zero while muted is what a person expects to unmute.
            if pct > 0, CoreAudioKit.muted(dev) == true { CoreAudioKit.setMuted(dev, false) }
            let now = clampPercent(Double(CoreAudioKit.volume(dev) ?? 0) * 100)
            return ToolOutput("Volume set to \(now)% on \(name).", ["volume": .int(now), "muted": .bool(CoreAudioKit.muted(dev) ?? false), "device": .string(name)])
        }

        register("audio_change_volume") { args in
            guard let delta = args.int("delta") else { throw ToolFailure(.failed, "missing argument: delta") }
            let (dev, before, _, name) = try state()
            let target = max(0, min(100, before + delta))
            if args.dry { return args.wouldDo("change volume from \(before)% to \(target)% on \(name)", ["volume": .int(target), "previous": .int(before), "device": .string(name)]) }
            guard CoreAudioKit.setVolume(dev, Float(target) / 100) else { throw ToolFailure(.unsupported, noVolumeMessage) }
            if delta > 0, CoreAudioKit.muted(dev) == true { CoreAudioKit.setMuted(dev, false) }
            let now = clampPercent(Double(CoreAudioKit.volume(dev) ?? 0) * 100)
            return ToolOutput("Volume \(delta >= 0 ? "up" : "down") from \(before)% to \(now)%.",
                              ["volume": .int(now), "previous": .int(before), "muted": .bool(CoreAudioKit.muted(dev) ?? false), "device": .string(name)])
        }

        register("audio_mute") { args in
            guard let muted = args.bool("muted") else { throw ToolFailure(.failed, "missing argument: muted") }
            guard let dev = CoreAudioKit.defaultOutput() else { throw ToolFailure(.notFound, "no audio output device") }
            if args.dry { return args.wouldDo(muted ? "mute the output" : "unmute the output", ["muted": .bool(muted)]) }
            if CoreAudioKit.setMuted(dev, muted) {
                return ToolOutput(muted ? "Muted." : "Unmuted.", ["muted": .bool(muted)])
            }
            // Devices without a mute switch: emulate with volume 0 and remember the old level.
            guard let cur = CoreAudioKit.volume(dev) else { throw ToolFailure(.unsupported, noVolumeMessage) }
            let key = "nightfoll.premute.\(dev)"
            if muted {
                if cur > 0 { UserDefaults.standard.set(Double(cur), forKey: key) }
                CoreAudioKit.setVolume(dev, 0)
            } else {
                let prev = UserDefaults.standard.double(forKey: key)
                CoreAudioKit.setVolume(dev, Float(prev > 0 ? prev : 0.5))
            }
            return ToolOutput(muted ? "Muted (volume 0)." : "Unmuted.", ["muted": .bool(muted), "emulated": .bool(true)])
        }

        register("audio_set_output_device") { args in
            let query = try args.requireString("device")
            let outs = CoreAudioKit.devices().filter { $0.isOutput }
            guard !outs.isEmpty else { throw ToolFailure(.notFound, "no output devices") }
            let q = Fuzzy.squash(query)
            let synonyms: [String: [String]] = [
                "speakers": ["speaker", "builtin"], "speaker": ["speaker", "builtin"], "builtin": ["builtin"],
                "headphones": ["headphone", "airpods", "bluetooth"], "headset": ["headset", "headphone", "airpods"],
                "bluetooth": ["bluetooth"], "airpods": ["airpods"], "hdmi": ["hdmi", "display"], "monitor": ["display", "hdmi"],
                "tv": ["tv", "hdmi", "display"], "usb": ["usb"],
            ]
            var scored: [(AudioDevice, Double)] = outs.map { d in
                let n = Fuzzy.squash(d.name)
                var s = 0.0
                if n == q { s = 1 } else if n.contains(q) { s = 0.9 } else if q.contains(n) { s = 0.8 }
                else {
                    s = Fuzzy.jaroWinkler(q, n) * 0.7
                    for (k, words) in synonyms where q.contains(k) {
                        let tn = CoreAudioKit.transportName(d.transport)
                        if words.contains(where: { n.contains($0) || tn.contains($0) }) { s = max(s, 0.75) }
                    }
                }
                return (d, s)
            }.filter { $0.1 >= 0.6 }
            scored.sort { $0.1 > $1.1 }
            guard let best = scored.first else {
                throw ToolFailure(.notFound, "no output device matches '\(query)'", extra: ["devices": .strings(outs.map(\.name))])
            }
            if scored.count > 1, scored[1].1 >= best.1 - 0.001, scored[1].0.id != best.0.id, best.1 < 1 {
                throw ToolFailure(.ambiguous, "'\(query)' matches \(scored.map { $0.0.name }.joined(separator: ", "))",
                                  extra: ["candidates": .strings(scored.map { $0.0.name })])
            }
            let already = CoreAudioKit.defaultOutput() == best.0.id
            if args.dry {
                return args.wouldDo(already ? "keep \(best.0.name) as the output" : "switch output to \(best.0.name)",
                                    ["device": .string(best.0.name), "uid": .string(best.0.uid), "changed": .bool(!already), "available": .strings(outs.map(\.name))])
            }
            if !already, !CoreAudioKit.setDefaultOutput(best.0.id) {
                throw ToolFailure(.failed, "could not switch output to \(best.0.name)")
            }
            return ToolOutput(already ? "\(best.0.name) is already the output." : "Output switched to \(best.0.name).",
                              ["device": .string(best.0.name), "uid": .string(best.0.uid), "changed": .bool(!already),
                               "available": .strings(outs.map(\.name))])
        }
    }
}
