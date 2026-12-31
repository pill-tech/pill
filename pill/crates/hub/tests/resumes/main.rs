//! A turn that failed, tried again or resumed.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test resumes content_blocked_resume::`.

#[path = "../common/mod.rs"]
mod common;

mod content_blocked_resume;
mod create_thread_retry;
mod file_decode_resume;
mod p1_retry_and_ag_feedback;
mod prompt_persisted_retry;
mod relay_disconnect_recovery;
mod retry;
mod shown_once;
mod transient_resume;
mod turn_signin_unread;
