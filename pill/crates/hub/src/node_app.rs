//! The node's app (`PillNode.app`, macOS) in the hub's own update.
//!
//! `install.sh` has the hub run its machine's node from
//! `<share>/pill/PillNode.app/Contents/MacOS/pill-node`: macOS keeps what
//! that node was granted (Calendar, Screen Recording) by the app. That node
//! is updated with the hub, never by an order of its own, so the hub's
//! update takes the release's app too: unpacked with the rest
//! ([`crate::release_unpack`]), its signature checked here, and put in place
//! of the installed one by `pill-watchdog` (`node_app` in `request.json`).
//! Where it cannot be, the whole update fails, never the app alone: a node
//! left behind in an old app, said in the log and nowhere else, is the fault
//! this is here to end.
//! A node that runs on its own swaps its app itself
//! (`crates/node/src/update.rs`); the signature is held to the same here.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pill_watchdog::NODE_APP;

/// macOS's own, by its whole path: never one first on `PATH`.
const CODESIGN: &str = "/usr/bin/codesign";
/// How long one run of it is given, as the node gives it: it reads the whole
/// app.
const CODESIGN_WAIT: Duration = Duration::from_secs(120);

/// The installed app `program` is the node of, its folder's real path. None
/// where it runs from no [`NODE_APP`]; an error says why one is not to be
/// swapped: it, or a folder of it down to the program, is a link (the swap
/// would rename the link, and leave the app it names as it is), or there is
/// none.
pub(crate) fn installed(program: &Path) -> Result<Option<PathBuf>, String> {
    let up = |path: &Path, name: &str| path.file_name().is_some_and(|n| n == name).then(|| path.parent().map(Path::to_path_buf)).flatten();
    let Some(app) = up(program, "pill-node").and_then(|dir| up(&dir, "MacOS")).and_then(|dir| up(&dir, "Contents")) else { return Ok(None) };
    if app.file_name().is_none_or(|name| name != NODE_APP) {
        return Ok(None);
    }
    for path in [app.clone(), app.join("Contents"), app.join("Contents/MacOS"), program.to_path_buf()] {
        let meta = fs::symlink_metadata(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("{} is a link: {NODE_APP} is updated only where it really is", path.display()));
        }
    }
    let parent = app.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|err| format!("{}: {err}", parent.display()))?;
    Ok(Some(parent.join(NODE_APP)))
}

/// `codesign` on macOS, never skipped there; none elsewhere, where no app is
/// signed.
pub(crate) fn codesign() -> Option<&'static Path> {
    cfg!(target_os = "macos").then(|| Path::new(CODESIGN))
}

/// The installed app the hub's own update is to put the release's over, for a
/// hub that runs its machine's node as `program`. None where it runs none from
/// a [`NODE_APP`], or leaves it running (`hub_only`): that one runs from its
/// app, which is then not looked at either. None too, said in the log, under a
/// watchdog from before it could (`watchdog_swaps`): an install of that age
/// takes the rest as it always did. An error fails the update.
pub(crate) fn to_update(
    program: Option<&Path>,
    hub_only: bool,
    watchdog_swaps: bool,
) -> Result<Option<PathBuf>, String> {
    let Some(program) = program.filter(|_| !hub_only) else {
        return Ok(None);
    };
    let app = installed(program);
    if watchdog_swaps {
        return app;
    }
    match app {
        Ok(None) => {}
        Ok(Some(app)) => eprintln!("pill-hub: {} is not updated with the hub: the pill-watchdog running is from before it could be; start the hub's service again, and the next update takes it", app.display()),
        Err(why) => eprintln!("pill-hub: the node's app is not updated with the hub: {why}"),
    }
    Ok(None)
}

