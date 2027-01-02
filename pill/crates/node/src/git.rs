//! Git on the node's machine, for the hub: which forge tools are signed in
//! and as whom, which repositories are under the folders the member allows,
//! what a thread's turn changed, and a forge tool asked about a pull
//! request.
//!
//! A forge's tool is data ([`ForgeCli`]): this module names none. A tool's
//! token is never asked for, read or kept; only what it says of the host and
//! the login.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pill_proto::wire::{ChangedFile, ChangesFrame, ChangesScope, CliProbe, ForgeCli, ForgeFrame, ForgeOrder, GitCliFound, ReadChanges, RepoFound};
use regex::Regex;
use serde_json::{json, Value};

use crate::connections::Ends;
use crate::engine;
use crate::node::Node;
use crate::sessions::expand;
use crate::tasks::{AbortOnDrop, REAP, kill_within, kill_within_sync};

/// How long a forge's tool, or a quick git command, may take to answer.
const CLI_WAIT: Duration = Duration::from_secs(20);
/// How long `git worktree add` and `git worktree remove` may take: a
/// checkout, in a repository with hundreds of worktrees, under load.
const WORKTREE_WAIT: Duration = Duration::from_secs(120);
/// How deep under an allowed folder repositories are looked for.
const REPO_DEPTH: usize = 4;
/// How many repositories are reported at most.
const REPOS_MOST: usize = 500;
/// Folders never looked into for repositories.
const SKIP: &[&str] = &["node_modules", "target", "vendor", "dist", "build", "Library"];

/// Each forge tool on this machine, and each account it says it is signed
/// in to.
pub async fn clis(forges: &[ForgeCli]) -> Vec<GitCliFound> {
    let mut found = Vec::new();
    for forge in forges {
        let base = GitCliFound { forge: forge.forge.clone(), cli: forge.cli.clone(), ..GitCliFound::default() };
        let Some(path) = find(&forge.cli, &forge.places) else {
            found.push(base);
            continue;
        };
        let base = GitCliFound { installed: true, path: Some(path.to_string_lossy().into_owned()), ..base };
        let accounts = match probe(&path, &forge.accounts, None, None).await {
            Ok(accounts) => accounts,
            Err(why) => {
                found.push(GitCliFound { error: Some(why), ..base });
                continue;
            }
        };
        if accounts.is_empty() {
            found.push(base);
            continue;
        }
        for account in accounts {
            let host = account.get("host").cloned();
            let mut login = account.get("login").cloned();
            let mut error = None;
            if let (None, Some(ask), Some(host)) = (&login, &forge.login, &host) {
                match probe(&path, ask, Some(host), None).await {
                    Ok(said) => login = said.into_iter().find_map(|groups| groups.get("login").cloned()),
                    Err(why) => error = Some(why),
                }
            }
            found.push(GitCliFound { host, login, error, ..base.clone() });
        }
    }
    found
}

/// Where a tool's command is: on the node's `PATH`, then in its places.
pub(crate) fn find(command: &str, places: &[String]) -> Option<PathBuf> {
    find_in(command, places, &std::env::var_os("PATH").unwrap_or_default())
}

/// [`find`], with `path` for the node's `PATH`: its absolute folders alone,
/// as any other would be looked up from the folder the node runs in.
fn find_in(command: &str, places: &[String], path: &std::ffi::OsStr) -> Option<PathBuf> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    if command.contains('/') {
        let path = expand(command);
        return crate::setup::runnable(&path).then_some(path);
    }
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .chain(places.iter().map(|place| expand(place)))
        .find_map(|dir| crate::setup::runnable_as(dir.join(command)))
}

/// Runs a tool and reads what it says through the probe's pattern: one map
/// of named groups per match.
async fn probe(path: &Path, probe: &CliProbe, host: Option<&str>, cwd: Option<&Path>) -> Result<Vec<BTreeMap<String, String>>, String> {
    let pattern = Regex::new(&probe.pattern).map_err(|err| format!("the pattern {:?} is not one: {err}", probe.pattern))?;
    if let Some(why) = never_filled("host", host) {
        return Err(why);
    }
    let args: Vec<String> = probe.args.iter().map(|arg| fill(arg, host, None, None)).collect();
    let (_, out, err) = run(path, &args, cwd).await?;
    let said = format!("{out}\n{err}");
    let names: Vec<&str> = pattern.capture_names().flatten().collect();
    Ok(pattern
        .captures_iter(&said)
        .map(|caps| names.iter().filter_map(|name| caps.name(name).map(|m| ((*name).to_owned(), m.as_str().to_owned()))).collect())
        .collect())
}

/// Why `value` is not put in a forge tool's arguments as its `what`, if it is
/// not: read as an option (`-...`), it would say more than which host,
/// repository or pull request is asked about, and none of them has a control
/// character in it.
fn never_filled(what: &str, value: Option<&str>) -> Option<String> {
    let value = value?;
    if value.trim_start().starts_with('-') {
        return Some(format!("a {what} never starts with `-`: the forge's tool was not asked"));
    }
    value.chars().any(char::is_control).then(|| format!("a {what} never has a control character in it: the forge's tool was not asked"))
}

fn fill(arg: &str, host: Option<&str>, pr: Option<&str>, repo: Option<&str>) -> String {
    fill_all(arg, host, pr, repo, None)
}

/// Fills `{host}`, `{pr}`, `{folder}`, `{slug}` and `{slug_encoded}`.
fn fill_all(arg: &str, host: Option<&str>, pr: Option<&str>, repo: Option<&str>, slug: Option<&str>) -> String {
    let mut arg = arg.to_owned();
    let encoded = slug.map(|slug| slug.replace('/', "%2F"));
    // `{folder}`, not `{repo}`: some tools fill `{owner}` and `{repo}` themselves.
    for (key, value) in [("{host}", host), ("{pr}", pr), ("{folder}", repo), ("{slug_encoded}", encoded.as_deref()), ("{slug}", slug)] {
        if let Some(value) = value {
            arg = arg.replace(key, value);
        }
    }
    arg
}

/// Runs a command with no input: whether it succeeded, what it wrote out
/// and what it wrote to err.
async fn run(path: &Path, args: &[String], cwd: Option<&Path>) -> Result<(bool, String, String), String> {
    run_with_timeout(path, args, cwd, CLI_WAIT).await
}

/// [`run`], given `wait` to answer in rather than [`CLI_WAIT`].
async fn run_with_timeout(path: &Path, args: &[String], cwd: Option<&Path>, wait: Duration) -> Result<(bool, String, String), String> {
    run_env_timeout(path, args, cwd, &[], wait).await
}

/// git, in a folder that may not be the member's alone to write (an
/// Isolated VM's guest writes its thread's, `.git` included): kept from the
/// repository's own config, which may name programs to run
/// ([`pill_git_confine`]). As [`run`] otherwise.
async fn git_run(git: &Path, args: &[String], cwd: Option<&Path>) -> Result<(bool, String, String), String> {
    git_run_timeout(git, args, cwd, CLI_WAIT).await
}

/// [`git_run`], given `wait` to answer in.
async fn git_run_timeout(git: &Path, args: &[String], cwd: Option<&Path>, wait: Duration) -> Result<(bool, String, String), String> {
    git_env_timeout(git, args, cwd, &[], wait).await
}

/// [`git_run`], given `wait` to answer in, with `env` set for that one command
/// (the C locale, say, where its words are read).
async fn git_env_timeout(git: &Path, args: &[String], cwd: Option<&Path>, env: &[(&str, &str)], wait: Duration) -> Result<(bool, String, String), String> {
    // In no folder, there is no repository to be kept from; what this
    // process's own variables name (an `ssh`, a setting) is no more git's.
    let Some(dir) = cwd else { return run_held(git, args, None, &no_ambient(), env, wait).await };
    Ok(git_in(git, args, dir, env, wait).await?.0)
}

/// [`git_env_timeout`] in the folder `dir`, and whether a repository was found
/// there for git to run in ([`pill_git_confine::Held::in_repository`]).
async fn git_in(git: &Path, args: &[String], dir: &Path, env: &[(&str, &str)], wait: Duration) -> Result<((bool, String, String), bool), String> {
    let held = {
        let (git, dir, args) = (git.to_path_buf(), dir.to_path_buf(), args.to_vec());
        blocking(move || pill_git_confine::hold(&git, &dir, &args)).await??
    };
    let in_repository = held.in_repository();
    let ran = run_held(git, &held.args, Some(dir), &held.env, env, wait).await;
    // Whether or not it succeeded, or answered in time: git may have made
    // what it was asked for.
    let (ran, said) = match ran {
        Ok((ok, out, err)) => (Ok((ok, String::from_utf8_lossy(&held.answer(out.into_bytes())).into_owned())), err),
        Err(why) => (Err(why), String::new()),
    };
    let finished = blocking(move || held.finish(&said)).await?;
    let (ok, out) = ran?;
    Ok(((ok, out, finished?), in_repository))
}

/// This process's own variables that name a program or a setting for git,
/// each taken away ([`pill_git_confine::AMBIENT_VARS`]).
fn no_ambient() -> Vec<(&'static str, Option<std::ffi::OsString>)> {
    pill_git_confine::AMBIENT_VARS.iter().map(|var| (*var, None)).collect()
}

/// Runs a command with no input, `env` set for it alone, given `wait` to
/// answer in: whether it succeeded, what it wrote out and to err. On Unix it
/// runs in a process group of its own, and a command that does not answer
/// in time (or whose caller stops waiting) is ended with everything it
/// started, so no child of it (git's checkout, a hook) goes on working.
async fn run_env_timeout(path: &Path, args: &[String], cwd: Option<&Path>, env: &[(&str, &str)], wait: Duration) -> Result<(bool, String, String), String> {
    run_held(path, args, cwd, &[], env, wait).await
}

/// [`run_env_timeout`], with `held` set too, or taken away where it says
/// none.
async fn run_held<S: AsRef<std::ffi::OsStr>>(path: &Path, args: &[S], cwd: Option<&Path>, held: &[(&'static str, Option<std::ffi::OsString>)], env: &[(&str, &str)], wait: Duration) -> Result<(bool, String, String), String> {
    let mut command = tokio::process::Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    // `gh` starts git, and git its helpers, by their bare names: none is looked
    // for in `cwd`.
    command.env("PATH", pill_git_confine::search_path());
    // A tool that would ask a person something gets no terminal to ask on.
    command.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1").env("GIT_TERMINAL_PROMPT", "0");
    for (key, value) in held {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command.envs(env.iter().copied());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("{}: {err}", path.display()))?;
    // Ended however this ends, unless the command answered. Held after
    // `child`, so a caller that stops waiting drops it first: its group is
    // killed while its leader is not reaped yet (its id no one else's).
    let mut group = Ends::new(child.id());
    // What reads its pipes ends however this ends (a caller that stops
    // waiting included), never left holding them for a child that left
    // its group (`setsid`).
    let out = AbortOnDrop::new(tokio::spawn(read_all(child.stdout.take())));
    let err = AbortOnDrop::new(tokio::spawn(read_all(child.stderr.take())));
    let deadline = tokio::time::Instant::now() + wait;
    let late = || format!("{} did not answer in {} s", path.display(), wait.as_secs());
    let status = match tokio::time::timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) => status,
        unanswered => {
            // Its group first, while its leader is held unreaped; then the
            // leader, waited on a bounded time ([`REAP`]): one that ends
            // is gone before its caller looks at what it left (a worktree
            // half made), and one stuck in the kernel, on a volume that
            // hangs, holds up no caller past it (the runtime reaps it once
            // it ends). What reads its pipes goes as this returns.
            group.fire();
            kill_within(&mut child, REAP).await;
            return Err(match unanswered {
                Ok(Err(why)) => format!("{}: {why}", path.display()),
                _ => late(),
            });
        }
    };
    // Answered: what it wrote, read to its end in the time left. Pipes still
    // held past it by what it left in its group: that group is ended.
    let (out, err) = match tokio::time::timeout_at(deadline, async { (out.await, err.await) }).await {
        Ok((Ok(Ok(out)), Ok(Ok(err)))) => (out, err),
        Ok((Ok(Err(why)), _) | (_, Ok(Err(why)))) => return Err(format!("{}: {why}", path.display())),
        Ok(_) => return Err(format!("{}: its output could not be read", path.display())),
        Err(_) => return Err(late()),
    };
    group.let_go();
    Ok((status.success(), String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned()))
}

/// All a command wrote to one of its pipes (none, unpiped).
async fn read_all<R: tokio::io::AsyncRead + Unpin>(from: Option<R>) -> std::io::Result<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    if let Some(mut from) = from {
        from.read_to_end(&mut kept).await?;
    }
    Ok(kept)
}

/// `work` run where blocking the disk holds up no other task.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|err| format!("a disk task did not finish: {err}"))
}

/// The repository's git folder as git named it: refused unless it is an
/// absolute path to a folder (a git older than 2.31 echoes
/// `--path-format=absolute` back rather than name one).
fn common_folder(said: &str) -> Result<PathBuf, String> {
    let common = PathBuf::from(said.trim());
    if common.is_absolute() && common.is_dir() {
        Ok(common)
    } else {
        Err(format!("git did not name its repository's folder (it said {:?}); git 2.31 or later is needed", said.trim()))
    }
}

/// Where an editing thread works: a git worktree of its own, made at `at`
/// from the repository `folder` is in, on a new branch `branch` from that
/// checkout's `HEAD`, and the same folder inside it. A folder in no
/// repository, or in a repository with no commit yet (unless `branch` is
/// already there), has no worktree to make: `None`, and the thread shares
/// it.
pub async fn worktree_for(folder: &Path, at: &Path, branch: &str) -> Result<Option<PathBuf>, String> {
    let git = find("git", &[]).ok_or("git is not on this node")?;
    worktree_for_with(&git, folder, at, branch, WORKTREE_WAIT).await
}

/// [`worktree_for`] with `git` and the wait for `git worktree` given.
async fn worktree_for_with(git: &Path, folder: &Path, at: &Path, branch: &str, wait: Duration) -> Result<Option<PathBuf>, String> {
    // Never read by git as an option.
    if branch.starts_with('-') {
        return Err(format!("{branch:?} is not a branch's name"));
    }
    let arg = |s: &str| s.to_owned();
    let (ok, top, _) = git_run(git, &[arg("rev-parse"), arg("--show-toplevel")], Some(folder)).await?;
    if !ok {
        return Ok(None);
    }
    let top = PathBuf::from(top.trim());
    let (ok, common, err) = git_run(git, &[arg("rev-parse"), arg("--path-format=absolute"), arg("--git-common-dir")], Some(folder)).await?;
    if !ok {
        return Err(format!("{}: {}", folder.display(), last_words(&err, "")));
    }
    let common = common_folder(&common).map_err(|why| format!("{}: {why}", folder.display()))?;
    let inside = folder.canonicalize().ok().and_then(|f| top.canonicalize().ok().and_then(|t| f.strip_prefix(&t).ok().map(Path::to_path_buf))).unwrap_or_default();
    if usable(at, &common).await? {
        // Made before, and whole: the thread goes on in it, its git folder
        // (that very one, `usable` says) pinned as when it was made.
        pin_common(at, &common);
        return Ok(Some(at.join(inside)));
    }
    if let Some(parent) = at.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    // Something at `at` that is no whole worktree (one cut off while it was
    // made, a folder with no `.git`, a broken `.git`), or git still naming
    // `at` though its folder went away: cleared first. A worktree whose
    // folder went away leaves its branch, and the thread goes on from that
    // branch rather than make it again. Nothing there and nothing
    // registered, as for every new thread: git is not asked at all.
    let present = at.symlink_metadata().is_ok();
    let recorded = registered(&common, at).await?;
    if present || recorded.as_ref().is_none_or(|recorded| !recorded.is_empty()) {
        cleanup_worktree_at(git, &top, at, &common, recorded, wait).await?;
    }
    let (kept, _, _) = git_run(git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), format!("refs/heads/{branch}")], Some(&top)).await?;
    // A repository with no commit yet (`git init` and nothing since): its
    // `HEAD` names a branch that is not there, so there is nothing to make
    // a worktree from. The thread shares the folder, as one in no
    // repository does, rather than fail to be made. A `HEAD` that names
    // nothing at all is broken, not new: git is asked and says so.
    if !kept && unborn_head(git, &top).await? {
        tracing::info!(folder = %folder.display(), "repository has no commits yet (unborn HEAD); thread shares the folder without a worktree");
        return Ok(None);
    }
    let add = if kept {
        vec![arg("worktree"), arg("add"), at.to_string_lossy().into_owned(), arg(branch)]
    } else {
        vec![arg("worktree"), arg("add"), arg("-b"), arg(branch), at.to_string_lossy().into_owned(), arg("HEAD")]
    };
    // In the C locale: the lock git holds while it makes the worktree reads
    // `initializing` in its own words, not translated.
    let failed = match git_env_timeout(git, &add, Some(&top), C_LOCALE, wait).await {
        Ok((true, _, _)) => None,
        Ok((false, _, err)) => Some(format!("a worktree for {}: {}", folder.display(), last_words(&err, ""))),
        Err(why) => Some(why),
    };
    if let Some(failed) = failed {
        // git made the worktree whole and then failed, or ran out of time,
        // after it: in a `post-checkout` hook, say. Git keeps such a
        // worktree, and so does the thread.
        if usable(at, &common).await.unwrap_or(false) {
            tracing::warn!(at = %at.display(), %branch, why = %failed, "git made the thread's worktree, then failed after it (a post-checkout hook?); the thread goes on in it");
            pin_common(at, &common);
            return Ok(Some(at.join(inside)));
        }
        // Not left half made: the folder, git's record of it and, when this
        // call made it, the branch.
        tracing::warn!(at = %at.display(), %branch, why = %failed, "the thread's worktree was not made; clearing what was left");
        let cleared = match registered(&common, at).await {
            Ok(recorded) => cleanup_worktree_at(git, &top, at, &common, recorded, wait).await,
            Err(why) => Err(why),
        };
        if let Err(why) = cleared {
            tracing::warn!(at = %at.display(), %why, "clearing a worktree that was not made");
        }
        if !kept && let Ok((true, _, _)) = git_run(git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), format!("refs/heads/{branch}")], Some(&top)).await {
            // `branch -D` looks through every worktree: the worktree wait.
            match git_run_timeout(git, &[arg("branch"), arg("-D"), arg(branch)], Some(&top), wait).await {
                Ok((true, _, _)) => {}
                Ok((false, _, err)) => tracing::warn!(%branch, why = %last_words(&err, ""), "the branch of a worktree that was not made stays"),
                Err(why) => tracing::warn!(%branch, %why, "the branch of a worktree that was not made stays"),
            }
        }
        return Err(failed);
    }
    pin_common(at, &common);
    Ok(Some(at.join(inside)))
}

/// Whether the checkout at `top` has no commit yet: its `HEAD` resolves to
/// none, while still naming a branch (`git symbolic-ref`), as it does right
/// after `git init`. A `HEAD` that resolves to nothing and names no branch
/// is broken, and is not taken for new.
async fn unborn_head(git: &Path, top: &Path) -> Result<bool, String> {
    let (has_head, _, _) = git_run(git, &["rev-parse".to_owned(), "--verify".to_owned(), "--quiet".to_owned(), "HEAD".to_owned()], Some(top)).await?;
    if has_head {
        return Ok(false);
    }
    let (names_branch, _, _) = git_run(git, &["symbolic-ref".to_owned(), "--quiet".to_owned(), "HEAD".to_owned()], Some(top)).await?;
    Ok(names_branch)
}

