//! Engine (models, loaded once) and sessions (one audio stream with a worker thread).

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nf_vocab::{Corrector, VocabProvider, Vocabulary};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::config::{Mode, VoiceConfig};
use crate::error::{Result, VoiceError};
use crate::lexicon::Lexicon;
use crate::machine::MachineSound;
use crate::source::TranscriptStream;
use crate::stt::{Decoded, Hint, Recognizer, SttBackend, WordSpan};
use crate::turn::TurnDetector;
use crate::types::Transcript;
use crate::vad::{Vad, WINDOW};
use crate::SAMPLE_RATE;

const MS: usize = (SAMPLE_RATE / 1000) as usize;

enum Cmd {
    /// What tells speech from silence, and what is transcribed when that is another version of it.
    Audio(Vec<f32>, Option<Vec<f32>>),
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
    vocab: Option<VocabSetup>,
    machine: Option<Arc<MachineSound>>,
}

/// Per-utterance vocabulary: where it comes from, how it is turned into a prompt and how the
/// transcript is corrected against it.
#[derive(Clone)]
struct VocabSetup {
    provider: Arc<dyn VocabProvider>,
    corrector: Corrector,
    prompt_tokens: usize,
    hotwords: usize,
}

impl VoiceEngine {
    /// Load the models and build an engine.
    pub fn new(cfg: VoiceConfig) -> Result<Self> {
        let rec: Arc<dyn SttBackend> = Arc::new(Recognizer::new(&cfg)?);
        Ok(Self {
            cfg,
            rec,
            lexicon: None,
            vocab: None,
            machine: None,
        })
    }

    /// Use another backend (another engine behind the [`crate::stt::SttBackend`] trait); VAD and turn logic
    /// still come from `cfg`, but the sherpa model files are not loaded.
    pub fn with_backend(cfg: VoiceConfig, backend: Arc<dyn SttBackend>) -> Self {
        Self {
            cfg,
            rec: backend,
            lexicon: None,
            vocab: None,
            machine: None,
        }
    }

    /// Bias transcripts toward a vocabulary (installed app names, settings panes).
    pub fn with_lexicon(mut self, lex: Lexicon) -> Self {
        self.lexicon = Some(Arc::new(lex));
        self
    }

    /// Bias every utterance with a vocabulary taken from `provider` at the start of the turn:
    /// a prompt of at most `prompt_tokens` tokens and up to `hotwords` hotword phrases go to the
    /// recognizer, and the transcript is corrected with `corrector`. Replaces the fixed lexicon.
    pub fn with_vocab(
        mut self,
        provider: Arc<dyn VocabProvider>,
        corrector: Corrector,
        prompt_tokens: usize,
        hotwords: usize,
    ) -> Self {
        self.vocab = Some(VocabSetup {
            provider,
            corrector,
            prompt_tokens,
            hotwords,
        });
        self
    }

    /// Leave out what the computer itself plays: a copy of it comes in here.
    pub fn with_machine_sound(mut self, m: Arc<MachineSound>) -> Self {
        self.machine = Some(m);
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
            self.vocab.clone(),
            self.machine.clone(),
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
            .send(Cmd::Audio(samples.to_vec(), None))
            .map_err(|_| VoiceError::Closed)
    }

