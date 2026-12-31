//! The owner's assistant.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test assistant assistant_hive_mind::`.

#[path = "../common/mod.rs"]
mod common;

mod assistant;
mod assistant_hive_mind;
mod assistant_lineage_oracle;
mod assistant_notes;
mod assistant_owners_depth;
mod assistant_place_cap;
mod contact_isolation;
