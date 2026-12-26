//! Shared types for the NightFoll agent core.
//!
//! This crate is deliberately small and dependency-light so that every other
//! crate, including the voice workstream's `nf-voice`, can depend on it. It
//! holds:
//!
//! * [`Platform`] and [`Risk`] enums,
//! * the tool catalogue loaded from `spec/tools.json` ([`ToolCatalog`]),
//! * tool call and outcome types ([`ToolCall`], [`ToolOutcome`]),
//! * the [`TranscriptSource`] trait where speech input plugs in,
//! * [`CancelToken`] and [`CancelHub`] for physical-input cancellation,
//! * a request [`TraceId`].

mod cancel;
mod catalog;
mod context;
mod outcome;
mod platform;
mod transcript;

pub use cancel::{CancelHub, CancelToken};
pub use catalog::{CatalogError, Condition, RiskRule, ToolCatalog, ToolSpec};
pub use context::{
    is_browser, is_learned_browser, learn_browsers, ContextSnapshot, LastCall, LastTarget,
    TargetKind,
};
pub use outcome::{ErrorCode, ToolCall, ToolError, ToolOutcome};
pub use platform::{DeviceTarget, Platform, Risk};
pub use transcript::{
    ChannelSource, ScriptedSource, SourceError, TraceId, Transcript, TranscriptSource, WordTiming,
};
