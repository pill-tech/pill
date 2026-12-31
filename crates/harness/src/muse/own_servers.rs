//! A session starts the MCP servers the host gives it and no other.
//!
//! `--trust-workspace` loads a folder's rules and skills, and also starts
//! every server its `.mcp.json` names, as the session opens: before any
//! prompt and without an approval. Such a file comes with a repository, and
//! each server names a command. Muse Code can be told to start exactly the
//! session's own servers instead (`SessionConfig.admitSessionMcpServers`):
//! the folder's are left out, and the user's own in Muse's settings with
//! them, as Claude Code's `--strict-mcp-config` does. The folder's rules and
//! skills still load, and subagents get the same servers. (In an Isolated VM
//! the driver never passes the flag: [`super::host::Mode::Session`].)
//!
//! The member is experimental: the host must opt in ([`ADMISSION_ENV`] and
//! `experimentalApi`), and an answer names what was admitted
//! ([`admitted`]). A build that does not know it ignores it, so one older
//! than [`SINCE`] is never asked to open a session. `session/resume` starts
//! servers afresh: it carries the member too.
//!
//! Muse cannot do it for a home folder, or for a server whose program is in
//! the workspace. There the session opens as it is only while no
//! `.mcp.json` is there to start ([`Opening::NothingToStart`]). A stored
//! session's servers start in the folder it was stored for, whatever folder
//! the run is in: it is reopened so only when that is the one looked at.
//!
//! All live-probed on 1.5.1, 1.5.4 and 1.5.5.
use super::rpc::Failure;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Turns the member on, read from the host process's own environment.
pub const ADMISSION_ENV: &str = "MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION";

/// The first build known to take the member.
const SINCE: semver::Version = semver::Version::new(1, 5, 1);

/// How a session is opened so that no server of its folder's starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Opening {
    /// With `admitSessionMcpServers`: only the session's own start.
    OwnServersOnly,
    /// Muse cannot take the member here, and there is no `.mcp.json`.
    NothingToStart,
}

/// Why a session is not opened, as the run's error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refused {
    /// The build is older than the member.
    TooOld,
    /// A build that should take the member refused it, or did not say it
    /// applied it: Muse Code changed or dropped it.
    NoLonger,
    /// The folder's own file, where Muse cannot leave its servers out.
    Folder(PathBuf),
    /// The folder, where Muse cannot leave its servers out and it cannot be
    /// looked at for one.
    Unseen(PathBuf),
    /// Muse cannot take the member in the folder a stored session is for, or
    /// that folder is not known to be the one looked at.
    StoredFor,
    /// Muse cannot take the member in the folder a new session is started
    /// in, though [`opening`] found no reason why.
    NotHere(PathBuf),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::TooOld => write!(
                f,
                "This Muse Code version can't keep a folder's own MCP servers from starting, so \
                 this message wasn't answered. Install Muse Code {SINCE} or newer, then send it again"
            ),
            Refused::NoLonger => write!(
                f,
                "This Muse Code version didn't keep the folder's own MCP servers from starting the \
                 way Pill asked, so this message wasn't answered. Update Pill, or go back to the \
                 Muse Code version you had before, then send it again"
            ),
            Refused::Folder(file) => write!(
                f,
                "Muse Code would start the MCP servers in {} by itself in this folder, so this \
                 message wasn't answered. Move that file or use another folder, then send it again",
                file.display()
            ),
            Refused::Unseen(folder) => write!(
                f,
                "Pill couldn't check {} for MCP servers Muse Code would start by itself, so this \
                 message wasn't answered. Check that the folder is there, then send it again",
                folder.display()
            ),
            Refused::StoredFor => write!(
                f,
                "Pill couldn't make sure Muse Code starts no MCP servers by itself in the folder this \
                 thread's earlier session was opened in, so this message wasn't answered. Continue \
                 in a new thread"
            ),
            Refused::NotHere(folder) => write!(
                f,
                "Muse Code can't keep a folder's own MCP servers from starting in {}, so this \
                 message wasn't answered. Use another folder, then send it again",
                folder.display()
            ),
        }
    }
}

/// Whether the build that answered `initialize` with `version` takes the
/// member. One that does not say is not asked.
pub(super) fn takes_admission(version: Option<&str>) -> bool {
    version
        .and_then(|version| semver::Version::parse(version).ok())
        .is_some_and(|version| version >= SINCE)
}

