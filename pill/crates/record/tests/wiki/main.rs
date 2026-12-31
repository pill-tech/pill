//! The wiki, Memory and decisions.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test wiki contact_wikis::`.

#[path = "../common/mod.rs"]
mod common;

mod contact_wikis;
mod curated;
mod curated_backfill;
mod curated_in_step;
mod decisions;
mod memory;
mod memory_filters;
mod wiki;
mod wiki_assets;
mod wiki_incremental_refresh;
mod wiki_move;
mod wiki_repos;
mod wiki_split;
