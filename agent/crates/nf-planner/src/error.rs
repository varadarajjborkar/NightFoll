use std::time::Duration;

/// Errors from the planner.
#[derive(Debug, thiserror::Error)]
pub enum PlannerError {
    /// The model host could not be reached.
    #[error("cannot reach the model host at {url}: {message}")]
    Connect {
        /// URL tried.
        url: String,
        /// Transport error text.
        message: String,
    },
    /// The request exceeded the configured timeout.
    #[error("model request timed out after {0:?}")]
    Timeout(Duration),
    /// The TCP connection to the host was not made in time: the host is off, asleep, or not
    /// listening (a busy model is not this: it would accept and answer late).
    #[error("could not connect to the model host at {url} within {after:?}")]
    ConnectTimeout {
        /// URL tried.
        url: String,
        /// The connect timeout that elapsed.
        after: Duration,
    },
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
