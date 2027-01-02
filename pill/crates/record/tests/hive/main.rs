//! The Hive: what is ready, and who it is handed to.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test hive auto_dispatch::`.

#[path = "../common/mod.rs"]
mod common;

mod archived_project_told;
mod auto_dispatch;
mod coordinator_reachability;
mod dispatch_lock;
mod gated_item_dispatch;
mod handed_back_redispatch;
mod hive;
mod hive_dispatch_guards;
mod hive_ready_summary;
mod hive_sandbox_jobs;
mod hive_threads;
mod scoped_hive_workers;
mod settled_item_backlog;
mod tp4_hive_parity;
