//! Offline transducer recognizer (Parakeet-TDT through sherpa-onnx).

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

use crate::config::VoiceConfig;
use crate::error::{Result, VoiceError};
use crate::SAMPLE_RATE;

/// A speech-to-text backend: 16 kHz mono f32 in, text out. Implementations must be cheap to
/// call repeatedly (the session re-decodes a growing buffer for partials).
pub trait SttBackend: Send + Sync {
    /// Transcribe 16 kHz mono samples.
    fn transcribe(&self, samples: &[f32]) -> Decoded;
    /// Short backend name for logs.
    fn name(&self) -> &str;
}

/// In-process Parakeet-TDT through sherpa-onnx (cross-platform, CPU).
pub struct Recognizer {
    inner: OfflineRecognizer,
}

/// A decoded transcript with its confidence.
#[derive(Debug, Clone)]
pub struct Decoded {
    /// Recognised text.
    pub text: String,
    /// exp(mean token log probability), when the decoder reports it.
    pub confidence: Option<f32>,
}

impl Recognizer {
    /// Load the local Parakeet model.
    pub fn new(cfg: &VoiceConfig) -> Result<Self> {
        cfg.models.check()?;
        let m = &cfg.models;
        let s = |p: &std::path::Path| Some(p.to_string_lossy().into_owned());
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer = OfflineTransducerModelConfig {
            encoder: s(&m.encoder),
            decoder: s(&m.decoder),
            joiner: s(&m.joiner),
        };
        c.model_config.tokens = s(&m.tokens);
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.num_threads = cfg.threads;
        c.decoding_method = Some("greedy_search".into());
        let inner = OfflineRecognizer::create(&c).ok_or(VoiceError::ModelLoad("recognizer"))?;
        Ok(Self { inner })
    }

    fn run(&self, samples: &[f32]) -> Decoded {
        if samples.len() < (SAMPLE_RATE as usize) / 10 {
            return Decoded {
                text: String::new(),
                confidence: None,
            };
        }
        let stream = self.inner.create_stream();
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        self.inner.decode(&stream);
        match stream.get_result() {
            Some(r) => {
                let confidence = if r.ys_log_probs.is_empty() {
                    None
                } else {
                    let mean = r.ys_log_probs.iter().sum::<f32>() / r.ys_log_probs.len() as f32;
                    Some(mean.exp())
                };
                Decoded {
                    text: r.text.trim().to_string(),
                    confidence,
                }
            }
            None => Decoded {
                text: String::new(),
                confidence: None,
            },
        }
    }
}

impl SttBackend for Recognizer {
    fn transcribe(&self, samples: &[f32]) -> Decoded {
        self.run(samples)
    }
    fn name(&self) -> &str {
        "sherpa-onnx parakeet"
    }
}

/// Sidecar backend: POSTs raw little-endian f32 PCM to a local server (see
/// `evals/stt/bark_server.py`, which serves Bark 3.0 Pro with PyTorch on MPS, CUDA or CPU)
/// and reads `{"text": ...}`. Loopback HTTP only.
pub struct HttpBackend {
    url: String,
    agent: ureq::Agent,
}

impl HttpBackend {
    /// Client for an STT server at `base_url`.
    pub fn new(base_url: &str) -> Result<Self> {
        let agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(20))
            .build();
        let url = format!("{}/transcribe", base_url.trim_end_matches('/'));
        agent
            .get(&format!("{}/health", base_url.trim_end_matches('/')))
            .call()
            .map_err(|e| {
                VoiceError::Audio(format!("stt sidecar not reachable at {base_url}: {e}"))
            })?;
        Ok(Self { url, agent })
    }
}

impl SttBackend for HttpBackend {
    fn transcribe(&self, samples: &[f32]) -> Decoded {
        if samples.len() < (SAMPLE_RATE as usize) / 10 {
            return Decoded {
                text: String::new(),
                confidence: None,
            };
        }
        let mut body = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            body.extend_from_slice(&s.to_le_bytes());
        }
        let text = self
            .agent
            .post(&self.url)
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&body)
            .ok()
            .and_then(|r| r.into_json::<serde_json::Value>().ok())
            .and_then(|v| v["text"].as_str().map(|t| t.trim().to_string()))
            .unwrap_or_default();
        Decoded {
            text,
            confidence: None,
        }
    }
    fn name(&self) -> &str {
        "http sidecar"
    }
}