    /// The same moment in two versions of equal length: `ears` starts and ends a sentence, `words`
    /// is transcribed.
    pub fn feed_two(&self, ears: &[f32], words: &[f32]) -> Result<()> {
        debug_assert_eq!(ears.len(), words.len());
        self.tx
            .send(Cmd::Audio(ears.to_vec(), Some(words.to_vec())))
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
    vocab: Option<VocabSetup>,
    machine: Option<Arc<MachineSound>>,
    turn_vocab: Vocabulary,
    turn_hint: Hint,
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
    last_partial_raw: String,
    last_partial_changes: Vec<nf_vocab::Correction>,
    speech_since_partial: bool,
}

impl Worker {
    fn new(
        cfg: VoiceConfig,
        rec: Arc<dyn SttBackend>,
        lex: Option<Arc<Lexicon>>,
        vocab: Option<VocabSetup>,
        machine: Option<Arc<MachineSound>>,
        vad: Vad,
        out: UnboundedSender<Transcript>,
    ) -> Self {
        let turns = TurnDetector::new(&cfg);
        Self {
            cfg,
            rec,
            lex,
            vocab,
            machine,
            turn_vocab: Vocabulary::new(),
            turn_hint: Hint::default(),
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
            last_partial_raw: String::new(),
            last_partial_changes: Vec::new(),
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
                Cmd::Audio(mut a, w) => {
                    let mut w = w.unwrap_or_else(|| a.clone());
                    // Coalesce queued audio so a slow decode never builds an ever-growing backlog
                    // of partial passes: one pass per drain instead of one per chunk.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            Cmd::Audio(more, words) => {
                                w.extend_from_slice(words.as_ref().unwrap_or(&more));
                                a.extend(more);
                            }
                            other => {
                                carry = Some(other);
                                break;
                            }
                        }
                    }
                    self.on_audio(&a, &w);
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
        if let Some(v) = &self.vocab {
            self.turn_vocab = v.provider.vocabulary();
            self.turn_hint = Hint {
                prompt: self.turn_vocab.prompt(v.prompt_tokens),
                hotwords: self.turn_vocab.hotword_lines(v.hotwords),
            };
        }
    }

    fn reset_turn(&mut self) {
        self.active = false;
        self.buf.clear();
        self.heard_speech = false;
        self.last_partial = None;
    }

    /// Process a (possibly coalesced) batch in 100 ms pieces so turn start and end are found
    /// at fine granularity; only the last piece may trigger a partial decode.
    fn on_audio(&mut self, ears: &[f32], words: &[f32]) {
        let n = ears.chunks(1600).count();
        for (i, (e, w)) in ears.chunks(1600).zip(words.chunks(1600)).enumerate() {
            self.on_piece(e, w, i + 1 == n);
        }
    }

