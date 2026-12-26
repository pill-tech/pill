//! `pill-printenv NAME`: writes the environment variable `NAME`'s value and a
//! newline to its standard output. What a tool's config runs to read a
//! secret Pill gave its run (`{{secret_env_helper}}` in an integration's
//! seed template), in place of the system's `printenv`, which is one file
//! with `env` where coreutils is one program (Ubuntu since 25.10, BusyBox)
//! and so never let into a call from elsewhere's sandbox.
//!
//! That is all it does, so it can be let in: it starts no program, opens no
//! file and no connection, does the same whatever name it is called by, and
//! never lists the environment. Anything but one plain variable name, and a
//! variable that is not set, prints nothing and exits 1.

use std::io::Write as _;
use std::process::ExitCode;

/// The longest name it reads.
const NAME_MOST: usize = 128;

/// Whether `name` is a plain variable name: ASCII letters, digits and `_`,
/// no digit first. So no flag (`-0`, `--help`), no `NAME=value`.
fn plain(name: &str) -> bool {
    name.len() <= NAME_MOST && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(name), None) = (args.next(), args.next()) else { return ExitCode::FAILURE };
    let Some(value) = name.to_str().filter(|name| plain(name)).and_then(std::env::var_os) else { return ExitCode::FAILURE };
    // As it is, byte for byte (on Unix; on Windows as UTF-8).
    let mut line = value.into_encoded_bytes();
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    match out.write_all(&line).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_variable_name_is_read() {
        let longest = "A".repeat(NAME_MOST);
        for good in ["HIMALAYA_PASSWORD", "_", "a", "A1", "__x9", &longest] {
            assert!(plain(good), "{good}");
        }
        for bad in ["", "1A", "-0", "--help", "--null", "A=1", "=", "A B", "A-B", "A.B", "A\0", "A\n", "É", "Aé", "/bin/sh", "$A", &format!("{longest}A")] {
            assert!(!plain(bad), "{bad:?}");
        }
    }
}
