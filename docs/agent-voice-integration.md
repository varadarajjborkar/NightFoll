# Voice input boundary (TranscriptSource)

The agent core never touches audio. It consumes finished utterances through one trait, defined in `agent/crates/nf-core-types/src/transcript.rs`:

```rust
#[async_trait]
pub trait TranscriptSource: Send {
    async fn next_transcript(&mut self) -> Result<Option<Transcript>, SourceError>;
}

pub struct Transcript {
    pub text: String,               // final recognised text
    pub confidence: Option<f32>,    // 0.0..=1.0 when the engine reports one
    pub stt_latency_ms: Option<u64>,// end of speech to final text
}
```

Contract:

- `Ok(Some(t))` is one final utterance. Partials never cross this boundary.
- `Ok(None)` means the source is finished (shutdown, end of input). The agent stops its loop.
- `Err(SourceError)` is a device or engine failure. `Agent::run_source` returns the error; the caller decides whether to restart the source.
- `stt_latency_ms`, when set, appears as the `stt` stage in the request's timing breakdown, so end-to-end latency includes speech recognition.
- The trait is `Send`, not `Sync`: one task owns the source and calls it sequentially.
- Cancellation: the agent cancels in-flight actions through the `CancelHub` (physical input monitor), not through the source. Dropping the source must release the microphone.

Provided implementations (none needs extra dependencies):

| Type | Use |
| --- | --- |
| `ScriptedSource` | tests and `nightfoll-agent run --text` |
| `StdinSource` (in `nightfoll-agent`) | text REPL |
| `ChannelSource` | bridge for a producer on another thread or task |

## How nf-voice plugs in

`agent/crates/nf-voice` (branch `ws/voice`) is a standalone crate with its own `[workspace]` and heavy native dependencies (`cpal`, `sherpa-onnx`), so the agent workspace does not depend on it yet. Doing so now would add native build requirements to every `cargo check`, including the Windows cross-check, before the crate exists.

Two ways to connect, both without changing the agent:

1. Implement the trait directly. In `nf-voice/Cargo.toml` add
   `nf-core-types = { path = "../nf-core-types" }` and `async-trait = "0.1"`, then
   `impl TranscriptSource for VoiceSource` whose `next_transcript` waits for push-to-talk, VAD end of turn and the STT result.
2. Keep audio on its own thread and use `ChannelSource::channel(n)`: the voice side sends `Transcript` values with `tx.send(..).await` (or `try_send` to drop when the agent is busy) and the agent owns the receiver.

## Wiring it into the binary (after nf-voice lands on dev)

1. Move `nf-voice` into the agent workspace members (or keep it out and add a path dependency).
2. In `nightfoll-agent/Cargo.toml` add an optional dependency `nf-voice` behind a cargo feature `voice` (off by default, so CI and the Windows check stay light).
3. In `main.rs` add `Command::Listen` that builds the voice source and calls
   `agent.run_source(&mut source, |r| print_report(r, cli.json))`. Nothing else in the pipeline changes.

Mic access triggers the macOS permission prompt, so the first run of `listen` belongs in a user-scheduled trial window, never in automated tests. Tests keep using `ScriptedSource` and `ChannelSource`.
