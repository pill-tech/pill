//! Items, outcomes and what waits on what.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test items cascade::`.

#[path = "../common/mod.rs"]
mod common;

mod cascade;
mod claim_wait_resolved_wake;
mod dangling_waits;
mod item_closed_wakes;
mod item_drop_withdraws_asks;
mod item_file_retry_dedup;
mod item_focus_last_claimer;
mod item_move_cross_project;
mod item_own_project_guard;
mod item_paused_kept_outcomes;
mod item_resume;
mod item_update;
mod outcome_park;
mod outside_wakes;
mod phase32_deterministic_chaining;
mod retry_dedup_followup;
mod unblock_wake_coalescing;
mod wait_cancelled;
mod wait_edges;
mod waits;
