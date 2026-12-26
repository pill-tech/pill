//! What a command is caused by (invariant 9), and straddling threads.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test causes invariant9_answer_part_cause::`.

#[path = "../common/mod.rs"]
mod common;

mod invariant9_answer_part_cause;
mod invariant9_approved_job_cause;
mod invariant9_approved_setting_cause;
mod invariant9_ask_answer;
mod invariant9_queue_job_cause;
mod invariant9_queued_reorder;
mod invariant9_queued_turn_ended;
mod invariant9_relays;
mod invariant9_sandbox_job_failed;
mod straddler_implicit_defaults;
mod straddler_quarantine;
mod straddler_turn_setup;
