//! Dictation, transcription and read aloud.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test media dictation::`.

#[path = "../common/mod.rs"]
mod common;

mod dictation;
mod transcribe;
mod tts;
