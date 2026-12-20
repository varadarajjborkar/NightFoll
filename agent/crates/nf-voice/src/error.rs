use std::path::PathBuf;

/// Errors of the voice engine.
#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    /// A model file does not exist.
    #[error("model file missing: {0}")]
    MissingModel(PathBuf),
    /// A model could not be created.
    #[error("failed to create {0} (check the model files and threads)")]
    ModelLoad(&'static str),
    /// The audio device or a WAV file failed.
    #[error("audio error: {0}")]
    Audio(String),
    /// The session was closed.
    #[error("session closed")]
    Closed,
}

/// Result with a `VoiceError`.
pub type Result<T> = std::result::Result<T, VoiceError>;
