//! Walls: what a sealed project, a contact or an owner's reader never sees.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test walls confinement_matrix::`.

#[path = "../common/mod.rs"]
mod common;

mod confinement_matrix;
mod direct_authority;
mod jobs_listed_by_their_columns;
mod local_key_gate;
mod scope;
mod sealed_ask_auto_registration;
mod sealed_ask_memory_reads;
mod sealed_ask_parts_reads;
mod sealed_ask_routine_trigger;
mod sealed_behind_reads;
mod sealed_behind_rev_oracle;
mod sealed_handoff_removal;
mod sealed_held_routine_ask_reads;
mod sealed_item_reads_align;
mod sealed_merged_ask_reads;
mod sealed_mixed_hold_reads;
mod sealed_oracles;
mod sealed_outcome_playbook_reads;
mod sealed_reads_parity;
mod sealed_swept_helper_reach;
mod sealed_thread_changes_pr_notes;
mod socket_thread_parity;
mod swept_check_in_artifacts;
mod thread_machine_reads;
mod thread_routine_redaction;
mod thread_rows_redaction;
