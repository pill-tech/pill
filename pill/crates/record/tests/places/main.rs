//! Places, machines and targets.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test places fleet::`.

#[path = "../common/mod.rs"]
mod common;

mod device_key;
mod fleet;
mod fleet_auto_update;
mod folders;
mod new_device;
mod node_places;
mod one_off_placement;
mod own_workspace_paths;
mod pin_place_auth;
mod pin_place_sandbox_target;
mod place_kinds;
mod place_local_node_bind;
mod places;
mod project_places;
mod role_targets;
mod target_parity_m4_m5;
mod targets;
mod through_the_hub;
