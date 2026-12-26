use std::path::{Path, PathBuf};

use crate::error::{Result, VoiceError};

/// How turns start and end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The caller marks the start (`start_session`) and the end (`release`) of a turn, for
    /// example while a hotkey is held. VAD only trims silence.
    PushToTalk,
    /// VAD starts a turn at the first speech and the turn detector ends it.
    Auto,
}

/// Files of the speech models.
#[derive(Debug, Clone)]
pub struct ModelPaths {
    /// Parakeet encoder (ONNX).
    pub encoder: PathBuf,
    /// Parakeet decoder (ONNX).
    pub decoder: PathBuf,
    /// Parakeet joiner (ONNX).
    pub joiner: PathBuf,
    /// Token table of the STT model.
    pub tokens: PathBuf,
    /// Silero voice activity model (ONNX).
    pub silero_vad: PathBuf,
}

impl ModelPaths {
    /// Layout used by `~/nightfoll-data/voice/models`: `parakeet-v3-int8/` plus
    /// `silero_vad_sherpa.onnx`.
    pub fn from_dir(models: impl AsRef<Path>) -> Self {
        Self::with_model(models, "parakeet-v3-int8")
    }

    /// Same layout with a different Parakeet directory name (for example `parakeet-v2-int8`).
    pub fn with_model(models: impl AsRef<Path>, model_dir: &str) -> Self {
        let m = models.as_ref();
        let p = m.join(model_dir);
        Self {
            encoder: p.join("encoder.int8.onnx"),
            decoder: p.join("decoder.int8.onnx"),
            joiner: p.join("joiner.int8.onnx"),
            tokens: p.join("tokens.txt"),
            silero_vad: m.join("silero_vad_sherpa.onnx"),
        }
    }

    /// Fail with `MissingModel` for the first model file that does not exist.
    pub fn check(&self) -> Result<()> {
        self.check_ears()?;
        for p in [&self.encoder, &self.decoder, &self.joiner, &self.tokens] {
            if !p.exists() {
                return Err(VoiceError::MissingModel(p.clone()));
            }
        }
        Ok(())
    }

    /// Only what tells speech from silence: the recognizer on the Neural Engine brings its own model.
    pub fn check_ears(&self) -> Result<()> {
        if self.silero_vad.exists() {
            Ok(())
        } else {
            Err(VoiceError::MissingModel(self.silero_vad.clone()))
        }
    }
}

/// Voice engine settings.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Model files.
    pub models: ModelPaths,
    /// Push-to-talk or automatic end of turn.
    pub mode: Mode,
    /// ONNX Runtime threads for STT (the VAD always uses one).
    pub threads: i32,
    /// Silero speech probability threshold.
    pub vad_threshold: f32,
    /// Emit a partial roughly every this many ms of new audio (0 disables partials).
    pub partial_interval_ms: u64,
    /// Longest audio re-decoded for a partial, in seconds (bounds the quadratic cost).
    pub max_partial_secs: f32,
    /// Auto mode: silence needed to end a turn when the text looks complete.
    pub turn_silence_ms: u64,
    /// Auto mode: silence needed when the text ends on a word that expects more.
    pub turn_hanging_silence_ms: u64,
    /// Audio kept before the first detected speech, in ms.
    pub preroll_ms: u64,
    /// Hard cap on one turn, in seconds.
    pub max_turn_secs: f32,
    /// Save every utterance (WAV plus text) into this folder. `None` stores nothing.
    pub save_audio_dir: Option<std::path::PathBuf>,
    /// Spoken language code. For a Latin-script language a transcript in another script is
    /// transliterated or dropped (see `script`).
    pub language: String,
}

impl VoiceConfig {
    /// Defaults for these model files.
    pub fn new(models: ModelPaths) -> Self {
        Self {
            models,
            mode: Mode::PushToTalk,
            threads: 3,
            vad_threshold: 0.5,
            partial_interval_ms: 400,
            max_partial_secs: 12.0,
            turn_silence_ms: 400,
            turn_hanging_silence_ms: 900,
            preroll_ms: 400,
            max_turn_secs: 30.0,
            save_audio_dir: None,
            language: "en".into(),
        }
    }
}
