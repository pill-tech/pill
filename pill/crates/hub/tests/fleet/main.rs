//! Releases rolled out over the fleet.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test fleet fleet::`.

#[path = "../common/mod.rs"]
mod common;

mod desktop_update;
mod fleet;
mod fleet_waves;
mod outbound_user_agent;
