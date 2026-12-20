//! Silero VAD through sherpa-onnx, exposed as a frame-level "is speech now" signal.

use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::config::VoiceConfig;
use crate::error::{Result, VoiceError};
use crate::SAMPLE_RATE;

/// Silero window size in samples (32 ms at 16 kHz).
pub const WINDOW: usize = 512;

/// Silero voice activity detector over 32 ms windows.
pub struct Vad {
    det: VoiceActivityDetector,
    carry: Vec<f32>,
}

impl Vad {
    /// Load the Silero model with the threshold from `cfg`.
    pub fn new(cfg: &VoiceConfig) -> Result<Self> {
        let c = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(cfg.models.silero_vad.to_string_lossy().into_owned()),
                threshold: cfg.vad_threshold,
                min_silence_duration: 0.1,
                min_speech_duration: 0.06,
                window_size: WINDOW as i32,
                max_speech_duration: 60.0,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            ..Default::default()
        };
        let det =
            VoiceActivityDetector::create(&c, 30.0).ok_or(VoiceError::ModelLoad("silero vad"))?;
        Ok(Self {
            det,
            carry: Vec::new(),
        })
    }

    /// Feed samples. Returns, for each completed 32 ms window, whether speech is active.
    pub fn feed(&mut self, samples: &[f32]) -> Vec<bool> {
        self.carry.extend_from_slice(samples);
        let mut flags = Vec::new();
        while self.carry.len() >= WINDOW {
            let w: Vec<f32> = self.carry.drain(..WINDOW).collect();
            self.det.accept_waveform(&w);
            flags.push(self.det.detected());
            // Segments are not used; drop them so the internal queue stays small.
            while !self.det.is_empty() {
                self.det.pop();
            }
        }
        flags
    }

    /// Forget buffered audio and detector state.
    pub fn reset(&mut self) {
        self.det.reset();
        self.carry.clear();
    }
}
