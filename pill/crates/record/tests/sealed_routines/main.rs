//! Sealed work: routines, rules, settings and new threads.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test sealed_routines sealed_routine_check_oracles::`.

#[path = "../common/mod.rs"]
mod common;

mod sealed_routine_check_oracles;
mod sealed_routine_kept_names;
mod sealed_routine_pr_link_reach;
mod sealed_routine_reads_reach;
mod sealed_routine_scope_compat;
mod sealed_routine_setting_answered;
mod sealed_rule_commands_guard;
mod sealed_setting_answered;
mod sealed_workspace_playbook_guard;
mod sealed_workspace_rule_write_guard;
mod thing_report_reserved_events;
mod thread_create_sealed;
