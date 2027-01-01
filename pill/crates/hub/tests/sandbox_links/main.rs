//! A sandbox's link and life: found again after a restart, put to sleep and
//! woken, reaped, and what stays walled in it.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test sandbox_links microvm::`.

#[path = "../common/mod.rs"]
mod common;

mod microvm;
mod sandbox_dial_gate;
mod sandbox_links_recovery;
mod sandbox_s3;
mod sandbox_sleep_checkpoint;
mod sandbox_warm_reaper;
mod vm_files_confinement;
