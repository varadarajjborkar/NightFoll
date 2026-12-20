//! whisper.cpp backend: a `whisper-server` child process (Metal on Apple silicon) that stays
//! loaded between utterances, spoken to over loopback HTTP.
//!
//! Whisper takes an initial prompt, so the vocabulary of the utterance (visible labels,
//! running apps, chat names) goes in with every request and biases the decoder toward those
//! names. The encoder always processes a fixed window; the server is started with a shortened
//! audio context (`audio_ctx`, 50 frames per second of audio) so a short command costs about
//! a second instead of three. Audio longer than that window goes to a second, full-context
//! server that is started on first use.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::{Result, VoiceError};
use crate::stt::{Decoded, Hint, SttBackend};
use crate::SAMPLE_RATE;

/// Settings of the whisper.cpp sidecar.
#[derive(Debug, Clone)]
pub struct WhisperConfig {
    /// The `whisper-server` binary (a bare name is looked up on PATH and in Homebrew).
    pub server: String,
    /// ggml model file, for example `ggml-large-v3-turbo-q5_0.bin`.
    pub model: PathBuf,
    /// Compute threads of the server.
    pub threads: u32,
    /// Encoder audio context in frames (50 per second); 512 covers about 10 s. 0 is the full
    /// 30 s window.
    pub audio_ctx: u32,
    /// Beam size (1 is greedy and fastest).
    pub beam: u32,
    /// Spoken language code.
    pub language: String,
}

impl WhisperConfig {
    /// Defaults for a model file.
    pub fn new(model: impl Into<PathBuf>) -> Self {
        Self {
            server: "whisper-server".into(),
            model: model.into(),
            threads: 4,
            audio_ctx: 512,
            beam: 1,
            language: "en".into(),
        }
    }

    /// Fail when the binary or the model is missing, with the fix in the message.
    pub fn check(&self) -> Result<()> {
        if !self.model.exists() {
            return Err(VoiceError::MissingModel(self.model.clone()));
        }
        if resolve_binary(&self.server).is_none() {
            return Err(VoiceError::Audio(format!(
                "whisper-server not found ({}); install whisper.cpp (brew install whisper-cpp) \
                 or set stt.whisper_server",
                self.server
            )));
        }
        Ok(())
    }

    /// Seconds of audio the shortened context covers, with a margin.
    pub fn short_window_secs(&self) -> f32 {
        if self.audio_ctx == 0 {
            f32::INFINITY
        } else {
            self.audio_ctx as f32 / 50.0 - 0.5
        }
    }
}

/// Find an executable by name on PATH and in the usual Homebrew locations.
pub fn resolve_binary(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 {
        return p.exists().then(|| p.to_path_buf());
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default();
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.into_iter().map(|d| d.join(name)).find(|c| c.exists())
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| VoiceError::Audio(format!("no free port: {e}")))?;
    l.local_addr()
        .map(|a| a.port())
        .map_err(|e| VoiceError::Audio(e.to_string()))
}

