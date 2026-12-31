//! The owner's assistant, routines, and what they may do for the owner.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test assistant assistant::`.

#[path = "../common/mod.rs"]
mod common;

mod assistant;
mod assistant_answers;
mod assistant_helpers_parity;
mod contact_isolation;
mod home_assistant_grant;
mod outward_actions;
mod routines;
mod workspace_routine_routing;
