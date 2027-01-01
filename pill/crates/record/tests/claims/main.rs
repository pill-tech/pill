//! Claims, leases, holds and the paths work touches.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test claims claim_for_self::`.

#[path = "../common/mod.rs"]
mod common;

mod blocking_ask_leases;
mod claim_for_self;
mod claim_liveness_and_revocation;
mod claim_revoked_turn_only;
mod claim_waits_and_placing;
mod close_by_hand;
mod cross_project_awareness;
mod failed_task_recovery;
mod fencing;
mod hold_then_release;
mod leaf_focus_paths_and_exemptions;
mod lease_lapse_turn_only;
mod past_claims;
mod releases_go_hold_guard;
mod role_room_leases;
mod task_paths;
mod touch_path_validation;
