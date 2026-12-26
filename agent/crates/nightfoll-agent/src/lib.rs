//! The NightFoll agent core: wires the fast path, planner, safety gate and
//! platform executor into one request pipeline.
//!
//! ```text
//! transcript -> fastpath --match--------------------+
//!                  | defer                          v
//!                  +--> planner -> validate -> safety gate -> executor (MCP)
//!                                                   |              |
//!                                                   +-- confirm    +-- one bounded replan on failure
//! ```
//!
//! [`Agent::handle`] runs one request and returns a [`RequestReport`] with the
//! route taken, executed calls and a per-stage timing breakdown. Speech input
//! plugs in through [`nf_core_types::TranscriptSource`]; [`Agent::run_source`]
//! drives any source until it ends.

mod agent;
mod bench;
mod check;
mod context;
mod machine_ctx;
mod queue;
mod report;
mod stdin;

pub use agent::{Agent, AgentOptions, ExecutorChoice, LetterMode, Letters, StatusFn};
#[cfg(feature = "mock")]
pub use bench::run_context_bench;
pub use bench::{run_bench, run_context_cpu, BenchReport, ContextBench};
pub use check::{check_agent, check_hosts, probe_host, CheckReport, HostRole, HostStatus};
pub use queue::{already_satisfied, drop_reason, Ran};
pub use report::{
    AttentionInfo, ContextInfo, ExecutedCall, FloorAction, FloorEvent, InputRouteInfo,
    PerceptionInfo, PlannerInfo, PointerResolution, RequestReport, Route, SkillInfo, SnapInfo,
};
pub use stdin::{spoken_answer, StdinConfirmer, StdinSource, VoiceConfirmer};
