import CoreML
import FluidAudio
import Foundation

// Parakeet on the Neural Engine, as a small program beside the agent: speech comes in on stdin, words go out on
// stdout. It reads its model from a local folder and never uses the network.
//
//   nf-hear <model folder> [ane|gpu|cpu]
//
// In:  UInt32 (little endian) count of samples, then that many Float32 samples of 16 kHz mono sound.
// Out: one line of JSON per request: text, confidence, ms and the pieces with their times in seconds.
// The first line out says that it is ready: {"ready":true,"ms":...}.

struct Answer: Encodable {
    var text = ""
    var confidence: Float?
    var ms = 0.0
    var tokens: [String] = []
    var starts: [Double] = []
    var ends: [Double] = []
    var error: String?
}

struct Ready: Encodable { var ready = true; var ms: Double }

func say<T: Encodable>(_ v: T) {
    guard var d = try? JSONEncoder().encode(v) else { return }
    d.append(0x0A)
    FileHandle.standardOutput.write(d)
}

func read(_ n: Int) -> Data? {
    var out = Data(capacity: n)
    while out.count < n {
        guard let d = try? FileHandle.standardInput.read(upToCount: n - out.count), !d.isEmpty else { return nil }
        out.append(d)
    }
    return out
}

func fail(_ s: String) -> Never {
    FileHandle.standardError.write(Data((s + "\n").utf8))
    exit(1)
}

let args = CommandLine.arguments
guard args.count > 1 else { fail("usage: nf-hear <model folder> [ane|gpu|cpu]") }
let units: MLComputeUnits
switch args.count > 2 ? args[2] : "ane" {
case "gpu": units = .cpuAndGPU
case "cpu": units = .cpuOnly
default: units = .cpuAndNeuralEngine
}

let clock = ContinuousClock()
func ms(_ d: Duration) -> Double { Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15 }

let config = MLModelConfiguration()
config.computeUnits = units
let begun = clock.now
let models: AsrModels
do {
    models = try AsrModels.loadLocal(from: URL(fileURLWithPath: args[1]), version: .v3, configuration: config, encoderComputeUnits: units)
} catch { fail("could not load the model: \(error)") }
let asr = AsrManager(config: .default)
do {
    try await asr.loadModels(models)
    // The first run is slow while the chip takes the model in: done before anyone speaks.
    var s = TdtDecoderState.make(decoderLayers: await asr.decoderLayerCount)
    _ = try? await asr.transcribe([Float](repeating: 0, count: 32_000), decoderState: &s)
} catch { fail("could not start: \(error)") }
say(Ready(ms: ms(clock.now - begun)))

while let head = read(4) {
    let n = Int(head.withUnsafeBytes { $0.loadUnaligned(as: UInt32.self).littleEndian })
    guard n > 0, n < 16_000 * 600, let body = read(n * 4) else { break }
    var samples = [Float](repeating: 0, count: n)
    _ = samples.withUnsafeMutableBytes { body.copyBytes(to: $0) }
    let t0 = clock.now
    var a = Answer()
    do {
        // The model wants a second of sound at least.
        if samples.count < 16_000 { samples += [Float](repeating: 0, count: 16_000 - samples.count) }
        var state = TdtDecoderState.make(decoderLayers: await asr.decoderLayerCount)
        let r = try await asr.transcribe(samples, decoderState: &state)
        a.text = r.text
        a.confidence = r.confidence
        for t in r.tokenTimings ?? [] {
            a.tokens.append(t.token)
            a.starts.append(t.startTime)
            a.ends.append(t.endTime)
        }
    } catch { a.error = "\(error)" }
    a.ms = ms(clock.now - t0)
    say(a)
}
