//! Programs the tests write and then run.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes a program at `path`, through a process of its own: this one never
/// has it open to write, so no program another test starts meanwhile holds
/// it open too and keeps it "busy" to run (`ETXTBSY`).
pub fn write_program(path: &Path, text: &str) {
    let mut writer = Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 755 \"$1\"", "sh"]).arg(path).stdin(Stdio::piped()).spawn().unwrap();
    writer.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success(), "{}", path.display());
}
