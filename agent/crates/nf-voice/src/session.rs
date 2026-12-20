//! Engine (models, loaded once) and sessions (one audio stream with a worker thread).

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::config::{Mode, VoiceConfig};
use crate::error::{Result, VoiceError};
use crate::lexicon::Lexicon;
use crate::source::TranscriptStream;
use crate::stt::{Decoded, Recognizer, SttBackend, WordSpan};
use crate::turn::TurnDetector;
use crate::types::Transcript;
use crate::vad::{Vad, WINDOW};
use crate::SAMPLE_RATE;

const MS: usize = (SAMPLE_RATE / 1000) as usize;

enum Cmd {
    Audio(Vec<f32>),
    StartTurn,
    Release,
    Cancel,
    Shutdown,
}

/// Loaded models. Cheap to share; create one per process.
pub struct VoiceEngine {
    cfg: VoiceConfig,
    rec: Arc<dyn SttBackend>,
    lexicon: Option<Arc<Lexicon>>,
}

impl VoiceEngine {
    /// Load the models and build an engine.
    pub fn new(cfg: VoiceConfig) -> Result<Self> {
        let rec: Arc<dyn SttBackend> = Arc::new(Recognizer::new(&cfg)?);
        Ok(Self {
            cfg,
            rec,
            lexicon: None,
        })
    }

    /// Use another backend (for example [`crate::stt::HttpBackend`]); VAD and turn logic
    /// still come from `cfg`, but the sherpa model files are not loaded.
    pub fn with_backend(cfg: VoiceConfig, backend: Arc<dyn SttBackend>) -> Self {
        Self {
            cfg,
            rec: backend,
            lexicon: None,
        }
    }

    /// Bias transcripts toward a vocabulary (installed app names, settings panes).
    pub fn with_lexicon(mut self, lex: Lexicon) -> Self {
        self.lexicon = Some(Arc::new(lex));
        self
    }

    /// Open an audio session. Feed 16 kHz mono f32 with [`Session::feed`].
    pub fn open(&self) -> Result<(Session, TranscriptStream)> {
        let vad = Vad::new(&self.cfg)?;
        let (tx, rx) = mpsc::channel();
        let (otx, orx) = unbounded_channel();
        let worker = Worker::new(
            self.cfg.clone(),
            self.rec.clone(),
            self.lexicon.clone(),
            vad,
            otx,
        );
        let handle = std::thread::Builder::new()
            .name("nf-voice-worker".into())
            .spawn(move || worker.run(rx))
            .map_err(|e| VoiceError::Audio(e.to_string()))?;
        Ok((
            Session {
                tx,
                handle: Some(handle),
            },
            TranscriptStream { rx: orx },
        ))
    }
}

/// Handle used by the audio source and the hotkey handler.
pub struct Session {
    tx: Sender<Cmd>,
    handle: Option<JoinHandle<()>>,
}

impl Session {
    /// Push 16 kHz mono samples (any chunk size).
    pub fn feed(&self, samples: &[f32]) -> Result<()> {
        self.tx
            .send(Cmd::Audio(samples.to_vec()))
            .map_err(|_| VoiceError::Closed)
    }

    /// Push-to-talk: key down. The last `preroll_ms` of audio already fed is included.
    pub fn start_turn(&self) -> Result<()> {
        self.tx.send(Cmd::StartTurn).map_err(|_| VoiceError::Closed)
    }

    /// Push-to-talk: key up. Produces the final transcript (possibly empty).
    pub fn release(&self) -> Result<()> {
        self.tx.send(Cmd::Release).map_err(|_| VoiceError::Closed)
    }

    /// Drop the current turn without a transcript.
    pub fn cancel(&self) -> Result<()> {
        self.tx.send(Cmd::Cancel).map_err(|_| VoiceError::Closed)
    }

