//! MCP client for the platform executor.
//!
//! The executor (`nf-exec-mac` or `nf-exec-win.exe`) is an MCP server that
//! speaks newline-delimited JSON-RPC 2.0 over stdio. This crate is a small,
//! purpose-built client instead of the general `rmcp` SDK: the agent needs
//! exactly `initialize`, `tools/list`, `tools/call`, cancellation, per-call
//! timeouts, crash restarts with a budget and spec validation, and owning
//! that code keeps the hot path free of SDK abstractions and lets tests drive
//! it over in-memory pipes. The wire format is the MCP 2025-06-18 stdio
//! transport, so any MCP server works.
//!
//! * [`McpClient`]: connection manager and call API.
//! * [`Connector`]: how a connection is made ([`ProcessConnector`] spawns the
//!   executor; tests use in-memory pipes).
//! * [`validate_tool_list`]: compare `tools/list` with `spec/tools.json`.

mod client;
mod connector;
mod error;
mod validate;
mod wire;

pub use client::{
    CallOptions, Captioner, ClientOptions, McpClient, ServerInfo, CAPTION_META,
    CAPTION_NOTIFICATION,
};
pub use connector::{Connection, Connector, FnConnector, ProcessConnector};
pub use error::McpError;
pub use validate::{validate_tool_list, ListedTool, ToolListReport};
pub use wire::PROTOCOL_VERSION;
