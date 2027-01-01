//! The hub's push for a repository whose project set `no_ai_attribution`
//! holds its commits to `wip-push.sh`'s rules, with the system's git, on
//! any branch: a clean branch goes up; a commit of its own with an AI
//! trailer, author or committer is refused, named, with nothing pushed and
//! no commit changed, and told how to rewrite them alone, in one `edit`
//! pass: from the oldest of them on a straight run; when a merge sits from
//! it up, from where the branch left the nearest of origin's branches that
//! holds none of them. Always with `--rebase-merges`, so what it merged in
//! (since it was refused, too) stays as it is, and a check after that no file
//! changed since before the rebase, as one does when a merge edited by hand
//! is made again. The advice is followed as told here, and what comes of it
//! goes up.
//! A commit already on origin's `main` (or on the branch pushed to) is
//! never blamed. Without the setting (the default) nothing more is checked.

use std::path::{Path, PathBuf};
use std::process::Command;

use pill_git_handoff::{unique_name, Git, PushOptions, Remote};

/// A folder removed when the test ends.
struct Dir(PathBuf);

impl Dir {
    fn new(what: &str) -> Dir {
        let dir = std::env::temp_dir().join(unique_name(&format!("pill-gho-{what}-")));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const OWNER: (&str, &str) = ("Pill Owner", "owner@pill.invalid");

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

/// Runs git as a person called `who` would, its output's first line.
fn sh_as(who: (&str, &str), committer: (&str, &str), dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", who.0)
        .env("GIT_AUTHOR_EMAIL", who.1)
        .env("GIT_COMMITTER_NAME", committer.0)
        .env("GIT_COMMITTER_EMAIL", committer.1)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn sh(dir: &Path, args: &[&str]) -> String {
    sh_as(OWNER, OWNER, dir, args)
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    sh(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    sh(at, &["config", "receive.autogc", "false"]);
}

/// A commit of `file` by `author`, committed by `committer`.
fn commit_as(author: (&str, &str), committer: (&str, &str), repo: &Path, file: &str, message: &str) -> String {
    std::fs::write(repo.join(file), message).unwrap();
    sh_as(author, committer, repo, &["add", "--", file]);
    sh_as(author, committer, repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

fn commit(repo: &Path, file: &str, message: &str) -> String {
    commit_as(OWNER, OWNER, repo, file, message)
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn local(bare: &Path) -> Remote {
    Remote { url: file_url(bare), auth: None, allow_local: true }
}

/// A bare origin whose `main` holds a commit with an AI trailer and an AI
/// author (merged before the rule, or by hand), a clone of it, and the
/// hub's cache synced to it.
struct World {
    _tmp: Dir,
    bare: PathBuf,
    dev: PathBuf,
    cache: PathBuf,
    git: Git,
}

impl World {
    fn new(what: &str) -> World {
        let tmp = Dir::new(what);
        let bare = tmp.at("origin.git");
        init_bare(&bare);
        let dev = tmp.at("dev");
        sh(&tmp.0, &["clone", "-q", &file_url(&bare), dev.to_str().unwrap()]);
        sh(&dev, &["checkout", "-q", "-b", "main"]);
        commit(&dev, "README.md", "B-root");
        commit_as(("Claude (workhorse)", "noreply@anthropic.com"), OWNER, &dev, "old.txt", "old: on main already\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>");
        commit(&dev, "lib.txt", "B0");
        sh(&dev, &["push", "-q", "origin", "main"]);
        let cache = tmp.at("cache.git");
        let git = Git::new("git");
        let world = World { bare, dev, cache, git, _tmp: tmp };
        world.sync();
        world
    }

    fn sync(&self) {
        self.git.sync_cache(&self.cache, &local(&self.bare)).unwrap();
    }

    /// Takes `branch` of the clone into the cache, as a handoff's bundle is.
    fn take(&self, branch: &str) {
        let refspec = format!("+refs/heads/{branch}:refs/pill/handoffs/{branch}");
        sh(&self.cache, &["fetch", "-q", self.dev.to_str().unwrap(), &refspec]);
    }

    /// A push for a repository with `no_ai_attribution` set.
    fn push(&self, commit: &str, branch: &str) -> Result<bool, String> {
        self.git.push_fast_forward_with(&self.cache, &local(&self.bare), commit, branch, PushOptions { no_ai_attribution: true }).map(|pushed| pushed.pushed)
    }

    /// A push for a repository without it: the default.
    fn push_default(&self, commit: &str, branch: &str) -> Result<bool, String> {
        self.git.push_fast_forward(&self.cache, &local(&self.bare), commit, branch).map(|pushed| pushed.pushed)
    }

    fn on_origin(&self, branch: &str) -> Option<String> {
        let out = Command::new("git").args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).current_dir(&self.bare).output().unwrap();
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }
}

#[test]
fn a_clean_branch_goes_up_and_mains_own_history_is_never_blamed() {
    let w = World::new("clean");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    commit(&w.dev, "a.txt", "feat: a\n\nCo-authored-by: Claude Dupont <claude.dupont@example.com>");
    let c2 = commit(&w.dev, "b.txt", "feat: b\n\nGenerated by amplify.sh, not by hand.");
    w.take("feat/x");
    assert_eq!(w.git.unclean_commits(&w.cache, &c2, &[]).unwrap().len(), 2, "with no base, main's own AI commit is seen (its author and trailer)");
    assert_eq!(w.push(&c2, "wip/feat-x"), Ok(true), "main's AI commit is below the branch: not blamed");
    assert_eq!(w.on_origin("wip/feat-x").as_deref(), Some(c2.as_str()));
}

#[test]
fn an_ai_trailer_is_refused_and_named_with_nothing_pushed() {
    let w = World::new("trailer");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&w.dev, "a.txt", "feat: a");
    let c2 = commit(&w.dev, "b.txt", "feat: b\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>");
    let c3 = commit(&w.dev, "c.txt", "feat: c");
    w.take("feat/x");
    let why = w.push(&c3, "wip/feat-x").unwrap_err();
    assert!(why.contains(&format!("{} trailer: Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>", &c2[..12])), "{why}");
    assert!(why.contains("1 commit(s)") && why.contains("not on origin/main") && why.contains("`no_ai_attribution` enabled") && why.contains("nothing was pushed"), "{why}");
    // Rewritten from the commit at fault's parent, never from a placeholder;
    // a trailer alone needs no re-authoring.
    assert!(why.contains(&format!("from the oldest of them, {}", &c2[..12])) && why.contains(&format!("`git rebase -i --rebase-merges {}^` and mark each named commit `edit`", &c2[..12])), "{why}");
    assert!(why.contains("run `git commit --amend`, deleting its AI trailer lines"), "{why}");
    assert!(!why.contains("<base>") && !why.contains("--reset-author") && !why.contains("CONTRIBUTING"), "{why}");
    assert!(why.contains("only fast-forwards") && why.contains("force_with_lease") && why.contains("new wip/<slug>"), "{why}");
    assert!(!why.contains(&c1[..12]) && !why.contains(&c3[..12]), "only the commit at fault is named: {why}");
    assert_eq!(w.on_origin("wip/feat-x"), None, "nothing went up");
    assert_eq!(sh(&w.cache, &["rev-parse", "refs/pill/handoffs/feat/x"]), c3, "no commit was changed");
    // Any branch, not only a wip one: the repository's rule.
    assert!(w.push(&c3, "review/x").is_err());
    assert!(w.push(&c3, "main").is_err());
    assert_eq!((w.on_origin("review/x"), w.on_origin("main").is_some()), (None, true));
    // Without the setting, the same commits go up.
    assert_eq!(w.push_default(&c3, "wip/feat-x"), Ok(true));
    assert_eq!(w.push_default(&c3, "review/x"), Ok(true));
}

#[test]
fn the_rewrite_starts_at_the_oldest_commit_at_fault() {
    let w = World::new("oldest");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&w.dev, "a.txt", "feat: a");
    let c2 = commit(&w.dev, "b.txt", "feat: b\n\nCo-authored-by: Codex <codex@openai.com>");
    // Someone else's, over a commit at fault: replayed, never re-authored.
    let other = ("Other Person", "other@pill.invalid");
    let c3 = commit_as(other, other, &w.dev, "c.txt", "feat: c");
    let c4 = commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, "d.txt", "feat: d");
    w.take("feat/x");
    let found = w.git.unclean_commits(&w.cache, &c4, &[sh(&w.cache, &["rev-parse", "refs/remotes/origin/main"])]).unwrap();
    assert_eq!(found.iter().map(|u| (u.commit.as_str(), u.what)).collect::<Vec<_>>(), vec![(c4.as_str(), "author"), (c2.as_str(), "trailer")], "children first: the last is the oldest");
    let why = w.push(&c4, "wip/feat-x").unwrap_err();
    assert!(why.contains("2 commit(s)"), "{why}");
    assert!(why.contains(&format!("from the oldest of them, {}, keeping the commits before it", &c2[..12])), "{why}");
    assert_eq!(rebase_args(&why), ["--rebase-merges", &format!("{}^", &c2[..12])]);
    assert!(why.contains("run `git commit --amend` (adding `--reset-author` where an AI author is named), deleting its AI trailer lines"), "{why}");
    assert!(!why.contains(&c1[..12]) && !why.contains(&c3[..12]), "{why}");
    let (dir, fixed) = followed(&w, &why);
    assert_eq!(sh(&dir, &["log", "--format=%s|%an", &format!("{c1}..HEAD")]), "feat: d|Pill Owner\nfeat: c|Other Person\nfeat: b|Pill Owner");
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

/// The one rebase the refusal says to run: its arguments past `rebase -i`.
fn rebase_args(why: &str) -> Vec<String> {
    let told: Vec<&str> = why.split("`git rebase ").skip(1).filter(|rest| !rest.starts_with("--continue`")).collect();
    assert!(told.len() == 1 && told[0].starts_with("-i ") && !why.contains("--exec"), "one `edit` pass: {why}");
    told[0].split('`').next().unwrap().split_whitespace().skip(1).map(str::to_owned).collect()
}

/// The revision the refusal says to rewrite from.
fn rewrite_from(why: &str) -> String {
    rebase_args(why).pop().unwrap()
}

/// What the refusal names: each commit (12 characters) and what is at fault
/// on it, whether said in full or listed after.
fn named(why: &str) -> Vec<(String, Vec<String>)> {
    let mut named: Vec<(String, Vec<String>)> = Vec::new();
    for line in why.lines().filter_map(|line| line.strip_prefix("  ")) {
        let said: Vec<&str> = match line.strip_prefix("(and ").and_then(|rest| rest.strip_suffix(')')) {
            Some(rest) => rest.split_once(": ").unwrap().1.split(", ").collect(),
            None => line.split(": ").take(1).collect(),
        };
        for one in said {
            let Some((sha, what)) = one.split_once(' ').filter(|(sha, what)| sha.len() == 12 && ["trailer", "author", "committer"].contains(what)) else { continue };
            match named.iter_mut().find(|(at, _)| at == sha) {
                Some((_, whats)) => whats.push(what.to_owned()),
                None => named.push((sha.to_owned(), vec![what.to_owned()])),
            }
        }
    }
    named
}

/// The commit [`follow`] puts back with what a merge made again lost.
const PUT_BACK: &str = "put back what the merge held";

/// Follows the refusal in `dir` as told, in its one rebase: a stop at each
/// commit it names and no other, amended there once as it says. It always
/// says to keep merges and the head from before the rebase, to check the
/// files against it after, and how to put back what a merge made again lost:
/// done too, so the files are always as they were, a commit `dir` has over
/// the one refused included.
/// Returns the rewritten head.
fn follow(dir: &Path, why: &str) -> String {
    let old = sh(dir, &["rev-parse", "HEAD"]);
    let named = named(why);
    let subjects: Vec<String> = named.iter().map(|(sha, _)| sh(dir, &["log", "-1", "--format=%s", sha])).collect();
    // Marks each named commit `edit`, and puts a `break` after a named merge.
    let editor = dir.with_extension("todo.sh");
    let shas = named.iter().map(|(sha, _)| sha.as_str()).collect::<Vec<_>>().join(" ");
    let marks = r#"{ sha = $1 == "merge" ? $3 : $2; hit = 0; for (i in at) if (length(sha) >= 4 && (index(at[i], sha) == 1 || index(sha, at[i]) == 1)) hit = 1; if (hit && $1 == "pick") sub(/^pick/, "edit"); print; if (hit && $1 == "merge") print "break" }"#;
    std::fs::write(&editor, format!("awk -v named='{shas}' 'BEGIN {{ split(named, at, \" \") }} {marks}' \"$1\" > \"$1.new\" && mv \"$1.new\" \"$1\"\n")).unwrap();
    let editor = format!("sequence.editor=sh '{}'", editor.display());
    let args = rebase_args(why);
    let pre = "refs/worktree/pre-rebase";
    let keep = format!("  2. keep the branch's head from before the rebase: `git update-ref {pre} HEAD`\n  3. `git rebase -i --rebase-merges ");
    let (check, restore) = (format!("check that `git diff {pre} HEAD` is empty"), format!("`git restore --source={pre} --staged --worktree :/`"));
    assert!(why.contains(&keep) && why.contains(&check) && why.contains(&restore), "{why}");
    sh(dir, &["update-ref", pre, "HEAD"]);
    let mut rebase = vec!["-c", editor.as_str(), "rebase", "-q", "-i"];
    rebase.extend(args.iter().map(String::as_str));
    sh(dir, &rebase);
    let mut stops = 0;
    while dir.join(".git/rebase-merge").exists() {
        let subject = sh(dir, &["log", "-1", "--format=%s"]);
        let at = subjects.iter().position(|s| *s == subject).unwrap_or_else(|| panic!("stopped at {subject}, which is not named: {why}"));
        let has = |what: &str| named[at].1.iter().any(|w| w == what);
        let mut amend = vec!["commit", "-q", "--amend"];
        let clean = sh(dir, &["log", "-1", "--format=%B"]).lines().filter(|line| !pill_git_handoff::wip::ai_trailer(line)).collect::<Vec<_>>().join("\n");
        if has("trailer") {
            amend.extend(["-m", clean.as_str()]);
        } else {
            amend.push("--no-edit");
        }
        if has("author") {
            assert!(why.contains("--reset-author"), "{why}");
            amend.push("--reset-author");
        }
        sh(dir, &amend);
        sh(dir, &["rebase", "--continue"]);
        stops += 1;
    }
    assert_eq!(stops, named.len(), "one stop for each named commit: {why}");
    if !sh(dir, &["diff", pre, "HEAD"]).is_empty() {
        sh(dir, &["restore", &format!("--source={pre}"), "--staged", "--worktree", ":/"]);
        sh(dir, &["commit", "-q", "-m", PUT_BACK]);
    }
    assert_eq!(sh(dir, &["rev-parse", "HEAD^{tree}"]), sh(dir, &["rev-parse", &format!("{old}^{{tree}}")]), "no file changed: {why}");
    sh(dir, &["rev-parse", "HEAD"])
}

/// Follows the refusal in a checkout of its own, and takes what comes of it
/// into the cache. Returns the checkout and its head.
fn followed(w: &World, why: &str) -> (PathBuf, String) {
    let dir = follower(w, &unique_name("follows-"));
    let fixed = follow(&dir, why);
    take_from(w, &dir);
    (dir, fixed)
}

/// Takes `feat/x` of the checkout `dir` into the cache.
fn take_from(w: &World, dir: &Path) {
    sh(&w.cache, &["fetch", "-q", dir.to_str().unwrap(), "+refs/heads/feat/x:refs/pill/handoffs/feat/x"]);
}

/// A clone of the dev repository holding `feat/x`, as a follower's checkout.
fn follower(w: &World, name: &str) -> PathBuf {
    let dir = w.dev.parent().unwrap().join(name);
    sh(w.dev.parent().unwrap(), &["clone", "-q", w.dev.to_str().unwrap(), dir.to_str().unwrap()]);
    sh(&dir, &["checkout", "-q", "-B", "feat/x", "origin/feat/x"]);
    dir
}

#[test]
fn a_merged_main_above_the_oldest_is_rewritten_from_where_it_left_main_never_replayed() {
    let w = World::new("merged-main");
    let b0 = sh(&w.dev, &["rev-parse", "main"]);
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let one = commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, "one.txt", "feat: one");
    // Someone else's work lands on main; the branch merges it, then goes on.
    let other = ("Other Person", "other@pill.invalid");
    sh(&w.dev, &["checkout", "-q", "main"]);
    let theirs = commit_as(other, other, &w.dev, "theirs.txt", "main: someone else's work");
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "feat/x"]);
    sh(&w.dev, &["merge", "-q", "--no-ff", "-m", "merge main", "main"]);
    let two = commit(&w.dev, "two.txt", "feat: two");
    w.sync();
    w.take("feat/x");
    let why = w.push(&two, "wip/feat-x").unwrap_err();
    assert!(why.contains("1 commit(s)") && why.contains(&format!("{} author: Claude Code", &one[..12])) && !why.contains(&format!("{} author", &theirs[..12])), "{why}");
    // From the newest of main the branch holds, by its id: never
    // `<oldest>^` (main's commit would be among those listed), nor `origin/main` by name (stale or missing in
    // the follower's checkout).
    assert!(why.contains(&format!("rewrite them from {}, where the branch left origin/main", &theirs[..12])), "{why}");
    assert_eq!(rebase_args(&why), ["--rebase-merges", &theirs[..12]]);
    assert!(why.contains("run `git commit --amend --no-edit --reset-author`, then"), "{why}");
    assert!(!why.contains(&format!("{}^", &one[..12])) && !why.contains("rebase origin/main") && !why.contains("--root"), "{why}");
    // Followed verbatim, as an agent would, in a checkout whose origin/main
    // is stale (behind what the branch merged) and in one with no origin at
    // all: only the commit at fault re-authored, the merge kept, main's
    // commit itself in it; then it goes up.
    let stale = follower(&w, "stale");
    sh(&stale, &["update-ref", "refs/remotes/origin/main", &b0]);
    let gone = follower(&w, "gone");
    sh(&gone, &["remote", "remove", "origin"]);
    for dir in [&stale, &gone] {
        follow(dir, &why);
        assert_eq!(sh(dir, &["log", "--topo-order", "--format=%s|%an", &format!("{theirs}..HEAD")]), "feat: two|Pill Owner\nmerge main|Pill Owner\nfeat: one|Pill Owner", "{}", dir.display());
        assert_eq!(sh(dir, &["log", "-1", "--format=%an", &theirs]), "Other Person");
        sh(dir, &["merge-base", "--is-ancestor", &theirs, "HEAD"]);
    }
    let fixed = sh(&stale, &["rev-parse", "HEAD"]);
    take_from(&w, &stale);
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
    assert_eq!(w.on_origin("wip/feat-x").as_deref(), Some(fixed.as_str()));
}

/// A merge edited by hand with no conflict (a file changed, one added, one
/// removed) is made again above a rewritten commit without the edit, and the
/// rebase says nothing: the check it is told to end with finds it, and what
/// it says to do puts all of it back. The branch having gone on since it was
/// refused, what came after is no loss, and is never undone.
#[test]
fn an_edit_made_by_hand_in_a_merge_is_found_missing_and_put_back() {
    let w = World::new("hand-edited-merge");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, "one.txt", "feat: one");
    commit(&w.dev, "gone.txt", "feat: gone");
    sh(&w.dev, &["checkout", "-q", "main"]);
    commit(&w.dev, "theirs.txt", "main: someone else's work");
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "feat/x"]);
    sh(&w.dev, &["merge", "-q", "--no-ff", "--no-commit", "main"]);
    std::fs::write(w.dev.join("lib.txt"), "made to fit main by hand").unwrap();
    std::fs::write(w.dev.join("added.txt"), "added by hand").unwrap();
    sh(&w.dev, &["rm", "-q", "gone.txt"]);
    sh(&w.dev, &["add", "--", "lib.txt", "added.txt"]);
    sh(&w.dev, &["commit", "-q", "-m", "merge main"]);
    let top = commit(&w.dev, "two.txt", "feat: two");
    w.sync();
    w.take("feat/x");
    let why = w.push(&top, "wip/feat-x").unwrap_err();
    let (dir, fixed) = followed(&w, &why);
    assert_eq!(sh(&dir, &["log", "-1", "--format=%s"]), PUT_BACK, "the merge made again had lost it");
    let lost = "A\tadded.txt\nD\tgone.txt\nM\tlib.txt";
    assert_eq!(sh(&dir, &["show", "--no-renames", "--name-status", "--format=", "HEAD"]), lost);
    // The same refusal, followed where the branch holds more by now: a file
    // added, and a fix to one the refused commit has.
    let on = follower(&w, "gone-on");
    commit(&on, "later.txt", "feat: later");
    std::fs::write(on.join("two.txt"), "fixed since").unwrap();
    sh(&on, &["commit", "-q", "-a", "-m", "fix: two"]);
    follow(&on, &why);
    assert_eq!(sh(&on, &["log", "-3", "--format=%s"]), format!("{PUT_BACK}\nfix: two\nfeat: later"));
    assert_eq!(sh(&on, &["show", "--no-renames", "--name-status", "--format=", "HEAD"]), lost, "only what the merge lost");
    assert_eq!((on.join("later.txt").exists(), std::fs::read_to_string(on.join("two.txt")).unwrap().as_str()), (true, "fixed since"));
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

