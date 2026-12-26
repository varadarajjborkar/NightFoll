//! nf-voice: speech input for NightFoll.
//!
//! Pipeline: audio (microphone or file) -> 16 kHz mono -> Silero VAD -> turn detector ->
//! offline transducer STT (Parakeet via sherpa-onnx) -> partial and final transcripts.
//!
//! The public surface is [`VoiceEngine`] (loads models once), [`Session`] (one push-to-talk
//! or automatic turn) and [`TranscriptSource`] (async stream of [`Transcript`]).

pub mod audio;
/// Model paths and engine settings.
pub mod config;
pub mod echo;
/// Error type of the crate.
pub mod error;
mod find_echo;
mod kalman;
pub mod lexicon;
pub mod machine;
pub mod npu;
mod resample;
pub mod save;
pub mod script;
pub mod session;
/// Audio sources: the microphone and WAV files.
pub mod source;
pub mod stt;
mod timeline;
pub mod turn;
/// Transcript and other public value types.
pub mod types;
pub mod vad;

pub use config::{Mode, ModelPaths, VoiceConfig};
pub use error::VoiceError;
pub use lexicon::Lexicon;
pub use session::{Session, VoiceEngine};
pub use source::{TranscriptSource, TranscriptStream};
pub use stt::{Hint, WordSpan};
pub use types::Transcript;

/// Sample rate every component works at.
pub const SAMPLE_RATE: u32 = 16_000;
