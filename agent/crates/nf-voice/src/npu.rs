//! Parakeet on Apple's Neural Engine, run by a small program beside the agent (`nf-hear`). It reads
//! its model from a local folder and never uses the network. When it stops or takes too long it is
//! started again and hears the same sentence once more. Only when that fails too the recognizer on the
//! processor takes that sentence, where its model is installed.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::config::VoiceConfig;
use crate::error::{Result, VoiceError};
use crate::stt::{words_from_tokens, Decoded, Recognizer, SttBackend};

/// The program and its model, in one folder of the speech models.
pub const FOLDER: &str = "parakeet-v3-npu";
/// The first start after an install hands the model to the chip, which takes half a minute.
const START: Duration = Duration::from_secs(90);
/// Longest wait for one utterance: it takes about a tenth of a second.
const ANSWER: Duration = Duration::from_secs(3);

/// What `nf-hear` writes, one line per request.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Line {
    ready: bool,
    text: String,
    confidence: Option<f32>,
    tokens: Vec<String>,
    starts: Vec<f32>,
    ends: Vec<f32>,
    error: Option<String>,
}

impl Line {
    fn decoded(self) -> Decoded {
        let durs: Vec<f32> = self
            .starts
            .iter()
            .zip(&self.ends)
            .map(|(a, b)| b - a)
            .collect();
        Decoded {
            words: words_from_tokens(&self.tokens, &self.starts, Some(&durs)),
            text: self.text.trim().to_string(),
            confidence: self.confidence.filter(|c| *c > 0.0),
        }
    }
}

struct Helper {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    fn start(program: &Path, model: &Path) -> Option<Self> {
        let mut child = Command::new(program)
            .arg(model)
            .arg("ane")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let out = child.stdout.take()?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        let mut h = Self {
            child,
            stdin,
            lines,
        };
        h.line(START).filter(|l| l.ready).map(|_| h)
    }

    fn line(&mut self, wait: Duration) -> Option<Line> {
        let l = self.lines.recv_timeout(wait).ok()?;
        serde_json::from_str(&l).ok()
    }

    fn ask(&mut self, samples: &[f32]) -> Option<Line> {
        let mut b = Vec::with_capacity(4 + samples.len() * 4);
        b.extend(u32::try_from(samples.len()).ok()?.to_le_bytes());
        for s in samples {
            b.extend(s.to_le_bytes());
        }
        self.stdin.write_all(&b).ok()?;
        self.stdin.flush().ok()?;
        self.line(ANSWER).filter(|l| l.error.is_none())
    }
}

/// The recognizer on the Neural Engine, with the one on the processor behind it.
pub struct NpuRecognizer {
    helper: Mutex<Option<Helper>>,
    program: PathBuf,
    model: PathBuf,
    cfg: VoiceConfig,
    behind: OnceLock<Option<Recognizer>>,
}

impl NpuRecognizer {
    /// The program and the model in this folder of speech models, when they are there.
    pub fn find(models_dir: &Path) -> Option<(PathBuf, PathBuf)> {
        let d = models_dir.join(FOLDER);
        let program = d.join("nf-hear");
        (program.is_file() && d.join("Encoder.mlmodelc").is_dir()).then_some((program, d))
    }

    /// Start the program and wait until it is ready.
    pub fn new(cfg: &VoiceConfig, program: &Path, model: &Path) -> Result<Self> {
        let helper =
            Helper::start(program, model).ok_or(VoiceError::ModelLoad("Neural Engine helper"))?;
        Ok(Self {
            helper: Mutex::new(Some(helper)),
            program: program.to_path_buf(),
            model: model.to_path_buf(),
            cfg: cfg.clone(),
            behind: OnceLock::new(),
        })
    }

    fn on_processor(&self, samples: &[f32]) -> Decoded {
        match self.behind.get_or_init(|| Recognizer::new(&self.cfg).ok()) {
            Some(r) => r.transcribe(samples),
            None => {
                eprintln!(
                    "I did not hear that: the speech recognizer stopped. Please say it again."
                );
                Decoded {
                    text: String::new(),
                    confidence: None,
                    words: Vec::new(),
                }
            }
        }
    }
}

impl SttBackend for NpuRecognizer {
    fn transcribe(&self, samples: &[f32]) -> Decoded {
        if samples.len() < (crate::SAMPLE_RATE as usize) / 10 {
            return Decoded {
                text: String::new(),
                confidence: None,
                words: Vec::new(),
            };
        }
        let mut g = self.helper.lock().unwrap_or_else(|e| e.into_inner());
        for again in [false, true] {
            if g.is_none() {
                *g = Helper::start(&self.program, &self.model);
            }
            if let Some(l) = g.as_mut().and_then(|h| h.ask(samples)) {
                return l.decoded();
            }
            // A late answer would be taken for the next utterance: this program is given up.
            *g = None;
            tracing::warn!(again, "the Neural Engine helper failed");
        }
        drop(g);
        self.on_processor(samples)
    }

    fn name(&self) -> &str {
        "parakeet on the Neural Engine"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_becomes_text_and_words() {
        let l: Line = serde_json::from_str(
            r#"{"text":"Open safari.","confidence":0.89,"starts":[0,0.16,0.32,0.56,0.8],"ms":150.9,"tokens":[" O","pen"," sa","f","ari."],"ends":[0.16,0.32,0.56,0.8,1.04]}"#,
        )
        .expect("a line");
        let d = l.decoded();
        assert_eq!(d.text, "Open safari.");
        assert_eq!(d.confidence, Some(0.89));
        let w: Vec<(&str, u64, u64)> = d
            .words
            .iter()
            .map(|w| (w.word.as_str(), w.start_ms, w.end_ms))
            .collect();
        assert_eq!(w, [("Open", 0, 320), ("safari.", 320, 1040)]);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_says_nothing_or_ends_is_given_up() {
        assert!(Helper::start(Path::new("/usr/bin/true"), Path::new("/")).is_none());
        assert!(Helper::start(Path::new("/no/such/program"), Path::new("/")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_spoken_request_goes_through_and_an_error_does_not() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("nf-hear-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("folder");
        let p = d.join("fake");
        std::fs::write(
            &p,
            "#!/bin/sh\necho '{\"ready\":true}'\nhead -c 12 >/dev/null\necho '{\"text\":\"hi\"}'\nhead -c 12 >/dev/null\necho '{\"error\":\"x\"}'\nsleep 5\n",
        )
        .expect("script");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let mut h = Helper::start(&p, &d).expect("ready");
        assert_eq!(h.ask(&[0.0, 0.1]).expect("an answer").text, "hi");
        assert!(h.ask(&[0.0, 0.1]).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_stops_is_started_again_for_the_same_sentence() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("nf-hear-again-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("folder");
        let p = d.join("fake");
        // The first one ends without an answer, the next one hears it.
        std::fs::write(
            &p,
            "#!/bin/sh\necho '{\"ready\":true}'\nhead -c 6404 >/dev/null\nif [ -e \"$1/once\" ]; then echo '{\"text\":\"hi\"}'; sleep 5; else touch \"$1/once\"; fi\n",
        )
        .expect("script");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let cfg = VoiceConfig::new(crate::config::ModelPaths::from_dir(&d));
        let r = NpuRecognizer::new(&cfg, &p, &d).expect("ready");
        assert_eq!(r.transcribe(&[0.1; 1600]).text, "hi");
        let _ = std::fs::remove_dir_all(&d);
    }
}