/// The git folder the worktree at `at` was made from (`common`, as git
/// named it for the member's folder, never as the worktree's own `.git`
/// says), pinned beside it, outside it ([`worktree_common_pin`]). The pin
/// is in the thread's own folder, where what runs there may write it, so it
/// grants nothing by itself: the node writes outside that folder (an
/// `info/exclude`) only in the git folder of the repository its own store
/// says the worktree was made from (`thread_worktrees`,
/// [`crate::store::Store::worktree`]), and a pin that is there only has to
/// agree with that ([`vouched_common`]). Written beside its place under a
/// name of its own (`O_EXCL`, never through a link) and moved onto it
/// whole: a link left at the pin's name is replaced, never followed, and no
/// reader sees half a pin.
fn pin_common(at: &Path, common: &Path) {
    let pin = worktree_common_pin(at);
    if let Err(err) = write_pin(&pin, format!("{}\n", common.display()).as_bytes()) {
        tracing::warn!(at = %pin.display(), "where the worktree was made from could not be noted: {err}");
    }
}

/// `body` as the file `pin`, written beside it and renamed onto it
/// ([`pin_common`]). Nothing is left on an error.
fn write_pin(pin: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = pin.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = pin.with_file_name(format!("{name}.pill-new.{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let written = (|| {
        let mut file = pill_platform::sealed_root::create_new_no_follow(&temp, 0o600)?;
        file.write_all(body)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, pin)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// [`is_usable_worktree`], off the async workers.
async fn usable(at: &Path, common: &Path) -> Result<bool, String> {
    let (at, common) = (at.to_path_buf(), common.to_path_buf());
    blocking(move || is_usable_worktree(&at, &common)).await
}

/// [`registered_worktree_paths`], off the async workers.
async fn registered(common: &Path, at: &Path) -> Result<Option<Vec<PathBuf>>, String> {
    let (common, at) = (common.to_path_buf(), at.to_path_buf());
    blocking(move || registered_worktree_paths(&common, &at)).await
}

/// [`remove_path`], off the async workers.
pub(crate) async fn remove_path_off(path: &Path) -> Result<(), String> {
    let path = path.to_path_buf();
    blocking(move || remove_path(&path)).await?
}

/// Whether `at` holds a whole worktree of the repository whose git folder
/// is `common`: `at` a folder, not a link; its `.git` a file naming a git
/// folder of its own that names it back, has its `HEAD`, `commondir` and
/// `index`, names `common`, and is not still locked as git leaves one it
/// was cut off making. A worktree the member locked for a reason of their
/// own is whole.
fn is_usable_worktree(at: &Path, common: &Path) -> bool {
    // A link at `at` leads to some other folder: never this thread's own.
    if !at.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return false;
    }
    let dot_git = at.join(".git");
    if !dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let Some(admin) = gitdir_of(&dot_git, at) else { return false };
    if !admin.is_dir() {
        return false;
    }
    // git names worktree folders again once they are free (every thread's
    // is `tree`, `tree1`, …): a `.git` left from a worktree that went may
    // name another's. Only a git folder that names `at` back is its own.
    let Some(back) = said_in(&admin.join("gitdir")).map(|named| named.trim().to_owned()).filter(|named| !named.is_empty()) else { return false };
    let back = if Path::new(&back).is_absolute() { PathBuf::from(back) } else { admin.join(back) };
    if resolved(&back) != resolved(&dot_git) {
        return false;
    }
    if said_in(&admin.join("locked")).is_some_and(|reason| reason.trim() == "initializing") {
        return false;
    }
    if !["HEAD", "commondir", "index"].iter().all(|name| admin.join(name).is_file()) {
        return false;
    }
    let Some(named) = said_in(&admin.join("commondir")) else { return false };
    let named = named.trim();
    let named = if Path::new(named).is_absolute() { PathBuf::from(named) } else { admin.join(named) };
    matches!((named.canonicalize(), common.canonicalize()), (Ok(named), Ok(common)) if named == common)
}

/// The most of one of git's own small files that is read, and of a config.
const SAID_MOST: u64 = 64 << 10;
const CONFIG_MOST: u64 = 1 << 20;

/// What one of git's own small files says (`gitdir`, `HEAD`): `None` when it
/// is unreadable, or no such file. What runs in a worktree may write it: a
/// link there is not followed, a pipe not waited on, a huge one not read.
fn said_in(file: &Path) -> Option<String> {
    String::from_utf8(pill_git_confine::small_file(file, SAID_MOST).ok()?).ok()
}

/// The git folder a worktree's `.git` file names, relative to `at` when
/// it is not absolute; `None` when the file is unreadable or names none.
fn gitdir_of(dot_git: &Path, at: &Path) -> Option<PathBuf> {
    let text = said_in(dot_git)?;
    let named = text.lines().find_map(|line| line.strip_prefix("gitdir:")).map(str::trim).filter(|named| !named.is_empty())?;
    Some(if Path::new(named).is_absolute() { PathBuf::from(named) } else { at.join(named) })
}

/// The worktree paths git has recorded as `at`, however spelt (`/var` or
/// `/private/var`, say), from `<common>/worktrees/*/gitdir`: none when git
/// has none, `None` when git's records could not be read.
fn registered_worktree_paths(common: &Path, at: &Path) -> Option<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(common.join("worktrees")) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let wanted = resolved(&at.join(".git"));
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(named) = said_in(&entry.path().join("gitdir")) else { continue };
        let named = named.trim();
        if named.is_empty() {
            continue;
        }
        let named = if Path::new(named).is_absolute() { PathBuf::from(named) } else { entry.path().join(named) };
        if resolved(&named) == wanted {
            let tree = if named.file_name().is_some_and(|name| name == ".git") { named.parent().map(Path::to_path_buf).unwrap_or(named) } else { named };
            found.push(tree);
        }
    }
    Some(found)
}

/// A path as the disk has it, though its last parts may not be there: the
/// nearest part that is there resolved, the rest added back.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut base = path;
    loop {
        if let Ok(real) = base.canonicalize() {
            return rest.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (base.parent(), base.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                base = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `at` and git's record of it taken away, whatever state either is in:
/// git asked to remove the worktree even locked (by `at`, and by each
/// spelling git recorded it under, as `recorded` found them), then anything
/// left at `at` removed without following a link, then git asked again if
/// it still records `at` (git will not remove a worktree whose folder is
/// there with no `.git` of its own; with the folder gone, it does).
///
/// A link at `at` (on Windows a junction, or any other reparse point) is only
/// unlinked, never handed to git, which would follow it to whatever worktree
/// it leads to. A repository of its own at `at` (a `.git` folder) is refused,
/// never deleted. The member's other worktrees, one on a volume not mounted
/// now say, stay as git has them: nothing is pruned.
async fn cleanup_worktree_at(git: &Path, top: &Path, at: &Path, common: &Path, recorded: Option<Vec<PathBuf>>, wait: Duration) -> Result<(), String> {
    let meta = at.symlink_metadata().ok();
    let recorded = if meta.as_ref().is_some_and(pill_platform::sealed_root::is_link) {
        remove_path_off(at).await?;
        // Looked for through the link, git's records named where it led.
        registered(common, at).await?
    } else {
        if at.join(".git").symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err(format!("{} holds a git repository of its own, not a worktree; it is left as it is", at.display()));
        }
        recorded
    };
    remove_registered(git, top, at, recorded, wait).await?;
    remove_path_off(at).await?;
    let left = registered(common, at).await?;
    if left.as_ref().is_none_or(|left| !left.is_empty()) {
        remove_registered(git, top, at, left, wait).await?;
    }
    Ok(())
}

/// git asked to remove the worktree at `at`, and at each other spelling
/// it recorded `at` under, even locked. Not a worktree git knows of is no
/// failure: there may be none.
async fn remove_registered(git: &Path, top: &Path, at: &Path, recorded: Option<Vec<PathBuf>>, wait: Duration) -> Result<(), String> {
    let mut targets = vec![at.to_path_buf()];
    for path in recorded.unwrap_or_default() {
        if !targets.contains(&path) {
            targets.push(path);
        }
    }
    for target in targets {
        let remove = ["worktree", "remove", "--force", "--force"].map(str::to_owned).into_iter().chain([target.to_string_lossy().into_owned()]).collect::<Vec<_>>();
        git_run_timeout(git, &remove, Some(top), wait).await?;
    }
    Ok(())
}

/// Whatever is at `path` removed: a link or file itself, a folder with
/// all in it, however deep what ran there made it. Nothing there, nothing to
/// do; one that cannot be looked at is an error, never taken as gone.
pub(crate) fn remove_path(path: &Path) -> Result<(), String> {
    pill_platform::sealed_root::at::remove_tree(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// Beside a worktree the node made (`<thread>/tree`), the file that names
/// the git folder it was made from (`.tree.git-common`), noted as it is
/// made: outside the worktree, where nothing in it reaches by its own
/// paths.
pub fn worktree_common_pin(worktree: &Path) -> PathBuf {
    let name = worktree.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    worktree.with_file_name(format!(".{name}.git-common"))
}

/// The git folder noted beside the worktree at `worktree` as it was made
/// ([`worktree_common_pin`]), if one is: `Err` when what is there says none
/// that is there (a link, say).
pub(crate) fn pinned_common(worktree: &Path) -> Result<Option<PathBuf>, String> {
    use std::io::Read;
    let pin = worktree_common_pin(worktree);
    if let Err(err) = pin.symlink_metadata() {
        return if err.kind() == std::io::ErrorKind::NotFound { Ok(None) } else { Err(format!("{}: {err}", pin.display())) };
    }
    let said = (|| {
        let file = pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), &pin, true)?;
        let mut text = String::new();
        if file.metadata()?.is_file() {
            file.take(64 << 10).read_to_string(&mut text)?;
        }
        std::fs::canonicalize(text.trim())
    })();
    said.map(Some).map_err(|err| format!("{}: {err}", pin.display()))
}

/// A removed thread's worktree at `at` and its branch, taken away: the
/// worktree from its repository, even locked, then the branch if it is
/// there. Nothing there, nothing to do; a `.git` file naming a git folder
/// that is gone is only a leftover folder, and goes. A link at `at` leads
/// to some other folder, never this thread's own: only the link goes, and
/// git is never asked (it would follow the link and take away the worktree
/// it leads to, a member's own, uncommitted work and all).
pub async fn remove_worktree(at: &Path, branch: &str) -> Result<(), String> {
    if at.symlink_metadata().is_ok_and(|meta| pill_platform::sealed_root::is_link(&meta)) {
        return remove_path_off(at).await;
    }
    let dot_git = at.join(".git");
    let Ok(meta) = dot_git.symlink_metadata() else { return Ok(()) };
    if meta.is_file() && gitdir_of(&dot_git, at).is_none_or(|admin| !admin.is_dir()) {
        return remove_path_off(at).await;
    }
    let git = find("git", &[]).ok_or("git is not on this node")?;
    let arg = |s: &str| s.to_owned();
    // What ran in it may have pointed its `.git` at any repository of this
    // machine since: the one it was made from is the one noted beside it.
    if let Some(pinned) = pinned_common(at)? {
        let of = gitdir_of(&dot_git, at).and_then(|admin| named_in(&admin, "commondir")).and_then(|common| common.canonicalize().ok());
        if !meta.is_file() || of.as_ref() != Some(&pinned) {
            tracing::warn!(at = %at.display(), "a removed thread's worktree is not of the repository it was made from any more: only that one is asked");
            // A `.git` folder or link put there since goes with the worktree
            // the node made there.
            if !meta.is_file() {
                remove_path_off(at).await?;
            }
            let repo = repo_root_of_common(&pinned);
            let recorded = registered(&pinned, at).await?;
            cleanup_worktree_at(&git, &repo, at, &pinned, recorded, WORKTREE_WAIT).await?;
            return remove_branch_in(&repo, branch).await;
        }
    }
    // The repository it was made from: where the worktree's git keeps it.
    // Its top must be `at` itself, never a checkout above it.
    let (ok, said, err) = git_run(&git, &[arg("rev-parse"), arg("--path-format=absolute"), arg("--show-toplevel"), arg("--git-common-dir")], Some(at)).await?;
    if !ok {
        return Err(format!("{}: {}", at.display(), last_words(&err, "")));
    }
    let mut lines = said.lines().map(str::trim);
    let (Some(top), Some(common)) = (lines.next(), lines.next()) else {
        return Err(format!("{}: git did not say where its repository is", at.display()));
    };
    if resolved(Path::new(top)) != resolved(at) {
        return Err(format!("{} is not a worktree of its own: git's top is {top}", at.display()));
    }
    let common = common_folder(common).map_err(|why| format!("{}: {why}", at.display()))?;
    let repo = if common.file_name().is_some_and(|n| n == ".git") { common.parent().map(Path::to_path_buf).unwrap_or(common.clone()) } else { common.clone() };
    let (ok, _, err) = git_run_timeout(&git, &[arg("worktree"), arg("remove"), arg("--force"), arg("--force"), at.to_string_lossy().into_owned()], Some(&repo), WORKTREE_WAIT).await?;
    if !ok {
        return Err(format!("removing the worktree {}: {}", at.display(), last_words(&err, "")));
    }
    let (there, _, _) = git_run(&git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), format!("refs/heads/{branch}")], Some(&repo)).await?;
    if !there {
        return Ok(());
    }
    // `branch -D` looks through every worktree: the worktree wait.
    let (ok, _, err) = git_run_timeout(&git, &[arg("branch"), arg("-D"), arg(branch)], Some(&repo), WORKTREE_WAIT).await?;
    if !ok {
        return Err(format!("removing the branch {branch}: {}", last_words(&err, "")));
    }
    Ok(())
}

/// What is left at `at` of a worktree whose repository is gone, taken away:
/// a folder (not a link) whose `.git` file names a git folder that is not
/// there. Whether it was one; anything else stays as it is. No git is run,
/// not even where the repository is back by now (its volume mounted again).
pub(crate) async fn remove_leftover_worktree(at: &Path) -> Result<bool, String> {
    let at = at.to_path_buf();
    blocking(move || {
        let dot_git = at.join(".git");
        let left = at.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            && dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file())
            && gitdir_of(&dot_git, &at).is_some_and(|admin| admin.symlink_metadata().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound));
        if left { remove_path(&at).map(|()| true) } else { Ok(false) }
    })
    .await?
}

// --- an archived thread's worktree, taken by the retention sweep -------------

/// [`run_env_timeout`] for a caller off the async workers (the retention
/// sweep, under `spawn_blocking`, or a test with no runtime): a plain
/// process with no input, its out and err drained on threads of their own
/// so neither pipe fills and holds it up, asked whether it ended until
/// `wait` is up, then ended with everything it started (on Unix it runs in
/// a process group of its own). Git is run in the C locale, never asks on
/// a terminal, and is told of no repository by the node's own environment.
fn run_sync_timeout<S: AsRef<std::ffi::OsStr>>(path: &Path, args: &[S], cwd: Option<&Path>, held: &[(&'static str, Option<std::ffi::OsString>)], env: &[(&str, &str)], wait: Duration) -> Result<(bool, String, String), String> {
    let mut command = std::process::Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"] {
        command.env_remove(var);
    }
    command.env("PATH", pill_git_confine::search_path()).env("LC_ALL", "C").env("LANG", "C").env("GIT_TERMINAL_PROMPT", "0");
    for (key, value) in held {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command.envs(env.iter().copied());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("{}: {err}", path.display()))?;
    // Ended however this ends, unless the command answered.
    let mut group = Ends::new(Some(child.id()));
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= wait => {
                // Its group, then its leader, waited on a bounded time: one
                // stuck in the kernel holds up no sweep past [`REAP`] (a
                // thread of its own reaps it once it ends).
                group.fire();
                kill_within_sync(child, REAP);
                return Err(format!("{} did not answer in {} s", path.display(), wait.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        }
    };
    group.let_go();
    // A child it left holding the pipes (a hook gone to the background)
    // keeps nothing waiting long; what was not read is an error, never
    // taken as nothing said (an empty `status` reads as clean).
    let read = |said: std::sync::mpsc::Receiver<Vec<u8>>| {
        said.recv_timeout(Duration::from_secs(5)).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).map_err(|_| format!("what {} said could not be read", path.display()))
    };
    let out = read(out)?;
    let err = read(err)?;
    Ok((status.success(), out, err))
}

/// [`git_run`] for a caller off the async workers.
fn git_sync_timeout(git: &Path, args: &[String], cwd: Option<&Path>, env: &[(&str, &str)], wait: Duration) -> Result<(bool, String, String), String> {
    let Some(dir) = cwd else { return run_sync_timeout(git, args, cwd, &no_ambient(), env, wait) };
    let held = pill_git_confine::hold(git, dir, args)?;
    // (Not answered in time, it is finished as `held` goes.)
    let (ok, out, err) = run_sync_timeout(git, &held.args, cwd, &held.env, env, wait)?;
    Ok((ok, String::from_utf8_lossy(&held.answer(out.into_bytes())).into_owned(), held.finish(&err)?))
}

/// What a pipe says, read whole on a thread of its own.
fn drain<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            let _ = tx.send(bytes);
        });
    }
    rx
}

/// A path a git file in `admin` names (`gitdir`, `commondir`), relative to
/// `admin` when it is not absolute; `None` when it is unreadable or blank.
fn named_in(admin: &Path, file: &str) -> Option<PathBuf> {
    let named = said_in(&admin.join(file))?;
    let named = named.trim();
    if named.is_empty() {
        return None;
    }
    Some(if Path::new(named).is_absolute() { PathBuf::from(named) } else { admin.join(named) })
}

/// The root of the repository whose git folder is `common`: the folder
/// holding it when it is a checkout's `.git`, else (a bare clone) itself. On
/// Windows without the `\\?\` a resolved path begins with: it is noted as
/// where to make a worktree again from, and git is run in it.
fn repo_root_of_common(common: &Path) -> PathBuf {
    let root = if common.file_name().is_some_and(|name| name == ".git") { common.parent().unwrap_or(common) } else { common };
    pill_files::shown_path(root.to_path_buf())
}

/// The root of the repository the linked worktree at `at` is of, from git's
/// own files and without running git: `at` a folder (not a link), its
/// `.git` a file (not a link, not a folder) naming a git folder that is
/// there, whose `commondir` names the repository's. `None` for anything
/// else.
pub(crate) fn repo_root_of_worktree(at: &Path) -> Option<PathBuf> {
    if !at.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return None;
    }
    let dot_git = at.join(".git");
    if !dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let admin = gitdir_of(&dot_git, at).filter(|admin| admin.is_dir())?;
    let common = named_in(&admin, "commondir")?.canonicalize().ok().filter(|common| common.is_dir())?;
    Some(repo_root_of_common(&common))
}

/// The git folder of the worktree the node made at `tree` (a folder, not a
/// link), when every record there is of it agrees: the `.git` in it and git's
/// own record in that git folder ([`pill_git_confine::find_repo`] holds the
/// two to each other), and the repository the node noted it was made from
/// (`repo_root`, in its own store, where nothing in a thread writes). The pin
/// beside it ([`worktree_common_pin`]) must agree too where there is one. One
/// that is not there is no refusal: a worktree made before the node pinned
/// them has none, nor has one whose pin could not be written, and the node's
/// note says the same. `None` for anything else. No git is run.
pub(crate) fn vouched_common(tree: &Path, repo_root: &Path) -> Option<PathBuf> {
    if !tree.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return None;
    }
    let repo_at = |at: &Path| pill_git_confine::find_repo(at).ok().flatten();
    let made = repo_at(tree)?;
    let is_its_own = made.work_tree.is_some() && made.work_tree == tree.canonicalize().ok();
    let is_linked = made.git_dir.parent() == Some(&made.common_dir.join("worktrees"));
    (is_its_own && is_linked && repo_at(repo_root)?.common_dir == made.common_dir).then_some(made.common_dir)
}

/// A path as the disk has it, though its last parts may not be there
/// ([`resolved`]): `/var` and `/private/var` are one, and a worktree's
/// path still compares once its folder is gone.
pub(crate) fn resolved_path(path: &Path) -> PathBuf {
    resolved(path)
}

/// Whether the repository `folder` is in has the branch `branch`.
pub async fn branch_exists(folder: &Path, branch: &str) -> Result<bool, String> {
    let git = find("git", &[]).ok_or("git is not on this node")?;
    let (there, _, _) = git_run(&git, &["rev-parse".to_owned(), "--verify".to_owned(), "--quiet".to_owned(), format!("refs/heads/{branch}")], Some(folder)).await?;
    Ok(there)
}