    /// Flush and stop. The transcript stream ends after any pending final.
    pub fn close(mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct Worker {
    cfg: VoiceConfig,
    rec: Arc<dyn SttBackend>,
    lex: Option<Arc<Lexicon>>,
    vad: Vad,
    turns: TurnDetector,
    out: UnboundedSender<Transcript>,
    // audio position and buffers
    pos: u64,
    ring: VecDeque<f32>,
    buf: Vec<f32>,
    active: bool,
    turn: u64,
    turn_start_pos: u64,
    last_speech_pos: u64,
    heard_speech: bool,
    // partial decoding state
    last_partial_len: usize,
    last_partial: Option<Decoded>,
    speech_since_partial: bool,
}

impl Worker {
    fn new(
        cfg: VoiceConfig,
        rec: Arc<dyn SttBackend>,
        lex: Option<Arc<Lexicon>>,
        vad: Vad,
        out: UnboundedSender<Transcript>,
    ) -> Self {
        let turns = TurnDetector::new(&cfg);
        Self {
            cfg,
            rec,
            lex,
            vad,
            turns,
            out,
            pos: 0,
            ring: VecDeque::new(),
            buf: Vec::new(),
            active: false,
            turn: 0,
            turn_start_pos: 0,
            last_speech_pos: 0,
            heard_speech: false,
            last_partial_len: 0,
            last_partial: None,
            speech_since_partial: false,
        }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        let mut carry: Option<Cmd> = None;
        loop {
            let cmd = match carry.take() {
                Some(c) => c,
                None => match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                },
            };
            match cmd {
                Cmd::Audio(mut a) => {
                    // Coalesce queued audio so a slow decode never builds an ever-growing backlog
                    // of partial passes: one pass per drain instead of one per chunk.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            Cmd::Audio(more) => a.extend(more),
                            other => {
                                carry = Some(other);
                                break;
                            }
                        }
                    }
                    self.on_audio(&a);
                }
                Cmd::StartTurn => self.begin_turn(),
                Cmd::Release => {
                    if self.active {
                        self.finalize(Instant::now(), 0);
                    }
                }
                Cmd::Cancel => self.reset_turn(),
                Cmd::Shutdown => {
                    if self.active && self.heard_speech {
                        self.finalize(Instant::now(), 0);
                    }
                    break;
                }
            }
        }
    }

    fn begin_turn(&mut self) {
        if self.active {
            return;
        }
        self.active = true;
        self.turn += 1;
        self.buf = self.ring.drain(..).collect();
        self.turn_start_pos = self.pos - self.buf.len() as u64;
        self.last_speech_pos = self.turn_start_pos;
        self.heard_speech = false;
        self.last_partial_len = 0;
        self.last_partial = None;
        self.speech_since_partial = false;
    }

    fn reset_turn(&mut self) {
        self.active = false;
        self.buf.clear();
        self.heard_speech = false;
        self.last_partial = None;
    }

    /// Process a (possibly coalesced) batch in 100 ms pieces so turn start and end are found
    /// at fine granularity; only the last piece may trigger a partial decode.
    fn on_audio(&mut self, a: &[f32]) {
        let n = a.chunks(1600).count();
        for (i, piece) in a.chunks(1600).enumerate() {
            self.on_piece(piece, i + 1 == n);
        }
    }

    fn on_piece(&mut self, a: &[f32], allow_partial: bool) {
        let flags = self.vad.feed(a);
        let preroll = self.cfg.preroll_ms as usize * MS;
        let was_active = self.active;
        // Speech state at the end of this chunk drives turn logic; windows inside the chunk
        // refine `last_speech_pos` at 32 ms resolution.
        let chunk_start = self.pos;
        self.pos += a.len() as u64;
        let mut speech_now = false;
        for (i, &s) in flags.iter().enumerate() {
            if s {
                self.last_speech_pos = chunk_start + ((i + 1) * WINDOW).min(a.len()) as u64;
                speech_now = true;
            }
        }
        if !was_active {
            self.ring.extend(a.iter().copied());
            while self.ring.len() > preroll {
                self.ring.pop_front();
            }
            if self.cfg.mode == Mode::Auto && speech_now {
                self.begin_turn();
                self.heard_speech = true;
                self.speech_since_partial = true;
            }
        } else {
            self.buf.extend_from_slice(a);
            if speech_now {
                self.heard_speech = true;
                self.speech_since_partial = true;
            }
        }
        if !self.active {
            return;
        }
        if allow_partial {
            self.maybe_partial();
        }
        if self.cfg.mode == Mode::Auto && self.heard_speech {
            let silence_ms = (self.pos - self.last_speech_pos) / MS as u64;
            let text = self
                .last_partial
                .as_ref()
                .map(|d| d.text.as_str())
                .unwrap_or("");
            let need = self.turns.required_silence_ms(text);
            let too_long = self.buf.len() as f32 > self.cfg.max_turn_secs * SAMPLE_RATE as f32;
            if silence_ms >= need || too_long {
                self.finalize(Instant::now(), silence_ms);
            }
        }
    }

    fn maybe_partial(&mut self) {
        if self.cfg.partial_interval_ms == 0 || !self.heard_speech || !self.speech_since_partial {
            return;
        }
        let step = self.cfg.partial_interval_ms as usize * MS;
        if self.buf.len() < self.last_partial_len + step {
            return;
        }
        let max = (self.cfg.max_partial_secs * SAMPLE_RATE as f32) as usize;
        let start = self.buf.len().saturating_sub(max);
        let t0 = Instant::now();
        let d = self.rec.transcribe(&self.buf[start..]);
        let took = t0.elapsed().as_millis() as u64;
        self.last_partial_len = self.buf.len();
        self.speech_since_partial = false;
        let text = self.post(&d.text);
        let changed = self
            .last_partial
            .as_ref()
            .map(|p| p.text != text)
            .unwrap_or(true);
        let words = align_words(&text, d.words);
        self.last_partial = Some(Decoded {
            text: text.clone(),
            confidence: d.confidence,
            words: words.clone(),
        });
        if changed && !text.is_empty() {
            self.emit(false, text, d.confidence, took, 0, Vec::new());
        }
    }

    fn finalize(&mut self, eos: Instant, waited_ms: u64) {
        let (text, conf, words) = if !self.heard_speech {
            (String::new(), None, Vec::new())
        } else if !self.speech_since_partial
            && self.last_partial.is_some()
            && self.last_partial_len > 0
        {
            // No new speech since the last decode: its result already covers the utterance.
            let p = self.last_partial.take().unwrap();
            (p.text, p.confidence, p.words)
        } else {
            // Trim trailing silence (keep 200 ms after the last speech frame).
            let keep_to = ((self.last_speech_pos - self.turn_start_pos) as usize + 200 * MS)
                .min(self.buf.len());
            let d = self.rec.transcribe(&self.buf[..keep_to]);
            let text = self.post(&d.text);
            let words = align_words(&text, d.words);
            (text, d.confidence, words)
        };
        let latency = eos.elapsed().as_millis() as u64;
        self.emit(true, text, conf, latency, waited_ms, words);
        self.reset_turn();
    }

    fn post(&self, text: &str) -> String {
        match &self.lex {
            Some(l) => l.correct(text),
            None => text.to_string(),
        }
    }

    fn emit(
        &self,
        is_final: bool,
        text: String,
        confidence: Option<f32>,
        latency_ms: u64,
        endpoint_wait_ms: u64,
        words: Vec<WordSpan>,
    ) {
        let start_ms = self.turn_start_pos / MS as u64;
        let end_ms = if is_final {
            self.last_speech_pos / MS as u64
        } else {
            self.pos / MS as u64
        };
        let _ = self.out.send(Transcript {
            turn: self.turn,
            text,
            is_final,
            start_ms,
            end_ms,
            latency_ms,
            endpoint_wait_ms,
            confidence,
            words,
            emitted_at: Instant::now(),
        });
    }
}

/// Keep the word timings only when the corrected text still has the same words in the same
/// places (the lexicon may merge or split words); the corrected spelling wins.
fn align_words(text: &str, words: Vec<WordSpan>) -> Vec<WordSpan> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() != words.len() {
        return Vec::new();
    }
    words
        .into_iter()
        .zip(parts)
        .map(|(mut w, p)| {
            w.word = p.to_string();
            w
        })
        .collect()
}

#[cfg(test)]
mod word_tests {
    use super::*;

    fn w(word: &str, a: u64, b: u64) -> WordSpan {
        WordSpan {
            word: word.into(),
            start_ms: a,
            end_ms: b,
        }
    }

    #[test]
    fn corrected_text_keeps_the_timings_only_when_the_words_line_up() {
        let ws = vec![w("hi", 0, 100), w("vaibav", 200, 500)];
        let kept = align_words("Hi Vaibhav", ws.clone());
        assert_eq!(kept[1].word, "Vaibhav");
        assert_eq!(kept[1].start_ms, 200);
        assert!(align_words("Hi Vai bhav", ws).is_empty());
    }
}
