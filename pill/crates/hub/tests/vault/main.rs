//! The vault, its password, and cards.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test vault cards_relay::`.

#[path = "../common/mod.rs"]
mod common;

mod agent_vault_writes;
mod card_approve;
mod cards_relay;
mod cards_tools;
mod download_links_relay;
mod tp3_secret_safe_setup;
mod vault_cards;
mod vault_password;
