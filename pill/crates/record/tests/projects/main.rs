//! Projects, settings and what the member sees.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-record --test projects cross_project_outcome_and_sealed_project_create::`.

#[path = "../common/mod.rs"]
mod common;

mod cross_project_outcome_and_sealed_project_create;
mod dictation;
mod home_auto_register;
mod icons;
mod limits;
mod lists;
mod member_notices;
mod member_ui_prefs;
mod project_auto_register;
mod project_propose;
mod project_setup;
mod screens;
mod settings;
mod settings_propose;
mod setup_needs_pill_router;
mod tts;
mod whats_new;
