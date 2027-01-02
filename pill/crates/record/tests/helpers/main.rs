//! Helpers, peers and threads agents start.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test helpers across_projects::`.

#[path = "../common/mod.rs"]
mod common;

mod across_projects;
mod agent_managed_nodes;
mod agent_thread_lifecycle;
mod helper_wait;
mod helpers;
mod hive_parent_ask;
mod peer;
mod peer_queue;
mod sent_attached_marker;
mod sent_with;
mod subagent_model_choice;
mod worker_thread_tools_guarded;
