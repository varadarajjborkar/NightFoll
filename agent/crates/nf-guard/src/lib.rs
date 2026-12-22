//! Per-action guards, pure logic with no I/O, for our own tool calls and element rows:
//!
//! - [`already`]: before pressing a switch, checkbox, radio or selectable row, read its state; if
//!   it already shows what the user asked, do not press and say so.
//! - [`loopguard`]: the same action on the same target with no change, or several actions with no
//!   change, stops and says where it is stuck. Reading and waiting are a stall, never stuck.
//! - [`identity`]: right before a coordinate click, the element under the point must still be
//!   the thing named; otherwise snap to the one that is, or ask.
//! - [`readback`]: a write is done when the field shows the text.
//! - [`confidence`]: first-token confidence of the planner's tool choice and its calibration.

pub mod already;
pub mod confidence;
pub mod identity;
pub mod loopguard;
pub mod named;
pub mod readback;
