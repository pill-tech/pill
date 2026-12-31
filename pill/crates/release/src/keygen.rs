//! Which `ssh-keygen` signs with a YubiKey.
//!
//! A release, a root and a release tag are signed by `ssh-keygen -Y sign`
//! with an `sk-ssh-ed25519` key handle, which needs an `ssh-keygen` built
//! with FIDO2 (a `SecurityKeyProvider`). Apple's `/usr/bin/ssh-keygen` is
//! not: it fails on every `ed25519-sk` key ("No FIDO SecurityKeyProvider
//! specified"). Homebrew's OpenSSH (`brew install openssh`) is, at
//! `/opt/homebrew/bin` on Apple silicon and `/usr/local/bin` on Intel.
//!
//! The program is, in order:
//!
//! 1. `PILL_SSH_KEYGEN`, when set and not empty;
//! 2. on macOS, Homebrew's, the first of [`HOMEBREW`] that is an executable
//!    file;
//! 3. `ssh-keygen` on `PATH`.
//!
//! One given by name alone (3, or a bare name in 1) is looked up in the
//! absolute folders on `PATH` alone, and run by the path found, with those
//! folders as its own `PATH` ([`crate::programs`]).
//!
//! Checking a signature needs none of this: [`crate::sshsig`] checks
//! YubiKey signatures itself, and any `ssh-keygen -Y verify` checks them
//! without a provider.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::programs::{located, runs};

/// The variable naming the `ssh-keygen` to sign with.
pub const ENV: &str = "PILL_SSH_KEYGEN";
/// Apple's, without FIDO2.
pub const APPLE: &str = "/usr/bin/ssh-keygen";
/// Homebrew's OpenSSH, Apple silicon first, then Intel.
pub const HOMEBREW: [&str; 2] = ["/opt/homebrew/bin/ssh-keygen", "/usr/local/bin/ssh-keygen"];

/// The rule above, before any look at `PATH`: a path, or a name alone.
fn chosen(env: Option<&OsStr>, macos: bool, runs: impl Fn(&Path) -> bool) -> PathBuf {
    if let Some(program) = env.filter(|p| !p.is_empty()) {
        return PathBuf::from(program);
    }
    if macos {
        if let Some(brew) = HOMEBREW.iter().map(Path::new).find(|p| runs(p)) {
            return brew.to_path_buf();
        }
    }
    PathBuf::from("ssh-keygen")
}

/// The `ssh-keygen` to sign with, from the given `PILL_SSH_KEYGEN`, the OS,
/// `PATH` and what runs: the rule above, with no look at the machine itself.
/// What to say instead when `PATH` has none.
pub fn resolve(env: Option<&OsStr>, macos: bool, path: Option<&OsStr>, runs: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
    let program = chosen(env, macos, &runs);
    located(&program, path, runs).ok_or_else(|| {
        format!("no {} to sign with in the absolute folders on PATH: install OpenSSH, or set {ENV} to the path of an ssh-keygen", program.display())
    })
}

/// The `ssh-keygen` to sign with on this machine: run it by this very path.
pub fn ssh_keygen() -> Result<PathBuf, String> {
    resolve(std::env::var_os(ENV).as_deref(), cfg!(target_os = "macos"), std::env::var_os("PATH").as_deref(), runs)
}

