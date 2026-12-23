//! Library surface of `xtask`, so integration tests can exercise the gates.
//!
//! The binary in `main.rs` stays the only CLI entry point; everything else lives
//! here and is re-exported through `pub` modules.

pub mod agents;
pub mod authoring;
pub mod branding;
pub mod catalog;
pub mod ci;
pub mod github;
pub mod package;
pub mod release;
pub mod repo;
pub mod secrets;
pub mod signing;
pub mod tasks_github;
pub mod util;
pub mod validate;
