//! Integrations: called, suggested and watched.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test integrations integration_sessions::`.

#[path = "../common/mod.rs"]
mod common;

mod integration_sessions;
mod integrations_proxy;
mod integrations_suggest;
mod legal_global_suggest;
mod ni_w5_outward_drafts;
mod ni_w6_preflight_finance;
mod splunk_remote_mcp;
mod web_deploy;
