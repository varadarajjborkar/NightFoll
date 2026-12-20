use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt;

/// Identifier shared by every span and log line of one request.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TraceId(pub String);

impl TraceId {
    /// A fresh random id (12 hex characters).
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string()[..12].to_string())
    }
}

impl Default for TraceId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// When one word of an utterance was spoken, from the engine's token timestamps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordTiming {
    /// The word as the engine wrote it.
    pub word: String,
    /// Start, in milliseconds from the start of the utterance.
    pub start_ms: u64,
    /// End, in milliseconds from the start of the utterance.
    pub end_ms: u64,
}

/// One user utterance as text, produced by a [`TranscriptSource`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    /// The recognised text.
    pub text: String,
    /// Mean confidence in `0.0..=1.0` when the engine reports one.
    pub confidence: Option<f32>,
    /// Milliseconds from end of speech to this final text, when known. The
    /// pipeline adds it to the request's timing breakdown.
    pub stt_latency_ms: Option<u64>,
    /// Word timings when the engine gives them (text mode has none). A pause before "and send
    /// it" tells a command from content.
    #[serde(default)]
    pub words: Vec<WordTiming>,
}

impl Transcript {
    /// A transcript from plain text (typed input or tests).
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            confidence: None,
            stt_latency_ms: None,
            words: Vec::new(),
        }
    }
}

/// Failure while reading the next transcript.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// The device or engine failed.
    #[error("transcript source failed: {0}")]
    Failed(String),
}

/// Where utterances come from. The text REPL implements it with stdin; the
/// voice crate implements it with microphone, VAD, end-of-turn detection and
/// STT. `next_transcript` returns `Ok(None)` when the source is finished
/// (end of input or shutdown).
#[async_trait]
pub trait TranscriptSource: Send {
    /// Wait for the next final utterance.
    async fn next_transcript(&mut self) -> Result<Option<Transcript>, SourceError>;
}

/// A source that replays a fixed list of utterances. Used by tests and the
/// `run --text` command.
#[derive(Debug, Default)]
pub struct ScriptedSource {
    queue: VecDeque<Transcript>,
}

impl ScriptedSource {
    /// Build from plain strings.
    pub fn from_lines<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            queue: lines.into_iter().map(Transcript::from_text).collect(),
        }
    }
}

#[async_trait]
impl TranscriptSource for ScriptedSource {
    async fn next_transcript(&mut self) -> Result<Option<Transcript>, SourceError> {
        Ok(self.queue.pop_front())
    }
}

/// A source fed through a channel. The voice crate runs its audio thread (or
/// task), and sends each final utterance with the returned [`Sender`]; the
/// agent awaits them here. `next_transcript` returns `Ok(None)` once every
/// sender is dropped and the queue is empty, which is how the voice side
/// signals shutdown.
///
/// [`Sender`]: tokio::sync::mpsc::Sender
#[derive(Debug)]
pub struct ChannelSource {
    rx: tokio::sync::mpsc::Receiver<Transcript>,
}

impl ChannelSource {
    /// Create a bounded channel. `capacity` caps utterances waiting while the
    /// agent is busy; a sender using `send().await` then waits (back-pressure)
    /// and one using `try_send` can drop the utterance.
    pub fn channel(capacity: usize) -> (tokio::sync::mpsc::Sender<Transcript>, Self) {
        let (tx, rx) = tokio::sync::mpsc::channel(capacity.max(1));
        (tx, Self { rx })
    }
}

#[async_trait]
impl TranscriptSource for ChannelSource {
    async fn next_transcript(&mut self) -> Result<Option<Transcript>, SourceError> {
        Ok(self.rx.recv().await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scripted_source_drains_in_order() {
        let mut s = ScriptedSource::from_lines(["a", "b"]);
        assert_eq!(s.next_transcript().await.unwrap().unwrap().text, "a");
        assert_eq!(s.next_transcript().await.unwrap().unwrap().text, "b");
        assert!(s.next_transcript().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn channel_source_yields_in_order_then_ends_when_senders_drop() {
        let (tx, mut src) = ChannelSource::channel(4);
        tx.send(Transcript {
            text: "mute".into(),
            confidence: Some(0.9),
            stt_latency_ms: Some(60),
            words: Vec::new(),
        })
        .await
        .unwrap();
        tx.send(Transcript::from_text("open Notes")).await.unwrap();
        drop(tx);
        let first = src.next_transcript().await.unwrap().unwrap();
        assert_eq!(first.stt_latency_ms, Some(60));
        assert_eq!(
            src.next_transcript().await.unwrap().unwrap().text,
            "open Notes"
        );
        assert!(src.next_transcript().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn usable_as_trait_object() {
        let mut s: Box<dyn TranscriptSource> = Box::new(ScriptedSource::from_lines(["x"]));
        assert!(s.next_transcript().await.unwrap().is_some());
    }

    #[test]
    fn trace_ids_differ() {
        assert_ne!(TraceId::new(), TraceId::new());
        assert_eq!(TraceId::new().0.len(), 12);
    }
}