    fn on_piece(&mut self, ears: &[f32], a: &[f32], allow_partial: bool) {
        let flags = self.vad.feed(ears);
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
                // The sentence starts before the speech in it: the lead-in is no pause.
                let spoken = self.last_speech_pos;
                self.begin_turn();
                self.last_speech_pos = spoken;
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
        let d = self
            .rec
            .transcribe_hinted(&self.buf[start..], &self.turn_hint);
        let took = t0.elapsed().as_millis() as u64;
        self.last_partial_len = self.buf.len();
        self.speech_since_partial = false;
        let (text, changes) = self.post(&d.text);
        self.last_partial_raw = d.text.clone();
        self.last_partial_changes = changes.clone();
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
            self.emit(
                false,
                text,
                d.text,
                changes,
                d.confidence,
                took,
                0,
                Vec::new(),
            );
        }
    }

    fn finalize(&mut self, eos: Instant, waited_ms: u64) {
        if self.heard_speech {
            let empty = String::new;
            self.emit_marker(empty(), waited_ms);
        }
        let (text, raw, changes, conf, words) = if !self.heard_speech {
            (String::new(), String::new(), Vec::new(), None, Vec::new())
        } else if !self.speech_since_partial
            && self.last_partial.is_some()
            && self.last_partial_len > 0
        {
            // No new speech since the last decode: its result already covers the utterance.
            let p = self.last_partial.take().unwrap();
            (
                p.text,
                std::mem::take(&mut self.last_partial_raw),
                std::mem::take(&mut self.last_partial_changes),
                p.confidence,
                p.words,
            )
        } else {
            // Trim trailing silence (keep 200 ms after the last speech frame).
            let keep_to = ((self.last_speech_pos - self.turn_start_pos) as usize + 200 * MS)
                .min(self.buf.len());
            let d = self
                .rec
                .transcribe_hinted(&self.buf[..keep_to], &self.turn_hint);
            let (text, changes) = self.post(&d.text);
            let words = align_words(&text, d.words);
            (text, d.text, changes, d.confidence, words)
        };
        if self.heard_speech && !raw.is_empty() {
            self.save_turn(&raw, &text);
        }
        let (text, raw, changes, words) = if self.played_by_the_machine(&raw) {
            (String::new(), String::new(), Vec::new(), Vec::new())
        } else {
            (text, raw, changes, words)
        };
        let latency = eos.elapsed().as_millis() as u64;
        self.emit(true, text, raw, changes, conf, latency, waited_ms, words);
        self.reset_turn();
    }

    /// Whether the sentence just heard is what the computer played at that moment. Nothing is
    /// transcribed a second time while the computer is silent.
    fn played_by_the_machine(&self, raw: &str) -> bool {
        let said = !raw.trim().is_empty();
        let Some(m) = self.machine.as_ref().filter(|m| said && m.may_be_heard()) else {
            return false;
        };
        let span = (self.pos - self.turn_start_pos) / MS as u64 + 1000;
        let Some(copy) = m.recent(Duration::from_millis(span)) else {
            return false;
        };
        let played = self.rec.transcribe_hinted(&copy, &Hint::default()).text;
        let same = crate::machine::is_the_machine(raw, &played);
        if same {
            eprintln!("not for me: the Mac itself played \"{raw}\"");
        }
        same
    }

    /// Store the turn's audio when the config asks for it. Failures are logged, never raised.
    fn save_turn(&self, raw: &str, text: &str) {
        let Some(dir) = &self.cfg.save_audio_dir else {
            return;
        };
        let keep_to =
            ((self.last_speech_pos - self.turn_start_pos) as usize + 200 * MS).min(self.buf.len());
        if let Err(e) = crate::save::save_utterance(dir, self.turn, &self.buf[..keep_to], raw, text)
        {
            tracing::warn!("could not save the utterance: {e}");
        }
    }

    /// Correct a recognizer transcript: against the utterance vocabulary when there is one,
    /// else with the fixed lexicon.
    fn post(&self, text: &str) -> (String, Vec<nf_vocab::Correction>) {
        // A Latin-script language and a transcript in another script ("Опен превью."): read it
        // as Latin first so the correction below finds the word, or drop it.
        let guarded;
        let text = if crate::script::is_latin_language(&self.cfg.language) {
            match crate::script::guard(text) {
                crate::script::Script::Latin => text,
                crate::script::Script::Transliterated(t) => {
                    guarded = t;
                    guarded.as_str()
                }
                crate::script::Script::Foreign => return (String::new(), Vec::new()),
            }
        } else {
            text
        };
        if let Some(v) = &self.vocab {
            let c = v.corrector.correct(text, &self.turn_vocab);
            return (c.text, c.changes);
        }
        match &self.lex {
            Some(l) => (l.correct(text), Vec::new()),
            None => (text.to_string(), Vec::new()),
        }
    }

    /// The end of speech, before the decode: see [`Transcript::ended`].
    fn emit_marker(&self, text: String, endpoint_wait_ms: u64) {
        let _ = self.out.send(Transcript {
            turn: self.turn,
            ended: true,
            raw_text: text.clone(),
            text,
            corrections: Vec::new(),
            is_final: false,
            start_ms: self.turn_start_pos / MS as u64,
            end_ms: self.last_speech_pos / MS as u64,
            latency_ms: 0,
            endpoint_wait_ms,
            confidence: None,
            words: Vec::new(),
            emitted_at: Instant::now(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        is_final: bool,
        text: String,
        raw_text: String,
        corrections: Vec<nf_vocab::Correction>,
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
            ended: false,
            text,
            raw_text,
            corrections,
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
