//! Safety for tool execution.
//!
//! * [`SafetyGate`] reviews the calls of one request before anything runs:
//!   blocked or unknown tools and over-long plans are refused, and calls with
//!   `risk: confirm` (from `spec/tools.json`, plus [`escalate`] rules for
//!   dangerous arguments) need a yes from the user through a [`Confirmer`].
//!   The gate asks once per request, listing everything that needs approval.
//! * [`InputMonitor`] is the boundary for physical-input cancellation. A
//!   platform monitor (mouse or keyboard hook) calls
//!   [`nf_core_types::CancelHub::trigger`]; the pipeline and the MCP client
//!   then abort the running plan.

mod describe;
mod gate;
mod monitor;

pub use describe::describe_call;
pub use gate::{
    escalate, Answer, ConfirmPrompt, Confirmer, FixedConfirmer, Refusal, Review, SafetyGate,
};
pub use monitor::{InputMonitor, MonitorHandle, NullMonitor};
