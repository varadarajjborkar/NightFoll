//! Machine context buckets, installed-app inventory, session memory and
//! reference resolution.
//!
//! Pure logic: no executor calls, no network. The agent core feeds it the
//! outcomes of read-only executor getters and a read of the application
//! folders. `render` turns the buckets, memory and references into the text
//! block the planner reads.

pub mod entities;
pub mod inventory;
pub mod machine;
pub mod memory;
pub mod refs;
pub mod render;

pub use inventory::{refresh as refresh_inventory, Inventory, InventoryDiff};
pub use machine::{
    apps_from_running, AppEntry, InventorySummary, Machine, RecentFile, TabEntry, TabsBucket,
    WinEntry,
};
pub use memory::{
    action_line, host_of, mentions_secret, ActionRec, Entity, EntityKind, Memory, MemoryConfig,
    Offer, TurnRec,
};
pub use refs::{resolve as resolve_refs, RefCtx, RefHint};
pub use render::{est_tokens, names_unlisted_app, render, wants, RenderOpts, Rendered, Wants};
