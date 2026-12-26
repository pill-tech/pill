//! A thread's session: compacted, rotated, handed to another harness,
//! signed in again.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test sessions cold_compaction::`.

#[path = "../common/mod.rs"]
mod common;

mod cold_compaction;
mod cross_harness_handoff;
mod deferred_naming;
mod harness_ask;
mod pre_expiry_compaction;
mod session_rotation;
mod signin_again;
