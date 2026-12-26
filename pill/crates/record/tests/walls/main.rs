//! Walls between projects, contacts and owners.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test walls busy_focus_wall_isolation::`.

#[path = "../common/mod.rs"]
mod common;

mod busy_focus_wall_isolation;
mod busy_unseen_claimed_isolation;
mod compartment_confinement;
mod direct_authority;
mod direct_containment;
mod discussion_isolation;
mod lineage_depth_cap;
mod missing_vs_sealed_project;
mod overlap_decide;
mod overlap_wall_isolation;
mod removed_owner_isolation;
mod turn_containment;
mod unknown_wall_depth_cap;
mod unknown_wall_fail_closed;
mod vm_confinement;