/// Checks the release's app at `staged` with `codesign`, deep and strict, and
/// that it meets the designated requirement of the app `installed`, which is
/// what macOS keeps the app's permissions by. An error, and nothing of that
/// release goes in: its signature does not hold; it is an ad hoc build, or
/// another signer's, and macOS would drop every permission it granted; or the
/// installed one's signature or requirement cannot be read (an unsigned one).
/// An installed app signed ad hoc has no requirement another build could meet,
/// so the new one need only hold.
pub(crate) async fn check(codesign: &Path, staged: &Path, installed: &Path) -> Result<(), String> {
    let whole = ["--verify", "--strict", "--deep"].map(OsStr::new);
    let held = run(codesign, &[&whole[..], &[staged.as_os_str()]].concat()).await?;
    if !held.ok {
        return Err(format!("the release's {NODE_APP} is not signed as it should be: {}", held.complaint()));
    }
    let signer = run(codesign, &[OsStr::new("-dvv"), installed.as_os_str()]).await?;
    if !signer.ok {
        return Err(format!("the signature of {} could not be read: {}: if it is unsigned, put a signed {NODE_APP} in its place", installed.display(), signer.complaint()));
    }
    // Said on standard error; read from both, so an empty one is not taken
    // for a word on it.
    if signer.err.lines().chain(signer.out.lines()).any(|line| line.trim() == "Signature=adhoc") {
        return Ok(());
    }
    let said = run(codesign, &["-d", "-r-"].map(OsStr::new).into_iter().chain([installed.as_os_str()]).collect::<Vec<_>>()).await?;
    let requirement = said.out.lines().find_map(|line| line.trim().strip_prefix("designated => ")).map(str::trim).filter(|req| said.ok && !req.is_empty());
    let Some(requirement) = requirement else {
        return Err(format!(
            "the designated requirement of {} could not be read: {}",
            installed.display(),
            said.complaint()
        ));
    };
    let requirement = format!("={requirement}");
    let meets = run(codesign, &[&whole[..], &[OsStr::new("-R"), OsStr::new(&requirement), staged.as_os_str()]].concat()).await?;
    if !meets.ok {
        return Err(format!("the release's {NODE_APP} is another signer's than {}, and macOS would drop every permission it granted: {}", installed.display(), meets.complaint()));
    }
    Ok(())
}

/// What `codesign` said.
struct Said {
    ok: bool,
    out: String,
    err: String,
}

impl Said {
    /// Its first lines of error, for a message.
    fn complaint(&self) -> String {
        self.err.lines().map(str::trim).filter(|line| !line.is_empty()).take(3).collect::<Vec<_>>().join("; ")
    }
}

async fn run(program: &Path, args: &[&OsStr]) -> Result<Said, String> {
    let mut command = tokio::process::Command::new(program);
    command.args(args).stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(CODESIGN_WAIT, command.output())
        .await
        .map_err(|_| format!("{} did not answer in {} s", program.display(), CODESIGN_WAIT.as_secs()))?
        .map_err(|err| format!("{}: {err}", program.display()))?;
    Ok(Said { ok: out.status.success(), out: String::from_utf8_lossy(&out.stdout).into_owned(), err: String::from_utf8_lossy(&out.stderr).into_owned() })
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct Scratch(pub(crate) PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-hub-node-app-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }

        /// An app at `at`, signed by `signer`: a team, `adhoc`, `unsigned`,
        /// `broken` (its seal does not hold), or `mute` (its requirement is
        /// not said).
        pub(crate) fn app(&self, at: &str, signer: &str) -> PathBuf {
            let app = self.0.join(at).join(NODE_APP);
            fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            fs::write(app.join("Contents/MacOS/pill-node"), "node").unwrap();
            fs::write(app.join("signer"), signer).unwrap();
            app
        }

        /// A `codesign` that answers as macOS's does, by an app's `signer`.
        pub(crate) fn codesign(&self) -> PathBuf {
            let text = r#"#!/bin/sh
for app; do :; done
by=$(cat "$app/signer")
case "$1" in
  --verify)
    [ "$2 $3" = "--strict --deep" ] || exit 2
    case "$by" in unsigned | broken) echo "$app: a sealed resource is missing or invalid" >&2; exit 1 ;; esac
    if [ "$4" = -R ]; then
      [ "$5" = "=identifier \"dev.pill.node\" and certificate leaf[subject.OU] = $by" ] || { echo "$app: test-requirement: code failed to satisfy specified code requirement(s)" >&2; exit 3; }
    fi ;;
  -dvv)
    case "$by" in
      unsigned) echo "$app: code object is not signed at all" >&2; exit 1 ;;
      adhoc) echo "Signature=adhoc" >&2 ;;
      *) echo "TeamIdentifier=$by" >&2 ;;
    esac ;;
  -d)
    case "$by" in
      adhoc) echo '# designated => cdhash H"01"' ;;
      mute) ;;
      *) echo "designated => identifier \"dev.pill.node\" and certificate leaf[subject.OU] = $by" ;;
    esac ;;
