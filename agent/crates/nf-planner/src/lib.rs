//! Planner: turns a transcript into validated tool calls.
//!
//! The planner talks to any OpenAI-compatible `/v1/chat/completions` server
//! (llama.cpp `llama-server`, vLLM) with native tool calling.
//!
//! Pipeline for one request:
//!
//! 1. [`ToolSet`] holds the tools offered to the model (from `spec/tools.json`,
//!    filtered by platform and by what the executor actually lists) and one
//!    compiled JSON Schema validator per tool.
//! 2. [`build_user_message`] adds a compact context block (platform, frontmost
//!    app, recent actions) to the transcript. The system prompt and the tool
//!    list stay byte-identical between requests so the server's prompt cache
//!    keeps them warm; only the user message changes.
//! 3. [`ChatClient`] sends the request (streaming by default) and accumulates
//!    the reply. Tool calls the server did not parse are recovered from
//!    `<tool_call>` text ([`parse_inline_tool_calls`]).
//! 4. [`Planner`] validates every call strictly against its schema. If any
//!    call is invalid it performs one bounded repair retry that shows the
//!    model its own calls plus the validation errors.

mod client;
mod context;
mod error;
/// What the fields of a form should hold, asked of the model.
pub mod fill;
mod inline;
mod letters;
mod planner;
mod sse;
mod tools;
mod warm;

pub use client::{init_tls, ChatClient, ChatResult, HostHealth, RawToolCall, Usage};
pub use context::{
    build_user_message, build_user_message_v6, platform_notes, split_block, system_prompt, Order6,
    PlanContext, RecentAction, Sections6, ANDROID_NOTES, SYSTEM_PROMPT, SYSTEM_PROMPT_V2,
    SYSTEM_PROMPT_V3, SYSTEM_PROMPT_V6,
};
pub use error::PlannerError;
pub use inline::parse_inline_tool_calls;
pub use letters::{Done, Pick, MOST};
pub use planner::{AheadStep, Answer, NextStep, PlanOutput, PlanRequest, Planner, PriorStep};
pub use sse::{SseDecoder, StreamAccumulator};
pub use tools::{ToolSet, ToolSetOptions};
