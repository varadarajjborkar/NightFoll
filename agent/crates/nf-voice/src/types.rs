use std::time::Instant;

/// One transcript update for a turn. Partials are replaced by later partials; the final is
/// emitted once per turn.
#[derive(Debug, Clone)]
pub struct Transcript {
    /// Turn counter within the engine, starting at 1.
    pub turn: u64,
    /// The speaker stopped and the text is still being decoded: a marker with no text, sent so
    /// that "working" can be shown from this moment.
    pub ended: bool,
    /// Text of the transcript, after vocabulary correction.
    pub text: String,
    /// Text as the recognizer wrote it, before correction (equal to `text` when nothing changed).
    pub raw_text: String,
    /// Replacements the corrector made, in order.
    pub corrections: Vec<nf_vocab::Correction>,
    /// True for the last transcript of the turn.
    pub is_final: bool,
    /// Position of the first sample of the utterance in the session audio, in milliseconds.
    pub start_ms: u64,
    /// Position of the last sample covered by this transcript, in milliseconds.
    pub end_ms: u64,
    /// For finals: wall-clock ms from "end of speech known" (key release or turn detector
    /// trigger) to this transcript being ready. For partials: decode time in ms.
    pub latency_ms: u64,
    /// Auto mode finals: silence the turn detector waited for before triggering (0 for
    /// push-to-talk and partials). Speech end to final is `endpoint_wait_ms + latency_ms`.
    pub endpoint_wait_ms: u64,
    /// Mean token probability in 0..1 when the decoder reports it (finals), else None.
    pub confidence: Option<f32>,
    /// Word timings of finals when the decoder reports them (milliseconds from the start of the
    /// decoded audio), else empty.
    pub words: Vec<crate::stt::WordSpan>,
    /// When the transcript was produced.
    pub emitted_at: Instant,
}