/// The repository's git folder (`--git-common-dir`) of the checkout
/// `folder` is in, as the disk has it; `None` for a folder in no
/// repository.
pub async fn common_dir_of(folder: &Path) -> Result<Option<PathBuf>, String> {
    let git = find("git", &[]).ok_or("git is not on this node")?;
    let (ok, said, _) = git_run(&git, &["rev-parse".to_owned(), "--path-format=absolute".to_owned(), "--git-common-dir".to_owned()], Some(folder)).await?;
    Ok(ok.then(|| resolved(Path::new(said.trim()))))
}

/// The branch `branch` removed from the repository `repo`, if it is there:
/// a removed thread's own branch once its worktree is gone. git refuses a
/// branch checked out in any worktree, and that refusal is said.
pub async fn remove_branch_in(repo: &Path, branch: &str) -> Result<(), String> {
    if branch.starts_with('-') {
        return Err(format!("{branch:?} is not a branch's name"));
    }
    let git = find("git", &[]).ok_or("git is not on this node")?;
    let arg = |s: &str| s.to_owned();
    let (there, _, _) = git_run(&git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), format!("refs/heads/{branch}")], Some(repo)).await?;
    if !there {
        return Ok(());
    }
    // `branch -D` looks through every worktree: the worktree wait.
    let (ok, _, err) = git_run_timeout(&git, &[arg("branch"), arg("-D"), arg(branch)], Some(repo), WORKTREE_WAIT).await?;
    if !ok {
        return Err(format!("removing the branch {branch}: {}", last_words(&err, "")));
    }
    Ok(())
}

/// What is at a thread's worktree's place, from the files alone (no git
/// run, no link followed): what a turn that opens the thread may do there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorktreeDirState {
    /// Nothing there.
    Absent,
    /// A worktree git started and never finished making (cut off): its
    /// `.git` file names a git folder that names it back, locked
    /// `initializing` or without its `HEAD`, `commondir` or `index`. No turn
    /// ran in it: made again.
    HalfMade,
    /// A whole worktree: its `.git` file names a git folder that names it
    /// back, with its `HEAD`, `commondir` and `index`, not `initializing`.
    Ready,
    /// Anything else: no `.git`, a `.git` folder, a link, or a `.git` naming
    /// a git folder not there (a volume not mounted) or another's. Never
    /// removed, never made again over.
    PresentOther,
}

/// What is at `at` ([`WorktreeDirState`]).
pub(crate) fn worktree_dir_state(at: &Path) -> WorktreeDirState {
    let meta = match at.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return WorktreeDirState::Absent,
        Err(_) => return WorktreeDirState::PresentOther,
    };
    if !meta.is_dir() {
        return WorktreeDirState::PresentOther;
    }
    let dot_git = at.join(".git");
    if !dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return WorktreeDirState::PresentOther;
    }
    let Some(admin) = gitdir_of(&dot_git, at).filter(|admin| admin.is_dir()) else { return WorktreeDirState::PresentOther };
    if !named_in(&admin, "gitdir").is_some_and(|back| resolved(&back) == resolved(&dot_git)) {
        return WorktreeDirState::PresentOther;
    }
    let initializing = said_in(&admin.join("locked")).is_some_and(|reason| reason.trim() == "initializing");
    let whole = ["HEAD", "commondir", "index"].iter().all(|name| admin.join(name).symlink_metadata().is_ok_and(|meta| meta.is_file()));
    if initializing || !whole { WorktreeDirState::HalfMade } else { WorktreeDirState::Ready }
}

/// What [`reap_managed_worktree`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReapOutcome {
    /// The worktree went (and its branch, when nothing of it was lost).
    Reaped,
    /// The worktree stays as it is.
    Kept,
}

/// Who a worktree in a thread's own folder is said to be of, for
/// [`reap_managed_worktree`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReapClaim {
    /// A thread here has the folder (else: a folder of no thread here).
    pub known_thread: bool,
    /// That thread's folder is in the worktree.
    pub folder_under_tree: bool,
    /// Where that thread's worktree was made from is noted.
    pub has_stored_worktree: bool,
    /// That noted folder: a turn that opens the thread again branches from
    /// its checkout's `HEAD` (or, it gone, the repository's).
    pub reopen_source: Option<PathBuf>,
}

/// What a worktree's `HEAD` is on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Head {
    /// The thread's own branch.
    Own,
    /// Another branch, by its name.
    Other(String),
    /// A commit, on no branch.
    Detached,
}

/// A worktree's `HEAD` file read for `expected_branch`; `None` when it
/// says nothing that can be read (a reftable's worktrees all say
/// `refs/heads/.invalid`).
fn head_of_file(text: &str, expected_branch: &str) -> Option<Head> {
    let text = text.trim();
    match text.strip_prefix("ref:").map(str::trim) {
        Some("refs/heads/.invalid") => None,
        Some(named) => match named.strip_prefix("refs/heads/") {
            Some(branch) if branch == expected_branch => Some(Head::Own),
            Some(branch) if !branch.is_empty() => Some(Head::Other(branch.to_owned())),
            _ => None,
        },
        None if text.len() >= 40 && text.chars().all(|c| c.is_ascii_hexdigit()) => Some(Head::Detached),
        None => None,
    }
}

/// Whether the claim makes the worktree, on `head`, the thread's own.
fn owned(claim: &ReapClaim, head: &Head) -> bool {
    let own_branch = matches!(head, Head::Own);
    if claim.known_thread { claim.folder_under_tree || claim.has_stored_worktree || own_branch } else { own_branch }
}

/// A linked worktree as its files say, before git is asked.
struct Linked {
    admin: PathBuf,
    common: PathBuf,
    repo_root: PathBuf,
    /// Where git recorded it, as git spelt it.
    recorded: PathBuf,
    head: Head,
}

/// The files of a linked worktree at `tree` read, without git: a folder
/// (not a link) whose `.git` file names a git folder that is there and
/// names it back, of a repository that is there, not locked, with a `HEAD`
/// that can be read. Why not, otherwise.
fn linked_worktree(tree: &Path, expected_branch: &str) -> Result<Linked, &'static str> {
    if !tree.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err("not a folder (a link?)");
    }
    let dot_git = tree.join(".git");
    if !dot_git.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return Err("no worktree's `.git` file");
    }
    let admin = gitdir_of(&dot_git, tree).ok_or("its `.git` names no git folder")?;
    if !admin.is_dir() {
        return Err("its git folder is not there (on a volume not mounted?)");
    }
    let back = named_in(&admin, "gitdir").ok_or("its git folder names no worktree")?;
    if resolved(&back) != resolved(&dot_git) {
        return Err("its git folder is another worktree's");
    }
    let recorded = if back.file_name().is_some_and(|name| name == ".git") { back.parent().map(Path::to_path_buf).unwrap_or_else(|| back.clone()) } else { back.clone() };
    let common = named_in(&admin, "commondir").and_then(|common| common.canonicalize().ok()).filter(|common| common.is_dir()).ok_or("its repository is not there")?;
    // (Its git folder being outside it: what runs in it may write one of its
    // own that names it back.)
    if pinned_common(tree).map_err(|_| "where it was made from cannot be read")?.is_some_and(|pinned| pinned != common) {
        return Err("not of the repository it was made from");
    }
    let repo_root = repo_root_of_common(&common);
    if admin.join("locked").symlink_metadata().is_ok() {
        return Err("locked");
    }
    // (Whose `HEAD` may not be in that file, and where git is not run.)
    if !pill_git_confine::refs_in_files(&admin, &common) {
        return Err("its refs are not in files");
    }
    let head = said_in(&admin.join("HEAD")).unwrap_or_default();
    let head = head_of_file(&head, expected_branch).ok_or("its HEAD cannot be read")?;
    Ok(Linked { admin, common, repo_root, recorded, head })
}

/// The sweep's look before it walks a worktree or runs git: whether the
/// files of `tree` make it a linked worktree [`reap_managed_worktree`]
/// could take as the claim's thread's own; its git folder if so. Nothing is
/// run: a locked worktree, one whose repository is not there, one of its
/// own and one not the thread's cost nothing more.
pub(crate) fn reap_precheck(tree: &Path, expected_branch: &str, claim: &ReapClaim) -> Option<PathBuf> {
    let linked = linked_worktree(tree, expected_branch).ok()?;
    owned(claim, &linked.head).then_some(linked.admin)
}

/// A thread's own worktree at `tree` taken away, as the retention sweep
/// does once its thread is archived, or open and idle, for long enough (or
/// is not here any more), only when nothing in it is lost and it is the
/// thread's own:
///
/// - only a linked worktree whose git folder is there and names it back
///   (never a repository of its own, a link, one whose git folder is on a
///   volume not mounted now, or one the member locked);
/// - only the thread's: on its own branch `expected_branch`, or, for a
///   thread here, its folder in it or where it was made from noted;
/// - only one with nothing not committed and no file git does not ignore
///   left out of it, whose files git ignores are all ones a build
///   ([`rebuildable_ignored`]) or the node itself ([`nodes_own`]) makes
///   again (a `.env` or a local database put there by hand keeps it), and
///   whose commits stay on a branch, a remote's branch or a tag (on another
///   branch, that branch always stays);
/// - its own branch goes with it only when nothing of it is lost to a turn
///   that opens the thread again: for a thread here, when its commit is in
///   the `HEAD` that turn would branch from (the repository's checkout, and
///   the noted folder's when that is another checkout of it); for a folder
///   of no thread here, when another branch, remote's branch or tag holds
///   it;
/// - only one with no submodule in it, looked at once more just before git
///   removes it.
///
/// `before_remove` is given the repository's root and the other branch it
/// was on, if any, before anything is removed, to note where to make it
/// again from; an error from it keeps the worktree. Nothing is pruned: the
/// member's other worktrees stay as git has them. Blocking: called off the
/// async workers.
pub(crate) fn reap_managed_worktree(tree: &Path, expected_branch: &str, claim: &ReapClaim, before_remove: impl FnOnce(&Path, Option<String>) -> Result<(), String>) -> Result<ReapOutcome, String> {
    let git = find("git", &[]).ok_or("git is not on this node")?;
    refused_is(tree, ReapOutcome::Kept, reap_asking_git(&git, tree, expected_branch, claim, before_remove))
}

/// Whether [`reap_managed_worktree`] would take the worktree: every look it
/// makes before it changes anything, git's included, and nothing changed
/// (no lock taken, no index refreshed).
pub(crate) fn would_reap_managed_worktree(tree: &Path, expected_branch: &str, claim: &ReapClaim) -> Result<bool, String> {
    let git = find("git", &[]).ok_or("git is not on this node")?;
    refused_is(tree, false, reap_look(&git, tree, expected_branch, claim).map(|found| found.is_some()))
}

/// Where git is not run for what is in the worktree ([`pill_git_confine`]),
/// it is `kept` as any other that cannot be looked into: no failure of the
/// sweep's, to be tried and told again each time.
fn refused_is<T>(tree: &Path, kept: T, looked: Result<T, String>) -> Result<T, String> {
    match looked {
        Err(why) if why.contains(pill_git_confine::REFUSED) && tree.join(".git").symlink_metadata().is_ok() => {
            tracing::debug!(tree = %tree.display(), %why, "a thread's worktree is kept");
            Ok(kept)
        }
        looked => looked,
    }
}

/// Folders a build or a package manager makes again, by name, wherever in
/// a worktree they are.
const REBUILDABLE_DIRS: [&str; 20] = [
    "target", "node_modules", "dist", "build", ".next", ".nuxt", ".svelte-kit", ".turbo", ".cache", ".vite", ".parcel-cache", ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".gradle", ".build", "coverage",
];

/// Whether the folder `at`, its path ending in `dirs` (each folder's name on
/// the way to it), is one the member wrote for a harness, whatever it is
/// named: `build` or `coverage` straight in a harness's folder of skills,
/// commands or agents (`.claude/skills`, or that of any other dot folder) is
/// a skill, a command or a group of them, not a build's. Further in it is
/// one of a group (`.claude/skills/<group>/build`, and of commands or agents,
/// which harnesses look for at any depth, `.claude/commands/<a>/<b>/build`)
/// or what a build left in a skill (`.claude/skills/<skill>/build`), which
/// its path does not tell: it is the member's where a skill's has a
/// `SKILL.md` of its own, and a command's or an agent's what harnesses read
/// as one, in it or further in ([`holds_definition`]). Only a name the
/// member would give one ([`tools_alone`]). `dirs` is from the worktree's
/// top: no folder the worktree itself is in counts. (A `skills/` in no dot
/// folder is as likely sources with a build's folder in them: no such name
/// in it is taken for a skill.)
fn is_harness_folder(dirs: &[&str], at: &Path) -> bool {
    let Some((name, above)) = dirs.split_last() else { return false };
    if tools_alone(name) {
        return false;
    }
    match above {
        [.., dot, "skills" | "commands" | "command" | "agents" | "agent"] if dot.starts_with('.') => true,
        [.., dot, "skills", _] if dot.starts_with('.') => at.join("SKILL.md").symlink_metadata().is_ok(),
        _ => above.windows(2).any(|pair| matches!(pair, [dot, "commands" | "command" | "agents" | "agent"] if dot.starts_with('.'))) && holds_definition(at, 0),
    }
}

/// Whether a folder of [`REBUILDABLE_DIRS`] has a name only tools give: a
/// `node_modules` or a `__pycache__` is what it always is, wherever it is.
fn tools_alone(name: &str) -> bool {
    REBUILDABLE_DIRS.contains(&name) && name.contains(['.', '_'])
}

/// How far into a folder [`holds_definition`] looks.
const DEFINITION_DEPTH: usize = 6;

/// Whether the folder `at` has in it, at any depth, a file a harness reads a
/// command or an agent from: a `*.md`, or a `*.toml` (Gemini CLI's
/// commands), in either case. What only tools name ([`tools_alone`]) is not
/// looked in. Where it cannot be told, it is taken to: a folder that is there
/// and cannot be listed, one past [`DEFINITION_DEPTH`], and a link, which is
/// never followed (the member's, as [`nodes_own`] has it).
fn holds_definition(at: &Path, depth: usize) -> bool {
    let defines = |entry: std::io::Result<std::fs::DirEntry>| {
        let Ok(entry) = entry else { return true };
        let name = entry.file_name();
        if Path::new(&name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("toml")) {
            return true;
        }
        let Ok(meta) = entry.metadata() else { return true };
        if pill_platform::sealed_root::is_link(&meta) {
            return true;
        }
        meta.is_dir() && !name.to_str().is_some_and(tools_alone) && (depth >= DEFINITION_DEPTH || holds_definition(&entry.path(), depth + 1))
    };
    match std::fs::read_dir(at) {
        Ok(mut entries) => entries.any(defines),
        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Whether a file git ignores is one a tool leaves and makes again, by name.
fn rebuildable_file(name: &str) -> bool {
    name == ".DS_Store" || name.ends_with(".pyc")
}

/// Whether an ignored path git lists in the worktree `tree` (`status
/// --ignored=matching`, a folder with its `/`) is one a build makes again: in
/// or of a folder of [`REBUILDABLE_DIRS`] that is none of the member's for a
/// harness ([`is_harness_folder`]), a `.DS_Store`, or a `*.pyc`.
fn rebuildable_ignored(tree: &Path, path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let parts: Vec<&str> = trimmed.split('/').filter(|part| !part.is_empty()).collect();
    let Some(last) = parts.last() else { return false };
    let folder = path.ends_with('/');
    let dirs = if folder { &parts[..] } else { &parts[..parts.len() - 1] };
    let builds = |at: usize| REBUILDABLE_DIRS.contains(&dirs[at]) && !is_harness_folder(&dirs[..=at], &tree.join(dirs[..=at].join("/")));
    (0..dirs.len()).any(builds) || *last == ".DS_Store" || (!folder && rebuildable_file(last))
}

/// How far into a folder git ignores whole [`nodes_own`] looks.
const NODES_OWN_DEPTH: usize = 6;

/// What the node put in a thread's worktree (`<data>/threads/<thread>/tree`),
/// by its own records, for [`nodes_own`].
struct NodesPlaced<'a> {
    data: &'a Path,
    thread: &'a str,
    /// The worktree's own `.pill`.
    pill: PathBuf,
    skills: crate::harness_tools::NodesSkills,
}

impl<'a> NodesPlaced<'a> {
    fn of(tree: &'a Path) -> Option<Self> {
        let (own, data) = (tree.parent()?, tree.ancestors().nth(3)?);
        let thread = own.file_name()?.to_str()?;
        Some(NodesPlaced { data, thread, pill: tree.join(".pill"), skills: crate::harness_tools::NodesSkills::of(data, thread) })
    }
}

/// Whether what git ignores at `at`, in a thread's worktree `tree`, is all the
/// node's own, put there for a turn and put there again by the next: in the
/// worktree's own `.pill`, the copy of a past session it placed
/// ([`crate::sessions::placed_for`]), and a skill it put there, as its
/// records have it and with nothing in it changed since
/// ([`crate::harness_tools::NodesSkills::holds`]). The node names each in
/// the checkout's `info/exclude`, so every worktree a turn ran in has some;
/// a folder ignored whole (`.claude/`) is looked through. Anything else in
/// one (`.claude/settings.local.json`, a note in `.pill`), a folder that
/// only looks like the node's (a skill of its copied by hand, mark and all;
/// a `.pill` further in), a skill, command or agent of the member's named as
/// a build's folder ([`is_harness_folder`]), and any other link (a `.env` linked from elsewhere), is
/// the member's.
fn nodes_own(tree: &Path, at: &Path, placed: Option<&NodesPlaced>, depth: usize) -> bool {
    let Ok(meta) = at.symlink_metadata() else { return false };
    if let Some(placed) = placed {
        if at.parent() == Some(placed.pill.as_path()) {
            return crate::sessions::placed_for(placed.data, placed.thread, at);
        }
        if placed.skills.holds(at) {
            return true;
        }
    }
    if pill_platform::sealed_root::is_link(&meta) {
        return false;
    }
    let name = at.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    if !meta.is_dir() {
        return rebuildable_file(name);
    }
    if REBUILDABLE_DIRS.contains(&name) {
        let dirs: Vec<&str> = at.strip_prefix(tree).unwrap_or(at).iter().map(|part| part.to_str().unwrap_or_default()).collect();
        if !is_harness_folder(&dirs, at) {
            return true;
        }
    }
    depth < NODES_OWN_DEPTH && std::fs::read_dir(at).is_ok_and(|mut entries| entries.all(|entry| entry.is_ok_and(|entry| nodes_own(tree, &entry.path(), placed, depth + 1))))
}

/// Why something in the worktree would be lost with it, if anything: work
/// not committed, a file git does not ignore, or one it ignores that
/// neither a build ([`rebuildable_ignored`]) nor the node ([`nodes_own`])
/// makes again. No lock taken and no file-watching daemon started for it.
fn would_lose(git: &Path, tree: &Path) -> Result<Option<&'static str>, String> {
    let listing = ["status", "--porcelain", "--untracked-files=normal", "--ignored=matching", "-z"].map(str::to_owned);
    let (ok, listed, _) = git_sync_timeout(git, &listing, Some(tree), &[("GIT_OPTIONAL_LOCKS", "0")], CLI_WAIT)?;
    if !ok {
        return Ok(Some("what is in it could not be listed"));
    }
    // (The node's records are read only where something may be its own.)
    let placed = std::cell::LazyCell::new(|| NodesPlaced::of(tree));
    for entry in listed.split('\0').filter(|entry| !entry.is_empty()) {
        let Some(path) = entry.strip_prefix("!! ") else { return Ok(Some("work not committed")) };
        if !rebuildable_ignored(tree, path) && !nodes_own(tree, &tree.join(path.trim_end_matches('/')), placed.as_ref(), 0) {
            return Ok(Some("files git ignores that nothing makes again"));
        }
    }
    Ok(None)
}

