use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum VoiceError {
    #[error("model file missing: {0}")]
    MissingModel(PathBuf),
    #[error("failed to create {0} (check the model files and threads)")]
    ModelLoad(&'static str),
    #[error("audio error: {0}")]
    Audio(String),
    #[error("session closed")]
    Closed,
}

pub type Result<T> = std::result::Result<T, VoiceError>;
