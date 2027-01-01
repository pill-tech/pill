//! The node's app (`PillNode.app`, macOS) in the hub's own update.
//!
//! `install.sh` has the hub run its machine's node from
//! `<share>/pill/PillNode.app/Contents/MacOS/pill-node`: macOS keeps what
//! that node was granted (Calendar, Screen Recording) by the app. That node
//! is updated with the hub, never by an order of its own, so the hub's
//! update takes the release's app too: unpacked with the rest
//! ([`crate::release_unpack`]), its signature checked here, and put in place
//! of the installed one by `pill-watchdog` (`node_app` in `request.json`).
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

/// What the signatures say of putting a release's app over the installed one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    /// It goes in.
    Takes,
    /// The release's is whole, but macOS would not take it for the installed
    /// one, and drop every permission that was granted: the installed one is
    /// left, and why.
    Leaves(String),
}

/// Checks the release's app at `staged` with `codesign`, deep and strict: one
/// whose signature does not hold is an error, and nothing of that release
/// goes in. Then that it meets the designated requirement of the app
/// `installed`, which is what macOS keeps the app's permissions by: an ad hoc
/// build, or another signer's, does not, and nor does any where the installed
/// one's cannot be read (an unsigned one). An installed app signed ad hoc has
/// no requirement another build could meet, so the new one need only hold.
pub(crate) async fn check(codesign: &Path, staged: &Path, installed: &Path) -> Result<Fit, String> {
    let whole = ["--verify", "--strict", "--deep"].map(OsStr::new);
    let held = run(codesign, &[&whole[..], &[staged.as_os_str()]].concat()).await?;
    if !held.ok {
        return Err(format!("the release's {NODE_APP} is not signed as it should be: {}", held.complaint()));
    }
    let signer = run(codesign, &[OsStr::new("-dvv"), installed.as_os_str()]).await?;
    if !signer.ok {
        return Ok(Fit::Leaves(format!("the installed one's signature could not be read: {}", signer.complaint())));
    }
    // Said on standard error; read from both, so an empty one is not taken
    // for a word on it.
    if signer.err.lines().chain(signer.out.lines()).any(|line| line.trim() == "Signature=adhoc") {
        return Ok(Fit::Takes);
    }
    let said = run(codesign, &["-d", "-r-"].map(OsStr::new).into_iter().chain([installed.as_os_str()]).collect::<Vec<_>>()).await?;
    let requirement = said.out.lines().find_map(|line| line.trim().strip_prefix("designated => ")).map(str::trim).filter(|req| said.ok && !req.is_empty());
    let Some(requirement) = requirement else {
        return Ok(Fit::Leaves(format!("the installed one's designated requirement could not be read: {}", said.complaint())));
    };
    let requirement = format!("={requirement}");
    let meets = run(codesign, &[&whole[..], &[OsStr::new("-R"), OsStr::new(&requirement), staged.as_os_str()]].concat()).await?;
    Ok(if meets.ok { Fit::Takes } else { Fit::Leaves(format!("the release's is another signer's, and macOS would drop every permission it granted: {}", meets.complaint())) })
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
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-hub-node-app-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }

        /// An app at `at`, signed by `signer`: a team, `adhoc`, `unsigned`,
        /// `broken` (its seal does not hold), or `mute` (its requirement is
        /// not said).
        fn app(&self, at: &str, signer: &str) -> PathBuf {
            let app = self.0.join(at).join(NODE_APP);
            fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            fs::write(app.join("Contents/MacOS/pill-node"), "node").unwrap();
            fs::write(app.join("signer"), signer).unwrap();
            app
        }

        /// A `codesign` that answers as macOS's does, by an app's `signer`.
        fn codesign(&self) -> PathBuf {
            use std::io::Write;
            let at = self.0.join("codesign");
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
            // Written by a program of its own, so none another test starts
            // meanwhile holds it open to write (`ETXTBSY`).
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

    #[tokio::test]
    async fn a_releases_app_goes_in_only_where_macos_keeps_what_it_granted() {
        let dir = Scratch::new("check");
        let codesign = dir.codesign();
        // (the release's signer, the installed one's, what comes of it)
        for (staged, here, said) in [
            ("TEAM", "TEAM", "takes"),
            ("TEAM", "adhoc", "takes"),
            ("adhoc", "adhoc", "takes"),
            ("adhoc", "TEAM", "another signer's"),
            ("OTHER", "TEAM", "another signer's"),
            ("TEAM", "unsigned", "signature could not be read"),
            ("TEAM", "mute", "designated requirement could not be read"),
            ("broken", "TEAM", "refused"),
            ("unsigned", "adhoc", "refused"),
        ] {
            let (new, old) = (dir.app("staged", staged), dir.app("share", here));
            let fit = check(&codesign, &new, &old).await;
            match said {
                "takes" => assert_eq!(fit, Ok(Fit::Takes), "{staged} over {here}"),
                "refused" => assert!(fit.as_ref().is_err_and(|why| why.contains("sealed resource")), "{staged} over {here}: {fit:?}"),
                why => assert!(matches!(&fit, Ok(Fit::Leaves(said)) if said.contains(why)), "{staged} over {here}: {fit:?}"),
            }
        }
        assert!(check(&dir.0.join("no-codesign"), &dir.app("staged", "TEAM"), &dir.app("share", "TEAM")).await.is_err(), "never passed over");
    }
}
