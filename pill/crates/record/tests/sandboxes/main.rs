//! Sandboxes, jobs and the queue.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test sandboxes cloud_sandbox_place_room::`.

#[path = "../common/mod.rs"]
mod common;

mod cloud_sandbox_place_room;
mod gated_jobs;
mod job_ended_wakes;
mod job_place_guard;
mod machine_reach_turn_started;
mod queue_sandbox_jobs;
mod queueing;
mod readonly_sandbox_jobs;
mod remote_commands;
mod sandbox_ephemeral_upload_folder;
mod sandbox_job_parity;
mod sandbox_pull_workspace;
mod sandbox_room_wait;
mod sandbox_start_fail_closed;
mod sandbox_turn_runtime;
