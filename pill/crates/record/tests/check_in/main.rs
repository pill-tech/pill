//! The Hive's check-ins and their digest.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test check_in cb3d_check_in_runtime::`.

#[path = "../common/mod.rs"]
mod common;

mod cb3d_check_in_runtime;
mod check_in_automation;
mod check_in_delta_parity;
mod check_in_digest;
mod check_in_digest_visibility;
mod check_in_efficiency;
mod check_in_proactive;
mod check_in_retention;
mod check_in_routine_skips;
mod concurrent_project_check_ins;
mod hive_check_in;
