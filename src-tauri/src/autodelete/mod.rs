//! Auto-Delete: mail from senders the user has chosen goes to the Bin by itself.
//! docs/settings-format.md, "Auto-Delete".
//!
//! The Mac app had it first, and both follow the same page of rules, because they share the list
//! and take turns at it. Nothing is ever erased: a run is a move to the Bin.

pub mod find;
pub mod list;
pub mod pattern;
pub mod run;
pub mod schedule;
pub mod service;
pub mod store;
pub mod turns;

#[cfg(test)]
mod testing;
