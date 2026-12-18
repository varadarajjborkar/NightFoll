/// Errors from the MCP client.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// The executor process could not be started.
    #[error("cannot start executor: {0}")]
    Spawn(String),
    /// The `initialize` handshake failed.
    #[error("executor handshake failed: {0}")]
    Init(String),
    /// The executor closed the connection (crash or exit).
    #[error("executor disconnected")]
    Disconnected,
    /// The restart budget is used up.
    #[error("executor restarted too often ({0} starts in the window); giving up")]
    RestartLimit(u32),
    /// A call exceeded its timeout.
    #[error("executor call {method} timed out after {ms} ms")]
    Timeout {
        /// JSON-RPC method or tool name.
        method: String,
        /// Timeout that elapsed.
        ms: u64,
    },
    /// The call was cancelled by the user.
    #[error("cancelled")]
    Cancelled,
    /// The server answered with a JSON-RPC error object.
    #[error("executor error {code}: {message}")]
    Rpc {
        /// JSON-RPC error code.
        code: i64,
        /// Message from the server.
        message: String,
    },
    /// The server sent something that is not valid MCP.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// I/O failure on the pipes.
    #[error("io error: {0}")]
    Io(String),
}

impl McpError {
    /// True when the failure means the connection is gone and a restart may
    /// help.
    pub fn is_disconnect(&self) -> bool {
        matches!(self, McpError::Disconnected | McpError::Io(_))
    }
}
