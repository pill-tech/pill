//! Where the programs a release is made with are: `gh`, `git`, `curl`, `aws`
//! and `ssh-keygen` ([`crate::keygen`]), for `pill-release` and
//! `pill-release-sign` alike.
//!
//! Each is looked up here, in the absolute folders on `PATH`, and run by the
//! path found. Left to the system, an empty or relative entry would run one
//! from the folder it is started in: a `gh` there that only exits 0 would
//! pass for every build's provenance.
//!
//! Each is started with [`command`], whose `PATH` is those same folders: a
//! `gh` that is a script (`#!/usr/bin/env bash`, as asdf's are) has its
//! `bash` looked up by `env`, and would find one in that folder too.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The `PATH` of a program started where `PATH` has no absolute folder: what
/// a Unix system looks in with none set. Never empty there, which is the
/// folder it is started in; on Windows, empty is no folder.
const NO_PATH: &str = if cfg!(windows) { "" } else { "/usr/bin:/bin" };

/// The program `name` on this machine, or the one at the path it is: run it
/// by this very path, with [`command`]. What to say instead when `PATH` has
/// none.
pub fn find(name: impl AsRef<Path>) -> Result<PathBuf, String> {
    find_on(name.as_ref(), std::env::var_os("PATH").as_deref(), runs)
}

fn find_on(name: &Path, path: Option<&OsStr>, runs: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
    located(name, path, runs).ok_or_else(|| format!("no {} to run in the absolute folders on PATH: install it, or add its folder's full path to PATH", name.display()))
}

/// `program`, to be started with the absolute folders on `PATH` alone, in
/// their order: what it runs by name is never one of the folder it is in.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", absolute(std::env::var_os("PATH").as_deref()));
    command
}

/// The absolute folders on `path` (a `PATH` value).
fn folders(path: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path).filter(|dir| dir.is_absolute())
}

/// `path` with its absolute folders alone, or [`NO_PATH`] when it has none.
fn absolute(path: Option<&OsStr>) -> OsString {
    path.and_then(|path| std::env::join_paths(folders(path)).ok()).filter(|path| !path.is_empty()).unwrap_or_else(|| NO_PATH.into())
}

/// Whether `path` is a file someone may run: on Unix, one with any of its
/// three exec bits set. Not whether this user may: one that only another user
/// may run is taken all the same, and fails as it is started, where the
/// system would have gone on to the next folder.
pub fn runs(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

/// Where `program` runs from: itself when it names a path, else the first
/// match in the absolute folders on `path` (a `PATH` value); an empty or
/// relative one would be looked up from the folder this happens to run in.
pub fn located(program: &Path, path: Option<&OsStr>, runs: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return Some(program.to_path_buf());
    }
    let names = file_names(program, cfg!(windows));
    folders(path?).flat_map(|dir| names.iter().map(move |name| dir.join(name)).collect::<Vec<_>>()).find(|p| runs(p))
}

/// The files the bare name `program` may be, in the order they are looked
/// for. Windows runs a file by its extension, so there a name that ends in
/// one it runs is that file, and any other (`gh`, `ssh-keygen-9.9`) is
/// `<name>.exe`, then `<name>.com`: the rule of `pill-node`'s `runnable_as`.
fn file_names(program: &Path, windows: bool) -> Vec<PathBuf> {
    let ext = program.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    if !windows || matches!(ext.as_deref(), Some("exe" | "com" | "cmd" | "bat")) {
        return vec![program.to_path_buf()];
    }
    [".exe", ".com"]
        .map(|suffix| {
            let mut name = program.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An absolute folder on any OS, and `name` in it.
    fn folder(folder: &str, name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(folder);
        let program = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        (dir, program)
    }

    fn relative() -> [PathBuf; 4] {
        [PathBuf::new(), ".".into(), "bin".into(), "./bin".into()]
    }

    #[test]
    fn a_program_is_located_in_absolute_folders_alone() {
        for name in ["gh", "git", "curl", "aws", "ssh-keygen"] {
            let ((empty, _), (good, program)) = (folder("a", name), folder("b", name));
            let runs = |p: &Path| !p.starts_with(&empty);
            let path = std::env::join_paths(relative().iter().chain([&empty, &good])).unwrap();
            assert_eq!(find_on(Path::new(name), Some(&path), runs), Ok(program));
            // With none in an absolute folder it is refused, never left to the system.
            let path = std::env::join_paths(relative()).unwrap();
            for path in [Some(path.as_os_str()), Some(OsStr::new("")), None] {
                let none = find_on(Path::new(name), path, |_| true).unwrap_err();
                assert!(none.starts_with(&format!("no {name} ")) && none.contains("absolute folders on PATH"), "{none}");
            }
        }
    }

    #[test]
    fn a_program_is_started_with_the_absolute_folders_on_path_alone() {
        let ((a, _), (b, _)) = (folder("a", "gh"), folder("b", "gh"));
        let [empty, dot, bin, dot_bin] = relative();
        // From a drive's own folder, and on whichever drive it is started.
        let drives = if cfg!(windows) { [r"C:bin", r"\bin"] } else { ["", "."] }.map(PathBuf::from);
        let mixed = std::env::join_paths([&empty, &b, &dot, &bin, &drives[0], &a, &drives[1], &dot_bin]).unwrap();
        assert_eq!(absolute(Some(&mixed)), std::env::join_paths([&b, &a]).unwrap());
        // None is never an empty `PATH`, which a Unix system reads as the folder it is in.
        let none = std::env::join_paths(relative()).unwrap();
        for path in [Some(none.as_os_str()), Some(OsStr::new("")), None] {
            assert_eq!(absolute(path), OsStr::new(NO_PATH), "{path:?}");
        }
        assert!(cfg!(windows) || std::env::split_paths(NO_PATH).all(|dir| dir.is_absolute()));
        let started = command(Path::new("gh"));
        let given = started.get_envs().find(|(name, _)| *name == "PATH").and_then(|(_, value)| value).unwrap();
        assert_eq!(given, absolute(std::env::var_os("PATH").as_deref()));
    }

    #[test]
    fn one_that_names_a_path_is_run_as_given() {
        for given in ["/opt/custom/gh", "./gh"] {
            assert_eq!(located(Path::new(given), None, |_| false), Some(PathBuf::from(given)));
        }
    }

    #[test]
    fn a_bare_name_on_windows_is_an_exe_whatever_dots_it_has() {
        let names = |name: &str, windows| file_names(Path::new(name), windows).iter().map(|p| p.display().to_string()).collect::<Vec<_>>();
        for name in ["gh", "ssh-keygen", "ssh-keygen-9.9", "ssh-keygen.fido"] {
            assert_eq!(names(name, true), [format!("{name}.exe"), format!("{name}.com")]);
        }
        for name in ["gh.exe", "ssh-keygen-9.9.EXE", "gh.Com", "gh.cmd", "gh.bat"] {
            assert_eq!(names(name, true), [name]);
        }
        for name in ["gh", "ssh-keygen-9.9", "gh.exe"] {
            assert_eq!(names(name, false), [name]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_no_exec_bit_and_a_folder_are_passed_over() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-release-runs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("gh");
        std::fs::write(&file, "").unwrap();
        for (mode, may) in [(0o644, false), (0o755, true), (0o700, true), (0o601, true)] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(runs(&file), may, "{mode:o}");
        }
        assert!(!runs(&dir) && !runs(&dir.join("none")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