esac
"#;
            self.program("codesign", text)
        }

        /// A program of `text` at `at`. Written by a program of its own, so
        /// none another test starts meanwhile holds it open to write
        /// (`ETXTBSY`).
        pub(crate) fn program(&self, at: &str, text: &str) -> PathBuf {
            use std::io::Write;
            let at = self.0.join(at);
            let mut writer = std::process::Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 755 \"$1\"", "sh"]).arg(&at).stdin(Stdio::piped()).spawn().unwrap();
            writer.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            assert!(writer.wait().unwrap().success());
            at
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_the_nodes_own_app_where_it_really_is_is_one_to_swap() {
        let dir = Scratch::new("installed");
        let app = dir.app("share/pill", "TEAM");
        let program = "Contents/MacOS/pill-node";
        assert_eq!(installed(&app.join(program)), Ok(Some(app.clone())));
        // As install.sh may write it: through `..`, or a link above the app.
        fs::create_dir(dir.0.join("bin")).unwrap();
        assert_eq!(installed(&dir.0.join("bin/../share/pill/PillNode.app").join(program)), Ok(Some(app.clone())));
        std::os::unix::fs::symlink(dir.0.join("share"), dir.0.join("linked")).unwrap();
        assert_eq!(installed(&dir.0.join("linked/pill/PillNode.app").join(program)), Ok(Some(app.clone())));
        // No app, the desktop's, or another program in it.
        for other in ["bin/pill-node", "Pill.app/Contents/MacOS/pill-node", "share/pill/PillNode.app/Contents/MacOS/pill-shim", "share/pill/PillNode.app/MacOS/pill-node"] {
            assert_eq!(installed(&dir.0.join(other)), Ok(None), "{other}");
        }
        // A link where the app is, or in it; or nothing there.
        fs::create_dir(dir.0.join("other")).unwrap();
        std::os::unix::fs::symlink(&app, dir.0.join("other/PillNode.app")).unwrap();
        assert!(installed(&dir.0.join("other/PillNode.app").join(program)).unwrap_err().contains("is a link"));
        assert!(installed(&dir.0.join("gone/PillNode.app").join(program)).is_err());
        fs::rename(app.join("Contents/MacOS"), app.join("Contents/Real")).unwrap();
        std::os::unix::fs::symlink("Real", app.join("Contents/MacOS")).unwrap();
        assert!(installed(&app.join(program)).unwrap_err().contains("MacOS is a link"));
    }

    #[test]
    fn an_app_that_cannot_be_updated_fails_the_update_only_where_it_was_to_be() {
        let dir = Scratch::new("to-update");
        let program = "Contents/MacOS/pill-node";
        let app = dir.app("share", "TEAM");
        let linked = dir.0.join("linked/PillNode.app");
        fs::create_dir(dir.0.join("linked")).unwrap();
        std::os::unix::fs::symlink(&app, &linked).unwrap();
        let (node, by_link, gone, bare) = (
            app.join(program),
            linked.join(program),
            dir.0.join("gone/PillNode.app").join(program),
            dir.0.join("bin/pill-node"),
        );
        assert_eq!(to_update(Some(&node), false, true), Ok(Some(app)));
        assert!(to_update(Some(&by_link), false, true)
            .unwrap_err()
            .contains("is a link"));
        assert!(to_update(Some(&gone), false, true).is_err());
        // No app, or no node.
        assert_eq!(to_update(Some(&bare), false, true), Ok(None));
        assert_eq!(to_update(None, false, true), Ok(None));
        for program in [&node, &by_link, &gone, &bare] {
            assert_eq!(
                to_update(Some(program), true, true),
                Ok(None),
                "left running: {}",
                program.display()
            );
            assert_eq!(
                to_update(Some(program), false, false),
                Ok(None),
                "an older watchdog: {}",
                program.display()
            );
        }
    }

    #[tokio::test]
    async fn a_releases_app_goes_in_only_where_macos_keeps_what_it_granted() {
        let dir = Scratch::new("check");
        let codesign = dir.codesign();
        // (the release's signer, the installed one's, what comes of it)
        for (staged, here, said) in [
            ("TEAM", "TEAM", ""),
            ("TEAM", "adhoc", ""),
            ("adhoc", "adhoc", ""),
            ("adhoc", "TEAM", "another signer's"),
            ("OTHER", "TEAM", "another signer's"),
            ("TEAM", "unsigned", "put a signed PillNode.app in its place"),
            ("TEAM", "mute", "the designated requirement of"),
            ("broken", "TEAM", "sealed resource"),
            ("unsigned", "adhoc", "sealed resource"),
        ] {
            let (new, old) = (dir.app("staged", staged), dir.app("share", here));
            let fits = check(&codesign, &new, &old).await;
            match said {
                "" => assert_eq!(fits, Ok(()), "{staged} over {here}"),
                why => assert!(
                    fits.as_ref().is_err_and(|said| said.contains(why)),
                    "{staged} over {here}: {fits:?}"
                ),
            }
        }
        assert!(check(&dir.0.join("no-codesign"), &dir.app("staged", "TEAM"), &dir.app("share", "TEAM")).await.is_err(), "never passed over");
    }
}
