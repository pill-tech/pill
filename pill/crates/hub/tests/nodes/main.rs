//! Nodes: their places, jobs, Git and desktops, stand-in and real.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test nodes computer_use::`.

#[path = "../common/mod.rs"]
mod common;

mod agent_managed_moves;
mod computer_use;
mod gated_jobs;
mod git_handoff;
mod git_setup;
mod helper_asker_moved;
mod hub;
mod hub_node;
mod job_receipts;
mod job_wakes;
mod machine_owner_gate;
mod machine_reach_dispatch;
mod machine_telemetry;
mod node_lanes;
mod node_spotlight;
mod node_storage;
mod pin_place_auth;
mod places;
mod real;
mod remote_cua;
mod cua_takeover;
mod terminal_owner_gate;
mod verification;