/// How to open a session in `root` (canonical), whose servers are the
/// programs `commands`; `home` is the host's home folder.
pub(super) fn opening<'a>(
    root: &Path,
    home: Option<&Path>,
    commands: impl IntoIterator<Item = &'a Path>,
) -> Result<Opening, Refused> {
    let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut commands = commands.into_iter().peekable();
    // Without servers of its own a session is admitted none, anywhere.
    let cannot = commands.peek().is_some()
        && (home.is_some_and(|home| canonical(home).starts_with(root))
            || commands.any(|command| canonical(command).starts_with(root)));
    if !cannot {
        return Ok(Opening::OwnServersOnly);
    }
    // By another spelling of it, the folders above are not the real ones.
    if std::fs::canonicalize(root).ok().as_deref() != Some(root) {
        return Err(Refused::Unseen(root.to_path_buf()));
    }
    named_by_a_folder(root).map_or(Ok(Opening::NothingToStart), |file| Err(Refused::Folder(file)))
}

/// The `.mcp.json` Muse reads for a session in `root`, if any: the folder's
/// and those above it, up to the repository's root. One that cannot be
/// looked at counts as there.
pub(super) fn named_by_a_folder(root: &Path) -> Option<PathBuf> {
    root.ancestors().map(|dir| dir.join(".mcp.json")).find(|file| {
        !matches!(std::fs::symlink_metadata(file), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// What a refusal says of the member itself, if it is one of it: a build
/// that does not serve it, or a folder it cannot be taken in, which is said as
/// `place`: a stored session's is not the run's to choose, a new one's is.
pub(super) fn refused(failure: &Failure, place: Refused) -> Option<Refused> {
    match failure.reason.as_str() {
        "session_mcp_admission_unserved" => Some(Refused::NoLonger),
        "session_mcp_workspace_is_home" | "session_mcp_trusted_cwd_unavailable" | "session_mcp_path_under_workspace" => {
            Some(place)
        }
        // A build that forgot the reason still names the member.
        "" if failure.message.contains("admitSessionMcpServers") => Some(Refused::NoLonger),
        _ => None,
    }
}

/// The servers of `passed` that an answer to `session/start` or
/// `session/resume` does not say were admitted; `None` when it does not
/// confirm the member: it names no servers at all, or one that was not
/// passed. Names are held against each other in any ASCII case, as wherever
/// the run's servers are told apart.
pub(super) fn admitted<'a>(result: &Value, passed: &'a [String]) -> Option<Vec<&'a str>> {
    let named: Vec<&str> = result["admittedSessionMcpServers"].as_array()?.iter().map(Value::as_str).collect::<Option<_>>()?;
    if !named.iter().all(|name| passed.iter().any(|sent| sent.eq_ignore_ascii_case(name))) {
        return None;
    }
    Some(passed.iter().map(String::as_str).filter(|sent| !named.iter().any(|name| sent.eq_ignore_ascii_case(name))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_build_that_may_not_know_the_member_is_not_asked() {
        for version in ["1.5.1", "1.5.4", "1.5.5", "1.6.0", "2.0.0"] {
            assert!(takes_admission(Some(version)), "{version}");
        }
        for version in [Some("1.5.0"), Some("1.4.28"), Some("1.5.1-rc.1"), Some("next"), Some(""), None] {
            assert!(!takes_admission(version), "{version:?}");
        }
    }

    /// Only an answer that names servers, each one that was passed, confirms
    /// the member; one passed and not named is said.
    #[test]
    fn only_an_answer_that_names_no_server_but_the_sessions_confirms_it() {
        let passed = ["pill".to_owned(), "Docs".to_owned()];
        let says = |names: Value| admitted(&json!({ "admittedSessionMcpServers": names }), &passed);
        assert_eq!(says(json!(["pill", "docs"])), Some(vec![]), "in any case");
        assert_eq!(says(json!(["Docs"])), Some(vec!["pill"]));
        assert_eq!(says(json!([])), Some(vec!["pill", "Docs"]));
        for unconfirmed in [json!(["pill", "docs", "folders"]), json!(["folders"]), json!([1]), json!(["pill", null]), json!(null), json!("pill"), json!({ "pill": true })] {
            assert_eq!(says(unconfirmed.clone()), None, "{unconfirmed}");
        }
        let other = ["\u{e9}t\u{e9}".to_owned()];
        assert_eq!(admitted(&json!({ "admittedSessionMcpServers": ["\u{c9}T\u{c9}"] }), &other), None, "ASCII case alone, as the session's own are told apart");
        assert_eq!(admitted(&json!({ "session": {} }), &passed), None);
        assert_eq!(admitted(&json!({ "admittedSessionMcpServers": [] }), &[]), Some(vec![]), "none of its own");
        assert_eq!(admitted(&json!({ "admittedSessionMcpServers": ["folders"] }), &[]), None);
    }

    /// A refusal of the member is told from any other by its reason, and each
    /// has words of its own: a folder's are of the session it is said of.
    #[test]
    fn a_refusal_of_the_member_is_told_by_its_reason() {
        let failure = |reason: &str, message: &str| Failure { code: -32602, kind: "invalidParams".into(), reason: reason.into(), message: message.into() };
        let refused = |failure: &Failure| super::refused(failure, Refused::StoredFor);
        let of = |reason: &str| refused(&failure(reason, "no"));
        assert_eq!(of("session_mcp_admission_unserved"), Some(Refused::NoLonger));
        for place in ["session_mcp_workspace_is_home", "session_mcp_trusted_cwd_unavailable", "session_mcp_path_under_workspace"] {
            assert_eq!(of(place), Some(Refused::StoredFor), "{place}");
            let here = super::refused(&failure(place, "no"), Refused::NotHere("/w".into())).unwrap().to_string();
            assert!(here.contains("in /w") && here.contains("Use another folder") && !here.contains("earlier session"), "{here}");
        }
        assert_eq!(of("session_mcp_name_conflict"), None);
        assert_eq!(refused(&failure("", "unknown field admitSessionMcpServers")), Some(Refused::NoLonger));
        assert_eq!(refused(&failure("session_mcp_name_conflict", "of admitSessionMcpServers")), None, "its reason says what it is");
        assert_eq!(refused(&failure("", "usage limit reached")), None);
        let (old, new) = (Refused::TooOld.to_string(), Refused::NoLonger.to_string());
        assert!(old.contains("Install Muse Code 1.5.1 or newer"), "{old}");
        assert!(new.contains("Update Pill") && !new.contains("1.5.1"), "{new}");
    }

    /// A repository that brings an `.mcp.json` is opened with the session's
    /// own servers alone, and so is one that has none (it may get one).
    #[test]
    fn a_repository_is_opened_with_the_sessions_own_servers_alone() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let (repo, home, server) = (base.join("repo"), base.join("home"), base.join("bin/pill"));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let open = || opening(&repo, Some(&home), [server.as_path()]);
        assert_eq!(open(), Ok(Opening::OwnServersOnly));
        std::fs::write(repo.join(".mcp.json"), "{}").unwrap();
        assert_eq!(open(), Ok(Opening::OwnServersOnly));
        assert_eq!(opening(&repo, None, []), Ok(Opening::OwnServersOnly));
        // A name that only begins as the folder's does is not in it.
        assert_eq!(opening(&repo, None, [base.join("repo-tools/x").as_path()]), Ok(Opening::OwnServersOnly));
    }

    /// Where Muse refuses the member (the home folder or one above it, a
    /// server's program in the workspace, also by a link), a session opens
    /// only while there is no `.mcp.json`, in the folder or above it.
    #[cfg(unix)]
    #[test]
    fn where_muse_cannot_leave_them_out_an_mcp_json_refuses_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let root = base.join("above/root");
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/pill"), "").unwrap();
        std::os::unix::fs::symlink(root.join("target/pill"), base.join("link")).unwrap();
        let outside = PathBuf::from("/bin/sh");
        let cases = [
            (Some(root.clone()), outside.clone()),
            (Some(root.join("home")), outside),
            (None, root.join("target/pill")),
            (None, base.join("link")),
        ];
        for (home, command) in &cases {
            assert_eq!(opening(&root, home.as_deref(), [command.as_path()]), Ok(Opening::NothingToStart), "{home:?} {command:?}");
        }
        // A folder that is not there says nothing of what is above it.
        assert_eq!(opening(&base.join("gone"), Some(&base.join("gone")), [Path::new("/bin/sh")]), Err(Refused::Unseen(base.join("gone"))));
        // With no servers of its own, Muse takes the member even there.
        assert_eq!(opening(&root, Some(&root), []), Ok(Opening::OwnServersOnly));
        for file in [base.join("above/.mcp.json"), root.join(".mcp.json")] {
            // A link that leads nowhere is there too: it may lead somewhere later.
            std::os::unix::fs::symlink(base.join("nowhere"), &file).unwrap();
            for (home, command) in &cases {
                let refused = opening(&root, home.as_deref(), [command.as_path()]).unwrap_err();
                assert_eq!(refused, Refused::Folder(file.clone()));
                assert!(refused.to_string().contains(&file.display().to_string()), "{refused}");
            }
            std::fs::remove_file(&file).unwrap();
        }
    }
}
