//! End-of-turn detection for `Mode::Auto`.
//!
//! v0 is a silence timer whose length depends on whether the text so far looks finished:
//! a transcript ending in a word that expects more ("and", "to", "the", "volume by") waits
//! longer than one ending in a complete command. The pipecat smart-turn-v3 model (8 MB
//! ONNX, audio based) is the planned upgrade and would replace `is_hanging` with a score.

use crate::config::VoiceConfig;

const HANGING: &[&str] = &[
    "and", "or", "to", "the", "a", "an", "of", "in", "on", "at", "for", "with", "by", "from",
    "then", "my", "that", "this", "is", "please", "um", "uh", "hmm", "like", "into", "than",
];

/// True when the transcript so far ends on a word that normally continues the sentence.
pub fn is_hanging(text: &str) -> bool {
    let last = text
        .trim()
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or("")
        .to_lowercase();
    if text.trim_end().ends_with(',') {
        return true;
    }
    HANGING.contains(&last.as_str())
}

/// Decides when a pause ends the turn: a short pause after a complete phrase, a longer one after a hanging word.
pub struct TurnDetector {
    short_ms: u64,
    long_ms: u64,
}

impl TurnDetector {
    /// Detector with the pause lengths from `cfg`.
    pub fn new(cfg: &VoiceConfig) -> Self {
        Self {
            short_ms: cfg.turn_silence_ms,
            long_ms: cfg.turn_hanging_silence_ms,
        }
    }

    /// Silence (ms) required before the turn is considered over.
    pub fn required_silence_ms(&self, text_so_far: &str) -> u64 {
        if is_hanging(text_so_far) {
            self.long_ms
        } else {
            self.short_ms
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hanging_words() {
        assert!(is_hanging("open the"));
        assert!(is_hanging("decrease volume by"));
        assert!(is_hanging("turn on wifi,"));
        assert!(!is_hanging("open Chrome."));
        assert!(!is_hanging(""));
    }
}
