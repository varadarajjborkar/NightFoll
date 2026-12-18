use std::future::Future;

use tokio::sync::mpsc::UnboundedReceiver;

use crate::types::Transcript;

/// Anything that yields transcripts: the live voice pipeline, a replayed file, a test double.
pub trait TranscriptSource {
    /// Next transcript, or `None` when the source has ended.
    fn next(&mut self) -> impl Future<Output = Option<Transcript>> + Send;
}

/// Receiving end of a [`crate::Session`].
pub struct TranscriptStream {
    pub(crate) rx: UnboundedReceiver<Transcript>,
}

impl TranscriptSource for TranscriptStream {
    fn next(&mut self) -> impl Future<Output = Option<Transcript>> + Send {
        self.rx.recv()
    }
}

impl TranscriptStream {
    /// Blocking variant for non-async callers.
    pub fn blocking_next(&mut self) -> Option<Transcript> {
        self.rx.blocking_recv()
    }
}
