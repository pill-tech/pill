//! Channels: what comes in, what goes out, and the plugins that carry it.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test channels channel_actions::`.

#[path = "../common/mod.rs"]
mod common;

mod card_approve_link;
mod channel_actions;
mod channel_cards;
mod channel_check;
mod channel_files;
mod channel_location;
mod channel_react;
mod channel_send;
mod channel_steer;
mod channels;
mod contact_pictures;
mod pair_finish_lane;
mod released_files;
mod replies;
mod sendblue_spec2;
mod staged_reads;