/// Refused on a straight run, the branch merges main (by hand) before the
/// advice is followed: the merge and main's commit stay, by their place and
/// id, and what was edited in the merge is put back.
#[test]
fn a_main_merged_since_a_straight_branch_was_refused_is_kept() {
    let w = World::new("merged-since");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    commit(&w.dev, "a.txt", "feat: a");
    let bad = commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, "b.txt", "feat: b");
    w.take("feat/x");
    let why = w.push(&bad, "wip/feat-x").unwrap_err();
    assert_eq!(rebase_args(&why), ["--rebase-merges", &format!("{}^", &bad[..12])]);
    let other = ("Other Person", "other@pill.invalid");
    sh(&w.dev, &["checkout", "-q", "main"]);
    let theirs = commit_as(other, other, &w.dev, "theirs.txt", "main: someone else's work");
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "feat/x"]);
    sh(&w.dev, &["merge", "-q", "--no-ff", "--no-commit", "main"]);
    std::fs::write(w.dev.join("lib.txt"), "made to fit main by hand").unwrap();
    sh(&w.dev, &["add", "--", "lib.txt"]);
    sh(&w.dev, &["commit", "-q", "-m", "merge main"]);
    w.sync();
    let (dir, fixed) = followed(&w, &why);
    assert_eq!(sh(&dir, &["log", "--topo-order", "--format=%s|%an", &format!("{theirs}..HEAD")]), format!("{PUT_BACK}|Pill Owner\nmerge main|Pill Owner\nfeat: b|Pill Owner\nfeat: a|Pill Owner"));
    assert_eq!(sh(&dir, &["rev-parse", "HEAD~1^2"]), theirs, "still a merge of main's commit itself");
    assert_eq!(sh(&dir, &["show", "--name-status", "--format=", "HEAD"]), "M\tlib.txt");
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