/// A running `whisper-server`; stopped when dropped.
struct Server {
    child: Child,
    base: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start(cfg: &WhisperConfig, audio_ctx: u32) -> Result<Self> {
        let bin = resolve_binary(&cfg.server)
            .ok_or_else(|| VoiceError::Audio(format!("{} not found", cfg.server)))?;
        let port = free_port()?;
        let child = Command::new(bin)
            .arg("-m")
            .arg(&cfg.model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-t", &cfg.threads.to_string()])
            .args(["-l", &cfg.language, "-nt", "--suppress-nst"])
            .args(["-ac", &audio_ctx.to_string()])
            .args(["-bs", &cfg.beam.to_string(), "-bo", &cfg.beam.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| VoiceError::Audio(format!("cannot start whisper-server: {e}")))?;
        let mut s = Server {
            child,
            base: format!("http://127.0.0.1:{port}"),
        };
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_millis(800))
            .build();
        let t0 = Instant::now();
        loop {
            // Any HTTP answer (even a 404) means the server is up.
            match agent.get(&format!("{}/", s.base)).call() {
                Ok(_) | Err(ureq::Error::Status(..)) => return Ok(s),
                Err(_) => {}
            }
            if let Ok(Some(st)) = s.child.try_wait() {
                return Err(VoiceError::Audio(format!(
                    "whisper-server exited at start ({st}); check the model file"
                )));
            }
            if t0.elapsed() > Duration::from_secs(90) {
                return Err(VoiceError::Audio("whisper-server did not start".into()));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

/// Whisper through a local `whisper-server`.
pub struct WhisperBackend {
    cfg: WhisperConfig,
    short: Server,
    full: Mutex<Option<Server>>,
    agent: ureq::Agent,
}

impl WhisperBackend {
    /// Start the server and wait until it answers. Takes a few seconds (model load).
    pub fn start(cfg: WhisperConfig) -> Result<Self> {
        cfg.check()?;
        let short = Server::start(&cfg, cfg.audio_ctx)?;
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(60))
            .build();
        let b = Self {
            cfg,
            short,
            full: Mutex::new(None),
            agent,
        };
        // Warm the Metal kernels with half a second of silence.
        let _ = b.post(&b.short.base, &vec![0.0; SAMPLE_RATE as usize / 2], "");
        Ok(b)
    }

    fn post(&self, base: &str, samples: &[f32], prompt: &str) -> Option<String> {
        let wav = wav_bytes(samples);
        let boundary = "----nightfoll7f3a9c1e";
        let mut body: Vec<u8> = Vec::with_capacity(wav.len() + 512);
        let mut part = |name: &str, filename: Option<&str>, data: &[u8]| {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            match filename {
                Some(f) => body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\n\
                         Content-Type: audio/wav\r\n\r\n"
                    )
                    .as_bytes(),
                ),
                None => body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
                ),
            }
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        };
        part("file", Some("utterance.wav"), &wav);
        part("response_format", None, b"json");
        part("temperature", None, b"0.0");
        if !prompt.is_empty() {
            part("prompt", None, prompt.as_bytes());
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        let r = self
            .agent
            .post(&format!("{base}/inference"))
            .set(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .send_bytes(&body)
            .ok()?;
        let v: serde_json::Value = r.into_json().ok()?;
        Some(clean(v["text"].as_str()?))
    }

    fn full_base(&self) -> Option<String> {
        let mut g = self.full.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            *g = Server::start(&self.cfg, 0).ok();
        }
        g.as_ref().map(|s| s.base.clone())
    }
}

impl SttBackend for WhisperBackend {
    fn transcribe(&self, samples: &[f32]) -> Decoded {
        self.transcribe_hinted(samples, &Hint::default())
    }

    fn transcribe_hinted(&self, samples: &[f32], hint: &Hint) -> Decoded {
        if samples.len() < (SAMPLE_RATE as usize) / 10 {
            return Decoded {
                text: String::new(),
                confidence: None,
                words: Vec::new(),
            };
        }
        let secs = samples.len() as f32 / SAMPLE_RATE as f32;
        let base = if secs > self.cfg.short_window_secs() {
            self.full_base().unwrap_or_else(|| self.short.base.clone())
        } else {
            self.short.base.clone()
        };
        let text = self.post(&base, samples, &hint.prompt).unwrap_or_default();
        Decoded {
            text,
            confidence: None,
            words: Vec::new(),
        }
    }

    fn name(&self) -> &str {
        "whisper.cpp"
    }
}

/// Whisper marks silence and sounds with bracketed tags; a transcript made only of those is
/// empty. Leading and trailing blanks go.
fn clean(raw: &str) -> String {
    let t = raw.trim();
    let only_tags = !t.is_empty()
        && t.split_whitespace().all(|w| {
            (w.starts_with('[') && w.ends_with(']'))
                || (w.starts_with('(') && w.ends_with(')'))
                || (w.starts_with('*') && w.ends_with('*'))
        });
    if only_tags {
        String::new()
    } else {
        t.to_string()
    }
}

/// 16-bit mono WAV bytes of 16 kHz float samples.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cur = Cursor::new(Vec::with_capacity(samples.len() * 2 + 64));
    {
        let mut w = hound::WavWriter::new(&mut cur, spec).expect("wav header");
        for s in samples {
            let _ = w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
        let _ = w.finalize();
    }
    cur.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_has_a_header_and_two_bytes_per_sample() {
        let w = wav_bytes(&[0.0, 0.5, -0.5, 1.0]);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + 8);
    }

    #[test]
    fn silence_tags_are_empty() {
        assert_eq!(clean(" [BLANK_AUDIO] "), "");
        assert_eq!(clean("(silence)"), "");
        assert_eq!(clean(" open Comet. "), "open Comet.");
        assert_eq!(clean("open (the) door"), "open (the) door");
    }

    #[test]
    fn short_window_follows_audio_ctx() {
        let mut c = WhisperConfig::new("/x");
        assert!((c.short_window_secs() - 9.74).abs() < 0.01);
        c.audio_ctx = 0;
        assert!(c.short_window_secs().is_infinite());
    }

    #[test]
    fn missing_model_is_reported() {
        let c = WhisperConfig::new("/definitely/not/here.bin");
        assert!(matches!(c.check(), Err(VoiceError::MissingModel(_))));
    }
}
