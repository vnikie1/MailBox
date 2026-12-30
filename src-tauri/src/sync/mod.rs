//! The IMAP sync engine. docs/03-architecture.md §5, docs/06 Phase 5.

pub mod backoff;
pub mod bodies;
pub mod drafts;
pub mod engine;
pub mod envelope;
pub mod events;
pub mod fetch;
pub mod folders;
pub mod idle;
pub mod mailboxes;
pub(crate) mod missed;
pub mod ops;
pub mod outbox;
pub(crate) mod parked;
pub mod persist;
pub mod repair;
pub mod sender;
pub mod session;
pub mod smtp;
pub mod sources;
pub mod threading;
pub mod upkeep;
pub mod utf7;

#[cfg(test)]
mod threading_tests;
