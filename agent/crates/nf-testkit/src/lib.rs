//! Test helpers shared by the NightFoll agent crates.
//!
//! * [`MockExecutor`]: an MCP server implementing the spec catalogue with
//!   in-memory OS state, controllable delays and crashes, and a call log.
//!   Runs in-process over pipes or as a real child process through
//!   `nightfoll-agent mock-exec`.
//! * [`MockOpenAi`]: a minimal OpenAI-compatible `/v1/chat/completions`
//!   server with scripted replies, streaming, and a request log.

mod executor;
mod openai;

pub use executor::{
    ArgsHook, CallHook, MockConfig, MockExecutor, MockPerception, MockScreen, MockState, MockWindow,
};
pub use openai::{MockOpenAi, MockReply};

use nf_core_types::Platform;

/// Platform that tests and the mock executor emulate: the host platform
/// on macOS and Windows, macOS elsewhere (Linux CI), since nightfoll
/// ships no Linux tool set.
pub fn test_platform() -> Platform {
    match Platform::current() {
        Platform::Linux => Platform::MacOs,
        p => p,
    }
}