#[test]
fn a_merge_below_the_oldest_keeps_the_rewrite_at_the_oldest() {
    let w = World::new("merge-below");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    commit(&w.dev, "a.txt", "feat: a");
    let other = ("Other Person", "other@pill.invalid");
    sh(&w.dev, &["checkout", "-q", "main"]);
    let theirs = commit_as(other, other, &w.dev, "theirs.txt", "main: someone else's work");
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "feat/x"]);
    sh(&w.dev, &["merge", "-q", "--no-ff", "-m", "merge main", "main"]);
    let merge = sh(&w.dev, &["rev-parse", "HEAD"]);
    let bad = commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, "b.txt", "feat: b");
    let top = commit(&w.dev, "c.txt", "feat: c");
    w.sync();
    w.take("feat/x");
    let why = w.push(&top, "wip/feat-x").unwrap_err();
    // The merge is below the commit at fault: a straight run from it up.
    assert!(why.contains(&format!("from the oldest of them, {}, keeping the commits before it", &bad[..12])), "{why}");
    assert_eq!(rebase_args(&why), ["--rebase-merges", &format!("{}^", &bad[..12])]);
    assert_eq!(sh(&w.dev, &["rev-parse", &format!("{bad}^")]), merge);
    assert!(!why.contains(&theirs[..12]), "{why}");
}

