//! nf-exec-win: the NightFoll Windows executor (MCP server over stdio).

pub mod mcp;
pub mod result;
pub mod schema;
pub mod secure;
pub mod spec;
pub mod tools;
pub mod util;

pub mod browser;
pub mod dock;
pub mod fuzzy;
pub mod gesture;
pub mod image;
pub mod aliases;
pub mod keys;
pub mod panes;
pub mod snap;
pub mod toggles;

#[cfg(windows)]
pub mod win;
