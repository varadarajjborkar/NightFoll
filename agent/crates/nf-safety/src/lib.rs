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

//! * [`floor`] is the action-time floor: deterministic checks right before a `ui_*` call.
//! * [`input`] tells the user's hands from our own synthetic input.

mod describe;
mod floor;
mod gate;
mod input;
mod monitor;

pub use describe::describe_call;
pub use floor::{
    codes, norm, Decided, Facts, Floor, Needs, PlanGuard, Reason, RequestText, Verdict,
};
pub use gate::{
    escalate, Answer, ConfirmPrompt, Confirmer, FixedConfirmer, Refusal, Review, SafetyGate,
};
pub use input::{
    real_idle, spawn_abort_watch, AbortWatch, ActivityTracker, EscDetector, InputSource,
    ScriptedInput, SyntheticSpan,
};
pub use monitor::{InputMonitor, MonitorHandle, NullMonitor};
