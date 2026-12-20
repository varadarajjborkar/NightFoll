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
    /// Transcribe with the vocabulary of this utterance. A backend that can bias decoding (an
    /// initial prompt, hotwords) uses `hint`; the default ignores it.
    fn transcribe_hinted(&self, samples: &[f32], hint: &Hint) -> Decoded {
        let _ = hint;
        self.transcribe(samples)
    }
    /// Short backend name for logs.
    fn name(&self) -> &str;
}

/// What the recognizer may use to bias one utterance toward names the user is likely to say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hint {
    /// Initial prompt text (names, comma separated), already capped to the prompt budget.
    pub prompt: String,
    /// Hotword phrases for a transducer decoder, best first.
    pub hotwords: Vec<String>,
}

impl Hint {
    /// Whether there is nothing to bias with.
    pub fn is_empty(&self) -> bool {
        self.prompt.is_empty() && self.hotwords.is_empty()
    }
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
    /// Words with start and end in milliseconds from the start of the decoded samples, when the
    /// decoder reports token timestamps (empty otherwise).
    pub words: Vec<WordSpan>,
}

/// One recognised word and when it was spoken.
#[derive(Debug, Clone, PartialEq)]
pub struct WordSpan {
    /// The word as the decoder wrote it.
    pub word: String,
    /// Start in milliseconds.
    pub start_ms: u64,
    /// End in milliseconds.
    pub end_ms: u64,
}

/// Group sentencepiece tokens into words. A token that starts with the word marker (`\u{2581}`)
/// or a space begins a new word; `starts` are token start times in seconds and `durs` token
/// durations in seconds when the decoder gives them (otherwise a token lasts 80 ms).
pub fn words_from_tokens(tokens: &[String], starts: &[f32], durs: Option<&[f32]>) -> Vec<WordSpan> {
    if tokens.is_empty() || starts.len() != tokens.len() {
        return Vec::new();
    }
    let ms = |x: f32| (x.max(0.0) * 1000.0).round() as u64;
    let mut out: Vec<WordSpan> = Vec::new();
    for (i, tok) in tokens.iter().enumerate() {
        let begins = tok.starts_with('\u{2581}') || tok.starts_with(' ');
        let piece = tok.trim_start_matches(['\u{2581}', ' ']);
        let start = ms(starts[i]);
        let dur = durs
            .and_then(|d| d.get(i).copied())
            .filter(|d| *d > 0.0)
            .unwrap_or(0.08);
        let end = start + ms(dur);
        match out.last_mut() {
            Some(w) if !begins => {
                w.word.push_str(piece);
                w.end_ms = end.max(w.end_ms);
            }
            _ => {
                if piece.is_empty() {
                    continue;
                }
                out.push(WordSpan {
                    word: piece.to_string(),
                    start_ms: start,
                    end_ms: end,
                });
            }
        }
    }
    out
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
                words: Vec::new(),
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
                let words = words_from_tokens(
                    &r.tokens,
                    r.timestamps.as_deref().unwrap_or(&[]),
                    r.durations.as_deref(),
                );
                Decoded {
                    text: r.text.trim().to_string(),
                    confidence,
                    words,
                }
            }
            None => Decoded {
                text: String::new(),
                confidence: None,
                words: Vec::new(),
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
                words: Vec::new(),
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
            words: Vec::new(),
        }
    }
    fn name(&self) -> &str {
        "http sidecar"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_group_into_words_with_times() {
        let t: Vec<String> = [
            "\u{2581}can",
            "\u{2581}you",
            "\u{2581}se",
            "nd",
            "\u{2581}it",
        ]
        .iter()
        .map(|x| x.to_string())
        .collect();
        let st = [0.1, 0.4, 0.6, 0.8, 1.5];
        let w = words_from_tokens(&t, &st, None);
        let names: Vec<_> = w.iter().map(|x| x.word.as_str()).collect();
        assert_eq!(names, ["can", "you", "send", "it"]);
        assert_eq!(w[2].start_ms, 600);
        assert_eq!(w[2].end_ms, 880);
        // The gap before "it" is what the send rule looks at.
        assert!(w[3].start_ms - w[2].end_ms >= 400);
        // With durations the end is the real end.
        let d = [0.2, 0.2, 0.1, 0.3, 0.2];
        assert_eq!(words_from_tokens(&t, &st, Some(&d))[2].end_ms, 1100);
        assert!(words_from_tokens(&t, &st[..2], None).is_empty());
    }
}
