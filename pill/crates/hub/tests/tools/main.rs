//! The tools the hub serves, their size, and what it says of itself.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test tools agent_parity::`.

#[path = "../common/mod.rs"]
mod common;

mod agent_parity;
mod eval_tool_surface;
mod feature_gates;
mod hillclimb_20b;
mod hillclimb_22b;
mod hillclimb_5b;
mod hillclimb_5c;
mod job_asked_why;
mod job_batch_note;
mod served_schemas;
mod telemetry;
mod tool_budgets;
mod tool_surface;
mod tools_orders;
mod whats_new_json;