/// A worktree nothing in it is lost with ([`reap_look`]).
struct Reapable {
    repo_root: PathBuf,
    /// As its repository's record names it.
    recorded: PathBuf,
    /// Its own branch and the commit it is at, to go with it.
    delete_branch: Option<(String, String)>,
    /// The other branch it is on, which stays.
    saved_branch: Option<String>,
}

/// Every look [`reap_managed_worktree`] makes before it changes anything:
/// None, it is kept.
fn reap_look(git: &Path, tree: &Path, expected_branch: &str, claim: &ReapClaim) -> Result<Option<Reapable>, String> {
    let kept = |why: &str| -> Result<Option<Reapable>, String> {
        tracing::debug!(tree = %tree.display(), why, "a thread's worktree is kept");
        Ok(None)
    };
    let arg = |s: &str| s.to_owned();
    let Linked { admin, common, repo_root, recorded, head } = match linked_worktree(tree, expected_branch) {
        Ok(linked) => linked,
        Err(why) => return kept(why),
    };
    if !owned(claim, &head) {
        return kept("not the thread's own worktree");
    }
    // git's own word: its top is the worktree itself, of this repository.
    let (ok, said, _) = git_sync_timeout(git, &[arg("rev-parse"), arg("--path-format=absolute"), arg("--show-toplevel"), arg("--git-common-dir")], Some(tree), &[], CLI_WAIT)?;
    if !ok {
        return kept("git does not read it as a worktree");
    }
    let mut lines = said.lines().map(str::trim);
    let (Some(top), Some(named_common)) = (lines.next(), lines.next()) else { return kept("git did not say where its repository is") };
    if resolved(Path::new(top)) != resolved(tree) || resolved(Path::new(named_common)) != resolved(&common) {
        return kept("git's top is not the worktree itself");
    }
    if let Some(why) = would_lose(git, tree)? {
        return kept(why);
    }
    // Its commits stay where they are.
    let mut delete_branch = None;
    let mut saved_branch = None;
    match head {
        Head::Own => {
            let own = format!("refs/heads/{expected_branch}");
            let (ok, oid, _) = git_sync_timeout(git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), own.clone()], Some(&repo_root), &[], CLI_WAIT)?;
            let oid = oid.trim().to_owned();
            let lost_nothing = ok && !oid.is_empty() && if claim.known_thread { in_reopens_head(git, &oid, &repo_root, &common, claim.reopen_source.as_deref())? } else { held_elsewhere(git, &oid, &own, &repo_root)? };
            if lost_nothing {
                delete_branch = Some((expected_branch.to_owned(), oid));
            }
        }
        Head::Other(branch) => saved_branch = Some(branch),
        Head::Detached => {
            let contains = [arg("for-each-ref"), arg("--count=1"), arg("--contains"), arg("HEAD"), arg("--format=%(refname)"), arg("refs/heads"), arg("refs/remotes"), arg("refs/tags")];
            let (ok, refs, _) = git_sync_timeout(git, &contains, Some(tree), &[], CLI_WAIT)?;
            if !ok || refs.trim().is_empty() {
                return kept("its commit is on no branch");
            }
        }
    }
    // No submodule in it, whose own work the look above did not see (nor its
    // git folder kept with the worktree's).
    let (ok, index, _) = git_sync_timeout(git, &[arg("ls-files"), arg("-s"), arg("-z")], Some(tree), &[], CLI_WAIT)?;
    if !ok || index.split('\0').any(|entry| entry.starts_with("160000 ")) || admin.join("modules").symlink_metadata().is_ok() {
        return kept("a submodule in it");
    }
    Ok(Some(Reapable { repo_root, recorded, delete_branch, saved_branch }))
}

fn reap_asking_git(git: &Path, tree: &Path, expected_branch: &str, claim: &ReapClaim, before_remove: impl FnOnce(&Path, Option<String>) -> Result<(), String>) -> Result<ReapOutcome, String> {
    let arg = |s: &str| s.to_owned();
    let Some(Reapable { repo_root, recorded, delete_branch, saved_branch }) = reap_look(git, tree, expected_branch, claim)? else { return Ok(ReapOutcome::Kept) };
    // Where to make it again from, noted before anything goes.
    before_remove(&repo_root, saved_branch)?;
    // Looked at again, last: git's own look as it removes one starts another
    // git in it, which may read the config this one is kept from. So none is
    // asked for (`--force`, which still refuses one locked since), and
    // the ignored files, looked at again too, go with it.
    if let Some(why) = would_lose(git, tree)? {
        tracing::debug!(tree = %tree.display(), why, "a thread's worktree is kept: changed since it was looked at");
        return Ok(ReapOutcome::Kept);
    }
    let (ok, _, err) = git_sync_timeout(git, &[arg("worktree"), arg("remove"), arg("--force"), recorded.to_string_lossy().into_owned()], Some(&repo_root), &[], WORKTREE_WAIT)?;
    if !ok {
        return Err(format!("removing the worktree {}: {}", tree.display(), last_words(&err, "")));
    }
    if let Some((branch, oid)) = delete_branch {
        // Only as it was when it was looked at: a branch moved since stays.
        let (there, now, _) = git_sync_timeout(git, &[arg("rev-parse"), arg("--verify"), arg("--quiet"), format!("refs/heads/{branch}")], Some(&repo_root), &[], CLI_WAIT)?;
        if there && now.trim() == oid {
            // `branch -D` looks through every worktree: the worktree wait.
            match git_sync_timeout(git, &[arg("branch"), arg("-D"), arg(&branch)], Some(&repo_root), &[], WORKTREE_WAIT) {
                Ok((true, _, _)) => {}
                Ok((false, _, err)) => tracing::warn!(%branch, why = %last_words(&err, ""), "the branch of a thread's worktree stays"),
                Err(why) => tracing::warn!(%branch, %why, "the branch of a thread's worktree stays"),
            }
        }
    }
    Ok(ReapOutcome::Reaped)
}

/// Whether the commit `oid` is in the `HEAD` a turn opening the thread
/// again would make its branch from: the repository's checkout's (a bare
/// repository has none: no), and, when the noted folder is another
/// checkout of the same repository, that one's too. Anything git cannot
/// say is a no.
fn in_reopens_head(git: &Path, oid: &str, repo_root: &Path, common: &Path, reopen_source: Option<&Path>) -> Result<bool, String> {
    let arg = |s: &str| s.to_owned();
    let ancestor = |checkout: &Path| -> Result<bool, String> {
        git_sync_timeout(git, &[arg("merge-base"), arg("--is-ancestor"), arg(oid), arg("HEAD")], Some(checkout), &[], CLI_WAIT).map(|(ok, _, _)| ok)
    };
    if resolved(repo_root) == resolved(common) || !ancestor(repo_root)? {
        return Ok(false);
    }
    let Some(source) = reopen_source.filter(|source| source.is_dir()) else { return Ok(true) };
    let (ok, said, _) = git_sync_timeout(git, &[arg("rev-parse"), arg("--path-format=absolute"), arg("--git-common-dir"), arg("--show-toplevel")], Some(source), &[], CLI_WAIT)?;
    let mut lines = said.lines().map(str::trim);
    match (ok, lines.next(), lines.next()) {
        // Another checkout of this repository: its `HEAD` too.
        (true, Some(named_common), Some(top)) if resolved(Path::new(named_common)) == resolved(common) => {
            if resolved(Path::new(top)) == resolved(repo_root) { Ok(true) } else { ancestor(source) }
        }
        // Of another repository, or none: a turn goes from the repository's.
        (true, Some(_), _) | (false, _, _) => Ok(true),
        // git said its repository and no top: a bare one, with no `HEAD` to go from.
        (true, None, _) => Ok(false),
    }
}

/// Whether a branch, a remote's branch or a tag other than `own` holds
/// the commit `oid`.
fn held_elsewhere(git: &Path, oid: &str, own: &str, repo_root: &Path) -> Result<bool, String> {
    let arg = |s: &str| s.to_owned();
    let contains = [arg("for-each-ref"), arg("--count=2"), arg("--contains"), arg(oid), arg("--format=%(refname)"), arg("refs/heads"), arg("refs/remotes"), arg("refs/tags")];
    let (ok, refs, _) = git_sync_timeout(git, &contains, Some(repo_root), &[], CLI_WAIT)?;
    Ok(ok && refs.lines().map(str::trim).any(|named| !named.is_empty() && named != own))
}

/// The git repositories under the folders, a few levels down, without
/// running git: the branch from `HEAD`, `origin` from the config.
pub fn repos(folders: &[String]) -> Vec<RepoFound> {
    let mut found = Vec::new();
    for folder in folders {
        let root = expand(folder);
        walk(&root, 0, &mut found);
        if found.len() >= REPOS_MOST {
            found.truncate(REPOS_MOST);
            break;
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<RepoFound>) {
    if found.len() >= REPOS_MOST {
        return;
    }
    let dot_git = dir.join(".git");
    if dot_git.exists() {
        found.push(repo_at(dir, &dot_git));
        return;
    }
    if depth >= REPO_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.') && !SKIP.contains(&name.as_ref())
        })
        .map(|entry| entry.path())
        .collect();
    children.sort();
    for child in children {
        walk(&child, depth + 1, found);
    }
}

/// What a repository's own files say of it. A worktree's `.git` is a file
/// naming its git folder.
fn repo_at(dir: &Path, dot_git: &Path) -> RepoFound {
    let git_dir = if dot_git.is_file() {
        said_in(dot_git)
            .and_then(|text| text.lines().find_map(|line| line.strip_prefix("gitdir:").map(|rest| rest.trim().to_owned())))
            .map(|named| if Path::new(&named).is_absolute() { PathBuf::from(named) } else { dir.join(named) })
            .unwrap_or_else(|| dot_git.to_path_buf())
    } else {
        dot_git.to_path_buf()
    };
    let branch = said_in(&git_dir.join("HEAD"))
        .and_then(|head| head.trim().strip_prefix("ref: refs/heads/").map(str::to_owned));
    // A worktree's config is its main repository's.
    let common = said_in(&git_dir.join("commondir"))
        .map(|named| { let named = named.trim(); if Path::new(named).is_absolute() { PathBuf::from(named) } else { git_dir.join(named) } })
        .unwrap_or_else(|| git_dir.clone());
    let config = pill_git_confine::small_file(&common.join("config"), CONFIG_MOST).ok().and_then(|config| String::from_utf8(config).ok());
    let remote = config.and_then(|config| origin_of(&config));
    let host = remote.as_deref().and_then(host_of);
    RepoFound { path: dir.to_string_lossy().into_owned(), branch, remote, host }
}

/// `origin`'s url from a git config, with any credentials taken out.
fn origin_of(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line.replace(' ', "") == "[remote\"origin\"]";
            continue;
        }
        if in_origin
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
        {
            return Some(without_credentials(value.trim()));
        }
    }
    None
}

fn without_credentials(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((userinfo, after)) if !userinfo.contains('/') => format!("{scheme}://{after}"),
            _ => url.to_owned(),
        },
        None => url.to_owned(),
    }
}

/// The host of a remote: `https://host/…`, `ssh://git@host:22/…` or
/// `git@host:owner/repo`.
fn host_of(url: &str) -> Option<String> {
    let rest = match url.split_once("://") {
        Some((_, rest)) => rest,
        None => url,
    };
    let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
    let host = rest.split(['/', ':']).next()?.trim();
    (!host.is_empty()).then(|| host.to_owned())
}

/// What a thread's turn changed in its folder, as the engine captures it,
/// each file with its own patch.
pub async fn changes(node: &Arc<Node>, order: &ReadChanges) -> ChangesFrame {
    let base = ChangesFrame::to(order.id.clone(), order.thread.clone());
    let row = match node.store().thread(&order.thread) {
        Ok(Some(row)) => row,
        Ok(None) => return ChangesFrame { error: Some(format!("thread {} is not on this node", order.thread)), ..base },
        Err(err) => return ChangesFrame { error: Some(err.to_string()), ..base },
    };
    // A folder that is there but in no git checkout has no changes to
    // read: said so plainly, not as git's own fatal error. A folder that is
    // not there, or git failing any other way, is still an error.
    match in_checkout(Path::new(&expand(&row.folder))).await {
        Ok(true) => {}
        Ok(false) => return ChangesFrame { not_git: Some(row.folder.clone()), ..base },
        // Its worktree taken by the retention sweep while it was archived:
        // said plainly, and how it comes back.
        Err(_) if worktree_cleared(node, &row) => return ChangesFrame { error: Some(WORKTREE_CLEARED.to_owned()), ..base },
        Err(why) => return ChangesFrame { error: Some(why), ..base },
    }
    // One turn, read from the checkpoints taken as it began and ended,
    // whatever later turns did to the same files.
    if let (ChangesScope::Turn, Some(seq)) = (order.scope, order.turn_seq) {
        let folder = expand(&row.folder);
        return match crate::checkpoints::turn_diff(&folder, row.thread.as_str(), seq).await {
            Some(Ok(diff)) => ChangesFrame {
                branch: branch_of(&folder).await,
                additions: diff.additions,
                deletions: diff.deletions,
                truncated: diff.truncated,
                files: diff
                    .files
                    .into_iter()
                    .map(|file| ChangedFile { path: file.path, old_path: None, status: file.status, additions: file.additions, deletions: file.deletions, binary: file.binary, patch: file.patch })
                    .collect(),
                ..base
            },
            Some(Err(why)) => ChangesFrame { error: Some(why), ..base },
            None => ChangesFrame { error: Some(format!("no checkpoint of the turn at piece {seq} is kept: it began before checkpoints, or its were let go")), ..base },
        };
    }
    let (mode, extra) = match order.scope {
        ChangesScope::Turn => ("turn", json!({ "chatId": row.chat })),
        ChangesScope::Branch => {
            let base_ref = order.base.clone().unwrap_or_else(|| "main".into());
            if let Err(why) = pill_proto::reads::check_base_ref(&base_ref) {
                return ChangesFrame { error: Some(why), ..base };
            }
            ("branch", json!({ "baseRef": base_ref }))
        }
        ChangesScope::Working => ("working", json!({})),
    };
    let mut params = json!({ "cwd": row.folder, "mode": mode });
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        params[key] = value;
    }
    let captured = match node.engine.call(engine::CALL_CHECKOUT_DIFF, params).await {
        Ok(captured) => captured,
        // A turn with no snapshot of its start: everything not committed.
        Err(_) if order.scope == ChangesScope::Turn => {
            match node.engine.call(engine::CALL_CHECKOUT_DIFF, json!({ "cwd": row.folder, "mode": "working" })).await {
                Ok(captured) => captured,
                Err(err) => return ChangesFrame { error: Some(err.to_string()), ..base },
            }
        }
        Err(err) => return ChangesFrame { error: Some(err.to_string()), ..base },
    };
    let root = captured["cwd"].as_str().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&row.folder));
    let patches = split_patch(captured["patch"].as_str().unwrap_or_default());
    let files = captured["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .map(|file| {
                    let path = file["path"].as_str().unwrap_or_default().to_owned();
                    ChangedFile {
                        patch: patches.get(&path).cloned().unwrap_or_default(),
                        old_path: file["oldPath"].as_str().map(str::to_owned),
                        status: file["status"].as_str().unwrap_or("modified").to_owned(),
                        additions: file["additions"].as_u64().unwrap_or(0) as u32,
                        deletions: file["deletions"].as_u64().unwrap_or(0) as u32,
                        binary: file["binary"].as_bool().unwrap_or(false),
                        path,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ChangesFrame {
        branch: branch_of(&root).await,
        files,
        additions: captured["additions"].as_u64().unwrap_or(0) as u32,
        deletions: captured["deletions"].as_u64().unwrap_or(0) as u32,
        truncated: captured["truncated"].as_bool().unwrap_or(false),
        ..base
    }
}

/// What a thread's changes read as once the retention sweep took its
/// worktree.
pub(crate) const WORKTREE_CLEARED: &str = "this archived thread's worktree was cleared to save space; send a message to restore it";

/// Whether the thread works in its own worktree, gone now, with where it
/// was made from noted: the retention sweep took it, and its next turn
/// makes it again.
fn worktree_cleared(node: &Node, row: &crate::store::ThreadRow) -> bool {
    let own = node.shared.config.data.join("threads").join(row.thread.as_str());
    !Path::new(&expand(&row.folder)).is_dir() && crate::drive::tree_subpath(&own, &row.folder).is_some() && node.store().worktree(&row.thread).ok().flatten().is_some()
}

/// Whether `folder` is inside a git working tree, as
/// `git rev-parse --is-inside-work-tree` says: false for a folder that is
/// there but in no checkout (or inside a `.git` folder); an error for a
/// folder that is not there, one whose `.git` file leads to a repository that
/// is not there or cannot be read, or whose `.git` folder has lost its `HEAD`,
/// `objects` or `refs` (both refused before git is run,
/// [`pill_git_confine::hold`]), one in a repository git does not take for one
/// (its `HEAD` is damaged), or git failing for any other reason.
pub(crate) async fn in_checkout(folder: &Path) -> Result<bool, String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder on this machine", folder.display()));
    }
    let git = find("git", &[]).ok_or("git is not on this node")?;
    // In no repository, as the disk alone says (a thread's own folder, every
    // turn of it): git would only say so too, and is not started for it.
    let at = folder.to_path_buf();
    if blocking(move || surely_no_repository(&at)).await? {
        return Ok(false);
    }
    // In the C locale, so "not a git repository" reads the same in any
    // language git speaks.
    let ((ok, out, err), in_repository) = git_in(&git, &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()], folder, C_LOCALE, CLI_WAIT).await?;
    Ok(match (ok, out.trim()) {
        (true, "true") => true,
        (true, _) => false,
        // (Said of a repository that was found, it is damaged, not absent.)
        (false, _) if !in_repository && not_a_repository(&err) => false,
        (false, _) => return Err(format!("{}: {}", folder.display(), last_words(&err, &out))),
    })
}

/// Whether git, looking from `folder` up, would surely find no repository:
/// neither `folder` nor any folder above it, where they really are, holds
/// anything named `.git` (a checkout's, or a worktree's file) or `HEAD` (a
/// bare repository's, or inside a `.git`). A few looks at the disk. False
/// wherever that cannot be told (a folder that cannot be read, a repository
/// named in this process's own variables): git is asked then.
fn surely_no_repository(folder: &Path) -> bool {
    if ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"].iter().any(|var| std::env::var_os(var).is_some()) {
        return false;
    }
    let Ok(real) = std::fs::canonicalize(folder) else { return false };
    real.ancestors().all(|at| [".git", "HEAD"].iter().all(|name| at.join(name).symlink_metadata().is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)))
}

/// The locale git's words are read in: its own, untranslated.
pub(crate) const C_LOCALE: &[(&str, &str)] = &[("LC_ALL", "C"), ("LANGUAGE", "C")];

/// Whether git's error says the folder is in no repository.
fn not_a_repository(err: &str) -> bool {
    err.to_ascii_lowercase().contains("not a git repository")
}

/// One unified patch cut into each file's, by the path after `b/` in its
/// `diff --git` line.
pub(crate) fn split_patch(patch: &str) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut current: Option<(String, String)> = None;
    for line in patch.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some((path, text)) = current.take() {
                files.insert(path, text);
            }
            let path = rest.trim_end().rsplit_once(" b/").map(|(_, path)| path.to_owned()).unwrap_or_default();
            current = Some((path, line.to_owned()));
        } else if let Some((_, text)) = current.as_mut() {
            text.push_str(line);
        }
    }
    if let Some((path, text)) = current {
        files.insert(path, text);
    }
    files
}

/// The branch checked out in a folder, from git's own files.
async fn branch_of(root: &Path) -> Option<String> {
    let dot_git = root.join(".git");
    if !dot_git.exists() {
        return None;
    }
    repo_at(root, &dot_git).branch
}

