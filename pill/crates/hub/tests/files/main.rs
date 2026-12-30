//! Files: read, written, attached, and walled.
//!
//! One test binary: each file here is a module of it, and `common` is built
//! once for them all. A new file goes in this folder and in the list below.
//! One file's tests: `cargo test -p pill-hub --test files attachments::`.

#[path = "../common/mod.rs"]
mod common;

mod attachments;
mod attachments_sweep_seams;
mod file_save;
mod file_send;
mod file_stream;
mod file_write_rpc;
mod files_agent_writes;
mod files_walls_revocation;
mod folder_access;
mod node_files;
mod pictures;
mod sealed_file_walls;
mod thread_files;
mod thread_send_attached_files;
mod view_files;