/// What to say when signing with `program`, as [`ssh_keygen`] gave it,
/// failed: on macOS, when it is Apple's, how to get one that can use a
/// YubiKey.
pub fn failure_hint(program: &Path, macos: bool) -> Option<String> {
    if !macos || program != Path::new(APPLE) {
        return None;
    }
    Some(format!(
        "{APPLE} is Apple's ssh-keygen, which has no FIDO2 support and cannot sign with a YubiKey (ed25519-sk); \
         install Homebrew's OpenSSH (`brew install openssh ykman`) or set {ENV} to a FIDO2-capable ssh-keygen"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn only(files: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| files.iter().any(|f| Path::new(f) == p)
    }

    /// An absolute folder on any OS, and the `ssh-keygen` in it.
    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(name);
        let program = dir.join(format!("ssh-keygen{}", std::env::consts::EXE_SUFFIX));
        (dir, program)
    }

    fn relative() -> [PathBuf; 4] {
        [PathBuf::new(), ".".into(), "bin".into(), "./bin".into()]
    }

    #[test]
    fn pill_ssh_keygen_wins_everywhere() {
        let env = OsString::from("/opt/custom/ssh-keygen");
        for macos in [true, false] {
            assert_eq!(resolve(Some(&env), macos, None, only(&HOMEBREW)), Ok(PathBuf::from("/opt/custom/ssh-keygen")));
        }
    }

    #[test]
    fn a_bare_name_in_pill_ssh_keygen_is_looked_up_on_path() {
        let (dir, _) = folder("a");
        let env = OsString::from("ssh-keygen-fido.exe");
        let path = std::env::join_paths(relative().iter().chain([&dir])).unwrap();
        assert_eq!(resolve(Some(&env), true, Some(&path), |_| true), Ok(dir.join("ssh-keygen-fido.exe")));
        let none = resolve(Some(&env), true, Some(&path), |_| false).unwrap_err();
        assert!(none.contains("ssh-keygen-fido.exe") && none.contains(ENV), "{none}");
    }

    #[test]
    fn an_empty_pill_ssh_keygen_is_unset() {
        let empty = OsString::new();
        let (dir, program) = folder("a");
        assert_eq!(resolve(Some(&empty), false, Some(dir.as_os_str()), |_| true), Ok(program));
        assert_eq!(resolve(Some(&empty), true, None, only(&["/usr/local/bin/ssh-keygen"])), Ok(PathBuf::from("/usr/local/bin/ssh-keygen")));
    }

    #[test]
    fn macos_prefers_homebrew_apple_silicon_then_intel_then_path() {
        assert_eq!(resolve(None, true, None, only(&HOMEBREW)), Ok(PathBuf::from("/opt/homebrew/bin/ssh-keygen")));
        assert_eq!(resolve(None, true, None, only(&["/usr/local/bin/ssh-keygen", APPLE])), Ok(PathBuf::from("/usr/local/bin/ssh-keygen")));
        let (dir, program) = folder("a");
        let on_path = program.clone();
        assert_eq!(resolve(None, true, Some(dir.as_os_str()), move |p| p == on_path), Ok(program));
    }

    #[test]
    fn elsewhere_it_is_ssh_keygen_on_path() {
        let (dir, program) = folder("a");
        assert_eq!(resolve(None, false, Some(dir.as_os_str()), |_| true), Ok(program));
    }

    #[test]
    fn signing_runs_the_one_located_by_its_absolute_path() {
        let ((first, _), (second, program)) = (folder("a"), folder("b"));
        let relative = relative();
        // There is one in every folder but the first absolute one.
        let runs = |p: &Path| !p.starts_with(&first);
        for order in [vec![&relative[0], &first, &second], vec![&relative[1], &relative[2], &second], vec![&second, &relative[3]]] {
            let path = std::env::join_paths(order).unwrap();
            let signs = resolve(None, false, Some(&path), runs);
            assert_eq!(signs, Ok(program.clone()), "{path:?}");
            assert!(program.is_absolute());
            assert_eq!(signs.ok(), located(Path::new("ssh-keygen"), Some(&path), runs), "{path:?}");
        }
        // With none in an absolute folder it is refused, never left to the system.
        let path = std::env::join_paths(&relative).unwrap();
        for path in [Some(path.as_os_str()), Some(OsStr::new("")), None] {
            let none = resolve(None, false, path, |_| true).unwrap_err();
            assert!(none.contains("absolute folders on PATH") && none.contains(ENV), "{none}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn apples_ssh_keygen_failing_says_what_to_install() {
        let hint_on = |path: &str, files: &'static [&'static str]| {
            let program = resolve(None, false, Some(OsStr::new(path)), only(files)).unwrap();
            failure_hint(&program, true)
        };
        let hint = hint_on("/usr/bin:/bin", &[APPLE]).expect("a hint");
        assert!(hint.contains("brew install openssh") && hint.contains(ENV), "{hint}");
        assert!(hint_on(".:bin:/usr/bin", &[APPLE, "./ssh-keygen", "bin/ssh-keygen"]).is_some());
        // Not Apple's, or not macOS: the failure says enough itself.
        assert!(hint_on("/opt/homebrew/bin:/usr/bin", &["/opt/homebrew/bin/ssh-keygen", APPLE]).is_none());
        assert!(failure_hint(Path::new(HOMEBREW[0]), true).is_none());
        assert!(failure_hint(Path::new(APPLE), false).is_none());
    }
}