/// A forge's tool asked about a pull request, in the repository's folder.
pub async fn forge_call(order: &ForgeOrder) -> ForgeFrame {
    let base = ForgeFrame { id: order.id.clone(), ..ForgeFrame::default() };
    let Some(call) = order.cli.calls.get(&order.call) else {
        return ForgeFrame { error: Some(format!("{} has no `{}` call in its settings", order.cli.cli, order.call)), ..base };
    };
    // Checked here too, whoever the hub had them from: a remote's address is
    // the repository's own word.
    let given = [("host", order.host.as_deref()), ("repository", order.slug.as_deref()), ("pull request", Some(order.pr.as_str())), ("folder", Some(order.repo.as_str()))];
    if let Some(why) = given.into_iter().find_map(|(what, value)| never_filled(what, value)) {
        return ForgeFrame { error: Some(why), ..base };
    }
    let Some(path) = find(&order.cli.cli, &order.cli.places) else {
        return ForgeFrame { error: Some(format!("{} is not on this machine", order.cli.cli)), ..base };
    };
    let args: Vec<String> = call.args.iter().map(|arg| fill_all(arg, order.host.as_deref(), Some(&order.pr), Some(&order.repo), order.slug.as_deref())).collect();
    let folder = if order.repo.trim().is_empty() { "~" } else { order.repo.as_str() };
    let (ok, out, err) = match run(&path, &args, Some(Path::new(&expand(folder)))).await {
        Ok(said) => said,
        Err(why) => return ForgeFrame { error: Some(why), ..base },
    };
    let answer: Value = match serde_json::from_str(out.trim()) {
        Ok(answer) => answer,
        Err(_) if !ok => return ForgeFrame { error: Some(last_words(&err, &out)), ..base },
        Err(parse) => return ForgeFrame { error: Some(format!("{} did not answer in JSON: {parse}", order.cli.cli)), ..base },
    };
    let items = pill_proto::wire::pick(&answer, call.each.as_deref(), &call.fields);
    ForgeFrame { items, error: (!ok).then(|| last_words(&err, &out)), ..base }
}

