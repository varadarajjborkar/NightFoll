//! nf-exec-android: the NightFoll Android executor, phase 0 (ADB). An MCP server over stdio that
//! speaks the tool spec and drives a phone through `adb`. See docs/design/android.md.

pub mod adb;
pub mod apps;
pub mod device;
pub mod image;
pub mod input;
pub mod keys;
pub mod mcp;
pub mod mock_phone;
pub mod result;
pub mod schema;
pub mod secure;
pub mod spec;
pub mod state;
pub mod tools;
pub mod uitree;
pub mod util;
