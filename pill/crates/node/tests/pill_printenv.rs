//! `pill-printenv` as a tool's config runs it: one plain variable's value,
//! byte for byte, and nothing for anything else.

use std::ffi::OsStr;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_pill-printenv");

/// Run with `args` and only `vars` set.
fn ran<A: AsRef<OsStr>>(args: &[A], vars: &[(&str, &OsStr)]) -> Output {
    Command::new(PROGRAM).args(args).env_clear().envs(vars.iter().copied()).output().unwrap()
}

/// Exit code 1, and not a byte on either stream.
fn says_nothing(out: &Output, what: &str) {
    assert_eq!((out.status.code(), out.stdout.as_slice(), out.stderr.as_slice()), (Some(1), &b""[..], &b""[..]), "{what}");
}

#[test]
fn a_set_variable_is_printed_as_it_is_with_a_newline() {
    for value in ["hunter2", "", " two  words\t", "a=b", "$HOME `id` \"q\" \\n", "line one\nline two\n", "pässwörd ✓", "abc"] {
        let out = ran(&["EX_SECRET"], &[("EX_SECRET", OsStr::new(value)), ("EX_OTHER", OsStr::new("other"))]);
        assert_eq!((out.status.code(), out.stderr.as_slice()), (Some(0), &b""[..]), "{value:?}");
        assert_eq!(out.stdout, format!("{value}\n").into_bytes(), "{value:?}");
    }
}

#[cfg(unix)]
#[test]
fn bytes_that_are_no_text_come_out_as_they_went_in() {
    use std::os::unix::ffi::OsStrExt;
    let raw = b"\xff\xfe not utf-8 \x80\x01";
    let out = ran(&["EX_SECRET"], &[("EX_SECRET", OsStr::from_bytes(raw))]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, [&raw[..], b"\n"].concat());
    says_nothing(&ran(&[OsStr::from_bytes(b"EX_\xff")], &[("EX_SECRET", OsStr::new("x"))]), "a name that is no text");
}

/// No argument never lists the environment, as `printenv` alone does.
#[test]
fn anything_but_one_plain_name_that_is_set_prints_nothing() {
    let long = "A".repeat(129);
    let vars = [("EX_SECRET", OsStr::new("hunter2")), ("EX_OTHER", OsStr::new("other")), (long.as_str(), OsStr::new("long"))];
    let refused: [&[&str]; 16] = [
        &[], &["EX_SECRET", "EX_OTHER"], &["EX_UNSET"], &["-0"], &["--null"], &["--help"], &["--version"], &["-0", "EX_SECRET"], &["--", "EX_SECRET"], &[""], &["EX_SECRET=hunter2"], &["EX_SECRET="], &["1EX"], &["EX SECRET"], &["EX_SÉCRET"], &[&long],
    ];
    for args in refused {
        says_nothing(&ran(args, &vars), &format!("{args:?}"));
    }
}

/// It is no other program by another name, as a coreutils multicall program
/// is: called `env` or `sh`, it reads a variable all the same.
#[cfg(unix)]
#[test]
fn the_name_it_is_called_by_changes_nothing() {
    use std::os::unix::process::CommandExt;
    for name in ["env", "sh", "printenv", "coreutils", ""] {
        let run = |args: &[&str]| Command::new(PROGRAM).arg0(name).args(args).env_clear().env("EX_SECRET", "hunter2").output().unwrap();
        assert_eq!(run(&["EX_SECRET"]).stdout, b"hunter2\n", "{name:?}");
        says_nothing(&run(&["-c", "echo ran"]), name);
        says_nothing(&run(&["/bin/echo", "ran"]), name);
        says_nothing(&run(&[]), name);
    }
}