#[test]
fn an_ai_committed_merge_as_the_oldest_is_rewritten_from_where_it_left_main() {
    let w = World::new("merge-oldest");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    commit(&w.dev, "a.txt", "feat: a");
    let other = ("Other Person", "other@pill.invalid");
    sh(&w.dev, &["checkout", "-q", "main"]);
    let theirs = commit_as(other, other, &w.dev, "theirs.txt", "main: someone else's work");
    sh(&w.dev, &["push", "-q", "origin", "main"]);
    sh(&w.dev, &["checkout", "-q", "feat/x"]);
    sh_as(OWNER, ("Claude Code", "noreply@anthropic.com"), &w.dev, &["merge", "-q", "--no-ff", "-m", "merge main", "main"]);
    let merge = sh(&w.dev, &["rev-parse", "HEAD"]);
    w.sync();
    w.take("feat/x");
    let why = w.push(&merge, "wip/feat-x").unwrap_err();
    assert!(why.contains(&format!("{} committer: Claude Code <noreply@anthropic.com>", &merge[..12])), "{why}");
    // `<merge>^` would list main's commit: from where the branch left main.
    assert_eq!(rebase_args(&why), ["--rebase-merges", &theirs[..12]]);
    assert!(why.contains("where the branch left origin/main") && !why.contains(&format!("{}^", &merge[..12])), "{why}");
    // No `edit` line stands for a merge: a `break` after its line does, and
    // an amend alone makes the committer its own; its author is not at fault.
    assert!(why.contains("(for a merge, add a `break` line after its `merge` line)") && why.contains("run `git commit --amend --no-edit`, then"), "{why}");
    let (dir, fixed) = followed(&w, &why);
    assert_eq!(sh(&dir, &["log", "-1", "--format=%s|%an|%cn"]), "merge main|Pill Owner|Pill Owner");
    assert_eq!(sh(&dir, &["rev-parse", "HEAD^2"]), theirs, "still a merge of main's commit itself");
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

#[test]
fn commits_already_on_the_branch_pushed_to_are_not_blamed_again() {
    let w = World::new("landed");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    // Pushed before the repository set the rule.
    let old = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    w.take("feat/x");
    assert_eq!(w.push_default(&old, "wip/feat-x"), Ok(true));
    // A clean commit on top goes up: what is there already is not this push's.
    let next = commit(&w.dev, "b.txt", "feat: b");
    w.sync();
    w.take("feat/x");
    assert_eq!(w.push(&next, "wip/feat-x"), Ok(true));
    // A new one at fault is named, and the old one is not.
    let bad = commit(&w.dev, "c.txt", "feat: c\n\nAssisted-by: Claude:claude-opus-5-5");
    w.sync();
    w.take("feat/x");
    let why = w.push(&bad, "wip/feat-x").unwrap_err();
    assert!(why.contains(&bad[..12]) && !why.contains(&old[..12]), "{why}");
    // Onto main, every commit not on main is the push's own.
    let why = w.push(&next, "main").unwrap_err();
    assert!(why.contains(&old[..12]), "{why}");
}

#[test]
fn a_leased_replace_checks_every_commit_of_its_own_the_branch_tip_too() {
    let w = World::new("lease");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    // Pushed before the repository set the rule: an older commit at fault,
    // and a clean one on top.
    let old = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    let top = commit(&w.dev, "b.txt", "feat: b");
    w.take("feat/x");
    assert_eq!(w.push_default(&top, "wip/feat-x"), Ok(true));
    w.sync();
    // The top commit alone rewritten: a fast-forward would not take it,
    // and a replace may not carry the older commit at fault up again.
    sh(&w.dev, &["commit", "-q", "--amend", "-m", "feat: b, reworded"]);
    let rewrite = sh(&w.dev, &["rev-parse", "HEAD"]);
    w.take("feat/x");
    let why = w.git.push_with_lease(&w.cache, &local(&w.bare), &rewrite, "wip/feat-x", &top, PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains(&old[..12]) && why.contains("`no_ai_attribution` enabled") && why.contains("nothing was pushed"), "{why}");
    assert_eq!(w.on_origin("wip/feat-x").as_deref(), Some(top.as_str()), "nothing went up");
    // Rewritten clean from main: the replace goes up.
    sh(&w.dev, &["reset", "-q", "--hard", "main"]);
    let clean = commit(&w.dev, "a.txt", "feat: a");
    w.take("feat/x");
    let pushed = w.git.push_with_lease(&w.cache, &local(&w.bare), &clean, "wip/feat-x", &top, PushOptions { no_ai_attribution: true }).unwrap();
    assert!(pushed.pushed && pushed.old.as_deref() == Some(top.as_str()), "{pushed:?}");
    assert_eq!(w.on_origin("wip/feat-x").as_deref(), Some(clean.as_str()));
}

#[test]
fn a_long_trailer_is_cut_in_the_refusal() {
    let w = World::new("long");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let long = format!("Co-authored-by: Claude Code <noreply@anthropic.com> {}", "é".repeat(400));
    let c = commit(&w.dev, "a.txt", &format!("feat: a\n\n{long}"));
    w.take("feat/x");
    let why = w.push(&c, "wip/feat-x").unwrap_err();
    let line = why.lines().find(|line| line.contains("trailer:")).expect(&why);
    assert!(line.ends_with('…') && line.chars().count() < 240, "{line}");
}

#[test]
fn a_base_is_only_ever_a_commit() {
    let w = World::new("bases");
    let main = sh(&w.cache, &["rev-parse", "refs/remotes/origin/main"]);
    let out = w.cache.join("injected");
    for base in [format!("--output={}", out.display()), "-p".to_owned(), "main".to_owned()] {
        assert!(w.git.unclean_commits(&w.cache, &main, std::slice::from_ref(&base)).is_err(), "{base}");
    }
    assert!(!out.exists(), "no option reached git");
}

#[test]
fn an_ai_author_or_committer_is_refused() {
    let w = World::new("identity");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/a"]);
    let by_author = commit_as(("Claude (workhorse)", "owner@pill.invalid"), OWNER, &w.dev, "a.txt", "feat: a");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/c", "main"]);
    let by_committer = commit_as(OWNER, ("Claude", "noreply@anthropic.com"), &w.dev, "c.txt", "feat: c");
    w.take("feat/a");
    w.take("feat/c");
    let why = w.push(&by_author, "wip/feat-a").unwrap_err();
    assert!(why.contains(&format!("{} author: Claude (workhorse) <owner@pill.invalid>", &by_author[..12])), "{why}");
    let why = w.push(&by_committer, "refs/heads/wip/feat-c").unwrap_err();
    assert!(why.contains(&format!("{} committer: Claude <noreply@anthropic.com>", &by_committer[..12])), "{why}");
    assert!(!why.contains("author:"), "the author is the owner: {why}");
    assert_eq!((w.on_origin("wip/feat-a"), w.on_origin("wip/feat-c")), (None, None));
}

#[test]
fn a_branch_merged_into_main_is_no_longer_its_own() {
    let w = World::new("merged");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let bad = commit_as(("Codex", "codex@openai.com"), OWNER, &w.dev, "a.txt", "feat: a");
    w.take("feat/x");
    assert!(w.push(&bad, "wip/feat-x").is_err());
    // Taken onto main by hand: the commit is main's now, and the branch's
    // next commit on top of it goes up.
    sh(&w.dev, &["push", "-q", "origin", "feat/x:main"]);
    let next = commit(&w.dev, "b.txt", "feat: b");
    w.sync();
    w.take("feat/x");
    assert_eq!(w.push(&next, "wip/feat-x"), Ok(true));
}

#[test]
fn with_no_main_the_other_branches_are_the_base() {
    let w = World::new("nomain");
    // origin's default branch is `trunk`, not main.
    sh(&w.dev, &["push", "-q", "origin", "main:trunk"]);
    sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
    // An AI commit already on another wip branch is not a base.
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let bad = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    sh(&w.dev, &["push", "-q", "origin", "feat/x:wip/someone-else"]);
    let next = commit(&w.dev, "b.txt", "feat: b");
    w.sync();
    w.take("feat/x");
    let why = w.push(&next, "wip/feat-x").unwrap_err();
    assert!(why.contains(&bad[..12]) && !why.contains(&next[..12]), "{why}");
    assert!(why.contains("not on origin's non-wip branches") && !why.contains("origin/main"), "{why}");
    // On trunk, it is the base's.
    sh(&w.dev, &["push", "-q", "origin", &format!("{bad}:refs/heads/trunk")]);
    w.sync();
    assert_eq!(w.push(&next, "wip/feat-x"), Ok(true), "main's old AI commit and the trunk's are both below it");
}

/// On `feat/x` from the clone's HEAD: a commit with an AI trailer on a side
/// branch and one by an AI author beside it, merged with a clean merge
/// commit, so neither is under the other. Returns both and the merge.
fn merged_pair(dev: &Path) -> (String, String, String) {
    sh(dev, &["checkout", "-q", "-b", "feat/x"]);
    sh(dev, &["checkout", "-q", "-b", "side"]);
    let side = commit(dev, "side.txt", "feat: side\n\nCo-authored-by: Codex <codex@openai.com>");
    sh(dev, &["checkout", "-q", "feat/x"]);
    let beside = commit_as(("Claude Code", "x@pill.invalid"), OWNER, dev, "beside.txt", "feat: beside");
    sh(dev, &["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    (side, beside, sh(dev, &["rev-parse", "HEAD"]))
}

#[test]
fn merged_history_with_no_main_is_rewritten_from_where_it_left_the_base() {
    let w = World::new("merged-nomain");
    sh(&w.dev, &["push", "-q", "origin", "main:trunk"]);
    sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
    let fork = sh(&w.dev, &["rev-parse", "HEAD"]);
    let (side, beside, merge) = merged_pair(&w.dev);
    w.sync();
    w.take("feat/x");
    let why = w.push(&merge, "wip/feat-x").unwrap_err();
    assert!(why.contains("2 commit(s)") && why.contains(&side[..12]) && why.contains(&beside[..12]), "{why}");
    assert!(why.contains("not on origin's non-wip branches"), "{why}");
    // From a real commit, the one the branch left trunk at, never a name.
    assert!(why.contains(&format!("from {}, where the branch left origin's non-wip branches", &fork[..12])), "{why}");
    assert_eq!(rebase_args(&why), ["--rebase-merges", &fork[..12]]);
    assert!(!why.contains("rebase -i origin's") && !why.contains("rebase origin's") && !why.contains("--root"), "{why}");
    assert!(why.contains("set your own (a person's) identity") && !why.contains("owner"), "{why}");
    let (_, fixed) = followed(&w, &why);
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

#[test]
fn with_no_base_at_all_the_whole_history_counts_and_merged_history_is_rewritten_from_the_root() {
    let w = World::new("nobase");
    // A history of its own, and origin with no branch but wip ones.
    sh(&w.dev, &["checkout", "-q", "--orphan", "fresh"]);
    sh(&w.dev, &["rm", "-q", "-rf", "--cached", "."]);
    let root = commit(&w.dev, "root.txt", "root");
    sh(&w.dev, &["push", "-q", "origin", "fresh:wip/someone-else"]);
    sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/wip/someone-else"]);
    sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
    let (side, beside, merge) = merged_pair(&w.dev);
    w.sync();
    w.take("feat/x");
    let why = w.push(&merge, "wip/feat-x").unwrap_err();
    assert!(why.contains("2 commit(s) for wip/feat-x in the branch's history (origin has no non-wip branch to measure from, so all of it counts)"), "{why}");
    assert!(why.contains(&side[..12]) && why.contains(&beside[..12]) && !why.contains(&root[..12]), "{why}");
    assert!(!why.contains("not on this branch's history") && !why.contains("not on origin"), "{why}");
    assert!(why.contains("from the branch's root commit") && why.contains("`git rebase -i --rebase-merges --root`"), "{why}");
    assert!(!why.contains("rebase -i this") && !why.contains("rebase -i origin's"), "{why}");
    // The default branch heard, a wip one: `origin/HEAD` is another name for
    // it, never a non-wip branch to measure from or to rewrite from.
    w.git.ls_remote(&w.cache, &local(&w.bare), false, false).unwrap();
    assert_eq!(w.git.cached_default_branch(&w.cache).as_deref(), Some("wip/someone-else"));
    assert_eq!(w.push(&merge, "wip/feat-x").unwrap_err(), why);
    let (_, fixed) = followed(&w, &why);
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

/// origin holds wip branches alone, the one pushed to among them: what is
/// up already is not blamed again, and the refusal says what it measured by.
#[test]
fn with_only_wip_branches_what_the_target_holds_is_up_and_the_rest_counts() {
    let w = World::new("wip-only");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let old = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    sh(&w.dev, &["push", "-q", "origin", "feat/x:wip/feat-x", "feat/x:wip/someone-else"]);
    sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/wip/someone-else"]);
    sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
    let bad = commit(&w.dev, "b.txt", "feat: b\n\nCo-authored-by: Codex <codex@openai.com>");
    w.sync();
    w.take("feat/x");
    let why = w.push(&bad, "wip/feat-x").unwrap_err();
    assert!(why.contains("1 commit(s) for wip/feat-x not on origin's wip/feat-x (origin has no non-wip branch to measure from, so the rest of the branch's history counts) carry AI attribution"), "{why}");
    assert!(why.contains(&format!("{} trailer: Co-authored-by: Codex", &bad[..12])) && !why.contains(&format!("{} trailer", &old[..12])), "{why}");
    assert!(why.contains(&format!("`git rebase -i --rebase-merges {}^`", &bad[..12])) && !why.contains("--root"), "{why}");
    assert_eq!(w.on_origin("wip/feat-x").as_deref(), Some(old.as_str()), "nothing went up");
}

/// Makes origin's `main` its `master`, its default branch.
fn master_not_main(w: &World) {
    sh(&w.dev, &["push", "-q", "origin", "main:master"]);
    sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/master"]);
    sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
    w.sync();
}

/// With no `main`, a push to a branch that is no wip one is not excused a
/// commit for its being on some other branch (`develop`), as it is not where
/// there is a `main`: whether the cache heard origin's default branch (as a
/// symref, or the plain ref a repository joined to it holds) or never did.
#[test]
fn with_no_main_a_push_to_a_non_wip_branch_is_not_excused_by_another_branch() {
    let w = World::new("master");
    master_not_main(&w);
    sh(&w.dev, &["checkout", "-q", "-b", "develop"]);
    let bad = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    sh(&w.dev, &["push", "-q", "origin", "develop"]);
    let next = commit(&w.dev, "b.txt", "feat: b");
    w.sync();
    w.take("develop");
    let refused = |branch: &str, base: &str| {
        let why = w.push(&next, branch).unwrap_err();
        assert!(why.contains(&format!("1 commit(s) for {branch} not on {base} carry AI attribution")) && why.contains(&format!("{} trailer", &bad[..12])), "{why}");
        assert!(why.contains(&format!("`git rebase -i --rebase-merges {}^`", &bad[..12])), "{why}");
    };
    // Never heard: by the branch pushed to alone.
    assert_eq!(w.git.cached_default_branch(&w.cache), None);
    refused("master", "origin/master");
    // Heard: by the default branch, a branch origin lacks too.
    w.git.ls_remote(&w.cache, &local(&w.bare), false, false).unwrap();
    assert_eq!(w.git.cached_default_branch(&w.cache).as_deref(), Some("master"));
    refused("master", "origin's default branch");
    refused("review/x", "origin's default branch");
    let master = sh(&w.cache, &["rev-parse", "refs/remotes/origin/master"]);
    sh(&w.cache, &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"]);
    sh(&w.cache, &["update-ref", "refs/remotes/origin/HEAD", &master]);
    assert_eq!(w.git.cached_default_branch(&w.cache), None);
    refused("master", "origin's default branch");
    assert_eq!((w.on_origin("master"), w.on_origin("review/x")), (Some(master), None), "nothing went up");
    // Onto develop, which holds it, and for a wip branch cut from develop,
    // it is up already.
    assert_eq!(w.push(&next, "wip/feat-x"), Ok(true));
    assert_eq!(w.push(&next, "develop"), Ok(true));
}

/// With no `main`, a replaced branch's own tip is no base: the commits at
/// fault it held are checked again, as they are where there is a `main`.
#[test]
fn with_no_main_a_replaced_feature_branch_is_not_its_own_base() {
    let w = World::new("master-lease");
    master_not_main(&w);
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let bad = commit(&w.dev, "a.txt", "feat: a\n\nGenerated-by: Gemini");
    let top = commit(&w.dev, "b.txt", "feat: b");
    sh(&w.dev, &["push", "-q", "origin", "feat/x"]);
    sh(&w.dev, &["commit", "-q", "--amend", "-m", "feat: b, reworded"]);
    let rewrite = sh(&w.dev, &["rev-parse", "HEAD"]);
    w.sync();
    w.take("feat/x");
    let unheard = w.git.no_ai_attribution_with(&w.cache, &rewrite, "feat/x", false).unwrap_err();
    assert!(unheard.contains("not on origin's non-wip branches") && unheard.contains(&bad[..12]), "{unheard}");
    let why = w.git.push_with_lease(&w.cache, &local(&w.bare), &rewrite, "feat/x", &top, PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains("not on origin's default branch") && why.contains(&bad[..12]), "{why}");
    assert_eq!(w.on_origin("feat/x").as_deref(), Some(top.as_str()), "nothing went up");
}

/// Of several bases, the rewrite starts at the nearest the branch left.
#[test]
fn merged_history_is_rewritten_from_the_nearest_of_several_bases() {
    let w = World::new("nearest");
    master_not_main(&w);
    let master = sh(&w.dev, &["rev-parse", "HEAD"]);
    sh(&w.dev, &["checkout", "-q", "-b", "develop"]);
    let fork = commit(&w.dev, "dev.txt", "develop: on");
    let (_, _, merge) = merged_pair(&w.dev);
    sh(&w.dev, &["checkout", "-q", "develop"]);
    commit(&w.dev, "dev2.txt", "develop: further on");
    // Names on either side of develop's, so its place in the list is no matter.
    sh(&w.dev, &["push", "-q", "origin", "develop", &format!("{master}:refs/heads/aaa"), &format!("{master}:refs/heads/zzz")]);
    w.sync();
    w.take("feat/x");
    let why = w.push(&merge, "wip/feat-x").unwrap_err();
    assert!(why.contains("2 commit(s)") && why.contains(&format!("from {}, where the branch left origin's non-wip branches", &fork[..12])), "{why}");
    assert_eq!(rewrite_from(&why), fork[..12]);
}

/// A push cut from another non-wip branch (`develop`), merges in it, is
/// rewritten from where it left that branch, whose commits are other
/// people's, not from where that left the default one: with a `main` and
/// with none. Never from a nearer branch that holds a commit at fault.
#[test]
fn merged_history_cut_from_another_branch_never_re_authors_that_branchs_commits() {
    let w = World::new("cut-from-develop");
    let other = ("Other Person", "other@pill.invalid");
    sh(&w.dev, &["checkout", "-q", "-b", "develop"]);
    let one = commit_as(other, other, &w.dev, "dev1.txt", "develop: one");
    let fork = commit_as(other, other, &w.dev, "dev2.txt", "develop: two");
    let (side, beside, merge) = merged_pair(&w.dev);
    // `aaa` and `zzz` are nearer, and hold a commit at fault each.
    sh(&w.dev, &["push", "-q", "origin", "develop", &format!("{side}:refs/heads/aaa"), &format!("{beside}:refs/heads/zzz")]);
    w.sync();
    w.take("feat/x");
    let refused = |branch: &str, base: &str| {
        let why = w.push(&merge, branch).unwrap_err();
        assert!(why.contains(&format!("2 commit(s) for {branch} not on {base} carry AI attribution")) && why.contains(&side[..12]) && why.contains(&beside[..12]), "{why}");
        assert!(why.contains(&format!("rewrite them from {}, where the branch left origin/develop", &fork[..12])), "{why}");
        assert_eq!(rewrite_from(&why), fork[..12], "{why}");
        why
    };
    for branch in ["review/x", "wip/feat-x", "main"] {
        refused(branch, "origin/main");
    }
    master_not_main(&w);
    w.git.ls_remote(&w.cache, &local(&w.bare), false, false).unwrap();
    refused("master", "origin's default branch");
    let why = refused("review/x", "origin's default branch");
    // Followed: the commits at fault rewritten, develop's as they were.
    let (dir, fixed) = followed(&w, &why);
    assert_eq!(sh(&dir, &["rev-list", "--count", "--no-merges", &format!("{fork}..HEAD")]), "2");
    sh(&dir, &["merge-base", "--is-ancestor", &fork, "HEAD"]);
    assert_eq!(sh(&dir, &["rev-list", "--count", "--author=Other Person", "HEAD"]), "2", "{one} and {fork}");
    assert_eq!(w.push(&fixed, "review/x"), Ok(true));
}

/// Cut from `develop`, `main` merged in since: whichever it is rewritten
/// from, the other's commits are listed too. One of `main`'s carries an AI
/// trailer, excused for being there: it stays as it is, never copied under
/// an id that is on origin no more, so the rewrite as told goes up. Of the
/// branch's own, one stop each, whatever is at fault on it: a trailer and an
/// author both, an author, a trailer on someone else's, a committer alone.
#[test]
fn a_branch_that_left_two_of_origins_rewrites_the_named_commits_alone_in_one_pass() {
    let w = World::new("crossed");
    let (other, ai) = (("Other Person", "other@pill.invalid"), ("Claude Code", "x@pill.invalid"));
    let trailer = "Co-authored-by: Codex <codex@openai.com>";
    sh(&w.dev, &["checkout", "-q", "main"]);
    let theirs = commit_as(other, other, &w.dev, "theirs.txt", &format!("main: someone else's work\n\n{trailer}"));
    sh(&w.dev, &["checkout", "-q", "-b", "develop", "main~1"]);
    commit_as(other, other, &w.dev, "dev1.txt", "develop: one");
    let fork = commit_as(other, other, &w.dev, "dev2.txt", "develop: two");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let both = commit_as(ai, OWNER, &w.dev, "both.txt", &format!("feat: both\n\n{trailer}"));
    let author = commit_as(ai, OWNER, &w.dev, "author.txt", "feat: author");
    sh(&w.dev, &["merge", "-q", "--no-ff", "-m", "merge main", "main"]);
    let kept = commit_as(other, OWNER, &w.dev, "trailer.txt", &format!("feat: trailer\n\n{trailer}"));
    let committer = commit_as(other, ("Claude", "noreply@anthropic.com"), &w.dev, "committer.txt", "feat: committer");
    let top = commit_as(other, other, &w.dev, "top.txt", "feat: top");
    sh(&w.dev, &["push", "-q", "origin", "main", "develop"]);
    w.sync();
    w.take("feat/x");
    let why = w.push(&top, "review/x").unwrap_err();
    let from = &fork[..12];
    assert!(why.contains(&format!("rewrite them from {from}, where the branch left origin/develop")) && !why.contains(&theirs[..12]), "{why}");
    assert_eq!(rebase_args(&why), ["--rebase-merges", from]);
    let mut at_fault = named(&why);
    at_fault.sort();
    let mut expected = [(&both, vec!["author", "trailer"]), (&author, vec!["author"]), (&kept, vec!["trailer"]), (&committer, vec!["committer"])].map(|(sha, whats)| (sha[..12].to_owned(), whats.into_iter().map(str::to_owned).collect::<Vec<_>>()));
    expected.sort();
    assert_eq!(at_fault, expected, "{why}");
    assert!(why.contains("run `git commit --amend` (adding `--reset-author` where an AI author is named), deleting its AI trailer lines") && why.contains("them alone"), "{why}");
    let (dir, fixed) = followed(&w, &why);
    for (subject, author) in [("feat: both", "Pill Owner"), ("feat: author", "Pill Owner"), ("feat: trailer", "Other Person"), ("feat: committer", "Other Person"), ("feat: top", "Other Person"), ("main: someone else's work", "Other Person"), ("develop: one", "Other Person"), ("develop: two", "Other Person")] {
        assert_eq!(sh(&dir, &["log", "--format=%an", &format!("--grep=^{subject}$")]), author, "{subject}");
    }
    for origins in [&theirs, &fork] {
        sh(&dir, &["merge-base", "--is-ancestor", origins, "HEAD"]);
    }
    assert_eq!(w.push(&fixed, "review/x"), Ok(true));
}

/// Only the commits named are rewritten, so all are named, past the ones
/// said in full too: one pass over a branch an agent wrote whole is enough.
#[test]
fn every_commit_at_fault_is_named_so_one_pass_fixes_them_all() {
    let w = World::new("many");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let mut commits = Vec::new();
    for n in 0..14 {
        commits.push(commit_as(("Claude Code", "x@pill.invalid"), OWNER, &w.dev, &format!("{n}.txt"), &format!("feat: number {n}")));
    }
    w.take("feat/x");
    let why = w.push(&commits[13], "wip/feat-x").unwrap_err();
    assert!(why.contains("14 commit(s)") && why.contains("  (and 4 more: ") && !why.contains("the next push names"), "{why}");
    assert!(commits.iter().all(|sha| why.contains(&format!("{} author", &sha[..12]))), "{why}");
    let (_, fixed) = followed(&w, &why);
    assert_eq!(w.push(&fixed, "wip/feat-x"), Ok(true));
}

/// With no `main` and origin's default branch not yet heard, a tag is held
/// to it all the same: the first refused as an identical second one is, and
/// told what to do of a tag, not of a branch.
#[test]
fn a_tag_is_held_to_origins_default_branch_from_the_first() {
    let w = World::new("tag-master");
    master_not_main(&w);
    let clean = sh(&w.dev, &["rev-parse", "main"]);
    sh(&w.dev, &["checkout", "-q", "-b", "release/1.x"]);
    let bad = commit(&w.dev, "a.txt", "fix: a\n\nGenerated-by: Gemini");
    let top = commit(&w.dev, "b.txt", "fix: b");
    sh(&w.dev, &["push", "-q", "origin", "release/1.x"]);
    w.sync();
    assert_eq!(w.git.cached_default_branch(&w.cache), None);
    let tag = |tag: &str, at: &str| w.git.push_tag(&w.cache, &local(&w.bare), tag, at, None, PushOptions { no_ai_attribution: true });
    let why = tag("snap-1", &top).unwrap_err();
    assert!(why.contains("1 commit(s) for tag snap-1 not on origin's default branch carry AI attribution") && why.contains(&format!("{} trailer", &bad[..12])), "{why}");
    assert!(why.contains("push the tag at it (`git_tag` with its `handoff_id`)") && why.contains(&format!("`git rebase -i --rebase-merges {}^`", &bad[..12])), "{why}");
    assert!(!why.contains("force_with_lease") && !why.contains("branch_push") && !why.contains("wip/<slug>"), "{why}");
    assert_eq!(tag("snap-1", &top).unwrap_err(), why, "the same the second time");
    assert_eq!(sh(&w.bare, &["tag", "--list"]), "", "nothing went up");
    // On the default branch, it is up already.
    assert!(tag("snap-1", &clean).is_ok());
}

/// A branch on a history its base never had (origin's `main` begun afresh,
/// say) is told to replay its own changes onto the base, never to rewrite
/// what is mostly not its own from its root or its oldest commit at fault:
/// on a straight run, over a merge, and with no `main` to name.
#[test]
fn a_branch_sharing_no_history_with_its_base_is_told_to_replay_onto_it_never_to_rewrite_its_root() {
    let w = World::new("disjoint");
    let old = sh(&w.dev, &["rev-parse", "main"]);
    let at_fault = sh(&w.dev, &["rev-parse", "main~1"]);
    sh(&w.dev, &["checkout", "-q", "-b", "feat/straight"]);
    let straight = commit(&w.dev, "mine.txt", "feat: mine");
    sh(&w.dev, &["checkout", "-q", "main"]);
    let (_, _, merged) = merged_pair(&w.dev);
    sh(&w.dev, &["checkout", "-q", "--orphan", "fresh", "main"]);
    sh(&w.dev, &["commit", "-q", "-m", "v1.0.0"]);
    let new = sh(&w.dev, &["rev-parse", "HEAD"]);
    sh(&w.dev, &["push", "-q", "--force", "origin", "fresh:main", "fresh:wip/mine"]);
    w.sync();
    w.take("feat/straight");
    w.take("feat/x");
    for (commit, base, onto) in [(&straight, "origin/main", "origin/main"), (&merged, "origin/main", "origin/main"), (&merged, "origin's non-wip branches", "origin/<its default branch>")] {
        if base != "origin/main" {
            sh(&w.dev, &["push", "-q", "origin", "fresh:trunk"]);
            sh(&w.bare, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
            sh(&w.bare, &["update-ref", "-d", "refs/heads/main"]);
            w.sync();
        }
        let why = w.push(commit, "wip/feat-x").unwrap_err();
        assert!(why.contains(&format!("not on {base} carry AI attribution")) && why.contains(&at_fault[..12]), "{why}");
        assert!(why.contains(&format!("shares no common history with {base}")) && why.contains("`git_fetch`") && why.contains(&format!("`git rebase --onto {onto} <old-base>`")) && why.contains("`git cherry-pick`"), "{why}");
        assert!(!why.contains("--root") && !why.contains("rebase -i") && !why.contains("--exec"), "{why}");
        assert_eq!(w.on_origin("wip/feat-x"), None);
        // A replace says the unrelated history alone, before any commit's
        // attribution.
        let why = w.git.push_with_lease(&w.cache, &local(&w.bare), commit, "wip/mine", &new, PushOptions { no_ai_attribution: true }).unwrap_err();
        assert!(why.contains("shares no history with origin's default branch") && !why.contains("AI attribution"), "{why}");
        assert_eq!(w.on_origin("wip/mine").as_deref(), Some(new.as_str()));
    }
    // As told: only its own change, on the new main, with nothing at fault.
    sh(&w.dev, &["rebase", "-q", "--onto", "fresh", &old, "feat/straight"]);
    let replayed = sh(&w.dev, &["rev-parse", "HEAD"]);
    w.take("feat/straight");
    assert_eq!(w.push(&replayed, "wip/feat-x"), Ok(true));
}

/// The rule holds for every way the hub moves origin: a lease-guarded
/// replace of an unprotected branch that is no `wip/<slug>` (a pull
/// request's), and a tag, its commit's own history and its message both.
#[test]
fn a_replaced_feature_branch_and_a_tag_are_held_to_the_rule_too() {
    let w = World::new("tag-and-feat");
    sh(&w.dev, &["checkout", "-q", "-b", "feat/x"]);
    let ai = commit_as(("Claude (workhorse)", "noreply@anthropic.com"), OWNER, &w.dev, "a.txt", "feat: a");
    sh(&w.dev, &["push", "-q", "origin", "feat/x"]);
    w.sync();
    // A rewrite of feat/x that keeps the AI-authored commit: refused.
    let top = commit(&w.dev, "b.txt", "feat: b");
    w.take("feat/x");
    let why = w.git.push_with_lease(&w.cache, &local(&w.bare), &top, "feat/x", &ai, PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains(&ai[..12]) && why.contains("`no_ai_attribution` enabled"), "{why}");
    assert_eq!(w.on_origin("feat/x").as_deref(), Some(ai.as_str()));
    // Rewritten clean from main: replaced.
    sh(&w.dev, &["reset", "-q", "--hard", "main"]);
    let clean = commit(&w.dev, "a.txt", "feat: a");
    w.take("feat/x");
    assert!(w.git.push_with_lease(&w.cache, &local(&w.bare), &clean, "feat/x", &ai, PushOptions { no_ai_attribution: true }).unwrap().pushed);
    // A tag at the AI commit, or with an AI trailer: refused; a clean one goes.
    let why = w.git.push_tag(&w.cache, &local(&w.bare), "snap-1", &ai, None, PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains(&ai[..12]), "{why}");
    let why = w.git.push_tag(&w.cache, &local(&w.bare), "snap-1", &clean, Some("snap-1\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"), PushOptions { no_ai_attribution: true }).unwrap_err();
    assert!(why.contains("message carries AI attribution"), "{why}");
    // Without the rule, the AI commit takes a tag as any other does.
    assert!(w.git.push_tag(&w.cache, &local(&w.bare), "snap-0", &ai, None, PushOptions::default()).is_ok());
    let tagged = w.git.push_tag(&w.cache, &local(&w.bare), "snap-1", &clean, Some("Release one"), PushOptions { no_ai_attribution: true }).unwrap();
    assert!(tagged.annotated && tagged.commit == clean);
}
