//! The version it says (`--version`), and the name, maker and version its
//! Windows program carries (`../win_versioninfo.rs`).

include!("../build_version.rs");
include!("../win_versioninfo.rs");

fn main() {
    stamp_build_version();
    embed_windows_version(&["pill-dictation-worker"]);
}
