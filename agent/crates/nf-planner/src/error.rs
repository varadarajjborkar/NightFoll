use std::time::Duration;

/// Errors from the planner.
#[derive(Debug, thiserror::Error)]
pub enum PlannerError {
    /// The model host could not be reached.
    #[error("cannot reach the planner host at {url}: {message}")]
    Connect {
        /// URL tried.
        url: String,
        /// Transport error text.
        message: String,
    },
    /// The request exceeded the configured timeout.
    #[error("planner request timed out after {0:?}")]
    Timeout(Duration),
    /// The server answered with a non-success status.
    #[error("planner host returned HTTP {status}: {body}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// First part of the response body.
        body: String,
    },
    /// The reply was not a valid chat completion.
    #[error("bad reply from planner host: {0}")]
    BadReply(String),
    /// The model kept returning invalid tool calls after the repair retry.
    #[error("model returned invalid tool calls: {0}")]
    InvalidCalls(String),
    /// Client-side setup problem (bad config, TLS).
    #[error("planner setup: {0}")]
    Setup(String),
}