pub(crate) fn last_words(err: &str, out: &str) -> String {
    let text = if err.trim().is_empty() { out } else { err };
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines[lines.len().saturating_sub(5)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What git or a forge's tool starts by its bare name is not looked for in
    /// the checkout either is run in.
    #[cfg(unix)]
    #[test]
    fn a_helper_planted_in_the_checkout_is_never_run() {
        pill_git_confine::testing::with_planted_helpers(module_path!(), "a_helper_planted_in_the_checkout_is_never_run", |planted| {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let own = Some(&*planted.root);
            let git = find("git", &[]).unwrap();
            let args = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
            // (`env` starts what it is given as they do.)
            for helper in ["gh", "ssh", "git-lfs"] {
                let asked = args(&[helper, "--version"]);
                let _ = runtime.block_on(run(Path::new("/usr/bin/env"), &asked, own)).unwrap();
                let _ = run_sync_timeout(Path::new("/usr/bin/env"), &asked, own, &[], &[], CLI_WAIT).unwrap();
                assert_eq!(planted.ran(), None, "{helper}");
            }
            for asked in [args(&["status", "--porcelain"]), args(&["ls-remote", "ssh://127.0.0.1/x"])] {
                let ok = asked[0] == "status";
                assert_eq!(runtime.block_on(git_run(&git, &asked, own)).unwrap().0, ok, "{asked:?}");
                assert_eq!(git_sync_timeout(&git, &asked, own, &[], CLI_WAIT).unwrap().0, ok, "{asked:?}");
                assert_eq!(planted.ran(), None, "{asked:?}");
            }
        });
    }

    /// `git` and a forge's tool are never run from a relative `PATH` entry.
    #[test]
    fn a_tool_is_never_taken_from_a_relative_path_entry() {
        let planted = crate::test_files::Planted::new();
        let good = planted.good();
        let find = |places: &[String], last: Option<&Path>| find_in(&planted.command, places, &planted.path(last));
        assert_eq!(find(&[], None), None);
        assert_eq!(find(&[], Some(good)), Some(good.join(&planted.file)));
        assert_eq!(find(&[good.to_string_lossy().into_owned()], None), Some(good.join(&planted.file)), "its places are looked in still");
    }

    /// Only what a build or a package manager makes again is rebuildable:
    /// in or of such a folder, at any depth, a `.DS_Store` or a `*.pyc`;
    /// never a `.env`, a local database or a folder of the member's own.
    #[test]
    fn only_what_a_build_makes_again_is_rebuildable() {
        let tree = std::env::temp_dir().join(format!("pill-rebuildable-{}", uuid::Uuid::new_v4().simple()));
        let rebuildable_ignored = |path: &str| rebuildable_ignored(&tree, path);
        for path in ["target/", "web/node_modules/", "app/.next/", "src/__pycache__/", "target/debug/app", "pkg/mod.pyc", ".DS_Store", "docs/.DS_Store", ".venv/", "coverage/"] {
            assert!(rebuildable_ignored(path), "{path}");
        }
        // A skill, a command's or an agent's folder named as a build's is not
        // one; what a build leaves in it, beside it or in a folder only named
        // so, is.
        for name in ["build", "dist", "target", "coverage", "venv"] {
            for own in [".claude/skills", ".agents/skills", "web/.gemini/skills", ".some-harness/skills", ".claude/commands", ".claude/agents", "web/.cursor/commands", ".opencode/command", ".opencode/agent"] {
                for path in [format!("{own}/{name}/"), format!("{own}/{name}/SKILL.md"), format!("{own}/{name}/deep/notes.md")] {
                    assert!(!rebuildable_ignored(&path), "{path}");
                }
                for path in [format!("{own}/{name}/node_modules/"), format!("{own}/{name}/.next/"), format!("{own}/{name}/__pycache__/x.pyc"), format!("{own}/node_modules/"), format!("{own}/.venv/"), format!("{own}/__pycache__/")] {
                    assert!(rebuildable_ignored(&path), "{path}");
                }
            }
            // In a folder in the skills: a skill of a group where it has a
            // `SKILL.md`, and a build's in a skill where it has none.
            let nested = format!(".claude/skills/group/{name}");
            for path in [format!("{nested}/"), format!("{nested}/out.js")] {
                assert!(rebuildable_ignored(&path), "{path}");
            }
            std::fs::create_dir_all(tree.join(&nested)).unwrap();
            assert!(rebuildable_ignored(&format!("{nested}/")), "{nested}: a build's, there");
            std::fs::write(tree.join(&nested).join("SKILL.md"), "x").unwrap();
            for path in [format!("{nested}/"), format!("{nested}/SKILL.md"), format!("{nested}/scripts/run.sh")] {
                assert!(!rebuildable_ignored(&path), "{path}");
            }
            for path in [format!("{nested}/node_modules/"), format!("{nested}/dist/"), format!("{nested}/.next/")] {
                assert!(rebuildable_ignored(&path), "{path}");
            }
            // In a folder in the commands or agents: of a group where it has a
            // file harnesses read one from, and a build's where it has none.
            for (own, file) in [(".claude/commands", "fix.md"), (".gemini/commands", "fix.toml"), (".opencode/command", "fix.md"), (".claude/agents", "fix.md"), (".opencode/agent", "fix.md")] {
                let nested = format!("{own}/group/{name}");
                assert!(rebuildable_ignored(&format!("{nested}/")), "{nested}: not there");
                std::fs::create_dir_all(tree.join(&nested)).unwrap();
                std::fs::write(tree.join(&nested).join("out.js"), "x").unwrap();
                for path in [format!("{nested}/"), format!("{nested}/out.js")] {
                    assert!(rebuildable_ignored(&path), "{path}: a build's, there");
                }
                assert!(nodes_own(&tree, &tree.join(&nested), None, 0), "{nested}: a build's, there");
                std::fs::write(tree.join(&nested).join(file), "x").unwrap();
                for path in [format!("{nested}/"), format!("{nested}/{file}"), format!("{nested}/deep/notes.md")] {
                    assert!(!rebuildable_ignored(&path), "{path}");
                }
                assert!(!nodes_own(&tree, &tree.join(&nested), None, 0), "{nested}: the member's");
                for path in [format!("{nested}/node_modules/"), format!("{nested}/dist/"), format!("{nested}/.next/")] {
                    assert!(rebuildable_ignored(&path), "{path}");
                }
            }
            // Of a group at any depth, its files straight in it or further
            // in, whatever the case of their names; a build's where it has
            // none, a tool's own folder in it not looked in.
            for (own, file) in [(".claude/commands", "FIX.MD"), (".gemini/commands", "Fix.Toml"), (".opencode/command", "fix.md"), (".claude/agents", "fix.md"), ("web/.opencode/agent", "fix.Md")] {
                for (group, inner) in [("a/b", ""), ("a/b/c/d", ""), ("one", "sub"), ("one/two", "sub/deeper")] {
                    let nested = format!("{own}/{group}/{name}");
                    let put = |path: String| {
                        let path = tree.join(path);
                        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                        std::fs::write(path, "x").unwrap();
                    };
                    put(format!("{nested}/js/out.js"));
                    put(format!("{nested}/node_modules/kit/README.md"));
                    for path in [format!("{nested}/"), format!("{nested}/js/out.js")] {
                        assert!(rebuildable_ignored(&path), "{path}: a build's, there");
                    }
                    assert!(nodes_own(&tree, &tree.join(&nested), None, 0), "{nested}: a build's, there");
                    let defined = Path::new(&nested).join(inner).join(file).to_str().unwrap().to_owned();
                    put(defined.clone());
                    for path in [format!("{nested}/"), defined, format!("{nested}/js/out.js")] {
                        assert!(!rebuildable_ignored(&path), "{path}");
                    }
                    assert!(!nodes_own(&tree, &tree.join(&nested), None, 0), "{nested}: the member's");
                    assert!(rebuildable_ignored(&format!("{nested}/node_modules/")), "{nested}: a tool's, in it");
                }
            }
            // Never for a name only tools give, nor outside a dot folder.
            for path in [".claude/skills/group/node_modules", ".claude/commands/group/node_modules", &format!("commands/group/{name}"), &format!("skills/group/{name}"), &format!("skills/{name}")] {
                std::fs::create_dir_all(tree.join(path)).unwrap();
                std::fs::write(tree.join(path).join("SKILL.md"), "x").unwrap();
                assert!(rebuildable_ignored(&format!("{path}/")), "{path}");
            }
        }
        let _ = std::fs::remove_dir_all(&tree);
        for path in [".claude/skills/kit/dist/", ".claude/skills/build/node_modules/", ".claude/skills/node_modules/", ".claude/skills/__pycache__/", ".claude/build/", "skills/build/", "src/skills/dist/", "dist/.claude/skills/build/", "commands/build/", "src/agents/dist/", ".claude/commands/node_modules/", "dist/.claude/commands/build/"] {
            assert!(rebuildable_ignored(path), "{path}");
        }
        for path in [".env", ".env.local", "data/local.sqlite3", "secrets/", "notes.md", "my-target/", "build.log.pyc/", "", "/"] {
            assert!(!rebuildable_ignored(path), "{path}");
        }
    }

    /// A build's folder is a build's whatever folders the worktree itself is
    /// in: a harness's folder of agents above it makes nothing in it one.
    #[test]
    fn a_harness_folder_above_the_worktree_does_not_count() {
        let top = std::env::temp_dir().join(format!("pill-above-{}", uuid::Uuid::new_v4().simple()));
        let tree = top.join(".data/agents/threads/thr_a/tree");
        std::fs::create_dir_all(tree.join("web/dist")).unwrap();
        std::fs::write(tree.join("web/dist/README.md"), "x").unwrap();
        assert!(rebuildable_ignored(&tree, "web/dist/") && nodes_own(&tree, &tree.join("web"), None, 0));
        let _ = std::fs::remove_dir_all(&top);
    }

    /// What may hold a command and cannot be told is taken to: a link, never
    /// followed (one that leads back to its own folder ends nothing), and a
    /// folder further in than is looked. A missing folder holds none.
    #[cfg(unix)]
    #[test]
    fn a_command_folder_that_cannot_be_looked_through_is_the_members() {
        let tree = std::env::temp_dir().join(format!("pill-definition-{}", uuid::Uuid::new_v4().simple()));
        let at = |group: &str| tree.join(".claude/commands").join(group).join("build");
        for (group, to) in [("round", "."), ("out", "/nonexistent")] {
            std::fs::create_dir_all(at(group).join("sub")).unwrap();
            assert!(!holds_definition(&at(group), 0), "{group}");
            std::os::unix::fs::symlink(to, at(group).join("sub/link")).unwrap();
            assert!(holds_definition(&at(group), 0) && !rebuildable_ignored(&tree, &format!(".claude/commands/{group}/build/")), "{group}");
        }
        let deep = |folders: usize| (0..folders).fold(at(&format!("deep{folders}")), |at, _| at.join("in"));
        for (folders, taken) in [(DEFINITION_DEPTH, false), (DEFINITION_DEPTH + 1, true)] {
            std::fs::create_dir_all(deep(folders)).unwrap();
            assert_eq!(holds_definition(&at(&format!("deep{folders}")), 0), taken, "{folders} folders in");
        }
        assert!(!holds_definition(&at("gone"), 0));
        let _ = std::fs::remove_dir_all(&tree);
    }

    /// What the node put in a worktree for a turn, by its records, is its
    /// own: a skill of the hub's laid out, a project's copied or linked, a
    /// past session placed in the worktree's `.pill`, and a folder of
    /// nothing else. One that only looks like it (a skill of its copied by
    /// hand, mark and all; a note in `.pill`; a `.pill` further in; a link
    /// that climbs out of the node's `skills/`, or into it from a folder no
    /// harness reads), one changed since, and a `.env` linked in, are not.
    #[cfg(unix)]
    #[test]
    fn only_what_the_node_put_in_a_worktree_is_its_own() {
        use crate::harness_tools::tests::{lay_hub_skill, put_project_skill};
        use std::os::unix::fs::symlink;
        let data = std::env::temp_dir().join(format!("pill-nodes-own-{}", uuid::Uuid::new_v4().simple()));
        let (tree, skills) = (data.join("threads/thr_a/tree"), data.join("skills"));
        std::fs::create_dir_all(&tree).unwrap();
        let put = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        };
        // The member's, from before any skill is put there.
        for skill in ["wiki", "copied-kit"] {
            put(data.join("older").join(skill).join(".env"));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        // (Read again each time, as a sweep does.)
        let own = |path: &str| nodes_own(&tree, &tree.join(path), NodesPlaced::of(&tree).as_ref(), 0);
        let laid = lay_hub_skill(&data, "thr_a", &tree, ".claude/skills", "wiki");
        let linked = put_project_skill(&data, "thr_a", &tree, "linked-kit", false);
        assert_eq!(std::fs::read_link(&linked).unwrap(), skills.join("linked-kit"));
        let session = data.join("sessions/thr_a/session.jsonl");
        put(session.clone());
        std::fs::create_dir_all(tree.join(".pill")).unwrap();
        std::fs::hard_link(&session, tree.join(".pill/session.jsonl")).unwrap();
        for path in [".claude/skills/wiki", ".claude", ".agents/skills/linked-kit", ".agents", ".pill/session.jsonl", ".pill"] {
            assert!(own(path), "{path}");
        }
        assert!(!nodes_own(&tree, &laid, None, 0) && !nodes_own(&tree, &linked, None, 0), "no records known: nothing is the node's");

        // Links: broken, but to the node's entry, is the node's still. One
        // to elsewhere, one that climbs out of `skills/` (whether or not
        // anything is there), and one to an entry of another name are not;
        // nor is one in a folder no harness reads skills from.
        put(data.join("outside/SKILL.md"));
        put(data.join("elsewhere/.env"));
        for (at, to, nodes) in [
            (".claude/skills/gone", skills.join("gone"), true),
            (".claude/skills/kit", data.join("outside"), false),
            (".claude/skills/outside", skills.join("../outside"), false),
            (".claude/skills/missing", skills.join("../missing"), false),
            (".claude/skills/gone-too", skills.join("gone-too/../../missing"), false),
            (".claude/skills/alias", skills.join("linked-kit"), false),
            ("foo/skills/linked-kit", skills.join("linked-kit"), false),
            (".env", data.join("elsewhere/.env"), false),
        ] {
            let at_path = tree.join(at);
            std::fs::create_dir_all(at_path.parent().unwrap()).unwrap();
            symlink(&to, &at_path).unwrap();
            assert_eq!(own(at), nodes, "{at} -> {}", to.display());
            std::fs::remove_file(&at_path).unwrap();
        }

        // A project's skill copied: the node's while it is as it was.
        let copied = put_project_skill(&data, "thr_a", &tree, "copied-kit", true);
        assert!(own(".agents/skills/copied-kit"));

        // Copied by hand, mark and all: the member's.
        for (from, to) in [(&laid, ".claude/skills/mine"), (&copied, ".agents/skills/mine")] {
            assert!(std::process::Command::new("cp").arg("-R").arg(from).arg(tree.join(to)).status().unwrap().success());
            assert!(!own(to), "{to}");
            std::fs::remove_dir_all(tree.join(to)).unwrap();
        }
        assert!(own(".claude"), "with it gone, nothing else in it");

        // Past the clock the node's marks were written by.
        std::thread::sleep(std::time::Duration::from_millis(20));
        // A file or a link added in one, or one of its files written.
        for (skill, name) in [(&laid, ".claude/skills/wiki"), (&copied, ".agents/skills/copied-kit")] {
            put(skill.join("deep/.env"));
            assert!(!own(name), "{name}: a file added");
            std::fs::remove_dir_all(skill.join("deep")).unwrap();
            symlink(data.join("elsewhere/.env"), skill.join(".env")).unwrap();
            assert!(!own(name), "{name}: a link added");
            std::fs::remove_file(skill.join(".env")).unwrap();
            put(skill.join("__pycache__/run.cpython-313.pyc"));
            assert!(own(name), "{name}: what a tool leaves is no one's");
            // A folder older than the skill moved in: its files keep their
            // times, and only its own time changed tells.
            std::fs::rename(data.join("older").join(skill.file_name().unwrap()), skill.join("moved")).unwrap();
            assert!(!own(name), "{name}: a folder moved in");
            // Then a tool left something in it, which sets both its times:
            // told where the disk says when the skill's folder was made.
            put(skill.join("moved/__pycache__/run.cpython-313.pyc"));
            if skill.metadata().unwrap().created().is_ok() {
                assert!(!own(name), "{name}: a folder moved in, then used");
            }
            std::fs::remove_dir_all(skill.join("moved")).unwrap();
            assert!(own(name), "{name}: as it was");
            std::fs::write(skill.join("SKILL.md"), "mine now").unwrap();
            assert!(!own(name), "{name}: changed");
        }

        // The member's own skill, named as a build's folder; one of the
        // hub's of that name is the node's still.
        std::fs::remove_dir_all(tree.join(".claude")).unwrap();
        lay_hub_skill(&data, "thr_a", &tree, ".claude/skills", "dist");
        assert!(own(".claude/skills/dist") && own(".claude"));
        put(tree.join(".claude/skills/build/SKILL.md"));
        assert!(!own(".claude/skills/build") && !own(".claude"));
        std::fs::remove_dir_all(tree.join(".claude/skills/build")).unwrap();
        put(tree.join(".claude/build/out.js"));
        assert!(own(".claude"), "a build's folder anywhere else");
        // So are its commands and agents, and a skill in a group of them; what
        // a build left in one is not.
        for theirs in [".claude/commands/build/ship.md", ".claude/agents/dist/reviewer.md", ".claude/skills/group/target/SKILL.md"] {
            put(tree.join(theirs));
            let folder = Path::new(theirs).parent().unwrap().to_str().unwrap();
            assert!(!own(folder) && !own(".claude"), "{theirs}");
            std::fs::remove_dir_all(tree.join(folder)).unwrap();
        }
        for left in [".claude/commands/node_modules/x.js", ".claude/skills/group/target/app.js", ".claude/commands/build/__pycache__/x.pyc"] {
            put(tree.join(left));
            assert!(own(".claude"), "{left}");
        }

        // `.pill`: what the node placed alone, and only the worktree's own.
        put(tree.join(".pill/notes.md"));
        assert!(!own(".pill/notes.md") && !own(".pill") && own(".pill/session.jsonl"));
        std::fs::remove_file(tree.join(".pill/notes.md")).unwrap();
        put(tree.join(".pill/build/plan.md"));
        assert!(!own(".pill"), "a folder in it, whatever its name");
        std::fs::remove_dir_all(tree.join(".pill/build")).unwrap();
        std::fs::create_dir_all(tree.join("sub/.pill")).unwrap();
        std::fs::hard_link(&session, tree.join("sub/.pill/session.jsonl")).unwrap();
        assert!(!own("sub/.pill"), "further in");
        // Written anew at the same name: no longer the file placed.
        std::fs::remove_file(tree.join(".pill/session.jsonl")).unwrap();
        put(tree.join(".pill/session.jsonl"));
        assert!(!own(".pill"));
        std::fs::remove_file(tree.join(".pill/session.jsonl")).unwrap();
        symlink(&session, tree.join(".pill/session.jsonl")).unwrap();
        assert!(own(".pill"), "placed as a link, where it cannot be the same file");

        // One file of the member's beside the node's, and the folder is not.
        put(tree.join(".pi/settings.json"));
        assert!(!own(".pi") && !own("nothing"));
        let _ = std::fs::remove_dir_all(&data);
    }
    use pill_proto::wire::at;

    /// A removed thread's worktree whose `.git` names nothing, with folders in one
    /// another past what a call for each could take: what ran in it may leave that.
    #[test]
    fn a_very_deep_leftover_worktree_goes_with_its_thread() {
        let root = std::env::temp_dir().join(format!("pill-git-deep-{}", uuid::Uuid::new_v4().simple()));
        let tree = root.join("tree");
        crate::test_files::very_deep(&tree.join("in"));
        std::fs::write(tree.join(".git"), "nothing\n").unwrap();
        // (On this runtime's own threads for the disk, whose stack is a worker's.)
        let at = tree.clone();
        let removed = crate::test_files::on_a_workers_stack(move || tokio::runtime::Builder::new_current_thread().thread_stack_size(2 * 1024 * 1024).enable_all().build().unwrap().block_on(remove_worktree(&at, "pill/thr_x")));
        assert_eq!(removed, Ok(()));
        assert!(!tree.exists() && root.exists());
        std::fs::remove_dir(&root).unwrap();
    }

    /// Nothing there is no error; what cannot be looked at is one, not said to
    /// be gone.
    #[cfg(unix)]
    #[test]
    fn a_path_that_cannot_be_looked_at_is_not_taken_as_gone() {
        let root = std::env::temp_dir().join(format!("pill-git-unseen-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&root).unwrap();
        assert_eq!(remove_path(&root.join("none")), Ok(()));
        assert_eq!(remove_path(&root.join("none/nor/this")), Ok(()));
        // (A loop on the way: an error for root too, whom no mode holds.)
        std::os::unix::fs::symlink("loop", root.join("loop")).unwrap();
        assert!(root.join("loop/tree").symlink_metadata().is_err());
        assert!(remove_path(&root.join("loop/tree")).is_err());
        assert_eq!(pinned_common(&root.join("tree")), Ok(None));
        assert!(pinned_common(&root.join("loop/tree")).is_err(), "what cannot be looked at was taken for none noted");
        assert_eq!(remove_path(&root.join("loop")), Ok(()), "the link itself goes");
        std::fs::remove_dir(&root).unwrap();
    }

    /// A junction where a removed thread's worktree was goes itself: git is
    /// never asked of the worktree it leads to, which stays, work and all.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_junction_in_a_worktrees_place_goes_and_the_one_it_leads_to_stays() {
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-git-junction-{}", uuid::Uuid::new_v4().simple()));
        let (repo, theirs) = (root.join("repo"), root.join("theirs"));
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0 && git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        assert!(git_in(&repo, &["worktree", "add", "-q", "-b", "pill/thr_x", theirs.to_str().unwrap()]).0);
        std::fs::write(theirs.join("work.txt"), "not committed").unwrap();
        let at = root.join("tree");
        let junction = || {
            let made = std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(&at).arg(&theirs).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        let kept = || {
            assert!(at.symlink_metadata().is_err(), "the junction is gone");
            assert_eq!(std::fs::read_to_string(theirs.join("work.txt")).unwrap(), "not committed");
            assert!(theirs.join(".git").is_file() && git_in(&repo, &["rev-parse", "--verify", "--quiet", "refs/heads/pill/thr_x"]).0);
        };
        junction();
        remove_worktree(&at, "pill/thr_x").await.unwrap();
        kept();
        let common = repo.join(".git");
        junction();
        cleanup_worktree_at(&real, &repo, &at, &common, None, WORKTREE_WAIT).await.unwrap();
        kept();
        // Nor where git's records, looked for through it, name that one.
        junction();
        let recorded = registered(&common, &at).await.unwrap();
        assert_eq!(recorded.as_ref().map(Vec::len), Some(1), "{recorded:?}");
        cleanup_worktree_at(&real, &repo, &at, &common, recorded, WORKTREE_WAIT).await.unwrap();
        kept();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_remote_is_reported_without_credentials_and_by_its_host() {
        let config = "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = https://someone:hunter2@forge.invalid/a/app.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";
        let remote = origin_of(config).unwrap();
        assert_eq!(remote, "https://forge.invalid/a/app.git");
        assert_eq!(host_of(&remote).as_deref(), Some("forge.invalid"));
        assert_eq!(host_of("git@forge.invalid:a/app.git").as_deref(), Some("forge.invalid"));
        assert_eq!(host_of("ssh://git@forge.invalid:2222/a/app.git").as_deref(), Some("forge.invalid"));
    }

    /// A folder in no checkout is told apart from one in a checkout, and
    /// from one that is not there.
    #[tokio::test]
    async fn a_folder_in_no_checkout_is_no_error() {
        if find("git", &[]).is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-in-checkout-{}", uuid::Uuid::new_v4()));
        let plain = root.join("plain");
        let repo = root.join("repo");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        // The temp folder itself may sit in a checkout on some machine:
        // only then is "no checkout" not what a plain folder reads as.
        let git = find("git", &[]).unwrap();
        let (inside, _, _) = run(&git, &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()], Some(&root)).await.unwrap();
        if !inside {
            assert_eq!(in_checkout(&plain).await, Ok(false));
        }
        let (ok, _, err) = run(&git, &["init".to_owned(), "-q".to_owned()], Some(&repo)).await.unwrap();
        assert!(ok, "{err}");
        assert_eq!(in_checkout(&repo).await, Ok(true));
        assert_eq!(in_checkout(&repo.join("sub")).await, Ok(true), "a folder under a checkout is in it");
        assert_eq!(in_checkout(&repo.join(".git")).await, Ok(false), "inside `.git` is no working tree");
        // Told from the disk alone only where there is surely none: never in
        // a checkout, under one, inside its `.git`, in a worktree (whose
        // `.git` is a file), in a bare repository, or through a link to one.
        if !inside {
            assert!(surely_no_repository(&plain), "git is not asked of a plain folder");
        }
        let (tree, bare) = (root.join("tree"), root.join("bare.git"));
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), "gitdir: elsewhere\n").unwrap();
        let (ok, _, err) = run(&git, &["init".to_owned(), "-q".to_owned(), "--bare".to_owned(), bare.to_string_lossy().into_owned()], Some(&root)).await.unwrap();
        assert!(ok, "{err}");
        for at in [repo.clone(), repo.join("sub"), repo.join(".git"), tree, bare.clone(), bare.join("refs"), plain.join("gone")] {
            assert!(!surely_no_repository(&at), "{}", at.display());
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(repo.join("sub"), plain.join("linked")).unwrap();
            assert!(!surely_no_repository(&plain.join("linked")));
            assert_eq!(in_checkout(&plain.join("linked")).await, Ok(true));
        }
        let refused = in_checkout(&plain.join("gone")).await.unwrap_err();
        assert!(refused.contains("is not a folder on this machine"), "{refused}");
        assert!(not_a_repository("fatal: not a git repository (or any of the parent directories): .git"));
        assert!(!not_a_repository("fatal: detected dubious ownership in repository"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A `.git` file that leads to a repository not there (its volume not
    /// mounted, say), or to one that cannot be read, is an error, never "in no
    /// checkout": a rewind would leave the files as they are and not say so, and
    /// a removed thread's checkpoints there would be taken for gone. It is told
    /// before git is run, so whichever words git has for it (2.56 has others) are
    /// not what is read. Git's own are, of a folder that only looks like one. A
    /// repository that is there but damaged is an error too, in git's words.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_git_file_whose_repository_is_not_there_is_an_error() {
        use crate::checkpoints::{Opened, Repo};
        use std::os::unix::fs::PermissionsExt;
        let Some(git) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-git-file-{}", uuid::Uuid::new_v4()));
        let told = async |at: &Path, name: &str| {
            let why = in_checkout(at).await.expect_err(name);
            assert!(!why.contains("fatal:"), "{name}: git was run: {why}");
            assert!(matches!(Repo::probe(at).await, Opened::Failed(_)), "{name}");
            why
        };
        let tree = |name: &str, led: &Path| {
            let at = root.join(name);
            std::fs::create_dir_all(at.join("sub")).unwrap();
            std::fs::write(at.join(".git"), format!("gitdir: {}\n", led.display())).unwrap();
            at
        };
        let gone = tree("gone", &root.join("nowhere/.git/worktrees/gone"));
        for at in [gone.clone(), gone.join("sub"), tree("relative", Path::new("../nowhere/repo"))] {
            let why = told(&at, "gone").await;
            assert!(why.contains("nowhere") && why.contains("No such file"), "{why}");
        }

        // Git is asked of these, and says there is none.
        let (inside, _, _) = run(&git, &["rev-parse".to_owned()], Some(&root)).await.unwrap();
        let (empty, stray) = (root.join("empty"), root.join("stray"));
        std::fs::create_dir_all(empty.join(".git")).unwrap();
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(stray.join("HEAD"), "no repository's\n").unwrap();
        for at in [empty, stray] {
            assert!(!surely_no_repository(&at), "{}", at.display());
            if !inside {
                assert_eq!(in_checkout(&at).await, Ok(false), "{}", at.display());
                assert!(matches!(Repo::probe(&at).await, Opened::NotGit), "{}", at.display());
            }
        }

        // A repository whose `HEAD` says nothing git can read: a linked
        // worktree's, and a checkout's own.
        let (main, linked) = (root.join("main"), root.join("linked"));
        std::fs::create_dir_all(&main).unwrap();
        let linked_at = linked.to_string_lossy().into_owned();
        for args in [&["init", "-q"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgSign=false", "commit", "-q", "--allow-empty", "-m", "one"], &["worktree", "add", "-q", "--detach", &linked_at]] {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            let (ok, _, err) = run(&git, &args, Some(&main)).await.unwrap();
            assert!(ok, "{args:?}: {err}");
        }
        for (at, git_dir) in [(&linked, main.join(".git/worktrees/linked")), (&main, main.join(".git"))] {
            std::fs::create_dir_all(at.join("sub")).unwrap();
            assert_eq!(in_checkout(at).await, Ok(true), "{}", at.display());
            let head = git_dir.join("HEAD");
            let was = std::fs::read(&head).unwrap();
            for damaged in [&b""[..], &[0; 41], b"no commit's\n"] {
                std::fs::write(&head, damaged).unwrap();
                for at in [at.clone(), at.join("sub")] {
                    let why = in_checkout(&at).await.expect_err("damaged");
                    assert!(not_a_repository(&why) && why.contains(&*git_dir.to_string_lossy()), "{damaged:?}: {why}");
                    assert!(matches!(Repo::probe(&at).await, Opened::Failed(_)), "{damaged:?}: {}", at.display());
                    let shown = crate::checkpoints::preview_at(Some(&at), "thr_damaged", 1, &Default::default()).await;
                    assert!(shown.is_err(), "{damaged:?}: a rewind's preview says so: {shown:?}");
                }
            }
            std::fs::write(&head, was).unwrap();
            assert_eq!(in_checkout(at).await, Ok(true), "{}", at.display());
        }

        // One whose `.git` folder has lost a part of it is told before git is
        // run: git would look further up, and say there is none.
        if !inside {
            for lost in ["HEAD", "objects", "refs"] {
                let (part, aside) = (main.join(".git").join(lost), root.join("aside"));
                std::fs::rename(&part, &aside).unwrap();
                for at in [main.clone(), main.join("sub")] {
                    let why = told(&at, lost).await;
                    assert!(why.contains(&format!("its `{lost}` is missing")), "{why}");
                    let shown = crate::checkpoints::preview_at(Some(&at), "thr_damaged", 1, &Default::default()).await;
                    assert!(shown.is_err(), "{lost}: a rewind's preview says so: {shown:?}");
                }
                std::fs::rename(&aside, &part).unwrap();
            }
            assert_eq!(in_checkout(&main).await, Ok(true));
        }

        let real = root.join("volume/repo");
        std::fs::create_dir_all(&real).unwrap();
        let (ok, _, err) = run(&git, &["init".to_owned(), "-q".to_owned(), "--bare".to_owned()], Some(&real)).await.unwrap();
        assert!(ok, "{err}");
        for name in ["the file", "the repository", "the folder it is in"] {
            let at = tree(name, &real);
            let shut = match name {
                "the file" => at.join(".git"),
                "the repository" => real.clone(),
                _ => root.join("volume"),
            };
            let was = shut.metadata().unwrap().permissions();
            std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
            // (Root may read any.)
            let any = if name == "the file" { std::fs::read(&shut).is_ok() } else { shut.join(".").read_dir().is_ok() };
            if any {
                eprintln!("SKIPPED: this user may read any file ({name})");
            } else {
                let why = told(&at, name).await;
                // (Linux opens a folder this user may not look into, and finds
                // no repository in it: the error names it, not why.)
                let named = name == "the repository" && why.contains("not a git repository: ") && why.contains("volume/repo");
                assert!(named || why.contains("Permission denied"), "{name}: {why}");
            }
            std::fs::set_permissions(&shut, was).unwrap();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What a repository's remote or a pull request says is never read as an
    /// option of the forge's tool, which is not run for it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_forges_tool_is_never_given_an_option_by_a_host_or_a_repository() {
        use pill_proto::wire::{ForgeCall, ForgeCli};
        let root = std::env::temp_dir().join(format!("pill-forge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let (tool, ran) = (root.join("forge"), root.join("ran"));
        crate::test_files::write_executable(&tool, format!("#!/bin/sh\ntouch '{}'\nprintf '{{\"title\":\"%s\"}}' \"$2\"", ran.display()));
        let call = ForgeCall { args: vec!["view".into(), "{host}/{slug}#{pr}".into()], fields: [("title".to_owned(), "title".to_owned())].into(), ..ForgeCall::default() };
        let order = ForgeOrder {
            id: "f".into(),
            cli: ForgeCli { cli: tool.to_string_lossy().into_owned(), calls: [("pr".to_owned(), call)].into(), ..ForgeCli::default() },
            call: "pr".into(),
            repo: root.to_string_lossy().into_owned(),
            pr: "7".into(),
            host: Some("forge.invalid:3000".into()),
            slug: Some("someone/my-app".into()),
        };
        let bad: [fn(&mut ForgeOrder); 8] = [
            |order| order.host = Some("--hostname=evil.invalid".into()),
            |order| order.host = Some(" -h".into()),
            |order| order.host = Some("forge.invalid\n--repo".into()),
            |order| order.slug = Some("--web".into()),
            |order| order.slug = Some("someone/app\0".into()),
            |order| order.slug = Some("someone/\u{1b}[2J".into()),
            |order| order.pr = "--web".into(),
            |order| order.repo = "-x".into(),
        ];
        for (n, spoil) in bad.into_iter().enumerate() {
            let mut spoilt = order.clone();
            spoil(&mut spoilt);
            let said = forge_call(&spoilt).await;
            assert!(said.error.is_some_and(|why| why.contains("was not asked")) && said.items.is_empty(), "{n}");
            assert!(!ran.exists(), "{n}: the tool was run");
        }
        let said = forge_call(&order).await;
        assert_eq!(said.error, None);
        assert_eq!(said.items[0]["title"], "forge.invalid:3000/someone/my-app#7");
        assert!(ran.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Git, run as the tests run it: someone, with no signing.
    fn git_in(dir: &Path, args: &[&str]) -> (bool, String) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=Someone", "-c", "user.email=someone@forge.invalid", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    /// A path in single quotes, for `sh`: nothing in it is read as shell.
    #[cfg(unix)]
    fn quoted(path: &Path) -> String {
        format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
    }

    /// Whether a process is running (not gone, and not a zombie waiting to
    /// be reaped).
    #[cfg(unix)]
    fn alive(pid: &str) -> bool {
        if Path::new("/proc/self/stat").exists() {
            return std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X'])));
        }
        std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().is_ok_and(|out| {
            let stat = String::from_utf8_lossy(&out.stdout);
            let stat = stat.trim();
            !stat.is_empty() && !stat.starts_with('Z')
        })
    }

    /// A git that makes the worktree it is asked for, leaves it as git
    /// leaves one it was cut off making (locked `initializing`, no index),
    /// then never answers; every other command is git's own.
    #[cfg(unix)]
    fn hanging_git(dir: &Path, real: &Path, at: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        // Its `sleep` is a child of the script, not the script itself: what
        // a timeout ends must be the whole group, not only the command.
        let body = format!(
            r#"#!/bin/sh
REAL={real}
AT={at}
PIDS={pids}
if [ "$1" = "worktree" ] && [ "$2" = "add" ]; then
  "$REAL" "$@" >/dev/null 2>&1
  gd=$(sed -n 's/^gitdir: //p' "$AT/.git")
  [ -n "$gd" ] && printf 'initializing\n' > "$gd/locked" && rm -f "$gd/index"
  sleep 60 &
  echo $! > "$PIDS"
  wait
  exit 0
fi
exec "$REAL" "$@"
"#,
            real = quoted(real),
            at = quoted(at),
            pids = quoted(&path.with_extension("pid")),
        );
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Another test's child may hold the file open for writing a moment
        // after it forks: run it once it can be run.
        for _ in 0..100 {
            match std::process::Command::new(&path).arg("--version").output() {
                Err(err) if err.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
                _ => break,
            }
        }
        path
    }

    /// `git worktree add` that does not answer in its wait is said to, with
    /// that wait; what it left (the folder, git's locked record of it, a
    /// branch this call made) is cleared, and a branch that was there
    /// before stays.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worktree_cut_off_by_its_wait_is_cleared_and_a_branch_made_for_it_goes() {
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-worktree-wait-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
        std::fs::write(repo.join("page.ts"), "old\n").unwrap();
        assert!(git_in(&repo, &["add", "."]).0);
        assert!(git_in(&repo, &["commit", "-q", "-m", "first"]).0);
        let wait = Duration::from_secs(5);
        let branch_there = |name: &str| git_in(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).0;
        let admin_for = |at: &Path| {
            let admin = repo.join(".git/worktrees");
            std::fs::read_dir(&admin).map(|entries| entries.flatten().any(|entry| std::fs::read_to_string(entry.path().join("gitdir")).is_ok_and(|named| resolved(Path::new(named.trim())) == resolved(&at.join(".git"))))).unwrap_or(false)
        };

        // A new branch: made for this worktree, so it goes with it.
        let at = root.join("threads/thr_new/tree");
        let fake = hanging_git(&root, &real, &at, "hanging-git-new");
        let why = worktree_for_with(&fake, &repo, &at, "pill/thr_new", wait).await.unwrap_err();
        assert!(why.contains("did not answer in 5 s"), "the wait it was given: {why}");
        assert!(at.symlink_metadata().is_err(), "the half-made worktree stays");
        assert!(!admin_for(&at), "git's locked record of it stays");
        assert!(!branch_there("pill/thr_new"), "the branch made for it stays");
        // What the command started was ended with it.
        let pid = std::fs::read_to_string(root.join("hanging-git-new.pid")).unwrap();
        let pid = pid.trim();
        let ended = (0..100).any(|_| {
            let gone = !alive(pid);
            if !gone {
                std::thread::sleep(Duration::from_millis(20));
            }
            gone
        });
        assert!(ended, "the command's child {pid} still runs after its timeout");

        // A branch that was there before: kept, with its work.
        assert!(git_in(&repo, &["branch", "pill/thr_kept"]).0);
        let at = root.join("threads/thr_kept/tree");
        let fake = hanging_git(&root, &real, &at, "hanging-git-kept");
        let why = worktree_for_with(&fake, &repo, &at, "pill/thr_kept", wait).await.unwrap_err();
        assert!(why.contains("did not answer in 5 s"), "{why}");
        assert!(at.symlink_metadata().is_err() && !admin_for(&at), "the half-made worktree stays");
        assert!(branch_there("pill/thr_kept"), "a branch that was there before is taken");

        // And with git answering, the worktree is made on it after all.
        let tree = worktree_for_with(&real, &repo, &at, "pill/thr_kept", wait).await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A command whose caller stops waiting (its future dropped, as a
    /// thread that is stopped drops it) is ended with all it started, its
    /// group killed before its leader goes; one that answers keeps what it
    /// said.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_whose_caller_stops_waiting_is_ended_with_its_group() {
        let root = std::env::temp_dir().join(format!("pill-run-dropped-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let pids = root.join("pids");
        let sh = Path::new("/bin/sh");
        let script = format!("sleep 60 & echo \"$$ $!\" > {}; wait", quoted(&pids));
        let args = [String::from("-c"), script];
        let cut = tokio::time::timeout(Duration::from_secs(2), run_env_timeout(sh, &args, None, &[], Duration::from_secs(30))).await;
        assert!(cut.is_err(), "its caller stopped waiting first");
        let said = std::fs::read_to_string(&pids).unwrap();
        let ended = (0..250).any(|_| {
            let gone = said.split_whitespace().all(|pid| !alive(pid));
            if !gone {
                std::thread::sleep(Duration::from_millis(20));
            }
            gone
        });
        assert!(ended, "the command {said:?} or its child still runs after its caller stopped waiting");

        // Answered: what it wrote out and to err, all of it.
        let args = [String::from("-c"), String::from("i=0; while [ $i -lt 20000 ]; do echo line $i; i=$((i+1)); done; echo oops >&2; exit 3")];
        let (ok, out, err) = run_env_timeout(sh, &args, None, &[], Duration::from_secs(30)).await.unwrap();
        assert!(!ok);
        assert_eq!((out.lines().count(), out.lines().last()), (20000, Some("line 19999")));
        assert_eq!(err, "oops\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A caller that stops waiting ends what reads the command's pipes too:
    /// a child that left its group (`setsid`) and still writes to them is
    /// never read for, so its writes fail and it ends.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_caller_that_stops_waiting_ends_what_reads_the_pipes() {
        let Some(setsid) = find("setsid", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-run-reads-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let pid = root.join("pid");
        let sh = Path::new("/bin/sh");
        // Out of its group, writing to the command's out until no one reads.
        let left = format!("echo $$ > {}; while echo x; do sleep 0.05; done", quoted(&pid));
        let script = format!("{} /bin/sh -c {} & sleep 60", quoted(&setsid), quoted(Path::new(&left)));
        let args = [String::from("-c"), script];
        let cut = tokio::time::timeout(Duration::from_secs(2), run_env_timeout(sh, &args, None, &[], Duration::from_secs(30))).await;
        assert!(cut.is_err(), "its caller stopped waiting first");
        let said = std::fs::read_to_string(&pid).unwrap();
        let said = said.trim();
        let mut ended = false;
        for _ in 0..250 {
            if !alive(said) {
                ended = true;
                break;
            }
            // The runtime's own sleep: what was aborted is dropped meanwhile.
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if !ended {
            let _ = std::process::Command::new("kill").arg("-9").arg(said).status();
        }
        assert!(ended, "the child {said} that left the group still has its pipes read");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A repository made with `git init` and no commit yet (its `HEAD`
    /// unborn) has nothing to make a worktree from: the thread shares the
    /// folder, nothing of a worktree left behind, rather than fail with
    /// git's `invalid reference: HEAD`. Once it has a commit, the worktree
    /// is made. A `HEAD` that is broken is no new repository: git's error
    /// is said.
    #[tokio::test]
    async fn a_repository_with_no_commit_yet_shares_its_folder_until_it_has_one() {
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-worktree-unborn-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
        std::fs::write(repo.join("sub/page.ts"), "old\n").unwrap();
        let wait = Duration::from_secs(30);
        let branch_there = |name: &str| git_in(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).0;

        let at = root.join("threads/thr_unborn/tree");
        assert_eq!(worktree_for_with(&real, &repo, &at, "pill/thr_unborn", wait).await, Ok(None), "no commit yet: the folder is shared");
        assert_eq!(worktree_for_with(&real, &repo.join("sub"), &at, "pill/thr_unborn", wait).await, Ok(None), "and a folder inside it too");
        assert!(at.symlink_metadata().is_err(), "no worktree folder left");
        assert!(!branch_there("pill/thr_unborn"), "no branch made");
        assert!(std::fs::read_dir(repo.join(".git/worktrees")).map(|mut entries| entries.next().is_none()).unwrap_or(true), "git keeps no record of one");

        // Its first commit: the worktree is made from it.
        assert!(git_in(&repo, &["add", "."]).0);
        assert!(git_in(&repo, &["commit", "-q", "-m", "first"]).0);
        let tree = worktree_for_with(&real, &repo.join("sub"), &at, "pill/thr_unborn", wait).await.unwrap().expect("a worktree once there is a commit");
        assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n");
        assert!(branch_there("pill/thr_unborn"));

        // `HEAD` unborn again (an orphan branch checked out), but the
        // thread's branch is already there: the worktree is made on it,
        // with its work, rather than the folder shared.
        assert!(git_in(&repo, &["branch", "pill/thr_kept"]).0);
        assert!(git_in(&repo, &["checkout", "-q", "--orphan", "fresh"]).0);
        assert!(unborn_head(&real, &repo).await.unwrap(), "an orphan branch checked out is unborn");
        let at = root.join("threads/thr_kept/tree");
        let tree = worktree_for_with(&real, &repo.join("sub"), &at, "pill/thr_kept", wait).await.unwrap().expect("a worktree on the branch that was there");
        assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n");
        // A thread with no branch yet still shares the folder.
        let at = root.join("threads/thr_fresh/tree");
        assert_eq!(worktree_for_with(&real, &repo, &at, "pill/thr_fresh", wait).await, Ok(None), "unborn and no branch: shared");
        assert!(!branch_there("pill/thr_fresh"));

        // A `HEAD` that names a branch whose ref is broken (not a commit
        // id): it resolves to nothing, yet `symbolic-ref` names no branch
        // either. Broken, not new: git's own error is said.
        let broken = root.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        assert!(git_in(&broken, &["init", "-q", "-b", "main"]).0);
        std::fs::write(broken.join("page.ts"), "old\n").unwrap();
        assert!(git_in(&broken, &["add", "."]).0);
        assert!(git_in(&broken, &["commit", "-q", "-m", "first"]).0);
        assert!(!unborn_head(&real, &broken).await.unwrap(), "a repository with a commit is not new");
        let (_, sha) = git_in(&broken, &["rev-parse", "HEAD"]);
        std::fs::write(broken.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(broken.join(".git/refs/heads/main"), "garbage\n").unwrap();
        assert!(!git_in(&broken, &["rev-parse", "--verify", "--quiet", "HEAD"]).0, "HEAD resolves to nothing");
        assert!(!git_in(&broken, &["symbolic-ref", "--quiet", "HEAD"]).0, "and names no branch");
        assert_eq!(unborn_head(&real, &broken).await, Ok(false), "a HEAD on a broken ref is not taken for new");
        let at = root.join("threads/thr_broken/tree");
        assert!(worktree_for_with(&real, &broken, &at, "pill/thr_broken", wait).await.is_err(), "git's own error is said");

        // Detached on a well-formed commit id that is not there: `HEAD`
        // still resolves (to that id), so it is not new either, and git's
        // error is said.
        std::fs::write(broken.join(".git/HEAD"), format!("{}\n", "0".repeat(sha.trim().len()))).unwrap();
        assert_eq!(unborn_head(&real, &broken).await, Ok(false), "a detached HEAD on a missing commit is not taken for new");
        let at = root.join("threads/thr_detached/tree");
        assert!(worktree_for_with(&real, &broken, &at, "pill/thr_detached", wait).await.is_err(), "git's own error is said");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A git whose `worktree add` makes the worktree whole, then fails (as
    /// a `post-checkout` hook that fails makes it); every other command is
    /// git's own.
    #[cfg(unix)]
    fn failing_after_git(dir: &Path, real: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        let body = format!(
            r#"#!/bin/sh
"{real}" "$@"
status=$?
if [ "$1" = "worktree" ] && [ "$2" = "add" ]; then
  echo "error: the post-checkout hook failed" >&2
  exit 1
fi
exit $status
"#,
            real = real.display(),
        );
        std::fs::write(&path, body).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        for _ in 0..100 {
            match std::process::Command::new(&path).arg("--version").output() {
                Err(err) if err.raw_os_error() == Some(26) => std::thread::sleep(Duration::from_millis(20)),
                _ => break,
            }
        }
        path
    }

    /// A worktree's git folder is vouched for while the node's note, git's own
    /// record, the worktree's `.git` and the pin, where there is one, all name
    /// one repository.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worktrees_git_folder_is_vouched_for_only_where_every_record_agrees() {
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-worktree-vouch-{}", uuid::Uuid::new_v4()));
        let (repo, other) = (root.join("repo"), root.join("other"));
        for repo in [&repo, &other] {
            std::fs::create_dir_all(repo).unwrap();
            assert!(git_in(repo, &["init", "-q", "-b", "main"]).0);
            assert!(git_in(repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        }
        let common = repo.join(".git").canonicalize().unwrap();
        let wait = Duration::from_secs(30);
        let at = root.join("threads/thr_a/tree");
        worktree_for_with(&real, &repo, &at, "pill/thr_a", wait).await.unwrap().unwrap();
        let beside = root.join("threads/thr_b/tree");
        worktree_for_with(&real, &repo, &beside, "pill/thr_b", wait).await.unwrap().unwrap();
        let theirs = root.join("threads/thr_c/tree");
        worktree_for_with(&real, &other, &theirs, "pill/thr_c", wait).await.unwrap().unwrap();
        assert_eq!(vouched_common(&at, &repo), Some(common.clone()));
        // Noted as made from another worktree of the repository: the same one.
        assert_eq!(vouched_common(&at, &beside), Some(common.clone()));

        assert_eq!(vouched_common(&at, &other), None, "made from another repository, the node says");
        assert_eq!(vouched_common(&at, &root), None, "made from no repository");
        assert_eq!(vouched_common(&repo, &repo), None, "a checkout, not a worktree");
        std::fs::create_dir(at.join("sub")).unwrap();
        assert_eq!(vouched_common(&at.join("sub"), &repo), None, "a folder in one");
        let link = root.join("link");
        std::os::unix::fs::symlink(&at, &link).unwrap();
        assert_eq!(vouched_common(&link, &repo), None, "a link to one");
        assert_eq!(vouched_common(&root.join("gone"), &repo), None, "nothing there");
        // Its `.git` pointed at another worktree's record, of its own
        // repository and of another, and at a repository whole.
        let dot_git = std::fs::read(at.join(".git")).unwrap();
        for (led, repo) in [(beside.join(".git"), &repo), (theirs.join(".git"), &other)] {
            std::fs::write(at.join(".git"), std::fs::read(led).unwrap()).unwrap();
            assert_eq!(vouched_common(&at, repo), None);
        }
        std::fs::write(at.join(".git"), format!("gitdir: {}\n", other.join(".git").display())).unwrap();
        assert_eq!(vouched_common(&at, &other), None);
        std::fs::write(at.join(".git"), dot_git).unwrap();
        assert_eq!(vouched_common(&at, &repo), Some(common.clone()));
        // Its pin saying another, or nothing.
        for pin in [format!("{}\n", other.join(".git").display()), String::new()] {
            std::fs::write(worktree_common_pin(&at), pin).unwrap();
            assert_eq!(vouched_common(&at, &repo), None);
        }
        // No pin: the node's note is held to all the same.
        std::fs::remove_file(worktree_common_pin(&at)).unwrap();
        assert_eq!(vouched_common(&at, &repo), Some(common.clone()));
        assert_eq!(vouched_common(&at, &other), None, "no pin, and made from another repository, the node says");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The git folder a worktree was made from is pinned beside it on each
    /// way a worktree is given: made now; made before and whole (a pin
    /// gone since is written again, and a link put in its place is
    /// replaced, never written through); and made whole by a git that then
    /// failed after it (a `post-checkout` hook).
    #[cfg(unix)]
    #[tokio::test]
    async fn the_git_folder_a_worktree_was_made_from_is_pinned_on_every_way_it_is_given() {
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-worktree-pin-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
        std::fs::write(repo.join("page.ts"), "old\n").unwrap();
        assert!(git_in(&repo, &["add", "."]).0);
        assert!(git_in(&repo, &["commit", "-q", "-m", "first"]).0);
        let (ok, said, _) = run(&real, &["rev-parse".to_owned(), "--path-format=absolute".to_owned(), "--git-common-dir".to_owned()], Some(&repo)).await.unwrap();
        assert!(ok);
        let common = said.trim().to_owned();
        let wait = Duration::from_secs(30);
        let pinned = |at: &Path| {
            let pin = worktree_common_pin(at);
            let meta = pin.symlink_metadata().ok()?;
            assert!(meta.is_file(), "a file of its own, never a link: {}", pin.display());
            std::fs::read_to_string(pin).ok().map(|text| text.trim().to_owned())
        };

        // Made now.
        let at = root.join("threads/thr_made/tree");
        worktree_for_with(&real, &repo, &at, "pill/thr_made", wait).await.unwrap().unwrap();
        assert_eq!(pinned(&at).as_deref(), Some(common.as_str()), "made now");

        // Made before and whole: a pin gone since is written again.
        std::fs::remove_file(worktree_common_pin(&at)).unwrap();
        worktree_for_with(&real, &repo, &at, "pill/thr_made", wait).await.unwrap().unwrap();
        assert_eq!(pinned(&at).as_deref(), Some(common.as_str()), "made before, pinned again");
        // A link in the pin's place: replaced, what it led to untouched.
        let elsewhere = root.join("elsewhere.txt");
        std::fs::write(&elsewhere, "not the node's\n").unwrap();
        std::fs::remove_file(worktree_common_pin(&at)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, worktree_common_pin(&at)).unwrap();
        worktree_for_with(&real, &repo, &at, "pill/thr_made", wait).await.unwrap().unwrap();
        assert_eq!(pinned(&at).as_deref(), Some(common.as_str()), "the link replaced");
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "not the node's\n", "never written through");
        let left: Vec<String> = std::fs::read_dir(at.parent().unwrap()).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.contains(".pill-new.")).collect();
        assert!(left.is_empty(), "no stage left: {left:?}");

        // Made whole, then git failed after it: the thread goes on in it,
        // pinned.
        let at = root.join("threads/thr_hook/tree");
        let fake = failing_after_git(&root, &real, "git-fails-after");
        let tree = worktree_for_with(&fake, &repo, &at, "pill/thr_hook", wait).await.unwrap().expect("a whole worktree is kept");
        assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n");
        assert_eq!(pinned(&at).as_deref(), Some(common.as_str()), "failed after it, pinned");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A worktree is whole only with its `.git` file naming a git folder of
    /// its own, of this repository, with its index and not locked as one
    /// cut off while it was made; a lock the member set for a reason of
    /// their own is no reason to make it again.
    #[test]
    fn a_worktree_is_whole_only_when_git_finished_making_it() {
        if find("git", &[]).is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-worktree-whole-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
        assert!(git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        let common = repo.join(".git");
        let at = root.join("tree");
        let (ok, said) = git_in(&repo, &["worktree", "add", "-q", "-b", "pill/whole", at.to_str().unwrap()]);
        assert!(ok, "{said}");
        let admin = gitdir_of(&at.join(".git"), &at).unwrap();
        assert!(is_usable_worktree(&at, &common));
        assert_eq!(registered_worktree_paths(&common, &at).map(|found| found.len()), Some(1));
        assert_eq!(registered_worktree_paths(&common, &root.join("other")), Some(vec![]));

        // Locked by the member, with or without a reason: whole.
        std::fs::write(admin.join("locked"), "").unwrap();
        assert!(is_usable_worktree(&at, &common), "an empty lock");
        std::fs::write(admin.join("locked"), "on a trip\n").unwrap();
        assert!(is_usable_worktree(&at, &common), "a lock of the member's own");
        // Locked as git leaves one it was cut off making: not.
        std::fs::write(admin.join("locked"), "initializing\n").unwrap();
        assert!(!is_usable_worktree(&at, &common));
        std::fs::remove_file(admin.join("locked")).unwrap();
        // No index: not.
        std::fs::rename(admin.join("index"), root.join("index")).unwrap();
        assert!(!is_usable_worktree(&at, &common));
        std::fs::rename(root.join("index"), admin.join("index")).unwrap();
        // Another repository's: not.
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(git_in(&elsewhere, &["init", "-q"]).0);
        assert!(!is_usable_worktree(&at, &elsewhere.join(".git")));
        // A `.git` that names nothing, or is a folder: not.
        let saved = std::fs::read_to_string(at.join(".git")).unwrap();
        std::fs::write(at.join(".git"), "not a gitdir\n").unwrap();
        assert!(!is_usable_worktree(&at, &common));
        std::fs::write(at.join(".git"), saved).unwrap();
        assert!(is_usable_worktree(&at, &common));
        assert!(!is_usable_worktree(&repo, &common), "the main checkout's `.git` is a folder");
        // A `.git` copied from another worktree names a git folder that does
        // not name it back: not.
        let copy = root.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(at.join(".git"), copy.join(".git")).unwrap();
        assert!(!is_usable_worktree(&copy, &common), "another worktree's git folder");
        // A link to a whole worktree: not this one's own.
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&at, &link).unwrap();
            assert!(!is_usable_worktree(&link, &common), "a link to another worktree");
        }
        // git older than 2.31 echoes `--path-format=absolute` back.
        assert!(common_folder("--path-format=absolute\n").is_err());
        assert!(common_folder(".git").is_err(), "not absolute");
        assert_eq!(common_folder(&format!("{}\n", common.display())), Ok(common.clone()));

        // A path whose last parts are not there is still spelt as the disk has it.
        let gone = root.join("not/there");
        assert_eq!(resolved(&gone), root.canonicalize().unwrap().join("not/there"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A command run off the async workers answers what it said and how
    /// it ended, in the C locale; one that does not answer in its wait is
    /// ended, with what it started, and said to.
    #[cfg(unix)]
    #[test]
    fn a_command_off_the_async_workers_is_ended_when_it_does_not_answer() {
        let sh = Path::new("/bin/sh");
        let said = run_sync_timeout(sh, &["-c".to_owned(), "echo \"$LC_ALL $GIT_TERMINAL_PROMPT\"; echo err >&2; exit 3".to_owned()], None, &[], &[], CLI_WAIT).unwrap();
        assert_eq!(said, (false, "C 0\n".to_owned(), "err\n".to_owned()));
        let root = std::env::temp_dir().join(format!("pill-sync-wait-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let pid = root.join("child.pid");
        let started = std::time::Instant::now();
        let script = format!("sleep 60 & echo $! > {}; wait", quoted(&pid));
        let why = run_sync_timeout(sh, &["-c".to_owned(), script], Some(&root), &[], &[], Duration::from_secs(1)).unwrap_err();
        assert!(why.contains("did not answer in 1 s"), "{why}");
        assert!(started.elapsed() < Duration::from_secs(15), "ended at its wait");
        let pid = std::fs::read_to_string(&pid).unwrap();
        let pid = pid.trim();
        let ended = (0..100).any(|_| {
            let gone = !alive(pid);
            if !gone {
                std::thread::sleep(Duration::from_millis(20));
            }
            gone
        });
        assert!(ended, "the command's child {pid} still runs after its wait");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A leftover worktree, whose `.git` file names a git folder that is not
    /// there, goes; one whose repository is there, or that cannot be told, and a
    /// link to a leftover stay as they are.
    #[tokio::test]
    async fn only_a_worktree_whose_repository_is_gone_is_a_leftover() {
        let root = std::env::temp_dir().join(format!("pill-node-leftover-{}", uuid::Uuid::new_v4()));
        let made = |name: &str, dot_git: &str| {
            let at = root.join(name);
            std::fs::create_dir_all(at.join("sub")).unwrap();
            std::fs::write(at.join(".git"), dot_git).unwrap();
            at
        };
        std::fs::create_dir_all(root.join("there")).unwrap();
        std::fs::write(root.join("file"), "").unwrap();
        for (name, dot_git) in [("whole", "gitdir: ../there\n"), ("malformed", "no word of one\n"), ("untold", "gitdir: ../file/inner\n")] {
            let at = made(name, dot_git);
            // (Windows says of a folder in a file that it is not there.)
            if cfg!(unix) || name != "untold" {
                assert_eq!(remove_leftover_worktree(&at).await, Ok(false), "{name}");
                assert!(at.join("sub").is_dir(), "{name}");
            }
        }
        std::fs::create_dir_all(root.join("checkout/.git")).unwrap();
        assert_eq!(remove_leftover_worktree(&root.join("checkout")).await, Ok(false), "a checkout of its own");
        assert_eq!(remove_leftover_worktree(&root.join("nothing")).await, Ok(false));
        let left = made("left", "gitdir: ../gone/.git/worktrees/tree\n");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&left, root.join("link")).unwrap();
            assert_eq!(remove_leftover_worktree(&root.join("link")).await, Ok(false), "a link");
            assert!(left.join("sub").is_dir());
        }
        assert_eq!(remove_leftover_worktree(&left).await, Ok(true));
        assert!(left.symlink_metadata().is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A linked worktree's repository is read from git's own files: none
    /// for a checkout of its own, a link, or a `.git` naming nothing there.
    /// One whose note of where it came from cannot be written is kept.
    #[test]
    fn a_worktrees_repository_is_read_from_its_files_and_it_stays_unless_noted() {
        if find("git", &[]).is_none() || crate::test_files::guarded() {
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-worktree-root-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
        assert!(git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        let at = root.join("threads/thr_a/tree");
        assert!(git_in(&repo, &["worktree", "add", "-q", "-b", "pill/thr_a", at.to_str().unwrap()]).0);
        assert_eq!(repo_root_of_worktree(&at), Some(pill_files::canonical(&repo).unwrap()));
        assert_eq!(repo_root_of_worktree(&repo), None, "a checkout of its own");
        assert_eq!(repo_root_of_worktree(&root.join("nothing")), None);
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&at, &link).unwrap();
            assert_eq!(repo_root_of_worktree(&link), None, "a link");
            let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
            assert_eq!(reap_managed_worktree(&link, "pill/thr_a", &claim, |_, _| Ok(())), Ok(ReapOutcome::Kept));
        }
        let stub = root.join("stub");
        std::fs::create_dir_all(&stub).unwrap();
        std::fs::write(stub.join(".git"), "gitdir: /not/mounted/.git/worktrees/tree\n").unwrap();
        assert_eq!(repo_root_of_worktree(&stub), None, "its git folder is not there");
        // Not noted: kept, and its branch with it.
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: false, reopen_source: None };
        let refused = reap_managed_worktree(&at, "pill/thr_a", &claim, |_, _| Err("the store is busy".to_owned()));
        assert_eq!(refused, Err("the store is busy".to_owned()));
        assert!(at.join(".git").is_file());
        assert!(git_in(&repo, &["rev-parse", "--verify", "--quiet", "refs/heads/pill/thr_a"]).0);
        // Noted: taken, and its branch, which `main` holds, with it.
        let mut noted = None;
        assert_eq!(reap_managed_worktree(&at, "pill/thr_a", &claim, |root, branch| {
            noted = Some((root.to_path_buf(), branch));
            Ok(())
        }), Ok(ReapOutcome::Reaped));
        assert_eq!(noted, Some((pill_files::canonical(&repo).unwrap(), None)));
        assert!(at.symlink_metadata().is_err());
        assert!(!git_in(&repo, &["rev-parse", "--verify", "--quiet", "refs/heads/pill/thr_a"]).0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A worktree's `HEAD` file is read for the thread's branch, another
    /// branch or a commit; a reftable's (`refs/heads/.invalid`) is never
    /// taken for a branch.
    #[test]
    fn a_worktrees_head_file_is_read_and_a_reftables_says_nothing() {
        let oid = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(head_of_file("ref: refs/heads/pill/thr_a\n", "pill/thr_a"), Some(Head::Own));
        assert_eq!(head_of_file("ref: refs/heads/feature/x", "pill/thr_a"), Some(Head::Other("feature/x".into())));
        assert_eq!(head_of_file(&format!("{oid}\n"), "pill/thr_a"), Some(Head::Detached));
        assert_eq!(head_of_file("ref: refs/heads/.invalid\n", "pill/thr_a"), None);
        assert_eq!(head_of_file("ref: refs/tags/v1", "pill/thr_a"), None);
        assert_eq!(head_of_file("", "pill/thr_a"), None);
        assert_eq!(head_of_file("not a commit", "pill/thr_a"), None);
        assert!(!owned(&ReapClaim::default(), &Head::Other("feature/x".into())));
    }

    /// A worktree of a repository keeping its refs in a reftable (where git
    /// can make one) is kept, and nothing is run to tell: git is not run
    /// there ([`pill_git_confine`]).
    #[test]
    fn a_reftable_worktree_is_kept() {
        if find("git", &[]).is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("pill-worktree-reftable-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        if !git_in(&repo, &["init", "-q", "--ref-format=reftable", "-b", "main"]).0 {
            // A git before reftables.
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        assert!(git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        let own = root.join("threads/thr_o/tree");
        assert!(git_in(&repo, &["worktree", "add", "-q", "-b", "pill/thr_o", own.to_str().unwrap()]).0);
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
        assert_eq!(reap_precheck(&own, "pill/thr_o", &claim), None);
        assert_eq!(reap_managed_worktree(&own, "pill/thr_o", &claim, |_, _| Err("asked".into())), Ok(ReapOutcome::Kept));
        assert!(own.join(".git").is_file() && git_in(&repo, &["rev-parse", "--verify", "--quiet", "refs/heads/pill/thr_o"]).0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A worktree git is not run in for what is in it or its repository, told
    /// before git is asked or by its refusal, is kept: no failure of the sweep.
    #[cfg(unix)]
    #[test]
    fn a_worktree_git_is_refused_in_is_kept() {
        if find("git", &[]).is_none() {
            return;
        }
        let root = resolved(&std::env::temp_dir()).join(format!("pill-worktree-refused-{}", uuid::Uuid::new_v4()));
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
        type Change<'a> = &'a dyn Fn(&Path, &Path);
        let config = |repo: &Path, _: &Path| {
            let config = repo.join(".git/config");
            let was = std::fs::read_to_string(&config).unwrap();
            std::fs::write(config, format!("{was}[extensions]\n\trefStorage = reftable\n")).unwrap();
        };
        let cases: [(&str, bool, Change); 6] = [
            ("folder", true, &|repo, _| std::fs::create_dir(repo.join(".git/reftable")).unwrap()),
            ("case", true, &|repo, _| std::fs::create_dir(repo.join(".git/RefTable")).unwrap()),
            ("file", true, &|repo, _| std::fs::write(repo.join(".git/reftable"), "").unwrap()),
            ("its own", true, &|repo, _| std::fs::write(repo.join(".git/worktrees/tree/reftable"), "").unwrap()),
            ("config", true, &config),
            // By git's refusal alone: another repository where a file was.
            ("nested", false, &|repo, tree| {
                std::fs::remove_file(tree.join("f")).unwrap();
                std::fs::create_dir(tree.join("f")).unwrap();
                std::fs::write(tree.join("f/.git"), format!("gitdir: {}\n", repo.join(".git").display())).unwrap();
            }),
        ];
        for (name, before_git, change) in cases {
            let (repo, tree) = (root.join(name).join("repo"), root.join(name).join("threads/thr_o/tree"));
            std::fs::create_dir_all(&repo).unwrap();
            assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
            std::fs::write(repo.join("f"), "one\n").unwrap();
            assert!(git_in(&repo, &["add", "."]).0 && git_in(&repo, &["commit", "-q", "-m", "first"]).0);
            assert!(git_in(&repo, &["worktree", "add", "-q", "-b", "pill/thr_o", tree.to_str().unwrap()]).0);
            assert!(reap_precheck(&tree, "pill/thr_o", &claim).is_some());
            change(&repo, &tree);
            assert_eq!(reap_precheck(&tree, "pill/thr_o", &claim).is_none(), before_git, "{name}");
            assert_eq!(reap_managed_worktree(&tree, "pill/thr_o", &claim, |_, _| Err("asked".into())), Ok(ReapOutcome::Kept), "{name}");
            assert!(tree.join(".git").is_file(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// One of git's own files in a worktree that is a pipe, a link or too
    /// large is not read, nor waited on: the worktree is kept, and no look at
    /// it says what a link there leads to.
    #[cfg(unix)]
    #[test]
    fn a_worktree_whose_files_do_not_end_is_kept() {
        if find("git", &[]).is_none() {
            return;
        }
        let root = resolved(&std::env::temp_dir()).join(format!("pill-worktree-endless-{}", uuid::Uuid::new_v4()));
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
        type Change<'a> = &'a dyn Fn(&Path);
        let pipe = |at: &Path| {
            std::fs::remove_file(at).unwrap();
            assert!(std::process::Command::new("mkfifo").arg(at).status().unwrap().success());
        };
        let link = |at: &Path| {
            let to = at.with_extension("real");
            std::fs::rename(at, &to).unwrap();
            std::os::unix::fs::symlink(&to, at).unwrap();
        };
        // What it says, and more spaces after it than are read.
        let large = |at: &Path| {
            let said = std::fs::read_to_string(at).unwrap();
            std::fs::write(at, said + &" ".repeat(SAID_MOST as usize)).unwrap();
        };
        let changes: [(&str, Change); 3] = [("pipe", &pipe), ("link", &link), ("large", &large)];
        for (how, change) in changes {
            for file in ["gitdir", "commondir", "HEAD"] {
                let name = format!("{how}-{file}");
                let (repo, tree) = (root.join(&name).join("repo"), root.join(&name).join("threads/thr_o/tree"));
                std::fs::create_dir_all(&repo).unwrap();
                assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
                assert!(git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
                assert!(git_in(&repo, &["worktree", "add", "-q", "-b", "pill/thr_o", tree.to_str().unwrap()]).0);
                assert!(reap_precheck(&tree, "pill/thr_o", &claim).is_some() && is_usable_worktree(&tree, &repo.join(".git")));
                change(&repo.join(".git/worktrees/tree").join(file));
                let (tx, rx) = std::sync::mpsc::channel();
                let (at, common, asked) = (tree.clone(), repo.join(".git"), claim.clone());
                std::thread::spawn(move || {
                    let reaped = (reap_precheck(&at, "pill/thr_o", &asked), reap_managed_worktree(&at, "pill/thr_o", &asked, |_, _| Err("asked".into())));
                    let usable = is_usable_worktree(&at, &common);
                    let recorded = registered_worktree_paths(&common, &at);
                    let _ = tx.send((reaped, usable, recorded, worktree_dir_state(&at), repo_root_of_worktree(&at), repo_at(&at, &at.join(".git"))));
                });
                let (reaped, usable, recorded, state, repo_root, found) = rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("{name}: waited on"));
                assert_eq!(reaped, (None, Ok(ReapOutcome::Kept)), "{name}");
                assert!(tree.join(".git").is_file(), "{name}");
                assert_eq!(recorded.unwrap().is_empty(), file == "gitdir", "{name}");
                assert_eq!(state == WorktreeDirState::PresentOther, file == "gitdir", "{name}: {state:?}");
                assert_eq!(repo_root.is_none(), file == "commondir", "{name}");
                assert_eq!(found.branch.is_none(), file == "HEAD", "{name}");
                assert!(usable == (file == "HEAD" && how != "pipe"), "{name}: {usable}");
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_patch_is_cut_into_each_files() {
        let patch = "diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/old.txt b/new.txt\nsimilarity index 90%\nrename from old.txt\nrename to new.txt\n";
        let files = split_patch(patch);
        assert_eq!(files.len(), 2);
        assert!(files["a.txt"].starts_with("diff --git a/a.txt b/a.txt\n") && files["a.txt"].ends_with("+y\n"));
        assert!(files["new.txt"].contains("rename to new.txt"));
    }

    #[test]
    fn a_path_reads_keys_indexes_and_the_whole() {
        let value = json!({ "a": { "b": [ { "c": 1 }, { "c": 2 } ] } });
        assert_eq!(at(&value, "a.b.1.c"), Some(&json!(2)));
        assert_eq!(at(&value, ""), Some(&value));
        assert_eq!(at(&value, "a.x"), None);
    }

    /// A folder whose `.git` names programs (an Isolated VM's guest writes
    /// its thread's): a worktree is made of it, looked at and taken away, and
    /// none is run on this machine.
    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_a_hostile_repositorys_config_names_is_run() {
        use pill_git_confine::testing::Hostile;
        let Some(real) = find("git", &[]) else { return };
        let root = std::env::temp_dir().join(format!("pill-git-hostile-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let hostile = Hostile::make(&root, false);
        let arg = |s: &str| s.to_owned();
        hostile.plain(&["worktree", "add", "-q", "--detach", root.join("plain").to_str().unwrap()]);
        assert!(hostile.ran().contains("smudge") && hostile.ran().contains("hook"), "plain git runs them: {:?}", hostile.ran());
        hostile.forget();

        let at = resolved(&root).join("threads/thr_x/tree");
        let tree = worktree_for_with(&real, &hostile.root, &at, "pill/thr_x", WORKTREE_WAIT).await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(tree.join("a.txt")).unwrap(), "one\n");
        assert!(is_usable_worktree(&at, &hostile.root.join(".git")), "whole, its git folder named by its own path");
        let status = [arg("status"), arg("--porcelain")];
        let (ok, said, _) = git_sync_timeout(&real, &status, Some(&hostile.root), &[], CLI_WAIT).unwrap();
        assert!(ok && said.contains(" M a.txt"), "{said}");
        assert!(crate::handoff::folder_drift(hostile.root.to_str().unwrap()).await.contains(&"a.txt".to_owned()));
        assert!(held_elsewhere(&real, &hostile.commit, "refs/heads/main", &hostile.root).unwrap());
        remove_branch_in(&hostile.root, "other").await.unwrap();
        cleanup_worktree_at(&real, &hostile.root, &at, &hostile.root.join(".git"), None, WORKTREE_WAIT).await.unwrap();
        assert!(!at.exists());
        assert!(hostile.ran().is_empty(), "ran {:?}", hostile.ran());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What ran in a thread's worktree pointed its `.git` at another
    /// repository since: removing the thread, or sweeping it, touches only the
    /// one it was made from.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worktree_pointed_at_another_repository_is_removed_from_its_own() {
        let Some(real) = find("git", &[]) else { return };
        let root = resolved(&std::env::temp_dir()).join(format!("pill-worktree-forged-{}", uuid::Uuid::new_v4()));
        let make = |name: &str| {
            let repo = root.join(name);
            std::fs::create_dir_all(&repo).unwrap();
            assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0);
            std::fs::write(repo.join("page.ts"), "old\n").unwrap();
            assert!(git_in(&repo, &["add", "."]).0 && git_in(&repo, &["commit", "-q", "-m", "first"]).0);
            repo
        };
        let (repo, private) = (make("repo"), make("private"));
        assert!(git_in(&private, &["branch", "pill/thr_x"]).0);
        let at = root.join("threads/thr_x/tree");
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
        let there = |repo: &Path| git_in(repo, &["rev-parse", "--verify", "--quiet", "refs/heads/pill/thr_x"]).0;
        // A git folder of its own making, in it, whose repository is the
        // other: it names the worktree back.
        let forge = || {
            let made = at.join("made");
            std::fs::create_dir_all(&made).unwrap();
            std::fs::write(made.join("HEAD"), "ref: refs/heads/pill/thr_x\n").unwrap();
            std::fs::write(made.join("commondir"), format!("{}\n", private.join(".git").display())).unwrap();
            std::fs::write(made.join("gitdir"), format!("{}\n", at.join(".git").display())).unwrap();
            std::fs::write(at.join(".git"), format!("gitdir: {}\n", made.display())).unwrap();
        };
        worktree_for_with(&real, &repo, &at, "pill/thr_x", WORKTREE_WAIT).await.unwrap().unwrap();
        forge();
        assert_eq!(linked_worktree(&at, "pill/thr_x").err(), Some("not of the repository it was made from"));
        let reaped = reap_managed_worktree(&at, "pill/thr_x", &claim, |_, _| panic!("nothing is noted of it")).unwrap();
        assert_eq!(reaped, ReapOutcome::Kept);
        assert!(git_run(&real, &["log".to_owned(), "-1".to_owned()], Some(&at)).await.is_err(), "nor read");
        remove_worktree(&at, "pill/thr_x").await.unwrap();
        assert!(!at.exists() && !there(&repo), "gone, and its branch with it");
        assert!(there(&private), "the other's is not touched");
        assert!(registered(&repo.join(".git"), &at).await.unwrap().unwrap().is_empty());

        // Or made a repository of its own in its place: it is not left there.
        worktree_for_with(&real, &repo, &at, "pill/thr_x", WORKTREE_WAIT).await.unwrap().unwrap();
        std::fs::remove_file(at.join(".git")).unwrap();
        assert!(git_in(&at, &["init", "-q", "-b", "main"]).0);
        remove_worktree(&at, "pill/thr_x").await.unwrap();
        assert!(!at.exists() && !there(&repo) && there(&private));
        assert!(registered(&repo.join(".git"), &at).await.unwrap().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A worktree with a submodule in it is not swept: what is only in that
    /// one is not seen, and git is not asked whether it may go.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_worktree_with_a_submodule_is_kept_and_a_clean_one_goes() {
        let Some(real) = find("git", &[]) else { return };
        let root = resolved(&std::env::temp_dir()).join(format!("pill-worktree-submodule-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        assert!(git_in(&repo, &["init", "-q", "-b", "main"]).0 && git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]).0);
        let claim = ReapClaim { known_thread: true, folder_under_tree: true, has_stored_worktree: true, reopen_source: None };
        let at = root.join("threads/thr_s/tree");
        worktree_for_with(&real, &repo, &at, "pill/thr_s", WORKTREE_WAIT).await.unwrap().unwrap();
        assert_eq!(reap_managed_worktree(&at, "pill/thr_s", &claim, |_, _| Ok(())).unwrap(), ReapOutcome::Reaped);
        assert!(!at.exists());
        let head = git_in(&repo, &["rev-parse", "HEAD"]).1;
        assert!(git_in(&repo, &["update-index", "--add", "--cacheinfo", &format!("160000,{},sub", head.trim())]).0 && git_in(&repo, &["commit", "-q", "-m", "a submodule"]).0);
        worktree_for_with(&real, &repo, &at, "pill/thr_s", WORKTREE_WAIT).await.unwrap().unwrap();
        assert_eq!(reap_managed_worktree(&at, "pill/thr_s", &claim, |_, _| Ok(())).unwrap(), ReapOutcome::Kept);
        assert!(at.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
