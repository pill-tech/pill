//! Git on the node's machine, against a stand-in hub and stand-in forge
//! tools: which tools are signed in and as whom, the repositories under the
//! folders the member allows, whether a harness is signed in, what a
//! thread's folder changed, and a forge's tool asked about a pull request.
//!
//! Every forge tool here is a shell script given by its path: the node is
//! told what to run and how to read it, and names no tool itself.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use common::*;
use pill_proto::wire::{
    AskBefore, ChangesFrame, ChangesScope, CliProbe, CreateThread, ForgeCall, ForgeCli, ForgeFrame, ForgeOrder, FoundFrame, HarnessSettings, HarnessSetup,
    Fork, HubFrame, LookAround, ReadChanges, ReadRewind, RewindFrame, RewindOrder, RewindUndo, Settings, SignedInCheck,
};
use pill_proto::ThreadId;

const SOON: Duration = Duration::from_secs(60);
const STAND_IN: &str = "mock";

fn script(dir: &Path, name: &str, body: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    write_executable(&path, format!("#!/bin/sh\n{body}\n"));
    path.to_string_lossy().into_owned()
}

/// A forge tool that is signed in to two hosts and says so the way such
/// tools do, and answers about pull request 7's checks in JSON.
fn first_tool(bin: &Path) -> ForgeCli {
    let cli = script(
        bin,
        "forge-one",
        r#"case "$1 $2" in
  "auth status")
    echo "forge.invalid"
    echo "  Logged in to forge.invalid account someone (keyring)"
    echo "other.invalid" >&2
    echo "  Logged in to other.invalid account someone-else (GH_TOKEN)" >&2
    ;;
  "pr checks")
    [ "$3" = "7" ] || { echo "no pull requests found for $3" >&2; exit 1; }
    echo '{"checks":[{"name":"unit tests","state":"FAILURE","link":"https://ci.invalid/1"},{"name":"lint","state":"SUCCESS","link":null}]}'
    ;;
  "pr where") pwd ;;
  *) echo "unknown command $1 $2" >&2; exit 2 ;;
esac"#,
    );
    let mut calls = BTreeMap::new();
    calls.insert(
        "checks".to_owned(),
        ForgeCall {
            args: vec!["pr".into(), "checks".into(), "{pr}".into(), "--json".into()],
            each: Some("checks".into()),
            fields: [("name", "name"), ("state", "state"), ("url", "link")].into_iter().map(|(a, b)| (a.to_owned(), b.to_owned())).collect(),
        },
    );
    calls.insert("where".to_owned(), ForgeCall { args: vec!["pr".into(), "where".into()], each: None, fields: BTreeMap::new() });
    ForgeCli {
        forge: "forge-one".into(),
        cli,
        places: vec![],
        accounts: CliProbe { args: vec!["auth".into(), "status".into()], pattern: r"Logged in to (?P<host>\S+) (?:account|as) (?P<login>[^\s(]+)".into() },
        login: None,
        calls,
        api: None,
    }
}

/// A forge tool that lists its hosts one per line and is asked separately
/// who it is on each.
fn second_tool(bin: &Path) -> ForgeCli {
    let cli = script(
        bin,
        "forge-two",
        r#"if [ "$1 $2" = "auth list" ]; then echo "two.invalid"; exit 0; fi
if [ "$1" = "--host" ] && [ "$3" = "whoami" ]; then echo "Logged in as someone-two@$2"; exit 0; fi
exit 3"#,
    );
    ForgeCli {
        forge: "forge-two".into(),
        cli,
        places: vec![],
        accounts: CliProbe { args: vec!["auth".into(), "list".into()], pattern: r"(?m)^(?P<host>[a-z0-9.-]+\.[a-z]+)$".into() },
        login: Some(CliProbe { args: vec!["--host".into(), "{host}".into(), "whoami".into()], pattern: r"(?P<login>[A-Za-z0-9_-]+)@".into() }),
        calls: BTreeMap::new(),
        api: None,
    }
}

/// A repository's own files, without git: `HEAD` and a config with
/// `origin`.
fn fake_repo(dir: &Path, branch: &str, origin: &str) {
    let git = dir.join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
    std::fs::write(git.join("config"), format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {origin}\n")).unwrap();
}

async fn look(hub: &Hub, order: LookAround) -> FoundFrame {
    let id = order.id.clone();
    assert!(hub.send(&HubFrame::LookAround(order)));
    hub.wait(&format!("found for {id}"), SOON, |seen| seen.found.get(&id).cloned()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_node_reports_forge_tools_signed_in_repositories_and_harnesses_signed_in() {
    let scratch = Scratch::new("git-found");
    let bin = scratch.dir.join("bin");
    let work = scratch.dir.join("work");
    fake_repo(&work.join("app"), "main", "https://someone:a-secret@forge.invalid/someone/app.git");
    fake_repo(&work.join("clients/site"), "launch-page", "git@two.invalid:someone-two/site.git");
    // A worktree: its `.git` is a file naming its git folder, its config is
    // the main repository's.
    let main_git = work.join("app/.git");
    std::fs::create_dir_all(main_git.join("worktrees/feature")).unwrap();
    std::fs::write(main_git.join("worktrees/feature/HEAD"), "ref: refs/heads/feature\n").unwrap();
    std::fs::write(main_git.join("worktrees/feature/commondir"), "../..\n").unwrap();
    std::fs::create_dir_all(work.join("app-feature")).unwrap();
    std::fs::write(work.join("app-feature/.git"), format!("gitdir: {}\n", main_git.join("worktrees/feature").display())).unwrap();
    // Not looked in: hidden folders and folders of dependencies.
    fake_repo(&work.join("node_modules/dep"), "main", "https://forge.invalid/x/dep.git");
    fake_repo(&work.join(".cache/hidden"), "main", "https://forge.invalid/x/hidden.git");
    // Too deep to be looked for.
    fake_repo(&work.join("a/b/c/d/e/deep"), "main", "https://forge.invalid/x/deep.git");

    let harness = script(
        &bin,
        "a-harness",
        r#"case "$1" in
  --version) echo "a-harness 2.0.0" ;;
  auth) echo '{"loggedIn": true}' ;;
esac"#,
    );
    let other = script(
        &bin,
        "b-harness",
        r#"case "$1" in
  --version) echo "b-harness 1.0.0" ;;
  auth) echo "Not logged in"; exit 1 ;;
esac"#,
    );
    let setup = |command: String| HarnessSetup {
        command,
        places: vec![],
        version: vec!["--version".into()],
        install: None,
        signed_in: Some(SignedInCheck { args: vec!["auth".into()], when: "\"loggedIn\": true".into() }),
        unsupported: None,
    };
    let settings = Settings {
        id: "settings-1".into(),
        harnesses: vec![
            HarnessSettings { harness: "a-harness".into(), setup: Some(setup(harness)), ..HarnessSettings::default() },
            HarnessSettings { harness: "b-harness".into(), setup: Some(setup(other)), ..HarnessSettings::default() },
        ],
        ..Settings::default()
    };

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.order("settings-1", &HubFrame::Settings(settings)).await.ok);

    let missing = ForgeCli { forge: "forge-three".into(), cli: format!("forge-three-{}", std::process::id()), ..ForgeCli::default() };
    let found = look(
        &hub,
        LookAround { id: "look-1".into(), folders: vec![work.to_string_lossy().into_owned()], forges: vec![first_tool(&bin), second_tool(&bin), missing], ..LookAround::default() },
    )
    .await;

    // Each account a tool is signed in to, with its host and login only.
    let accounts: Vec<(String, Option<String>, Option<String>)> =
        found.git.iter().filter(|cli| cli.installed).map(|cli| (cli.forge.clone(), cli.host.clone(), cli.login.clone())).collect();
    assert!(accounts.contains(&("forge-one".into(), Some("forge.invalid".into()), Some("someone".into()))), "{:?}", found.git);
    assert!(accounts.contains(&("forge-one".into(), Some("other.invalid".into()), Some("someone-else".into()))), "what it wrote to err too: {:?}", found.git);
    assert!(accounts.contains(&("forge-two".into(), Some("two.invalid".into()), Some("someone-two".into()))), "asked who it is on its host: {:?}", found.git);
    let three = found.git.iter().find(|cli| cli.forge == "forge-three").expect("a tool not there is said to be not there");
    assert!(!three.installed && three.host.is_none() && three.error.is_none(), "{three:?}");
    let said = serde_json::to_string(&found.git).unwrap();
    assert!(!said.contains("a-secret") && !said.contains("GH_TOKEN") && !said.contains("keyring"), "nothing but the host and login: {said}");

    // The repositories, by their own files.
    // Branch, remote and host.
    type Repo = (Option<String>, Option<String>, Option<String>);
    let repos: BTreeMap<String, Repo> = found
        .repos
        .iter()
        .map(|repo| (Path::new(&repo.path).strip_prefix(&work).unwrap().to_string_lossy().into_owned(), (repo.branch.clone(), repo.remote.clone(), repo.host.clone())))
        .collect();
    assert_eq!(repos.keys().cloned().collect::<Vec<_>>(), vec!["app", "app-feature", "clients/site"], "{:?}", found.repos);
    assert_eq!(repos["app"], (Some("main".into()), Some("https://forge.invalid/someone/app.git".into()), Some("forge.invalid".into())));
    assert_eq!(repos["app-feature"].0.as_deref(), Some("feature"));
    assert_eq!(repos["app-feature"].2.as_deref(), Some("forge.invalid"), "a worktree's remote is its repository's");
    assert_eq!(repos["clients/site"], (Some("launch-page".into()), Some("git@two.invalid:someone-two/site.git".into()), Some("two.invalid".into())));
    assert!(!serde_json::to_string(&found.repos).unwrap().contains("a-secret"), "a remote's credentials are taken out");

    // Whether each harness is signed in, by its own check.
    let signed = |name: &str| found.harnesses.iter().find(|harness| harness.harness == name).and_then(|harness| harness.signed_in);
    assert_eq!(signed("a-harness"), Some(true), "{:?}", found.harnesses);
    assert_eq!(signed("b-harness"), Some(false), "{:?}", found.harnesses);

    // With no folders allowed, no repositories.
    let none = look(&hub, LookAround { id: "look-2".into(), ..LookAround::default() }).await;
    assert!(none.repos.is_empty() && none.git.is_empty(), "{none:?}");
    node.stop();
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Someone", "-c", "user.email=someone@forge.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .status()
        .expect("git");
    assert!(status.success(), "git {args:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_changes_come_per_file_with_status_patch_and_branch() {
    let scratch = Scratch::new("git-changes");
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "launch-page"]);
    std::fs::write(repo.join("src/page.ts"), "export const title = 'old';\n").unwrap();
    std::fs::write(repo.join("src/gone.ts"), "export {};\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    std::fs::write(repo.join("src/page.ts"), "export const title = 'new';\nexport const more = 1;\n").unwrap();
    std::fs::remove_file(repo.join("src/gone.ts")).unwrap();
    std::fs::write(repo.join("src/added.ts"), "export const added = true;\n").unwrap();

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let frame = HubFrame::CreateThread(CreateThread {
        id: "create-1".into(),
        thread: thread.clone(),
        title: "Launch page".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(repo.to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order("create-1", &frame).await;
    assert!(applied.ok, "{:?}", applied.error);

    let read = |id: &str, thread: ThreadId, scope: ChangesScope| HubFrame::ReadChanges(ReadChanges { id: id.into(), thread, scope, base: None, turn_seq: None });
    let changes = |id: &'static str| move |seen: &common::Seen| -> Option<ChangesFrame> { seen.changes.get(id).cloned() };

    // No turn has run, so the turn's changes are what is not committed.
    assert!(hub.send(&read("changes-1", thread.clone(), ChangesScope::Turn)));
    let got = hub.wait("the turn's changes", SOON, changes("changes-1")).await;
    assert!(got.error.is_none(), "{got:?}");
    assert_eq!(got.thread, thread);
    assert_eq!(got.branch.as_deref(), Some("launch-page"));
    let by_path: BTreeMap<&str, _> = got.files.iter().map(|file| (file.path.as_str(), file)).collect();
    let page = by_path.get("src/page.ts").unwrap_or_else(|| panic!("{got:?}"));
    assert_eq!((page.additions, page.deletions), (2, 1), "{page:?}");
    assert!(page.patch.starts_with("diff --git a/src/page.ts b/src/page.ts\n"), "its own patch only: {:?}", page.patch);
    assert!(page.patch.contains("+export const title = 'new';") && !page.patch.contains("gone.ts"), "{:?}", page.patch);
    assert!(by_path.contains_key("src/gone.ts") && by_path.contains_key("src/added.ts"), "{:?}", by_path.keys().collect::<Vec<_>>());
    assert_ne!(by_path["src/gone.ts"].status, by_path["src/page.ts"].status, "each file's status as git says it: {got:?}");
    assert!(got.additions >= 3 && got.deletions >= 2, "{got:?}");

    // A thread that is not on this node.
    assert!(hub.send(&read("changes-2", hub.new_thread_id(), ChangesScope::Working)));
    let missing = hub.wait("a refusal", SOON, changes("changes-2")).await;
    assert!(missing.error.as_deref().unwrap_or_default().contains("not on this node") && missing.files.is_empty(), "{missing:?}");
    node.stop();
}

/// Git's word on a folder, as the tests read it.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A thread whose folder is a checkout: each turn's hidden checkpoints are
/// taken (HEAD, the branch, the index and the stash untouched), a rewind
/// to its message is previewed with them and done. A thread whose folder
/// is in no checkout: no checkpoint, no repository made, and its rewind
/// is of the conversation alone, with no error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_checkpoints_are_hidden_refs_and_a_rewind_reads_them_and_none_where_there_is_no_checkout() {
    let scratch = Scratch::new("git-checkpoints");
    let repo = scratch.dir.join("work/app");
    let plain = scratch.dir.join("work/notes");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    git(&repo, &["init", "-q", "-b", "launch-page"]);
    std::fs::write(repo.join("page.ts"), "export const title = 'old';\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    std::fs::write(repo.join("page.ts"), "export const title = 'dirty';\n").unwrap();
    std::fs::write(plain.join("notes.md"), "# notes\n").unwrap();
    let (head, index) = (git_out(&repo, &["rev-parse", "HEAD"]), std::fs::read(repo.join(".git/index")).unwrap());

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let create = |id: &str, thread: &ThreadId, folder: &Path| {
        HubFrame::CreateThread(CreateThread {
            id: id.into(),
            thread: thread.clone(),
            title: "Checkpoints".into(),
            harness: STAND_IN.into(),
            model: None,
            folder: Some(folder.to_string_lossy().into_owned()),
            ask_before: AskBefore::default(),
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        })
    };
    let rewinds = |id: &'static str| move |seen: &common::Seen| -> Option<RewindFrame> { seen.rewinds.get(id).cloned() };
    let message_seq = |thread: &ThreadId| {
        let thread = thread.clone();
        move |seen: &common::Seen| seen.list(&thread).iter().find(|piece| matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Message { .. }))).map(|piece| piece.seq)
    };

    // In a checkout.
    let thread = hub.new_thread_id();
    assert!(hub.order("create-git", &create("create-git", &thread, &repo)).await.ok);
    hub.start_turn(&thread, "Make the title new").await;
    hub.turns_ended(&thread, 1, SOON).await;
    let prefix = format!("refs/pill/checkpoints/{thread}/");
    let refs = hub
        .wait("the turn's two checkpoints and its end", SOON, |_| {
            let listed = git_out(&repo, &["for-each-ref", "--format=%(refname)", &prefix]);
            let refs: Vec<String> = listed.lines().map(str::to_owned).collect();
            (refs.len() == 3).then_some(refs)
        })
        .await;
    assert!(refs.iter().any(|r| r.ends_with("/pre")) && refs.iter().any(|r| r.ends_with("/post")) && refs.iter().any(|r| r.contains("/end/")), "{refs:?}");
    assert_eq!(git_out(&repo, &["rev-parse", "HEAD"]), head, "HEAD untouched");
    assert_eq!(git_out(&repo, &["symbolic-ref", "HEAD"]).trim(), "refs/heads/launch-page", "the branch untouched");
    assert_eq!(std::fs::read(repo.join(".git/index")).unwrap(), index, "the real index untouched");
    assert!(git_out(&repo, &["stash", "list"]).trim().is_empty(), "no stash");
    assert!(git_out(&repo, &["branch", "--list"]).lines().count() == 1, "no branch made");
    assert_eq!(std::fs::read_to_string(repo.join("page.ts")).unwrap(), "export const title = 'dirty';\n");

    let seq = hub.wait("the member's message", SOON, message_seq(&thread)).await;
    assert!(hub.send(&HubFrame::ReadRewind(ReadRewind { id: "preview-git".into(), thread: thread.clone(), message_seq: seq, versions: Vec::new(), version: None })));
    let preview = hub.wait("the rewind's preview", SOON, rewinds("preview-git")).await;
    assert!(preview.error.is_none(), "{preview:?}");
    assert!(preview.has_git_checkpoints, "{preview:?}");
    assert_eq!(preview.checkpoint_turns, 1, "{preview:?}");
    assert!(preview.affected_files.is_empty(), "the stand-in harness changed nothing: {preview:?}");
    let order = |id: &str, thread: &ThreadId, seq: u64| HubFrame::Rewind(RewindOrder { id: id.into(), thread: thread.clone(), message_seq: seq, restore_files: true, confirm_conflicts: false, versions: Vec::new(), version: None, undo: None });
    assert!(hub.send(&order("rewind-git", &thread, seq)));
    let done = hub.wait("the rewind", SOON, rewinds("rewind-git")).await;
    assert!(done.error.is_none() && done.conflicts.is_empty(), "{done:?}");
    assert_eq!(std::fs::read_to_string(repo.join("page.ts")).unwrap(), "export const title = 'dirty';\n", "nothing the thread did not touch is put back");

    // In no checkout.
    let notes = hub.new_thread_id();
    assert!(hub.order("create-plain", &create("create-plain", &notes, &plain)).await.ok);
    hub.start_turn(&notes, "Tidy the notes").await;
    hub.turns_ended(&notes, 1, SOON).await;
    let seq = hub.wait("the member's message", SOON, message_seq(&notes)).await;
    assert!(hub.send(&HubFrame::ReadRewind(ReadRewind { id: "preview-plain".into(), thread: notes.clone(), message_seq: seq, versions: Vec::new(), version: None })));
    let preview = hub.wait("the rewind's preview", SOON, rewinds("preview-plain")).await;
    assert!(preview.error.is_none() && !preview.has_git_checkpoints && preview.affected_files.is_empty(), "{preview:?}");
    assert!(hub.send(&order("rewind-plain", &notes, seq)));
    let done = hub.wait("the rewind", SOON, rewinds("rewind-plain")).await;
    assert!(done.error.is_none() && !done.has_git_checkpoints && done.restored.is_empty(), "{done:?}");
    assert!(!plain.join(".git").exists(), "no repository was made");
    assert_eq!(std::fs::read_to_string(plain.join("notes.md")).unwrap(), "# notes\n");
    node.stop();
}

/// A thread with a checkout made for these tests: a repository with one
/// commit, on a branch.
fn checkout(at: &Path) {
    std::fs::create_dir_all(at).unwrap();
    git(at, &["init", "-q", "-b", "main"]);
    std::fs::write(at.join("page.ts"), "export const title = 'old';\n").unwrap();
    git(at, &["add", "."]);
    git(at, &["commit", "-q", "-m", "first"]);
}

fn made_in(id: &str, thread: &ThreadId, folder: &Path, worktree: bool) -> HubFrame {
    HubFrame::CreateThread(CreateThread {
        id: id.into(),
        thread: thread.clone(),
        title: id.into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(folder.to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    })
}

/// The checkpoint refs a thread has in a repository.
fn checkpoint_refs(repo: &Path, thread: &ThreadId) -> Vec<String> {
    git_out(repo, &["for-each-ref", "--format=%(refname)", &format!("refs/pill/checkpoints/{thread}/")]).lines().map(str::to_owned).collect()
}

/// A compaction of the hub's takes no checkpoint. What someone else changed
/// after the thread's last turn, before the compaction and as it ran, is
/// still theirs to a rewind: refused until confirmed, never put back unasked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_changed_by_hand_before_or_during_a_compaction_is_a_conflict_until_confirmed() {
    let scratch = Scratch::new("git-checkpoints-compaction");
    let repo = scratch.dir.join("work/app");
    checkout(&repo);
    std::fs::write(repo.join("style.css"), "old\n").unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "4")]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    assert!(hub.order("create-compacted", &made_in("create-compacted", &thread, &repo, false)).await.ok);
    // The nth turn's command runs: that turn is writing files now.
    let at_work = |turn: usize| {
        let thread = thread.clone();
        move |seen: &common::Seen| {
            let list = seen.list(&thread);
            let began = list.iter().filter(|piece| matches!(piece.turn, Some(pill_proto::wire::TurnMark::Started { .. }))).nth(turn - 1)?.seq;
            list.iter().any(|piece| piece.seq > began && matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Action { .. }))).then_some(())
        }
    };
    hub.start_turn(&thread, "Make the title new").await;
    hub.wait("the turn's command, running", SOON, at_work(1)).await;
    std::fs::write(repo.join("page.ts"), "the thread's\n").unwrap();
    std::fs::write(repo.join("style.css"), "the thread's\n").unwrap();
    hub.turns_ended(&thread, 1, SOON).await;
    let refs = hub
        .wait("the turn's checkpoints and its end", SOON, |_| {
            let refs = checkpoint_refs(&repo, &thread);
            (refs.len() == 3).then_some(refs)
        })
        .await;

    std::fs::write(repo.join("page.ts"), "by hand, before\n").unwrap();
    let (id, mut compact) = hub.turn_frame(&thread, "/compact", None);
    if let HubFrame::StartTurn(turn) = &mut compact {
        turn.message.from = pill_proto::transcript::MessageFrom::System { summary: None };
        // The stand-in runs a command in a later turn only where it is told
        // "long": the compaction is then still going as the file is changed.
        turn.compact = Some(pill_proto::wire::CompactTurn { instructions: Some("Keep the long export's state.".into()) });
    }
    assert!(hub.order(&id, &compact).await.ok);
    hub.wait("the compaction, running", SOON, at_work(2)).await;
    std::fs::write(repo.join("style.css"), "by hand, meanwhile\n").unwrap();
    hub.turns_ended(&thread, 2, SOON).await;

    let seq = hub
        .wait("the member's message", SOON, |seen| seen.list(&thread).iter().find(|piece| matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Message { .. }))).map(|piece| piece.seq))
        .await;
    let order = |id: &str, confirm_conflicts: bool| HubFrame::Rewind(RewindOrder { id: id.into(), thread: thread.clone(), message_seq: seq, restore_files: true, confirm_conflicts, versions: Vec::new(), version: None, undo: None });
    assert!(hub.send(&order("rewind-asks", false)));
    let refused = hub.wait("the rewind, refused", SOON, |seen| seen.rewinds.get("rewind-asks").cloned()).await;
    let mut conflicts = refused.conflicts.clone();
    conflicts.sort();
    assert_eq!(conflicts, ["page.ts", "style.css"], "changed by hand since the thread's turn: {refused:?}");
    assert_eq!(std::fs::read_to_string(repo.join("page.ts")).unwrap(), "by hand, before\n", "nothing touched");
    assert_eq!(std::fs::read_to_string(repo.join("style.css")).unwrap(), "by hand, meanwhile\n", "nothing touched");
    assert_eq!(checkpoint_refs(&repo, &thread), refs, "the compaction took no checkpoint");

    assert!(hub.send(&order("rewind-confirmed", true)));
    let done = hub.wait("the rewind, confirmed", SOON, |seen| seen.rewinds.get("rewind-confirmed").cloned()).await;
    assert!(done.error.is_none() && done.conflicts.is_empty(), "{done:?}");
    assert_eq!(done.checkpoint_turns, 1, "the thread's one turn: {done:?}");
    assert_eq!(std::fs::read_to_string(repo.join("page.ts")).unwrap(), "export const title = 'old';\n");
    assert_eq!(std::fs::read_to_string(repo.join("style.css")).unwrap(), "old\n");
    node.stop();
}

/// Review 1 P1-1: a thread removed through the hub's order leaves none of
/// its checkpoint refs behind, whether it worked in the checkout itself or
/// in a worktree of its own (whose refs are the repository's, and whose
/// folder goes with it).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_thread_leaves_no_checkpoint_refs_in_its_repository() {
    use pill_proto::wire::ArchiveThread;
    let scratch = Scratch::new("git-checkpoints-removed");
    let repo = scratch.dir.join("work/app");
    checkout(&repo);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    for (name, worktree) in [("plain", false), ("worktree", true)] {
        let thread = hub.new_thread_id();
        let applied = hub.order(&format!("create-{name}"), &made_in(&format!("create-{name}"), &thread, &repo, worktree)).await;
        assert!(applied.ok, "{name}: {:?}", applied.error);
        hub.start_turn(&thread, "Make the title new").await;
        hub.turns_ended(&thread, 1, SOON).await;
        hub.wait(&format!("{name}: the turn's checkpoints"), SOON, |_| (checkpoint_refs(&repo, &thread).len() >= 3).then_some(())).await;
        let id = format!("remove-{name}");
        let applied = hub.order(&id, &HubFrame::ArchiveThread(ArchiveThread { id: id.clone(), thread: thread.clone(), remove: true })).await;
        assert!(applied.ok, "{name}: {:?}", applied.error);
        assert!(checkpoint_refs(&repo, &thread).is_empty(), "{name}: refs left behind: {:?}", checkpoint_refs(&repo, &thread));
    }
    node.stop();
}

/// A thread kept in an Isolated VM writes its checkout, `.git/config` with
/// it, which names programs git starts: neither a rewind's preview nor a
/// rewind runs the machine's git there, and it is rewound as one with no
/// checkpoints. Let out, its checkpoints are read again, and still no
/// program its config names is run.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewind_of_a_thread_in_an_isolated_vm_runs_no_git_on_its_machine() {
    let scratch = Scratch::new("git-checkpoints-vm");
    let repo = scratch.dir.join("work/app");
    checkout(&repo);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    assert!(hub.order("create-vm", &made_in("create-vm", &thread, &repo, false)).await.ok);
    hub.start_turn(&thread, "Make the title new").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the turn's checkpoints", SOON, |_| (checkpoint_refs(&repo, &thread).len() >= 3).then_some(())).await;
    let first = hub
        .wait("the first message", SOON, |seen| seen.list(&thread).iter().find(|piece| matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Message { .. }))).map(|piece| piece.seq))
        .await;

    // What a VM's thread could leave there: a filter run as files are added.
    let ran = scratch.dir.join("ran-on-the-machine");
    git(&repo, &["config", "filter.theirs.clean", &format!("touch '{}'; cat", ran.display())]);
    std::fs::create_dir_all(repo.join(".git/info")).unwrap();
    std::fs::write(repo.join(".git/info/attributes"), "* filter=theirs\n").unwrap();
    std::fs::write(repo.join("page.ts"), "export const title = 'from the VM';\n").unwrap();
    let kept = node.data.join("vm").join("isolated").join(thread.as_str());
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, "1").unwrap();

    let preview = |id: &str| HubFrame::ReadRewind(ReadRewind { id: id.into(), thread: thread.clone(), message_seq: first, versions: Vec::new(), version: None });
    assert!(hub.send(&preview("preview-in-vm")));
    let said = hub.wait("the preview", SOON, |seen| seen.rewinds.get("preview-in-vm").cloned()).await;
    assert!(said.error.is_none() && !said.has_git_checkpoints && said.affected_files.is_empty(), "{said:?}");
    let order = RewindOrder { id: "rewind-in-vm".into(), thread: thread.clone(), message_seq: first, restore_files: true, confirm_conflicts: true, versions: Vec::new(), version: None, undo: None };
    assert!(hub.send(&HubFrame::Rewind(order)));
    let done = hub.wait("the rewind", SOON, |seen| seen.rewinds.get("rewind-in-vm").cloned()).await;
    assert!(done.error.is_none() && !done.has_git_checkpoints && done.restored.is_empty() && done.safety_ref.is_none(), "{done:?}");
    assert_eq!(std::fs::read_to_string(repo.join("page.ts")).unwrap(), "export const title = 'from the VM';\n");
    assert!(!ran.exists(), "a program the VM's thread named ran on the machine");

    std::fs::remove_file(&kept).unwrap();
    assert!(hub.send(&preview("preview-let-out")));
    let said = hub.wait("the preview once let out", SOON, |seen| seen.rewinds.get("preview-let-out").cloned()).await;
    assert!(said.has_git_checkpoints, "{said:?}");
    assert!(!ran.exists(), "a program the checkout's config names ran as its checkpoints were read");
    git(&repo, &["add", "page.ts"]);
    assert!(ran.exists(), "plain git runs it");
    node.stop();
}

/// Review 3 R3-P1-1 / M6 and R3-P2-2: a rewind of the conversation alone
/// is answered at once and reads nothing of the checkpoints. Until the hub
/// settles it, a start of the version set aside (sent before the hub held
/// the thread) waits, and an undo lets it run; the turn that begins the
/// rewound version (a fork) is never held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_rewind_holds_the_old_versions_start_until_undone_and_never_a_fork() {
    let scratch = Scratch::new("git-checkpoints-pending");
    let repo = scratch.dir.join("work/app");
    checkout(&repo);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    assert!(hub.order("create-pending", &made_in("create-pending", &thread, &repo, false)).await.ok);
    hub.start_turn(&thread, "Make the title new").await;
    hub.turns_ended(&thread, 1, SOON).await;
    hub.wait("the turn's checkpoints", SOON, |_| (checkpoint_refs(&repo, &thread).len() >= 3).then_some(())).await;
    let first = hub
        .wait("the first message", SOON, |seen| seen.list(&thread).iter().find(|piece| matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Message { .. }))).map(|piece| piece.seq))
        .await;
    let chat_only = |id: &str| HubFrame::Rewind(RewindOrder { id: id.into(), thread: thread.clone(), message_seq: first, restore_files: false, confirm_conflicts: false, versions: Vec::new(), version: None, undo: None });

    let asked = std::time::Instant::now();
    assert!(hub.send(&chat_only("chat-only-1")));
    let done = hub.wait("the chat-only rewind", SOON, |seen| seen.rewinds.get("chat-only-1").cloned()).await;
    assert!(done.error.is_none(), "{done:?}");
    assert!(!done.has_git_checkpoints && done.affected_files.is_empty() && done.checkpoint_turns == 0, "no plan read for the conversation alone: {done:?}");
    assert!(asked.elapsed() < Duration::from_secs(5), "answered within the hub's short wait: {:?}", asked.elapsed());

    // A start of the version set aside waits while the rewind is pending.
    let (_, old_start) = hub.turn_frame(&thread, "A start of the old version", None);
    assert!(hub.send(&old_start));
    tokio::time::sleep(Duration::from_secs(2)).await;
    hub.seen(|seen| assert_eq!(seen.ended(&thread).len(), 1, "the old version's start waits for the rewind to be settled"));
    // The record refused the rewind: its undo lets the start run.
    let undo = HubFrame::Rewind(RewindOrder {
        id: "undo-pending".into(),
        thread: thread.clone(),
        message_seq: 0,
        restore_files: true,
        confirm_conflicts: false,
        versions: Vec::new(),
        version: None,
        undo: Some(RewindUndo { safety_ref: None, paths: Vec::new(), turns: Vec::new() }),
    });
    assert!(hub.send(&undo));
    let undone = hub.wait("the undo", SOON, |seen| seen.rewinds.get("undo-pending").cloned()).await;
    assert!(undone.error.is_none(), "{undone:?}");
    hub.turns_ended(&thread, 2, SOON).await;

    // Pending again: the rewound version's first turn is never held.
    assert!(hub.send(&chat_only("chat-only-2")));
    let done = hub.wait("the second chat-only rewind", SOON, |seen| seen.rewinds.get("chat-only-2").cloned()).await;
    assert!(done.error.is_none(), "{done:?}");
    let (_, mut fork) = hub.turn_frame(&thread, "The rewound version begins", None);
    if let HubFrame::StartTurn(turn) = &mut fork {
        turn.fork = Some(Fork { earlier: "member: Make the title new".into(), carryover: false });
    }
    let forked_at = std::time::Instant::now();
    assert!(hub.send(&fork));
    hub.turns_ended(&thread, 3, SOON).await;
    assert!(forked_at.elapsed() < Duration::from_secs(15), "the fork never waited on the pending rewind: {:?}", forked_at.elapsed());
    node.stop();
}

/// Review 1 P1-2 and spec §6.5: a rewind holds the thread. A message held
/// for its running turn is never given while the turn is stopped and the
/// files put back, nor after into the old session: it stays held until the
/// hub settles the rewind, and no turn starts by itself. The stopped turn's
/// end is kept, so after the node starts again (nothing of the turn in
/// memory) its checkpoints are still read for the same message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewind_holds_the_thread_keeps_what_was_held_and_is_read_again_after_a_restart() {
    let scratch = Scratch::new("git-checkpoints-held");
    let repo = scratch.dir.join("work/app");
    checkout(&repo);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_LONG_TOOL", "1"), ("ZERON_MOCK_TOOL_SECS", "8")]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    assert!(hub.order("create-held", &made_in("create-held", &thread, &repo, false)).await.ok);
    hub.start_turn(&thread, "Start the long work").await;
    hub.wait("the agent's command, running", SOON, |seen| {
        seen.list(&thread).iter().any(|piece| matches!(piece.entry, Some(pill_proto::transcript::EntryBody::Action { .. }))).then_some(())
    })
    .await;
    let (id, frame) = hub.turn_frame(&thread, "Now say this instead", None);
    let HubFrame::StartTurn(turn) = frame else { unreachable!() };
    let held = turn.message.id.clone();
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: turn.message, ephemeral: None, only_running: false });
    assert!(hub.order(&id, &steer).await.ok);
    hub.wait("word that the message is held", SOON, |seen| (seen.held(&thread) == [held.clone()]).then_some(())).await;
    let first = hub
        .wait("the first message", SOON, |seen| {
            seen.list(&thread).iter().find(|piece| matches!(&piece.entry, Some(pill_proto::transcript::EntryBody::Message { text, .. }) if text == "Start the long work")).map(|piece| piece.seq)
        })
        .await;

    let order = HubFrame::Rewind(RewindOrder { id: "rewind-held".into(), thread: thread.clone(), message_seq: first, restore_files: true, confirm_conflicts: false, versions: Vec::new(), version: None, undo: None });
    assert!(hub.send(&order));
    let done = hub.wait("the rewind", SOON, |seen| seen.rewinds.get("rewind-held").cloned()).await;
    assert!(done.error.is_none() && done.conflicts.is_empty(), "{done:?}");
    assert!(done.has_git_checkpoints, "the stopped turn's checkpoints were read: {done:?}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    hub.seen(|seen| {
        assert_eq!(seen.ended(&thread).len(), 1, "no turn started by itself after the rewind");
        let answered = seen.list(&thread).iter().any(|piece| matches!(&piece.entry, Some(pill_proto::transcript::EntryBody::Text { text }) if text.contains("Now say this instead")));
        assert!(!answered, "the held message was never given");
        // Kept, not lost: the hub has yet to settle the rewind (the turn
        // that begins the rewound version drops it, an undo lets it go).
        assert_eq!(seen.held(&thread), std::slice::from_ref(&held), "still held");
    });
    assert!(checkpoint_refs(&repo, &thread).iter().any(|reference| reference.contains("/end/")), "the stopped turn's end is kept: {:?}", checkpoint_refs(&repo, &thread));

    // Started again: nothing of the turn in memory, its checkpoints still read.
    node.stop();
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    assert!(hub.send(&HubFrame::ReadRewind(ReadRewind { id: "preview-after-restart".into(), thread: thread.clone(), message_seq: first, versions: Vec::new(), version: None })));
    let preview = hub.wait("the preview after a restart", SOON, |seen| seen.rewinds.get("preview-after-restart").cloned()).await;
    assert!(preview.error.is_none() && preview.has_git_checkpoints && preview.checkpoint_turns == 1, "{preview:?}");
    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forge_tool_is_run_in_the_repository_and_its_json_read_by_the_calls_fields() {
    let scratch = Scratch::new("git-forge");
    let bin = scratch.dir.join("bin");
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(&repo).unwrap();
    let tool = first_tool(&bin);

    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let order = |id: &str, call: &str, pr: &str| {
        HubFrame::ForgeCall(ForgeOrder {
            id: id.into(),
            cli: tool.clone(),
            call: call.into(),
            repo: repo.to_string_lossy().into_owned(),
            pr: pr.into(),
            host: Some("forge.invalid".into()),
            slug: Some("someone/app".into()),
        })
    };
    let answer = |id: &'static str| move |seen: &common::Seen| -> Option<ForgeFrame> { seen.forge.get(id).cloned() };

    assert!(hub.send(&order("forge-1", "checks", "7")));
    let got = hub.wait("the checks", SOON, answer("forge-1")).await;
    assert!(got.error.is_none(), "{got:?}");
    assert_eq!(got.items.len(), 2, "{got:?}");
    assert_eq!(got.items[0]["name"], "unit tests");
    assert_eq!(got.items[0]["state"], "FAILURE");
    assert_eq!(got.items[0]["url"], "https://ci.invalid/1");
    assert_eq!(got.items[1]["url"], serde_json::Value::Null);

    // The tool's own words when it fails.
    assert!(hub.send(&order("forge-2", "checks", "8")));
    let failed = hub.wait("a failure", SOON, answer("forge-2")).await;
    assert_eq!(failed.error.as_deref(), Some("no pull requests found for 8"), "{failed:?}");

    // Run in the repository's folder; not JSON is said to be not JSON.
    assert!(hub.send(&order("forge-3", "where", "7")));
    let where_ = hub.wait("not JSON", SOON, answer("forge-3")).await;
    assert!(where_.error.as_deref().unwrap_or_default().contains("did not answer in JSON"), "{where_:?}");

    // A call its settings do not have.
    assert!(hub.send(&order("forge-4", "merge", "7")));
    let unknown = hub.wait("no such call", SOON, answer("forge-4")).await;
    assert!(unknown.error.as_deref().unwrap_or_default().contains("no `merge` call"), "{unknown:?}");
    node.stop();
}

/// A thread that edits works in a git worktree of its own, on a branch of
/// its own, at the same folder inside it; readers share the checkout. A
/// folder in no repository is shared as it is, and asking again finds the
/// worktree made before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_writer_gets_a_worktree_of_its_own_and_a_reader_shares_the_checkout() {
    let scratch = Scratch::new("git-worktree");
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("src/page.ts"), "export const title = 'old';\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);

    let at = scratch.dir.join("threads/thr_a/tree");
    let tree = pill_node::git::worktree_for(&repo.join("src"), &at, "pill/thr_a").await.unwrap().expect("a repository has worktrees");
    assert_eq!(tree, at.join("src"), "the same folder inside it");
    assert!(tree.join("page.ts").exists());
    let branch = Command::new("git").args(["rev-parse", "--abbrev-ref", "HEAD"]).current_dir(&at).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "pill/thr_a");
    // The checkout it came from is untouched: a writer's edits are its own.
    std::fs::write(tree.join("page.ts"), "export const title = 'new';\n").unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("src/page.ts")).unwrap(), "export const title = 'old';\n");
    // Asked again, the same worktree.
    let again = pill_node::git::worktree_for(&repo.join("src"), &at, "pill/thr_a").await.unwrap();
    assert_eq!(again, Some(at.join("src")));

    let plain = scratch.dir.join("notes");
    std::fs::create_dir_all(&plain).unwrap();
    let none = pill_node::git::worktree_for(&plain, &scratch.dir.join("threads/thr_b/tree"), "pill/thr_b").await.unwrap();
    assert_eq!(none, None, "a folder in no repository is shared");
}

/// A worktree whose folder went away while its branch stayed is made again
/// on that branch, with what was committed on it; a removed thread's
/// worktree and branch are taken away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktree_comes_back_on_its_branch_and_goes_with_its_thread() {
    let scratch = Scratch::new("git-worktree-again");
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("page.ts"), "old\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);

    // The member's own worktree, on a volume not mounted now: its folder
    // is not there, and git still has it.
    let elsewhere = scratch.dir.join("volume/app-other");
    git(&repo, &["worktree", "add", "-q", "-b", "other", elsewhere.to_str().unwrap()]);
    std::fs::remove_dir_all(&elsewhere).unwrap();

    let at = scratch.dir.join("threads/thr_c/tree");
    let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_c").await.unwrap().unwrap();
    std::fs::write(tree.join("page.ts"), "mine\n").unwrap();
    git(&tree, &["commit", "-q", "-am", "the thread's work"]);
    // Its folder goes; its branch stays.
    std::fs::remove_dir_all(&at).unwrap();
    let back = pill_node::git::worktree_for(&repo, &at, "pill/thr_c").await.expect("made again on its own branch").unwrap();
    assert_eq!(std::fs::read_to_string(back.join("page.ts")).unwrap(), "mine\n", "the branch's work is there");
    // Only the thread's own worktree was forgotten: the member's stays.
    let listed = Command::new("git").args(["worktree", "list", "--porcelain"]).current_dir(&repo).output().unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.contains("app-other"), "the member's worktree is pruned: {listed}");
    assert!(listed.contains("branch refs/heads/other"), "{listed}");

    pill_node::git::remove_worktree(&at, "pill/thr_c").await.unwrap();
    assert!(!at.exists(), "the worktree stays");
    let branches = Command::new("git").args(["branch", "--list", "pill/thr_c"]).current_dir(&repo).output().unwrap();
    assert!(String::from_utf8_lossy(&branches.stdout).trim().is_empty(), "the branch stays");
    // Nothing there: nothing to do.
    pill_node::git::remove_worktree(&at, "pill/thr_c").await.unwrap();
}

/// A repository with one commit, and the member's own worktree on a volume
/// not mounted now: its folder is not there, and git still has it.
fn repo_with_unmounted_worktree(scratch: &Scratch) -> std::path::PathBuf {
    let repo = scratch.dir.join("work/app");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("page.ts"), "old\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let elsewhere = scratch.dir.join("volume/app-other");
    git(&repo, &["worktree", "add", "-q", "-b", "other", elsewhere.to_str().unwrap()]);
    std::fs::remove_dir_all(&elsewhere).unwrap();
    repo
}

/// The git folder a worktree's `.git` file names.
fn admin_of(at: &Path) -> std::path::PathBuf {
    let text = std::fs::read_to_string(at.join(".git")).unwrap();
    std::path::PathBuf::from(text.trim().strip_prefix("gitdir:").unwrap().trim())
}

fn listed(repo: &Path) -> String {
    let out = Command::new("git").args(["worktree", "list", "--porcelain"]).current_dir(repo).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn branch_there(repo: &Path, branch: &str) -> bool {
    Command::new("git").args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).current_dir(repo).status().unwrap().success()
}

/// A worktree git was cut off making (still locked `initializing`, its
/// index gone or not) is made again on its branch, with the branch's work;
/// one whose folder went away while so locked too. The member's worktree on
/// a volume not mounted now is not pruned.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktree_cut_off_while_it_was_made_is_made_again_on_its_branch() {
    for (n, case) in ["no index", "index", "folder gone"].into_iter().enumerate() {
        let scratch = Scratch::new(&format!("git-worktree-initializing-{n}"));
        let repo = repo_with_unmounted_worktree(&scratch);
        let at = scratch.dir.join("threads/thr_d/tree");
        let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_d").await.unwrap().unwrap();
        std::fs::write(tree.join("page.ts"), "mine\n").unwrap();
        git(&tree, &["commit", "-q", "-am", "the thread's work"]);
        let admin = admin_of(&at);
        std::fs::write(admin.join("locked"), "initializing\n").unwrap();
        match case {
            "no index" => std::fs::remove_file(admin.join("index")).unwrap(),
            "folder gone" => std::fs::remove_dir_all(&at).unwrap(),
            _ => {}
        }

        let back = pill_node::git::worktree_for(&repo, &at, "pill/thr_d").await.unwrap_or_else(|why| panic!("{case}: {why}")).unwrap();
        assert_eq!(back, at, "{case}");
        assert_eq!(std::fs::read_to_string(back.join("page.ts")).unwrap(), "mine\n", "{case}: the branch's work is there");
        let admin = admin_of(&at);
        assert!(!admin.join("locked").exists() && admin.join("index").is_file(), "{case}: made whole");
        let head = Command::new("git").args(["rev-parse", "--abbrev-ref", "HEAD"]).current_dir(&at).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "pill/thr_d", "{case}");
        let listed = listed(&repo);
        assert!(listed.contains("app-other") && listed.contains("branch refs/heads/other"), "{case}: the member's worktree is pruned: {listed}");
        assert_eq!(listed.matches("thr_d/tree").count(), 1, "{case}: {listed}");
    }
}

/// Something at a worktree's place that is no worktree (a folder with no
/// `.git`, a `.git` that names nothing) is cleared and the worktree made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_left_where_a_worktree_goes_is_cleared_for_it() {
    for (n, dot_git) in [None, Some("this is not a gitdir\n"), Some("gitdir: /nowhere/at/all/.git/worktrees/tree\n")].into_iter().enumerate() {
        let scratch = Scratch::new(&format!("git-worktree-partial-{n}"));
        let repo = repo_with_unmounted_worktree(&scratch);
        let at = scratch.dir.join("threads/thr_e/tree");
        std::fs::create_dir_all(at.join("half")).unwrap();
        std::fs::write(at.join("half/left.txt"), "left\n").unwrap();
        if let Some(dot_git) = dot_git {
            std::fs::write(at.join(".git"), dot_git).unwrap();
        }
        let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_e").await.unwrap_or_else(|why| panic!("{dot_git:?}: {why}")).unwrap();
        assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n", "{dot_git:?}");
        assert!(!at.join("half").exists(), "{dot_git:?}: what was left stays");
        assert!(listed(&repo).contains("app-other"), "{dot_git:?}: the member's worktree is pruned");
    }
}

/// A whole worktree is gone on in untouched, even one the member locked,
/// with no reason or one of their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_whole_worktree_is_gone_on_in_untouched_even_locked() {
    for (n, reason) in [None, Some(""), Some("on a trip")].into_iter().enumerate() {
        let scratch = Scratch::new(&format!("git-worktree-whole-{n}"));
        let repo = repo_with_unmounted_worktree(&scratch);
        let at = scratch.dir.join("threads/thr_f/tree");
        pill_node::git::worktree_for(&repo, &at, "pill/thr_f").await.unwrap().unwrap();
        std::fs::write(at.join("draft.txt"), "not committed\n").unwrap();
        match reason {
            None => {}
            Some("") => git(&repo, &["worktree", "lock", at.to_str().unwrap()]),
            Some(reason) => git(&repo, &["worktree", "lock", "--reason", reason, at.to_str().unwrap()]),
        }
        let locked = std::fs::read_to_string(admin_of(&at).join("locked")).ok();
        let again = pill_node::git::worktree_for(&repo, &at, "pill/thr_f").await.unwrap();
        assert_eq!(again, Some(at.clone()), "{reason:?}");
        assert_eq!(std::fs::read_to_string(at.join("draft.txt")).unwrap(), "not committed\n", "{reason:?}: made again");
        assert_eq!(std::fs::read_to_string(admin_of(&at).join("locked")).ok(), locked, "{reason:?}: the member's lock");
    }
}

/// A removed thread's worktree goes even locked as git leaves one it was
/// cut off making; a branch already gone is no failure; a `.git` file that
/// names nothing is only a leftover folder; a checkout git cannot read is
/// never taken away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_threads_worktree_goes_whatever_state_it_is_in() {
    let scratch = Scratch::new("git-worktree-remove");
    let repo = repo_with_unmounted_worktree(&scratch);

    // Locked `initializing`, its index gone.
    let at = scratch.dir.join("threads/thr_g/tree");
    pill_node::git::worktree_for(&repo, &at, "pill/thr_g").await.unwrap().unwrap();
    let admin = admin_of(&at);
    std::fs::write(admin.join("locked"), "initializing\n").unwrap();
    std::fs::remove_file(admin.join("index")).unwrap();
    pill_node::git::remove_worktree(&at, "pill/thr_g").await.unwrap();
    assert!(!at.exists() && !admin.exists(), "the locked worktree stays");
    assert!(!branch_there(&repo, "pill/thr_g"), "its branch stays");

    // On no branch: the worktree goes, and no branch is no failure.
    let at = scratch.dir.join("threads/thr_h/tree");
    git(&repo, &["worktree", "add", "-q", "--detach", at.to_str().unwrap()]);
    pill_node::git::remove_worktree(&at, "pill/thr_h").await.unwrap();
    assert!(!at.exists(), "the worktree stays");

    // A `.git` file naming a git folder that is gone, or nothing at all.
    for (n, dot_git) in ["gitdir: /nowhere/at/all/.git/worktrees/tree\n", "garbage\n"].into_iter().enumerate() {
        let at = scratch.dir.join(format!("threads/thr_i{n}/tree"));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(".git"), dot_git).unwrap();
        std::fs::write(at.join("left.txt"), "left\n").unwrap();
        pill_node::git::remove_worktree(&at, "pill/thr_i").await.unwrap();
        assert!(!at.exists(), "{dot_git:?}: the leftover folder stays");
    }

    // A `.git` folder git cannot read: refused, and nothing taken away.
    let at = scratch.dir.join("threads/thr_j/tree");
    std::fs::create_dir_all(at.join(".git")).unwrap();
    std::fs::write(at.join("work.txt"), "the member's\n").unwrap();
    assert!(pill_node::git::remove_worktree(&at, "pill/thr_j").await.is_err());
    assert!(at.join(".git").is_dir() && at.join("work.txt").exists(), "a checkout was taken away");

    // The member's worktree on the volume not mounted is still git's.
    assert!(listed(&repo).contains("app-other"));
    // Nothing there: nothing to do.
    pill_node::git::remove_worktree(&scratch.dir.join("threads/thr_k/tree"), "pill/thr_k").await.unwrap();
}

/// A link where a removed thread's worktree was, leading to another
/// worktree (the member's own): only the link goes. The worktree it leads
/// to stays, its uncommitted work, its lock and git's record of it too.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_where_a_removed_threads_worktree_was_goes_alone() {
    let scratch = Scratch::new("git-worktree-remove-link");
    let repo = repo_with_unmounted_worktree(&scratch);
    let members = scratch.dir.join("volume/app-mine");
    git(&repo, &["worktree", "add", "-q", "-b", "mine", members.to_str().unwrap()]);
    std::fs::write(members.join("draft.txt"), "not committed\n").unwrap();
    git(&repo, &["worktree", "lock", "--reason", "the member's", members.to_str().unwrap()]);
    let admin = admin_of(&members);

    let at = scratch.dir.join("threads/thr_l/tree");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&members, &at).unwrap();
    pill_node::git::remove_worktree(&at, "mine").await.unwrap();

    assert!(at.symlink_metadata().is_err(), "the link stays");
    assert_eq!(std::fs::read_to_string(members.join("draft.txt")).unwrap(), "not committed\n", "the member's work went");
    assert!(admin.join("locked").exists(), "the member's lock went");
    assert!(listed(&repo).contains("app-mine"), "git forgot the member's worktree");
    assert!(branch_there(&repo, "mine"), "the member's branch went");
}

/// A worktree git made whole before its `post-checkout` hook failed is the
/// thread's: kept, with its branch, as git keeps it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktree_whose_post_checkout_hook_fails_is_kept() {
    let scratch = Scratch::new("git-worktree-hook");
    let repo = repo_with_unmounted_worktree(&scratch);
    let hook = repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    write_executable(&hook, "#!/bin/sh\nexit 3\n");

    let at = scratch.dir.join("threads/thr_l/tree");
    let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_l").await.expect("the hook's failure is no failure to make it").unwrap();
    assert_eq!(tree, at);
    assert_eq!(std::fs::read_to_string(tree.join("page.ts")).unwrap(), "old\n");
    assert!(branch_there(&repo, "pill/thr_l"), "the branch made for it was taken away");
    let admin = admin_of(&at);
    assert!(!admin.join("locked").exists() && admin.join("index").is_file());
    // Asked again, the same worktree, untouched.
    std::fs::write(at.join("draft.txt"), "mine\n").unwrap();
    assert_eq!(pill_node::git::worktree_for(&repo, &at, "pill/thr_l").await.unwrap(), Some(at.clone()));
    assert!(at.join("draft.txt").exists(), "made again");
}

/// A worktree git still records whose folder is there but whose `.git` is
/// gone or broken (locked as one cut off while it was made, or not) is
/// made again in one call; the member's worktree not mounted stays git's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_worktree_with_its_git_file_gone_or_broken_is_made_again_in_one_call() {
    for (n, (locked, dot_git)) in [(false, None), (true, None), (false, Some("garbage\n")), (true, Some("garbage\n"))].into_iter().enumerate() {
        let case = format!("locked {locked}, .git {dot_git:?}");
        let scratch = Scratch::new(&format!("git-worktree-recorded-{n}"));
        let repo = repo_with_unmounted_worktree(&scratch);
        let at = scratch.dir.join("threads/thr_m/tree");
        let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_m").await.unwrap().unwrap();
        std::fs::write(tree.join("page.ts"), "mine\n").unwrap();
        git(&tree, &["commit", "-q", "-am", "the thread's work"]);
        let admin = admin_of(&at);
        if locked {
            std::fs::write(admin.join("locked"), "initializing\n").unwrap();
        }
        match dot_git {
            None => std::fs::remove_file(at.join(".git")).unwrap(),
            Some(text) => std::fs::write(at.join(".git"), text).unwrap(),
        }

        let back = pill_node::git::worktree_for(&repo, &at, "pill/thr_m").await.unwrap_or_else(|why| panic!("{case}: {why}")).unwrap();
        assert_eq!(std::fs::read_to_string(back.join("page.ts")).unwrap(), "mine\n", "{case}: the branch's work is there");
        let listed = listed(&repo);
        assert!(listed.contains("app-other"), "{case}: the member's worktree is pruned: {listed}");
        assert_eq!(listed.matches("thr_m/tree").count(), 1, "{case}: {listed}");
    }
}

/// A `.git` copied from another thread's worktree names that worktree's git
/// folder: the thread gets a worktree of its own, and the other is left as
/// it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_file_copied_from_another_worktree_is_not_taken_for_this_ones() {
    let scratch = Scratch::new("git-worktree-copied");
    let repo = repo_with_unmounted_worktree(&scratch);
    let theirs = scratch.dir.join("threads/thr_n/tree");
    pill_node::git::worktree_for(&repo, &theirs, "pill/thr_n").await.unwrap().unwrap();
    std::fs::write(theirs.join("draft.txt"), "theirs\n").unwrap();

    let at = scratch.dir.join("threads/thr_o/tree");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::copy(theirs.join(".git"), at.join(".git")).unwrap();
    let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_o").await.unwrap().unwrap();
    let head = Command::new("git").args(["rev-parse", "--abbrev-ref", "HEAD"]).current_dir(&tree).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "pill/thr_o", "its own branch");
    assert_ne!(admin_of(&at), admin_of(&theirs), "its own git folder");
    assert_eq!(std::fs::read_to_string(theirs.join("draft.txt")).unwrap(), "theirs\n", "the other worktree was touched");
    let head = Command::new("git").args(["rev-parse", "--abbrev-ref", "HEAD"]).current_dir(&theirs).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "pill/thr_n");
}

/// A repository of its own where a worktree goes is refused and left as it
/// is; a link there is only unlinked, and what it led to (another
/// worktree) stays.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repository_or_a_link_where_a_worktree_goes_is_never_deleted_through() {
    let scratch = Scratch::new("git-worktree-refused");
    let repo = repo_with_unmounted_worktree(&scratch);

    // A repository of its own.
    let at = scratch.dir.join("threads/thr_p/tree");
    std::fs::create_dir_all(&at).unwrap();
    git(&at, &["init", "-q", "-b", "main"]);
    std::fs::write(at.join("work.txt"), "the member's\n").unwrap();
    git(&at, &["add", "."]);
    git(&at, &["commit", "-q", "-m", "theirs"]);
    let why = pill_node::git::worktree_for(&repo, &at, "pill/thr_p").await.unwrap_err();
    assert!(why.contains("git repository of its own"), "{why}");
    assert!(at.join(".git").is_dir() && at.join("work.txt").exists(), "a repository was deleted");

    // A link to another thread's worktree.
    let theirs = scratch.dir.join("threads/thr_q/tree");
    pill_node::git::worktree_for(&repo, &theirs, "pill/thr_q").await.unwrap().unwrap();
    std::fs::write(theirs.join("draft.txt"), "theirs\n").unwrap();
    let at = scratch.dir.join("threads/thr_r/tree");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&theirs, &at).unwrap();
    let tree = pill_node::git::worktree_for(&repo, &at, "pill/thr_r").await.unwrap().unwrap();
    assert!(!at.symlink_metadata().unwrap().file_type().is_symlink(), "a folder of its own, not the link");
    let head = Command::new("git").args(["rev-parse", "--abbrev-ref", "HEAD"]).current_dir(&tree).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "pill/thr_r");
    assert_eq!(std::fs::read_to_string(theirs.join("draft.txt")).unwrap(), "theirs\n", "the worktree the link led to was removed");
    assert!(listed(&repo).contains("thr_q/tree"), "git's record of the other worktree was removed");
}

/// git records a worktree by its real path; a thread names it by another,
/// through a linked folder. A worktree cut off while it was made and gone
/// is made again whichever way it was named.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worktree_named_through_a_link_is_made_again_by_its_recorded_path() {
    for (n, made_through_link) in [true, false].into_iter().enumerate() {
        let scratch = Scratch::new(&format!("git-worktree-spelling-{n}"));
        let repo = repo_with_unmounted_worktree(&scratch);
        let real = scratch.dir.join("real-threads");
        let link = scratch.dir.join("threads");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (made, again) = if made_through_link { (link.join("thr_s/tree"), real.join("thr_s/tree")) } else { (real.join("thr_s/tree"), link.join("thr_s/tree")) };
        pill_node::git::worktree_for(&repo, &made, "pill/thr_s").await.unwrap().unwrap();
        std::fs::write(admin_of(&made).join("locked"), "initializing\n").unwrap();
        std::fs::remove_dir_all(real.join("thr_s")).unwrap();

        let back = pill_node::git::worktree_for(&repo, &again, "pill/thr_s").await.unwrap_or_else(|why| panic!("made through link {made_through_link}: {why}")).unwrap();
        assert!(back.join("page.ts").exists());
        let listed = listed(&repo);
        assert!(listed.contains("app-other"), "{listed}");
        assert_eq!(listed.matches("thr_s/tree").count(), 1, "made through link {made_through_link}: {listed}");
    }
}

/// A folder the hub names that is not on the node is refused: the node
/// makes no folder anywhere on its disk but under its own data.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_in_a_folder_not_on_the_node_is_refused_and_nothing_is_made() {
    let scratch = Scratch::new("git-no-folder");
    let missing = scratch.dir.join("not/there/at/all");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    for (n, worktree) in [(1, false), (2, true)] {
        let id = format!("create-missing-{n}");
        let frame = HubFrame::CreateThread(CreateThread {
            id: id.clone(),
            thread: hub.new_thread_id(),
            title: "Elsewhere".into(),
            harness: STAND_IN.into(),
            model: None,
            folder: Some(missing.to_string_lossy().into_owned()),
            ask_before: AskBefore::default(),
            worktree,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        });
        let applied = hub.order(&id, &frame).await;
        assert!(!applied.ok, "a thread was made in a folder not on the node");
        assert!(applied.error.as_deref().unwrap_or_default().contains("is not on this node"), "{:?}", applied.error);
        assert!(!scratch.dir.join("not").exists(), "the node made the folder");
    }
    assert!(pill_node::drive::given_folder("relative/path").is_err());
    node.stop();
}

/// Thread Mobility Slice 2: a thread that moved here from another machine
/// names the folder it worked in there. Not on this node, it is made in a
/// folder of its own rather than refused, and nothing is made where the
/// other machine's folder was. Made again on its way back (A to B to A), it
/// is the same thread, left as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_that_moved_here_from_a_folder_not_on_the_node_is_made_in_its_own() {
    let scratch = Scratch::new("git-moved-folder");
    let missing = scratch.dir.join("not/there/at/all");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    for (n, worktree) in [(1, true), (2, false)] {
        let id = format!("create-moved-{n}");
        let frame = HubFrame::CreateThread(CreateThread {
            id: id.clone(),
            thread: thread.clone(),
            title: "Moved".into(),
            harness: STAND_IN.into(),
            model: None,
            folder: Some(missing.to_string_lossy().into_owned()),
            ask_before: AskBefore::default(),
            worktree,
            reads_only: false,
            moved: true,
            base: 0,
            folder_threads: Vec::new(),
        });
        let applied = hub.order(&id, &frame).await;
        assert!(applied.ok, "{n}: {:?}", applied.error);
        assert!(!scratch.dir.join("not").exists(), "the node made the other machine's folder");
    }
    node.stop();
}

/// A folder the hub names is read on the node as what it really is, links
/// followed: a link planted in a folder a thread may name, to keys, to the
/// home folder or to the node's own data, is refused, and so is any part
/// of the node's data but a thread's own folder, wherever that data is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_in_a_folder_that_links_to_secrets_or_pills_data_is_refused() {
    use pill_node::drive::{checked_folder, folder_refused, folder_refused_for};
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("git-linked-folder");
    let data = scratch.dir.join("node");
    let work = scratch.dir.join("work");
    let keys = scratch.dir.join("elsewhere/.ssh");
    let mine = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
    let theirs = ThreadId::parse("thr_01JD0000000000000000000002").unwrap();
    let own = data.join("threads").join(mine.as_str());
    let other = data.join("threads").join(theirs.as_str());
    let hub_data = scratch.dir.join("hub");
    let agents = scratch.dir.join("elsewhere/Library/LaunchAgents");
    let hooks = scratch.dir.join("elsewhere/repo/.git/hooks");
    for dir in [&work, &keys, &own, &other, &own.join(".ssh"), &data.join("keys"), &hub_data.join("db"), &agents, &hooks] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let link = |name: &str, to: &Path| {
        let at = work.join(name);
        symlink(to, &at).unwrap();
        at
    };
    // A plain folder and a link to one are given; a thread's folder, to
    // no thread in particular, never.
    assert_eq!(folder_refused(&work, &data), None);
    assert_eq!(folder_refused(&link("plain", &scratch.dir.join("elsewhere")), &data), None);
    assert!(folder_refused(&own, &data).is_some_and(|why| why.contains("another thread's folder")));
    // A thread's own folder by any name; a starter's of its line named
    // outright; one not of its line, never.
    let line = [mine.clone(), theirs.clone()];
    let to_own = link("own", &own);
    assert_eq!(folder_refused_for(&to_own, &data, Some(&mine), &[]), None);
    assert_eq!(folder_refused_for(&other, &data, Some(&mine), &line), None);
    assert_eq!(folder_refused_for(&other.join("."), &data, Some(&mine), &line), None);
    let why = folder_refused_for(&other, &data, Some(&mine), std::slice::from_ref(&mine)).expect("a folder of a thread not of its line is given");
    assert!(why.contains("another thread's folder") && why.contains("not one of its line"), "{why}");
    // Kept as what it really is, never by the link's name: under the
    // node's `threads/`, by the name the node gives it there.
    assert_eq!(checked_folder(&to_own, &data, &mine, &[]).unwrap(), own);
    // Another thread's folder through a link from outside it: never, even
    // one of its line.
    let sneaky = link("sneaky", &other);
    for thread in [Some(&mine), None] {
        let why = folder_refused_for(&sneaky, &data, thread, &line).expect("a link to another thread's folder is given");
        assert!(why.contains("another thread's folder"), "{why}");
    }
    assert!(folder_refused_for(&to_own, &data, Some(&theirs), std::slice::from_ref(&theirs)).is_some(), "a link to a thread's folder is given to another");
    assert!(checked_folder(&sneaky, &data, &mine, &line).is_err());
    // Keys, the node's data, a hub's data beside it, what runs on its own,
    // the home folder: by a link or outright.
    for (named, said) in [
        (link("keys", &keys), "holds keys"),
        (keys.clone(), "holds keys"),
        (own.join(".ssh"), "holds keys"),
        (link("own-keys", &own.join(".ssh")), "holds keys"),
        (data.join("threads"), "pill's own data"),
        (link("threads", &data.join("threads")), "pill's own data"),
        (link("data", &data.join("keys")), "pill's own data"),
        (data.join("keys"), "pill's own data"),
        (data.clone(), "pill's own data"),
        (hub_data.clone(), "pill's own data"),
        (hub_data.join("db"), "pill's own data"),
        (link("hub", &hub_data.join("db")), "pill's own data"),
        (agents.clone(), "holds keys"),
        (link("agents", &agents), "holds keys"),
        (hooks.clone(), "holds keys"),
        (link("above-data", &scratch.dir), "holds pill's own data"),
        (link("root", Path::new("/")), "the whole machine"),
    ] {
        let why = folder_refused(&named, &data).unwrap_or_else(|| panic!("{} is given", named.display()));
        assert!(why.contains(said), "{}: {why}", named.display());
    }
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty() && Path::new(home).is_dir()) {
        let why = folder_refused(&link("home", Path::new(&home)), &data).expect("a link to the home folder is given");
        assert!(why.contains("home folder"), "{why}");
    }

    // On the node, as the hub orders it: refused, and nothing is made.
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let frame = HubFrame::CreateThread(CreateThread {
        id: "create-linked".into(),
        thread: thread.clone(),
        title: "Linked".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(work.join("keys").to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order("create-linked", &frame).await;
    assert!(!applied.ok, "a thread was made in a folder that links to keys");
    assert!(applied.error.as_deref().unwrap_or_default().contains("holds keys"), "{:?}", applied.error);

    // Made through a link to a plain folder, it is kept to that folder;
    // re-pointed under it to the node's data after, its next turn is
    // refused before anything runs there.
    let project = scratch.dir.join("elsewhere/project");
    std::fs::create_dir_all(&project).unwrap();
    let thread = hub.new_thread_id();
    let frame = HubFrame::CreateThread(CreateThread {
        id: "create-then-repointed".into(),
        thread: thread.clone(),
        title: "Re-pointed".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(link("project", &project).to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order("create-then-repointed", &frame).await;
    assert!(applied.ok, "a thread was not made through a link to a plain folder: {:?}", applied.error);
    std::fs::remove_dir_all(&project).unwrap();
    symlink(data.join("keys"), &project).unwrap();
    let (id, frame) = hub.turn_frame(&thread, "Go on", None);
    let applied = hub.order(&id, &frame).await;
    assert!(!applied.ok, "a turn ran in a folder re-pointed to the node's data");
    assert!(applied.error.as_deref().unwrap_or_default().contains("pill's own data"), "{:?}", applied.error);
    node.stop();
}

/// Review 1 P2-1: a turn a steer begins (no turn running, the last turn's
/// token still kept) is a turn as any other: its folder, re-pointed to the
/// node's data since the last turn ended, is refused before it runs there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_a_steer_begins_is_refused_in_a_folder_re_pointed_since() {
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("git-steer-repointed");
    let data = scratch.dir.join("node");
    let project = scratch.dir.join("elsewhere/project");
    for dir in [&project, &data.join("keys")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let thread = hub.new_thread_id();
    let frame = HubFrame::CreateThread(CreateThread {
        id: "create-for-steer".into(),
        thread: thread.clone(),
        title: "Steered".into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(project.to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order("create-for-steer", &frame).await;
    assert!(applied.ok, "the thread was not made: {:?}", applied.error);
    hub.start_turn(&thread, "Look around").await;
    hub.turns_ended(&thread, 1, SOON).await;
    assert!(kept_token(&node, &thread).is_some(), "the premise: the last turn's token is still kept, so a steer begins the next turn");

    // Re-pointed after the turn ended: the steer that would begin the next
    // turn is refused, and no turn begins.
    std::fs::remove_dir_all(&project).unwrap();
    symlink(data.join("keys"), &project).unwrap();
    let (id, frame) = hub.turn_frame(&thread, "Go on", None);
    let HubFrame::StartTurn(order) = frame else { unreachable!() };
    let steer = HubFrame::Steer(pill_proto::wire::Steer { id: id.clone(), thread: thread.clone(), message: order.message, ephemeral: Some(false), only_running: false });
    let refused = hub.order(&id, &steer).await;
    assert!(!refused.ok, "a turn a steer began ran in a folder re-pointed to the node's data");
    assert!(refused.error.as_deref().unwrap_or_default().contains("pill's own data"), "{:?}", refused.error);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(hub.seen(|seen| seen.ended(&thread)).len(), 1, "no second turn ran");
    node.stop();
}

/// Review 1 P2-3: `threads/` kept elsewhere through a link (moved to
/// another disk) is still read as the threads' folders: another thread's
/// folder reached through a link from outside, or `threads/` itself, is
/// refused; one named outright under the data folder is not.
#[cfg(unix)]
#[test]
fn a_linked_threads_folder_is_still_the_threads_folders() {
    use pill_node::drive::{checked_folder, folder_refused_for};
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("git-linked-threads");
    let data = scratch.dir.join("node");
    let moved = scratch.dir.join("other-disk/threads");
    let work = scratch.dir.join("work");
    let mine = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
    let theirs = ThreadId::parse("thr_01JD0000000000000000000002").unwrap();
    for dir in [&data, &work, &moved.join(mine.as_str()), &moved.join(theirs.as_str()).join(".ssh")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    symlink(&moved, data.join("threads")).unwrap();
    let other = data.join("threads").join(theirs.as_str());
    let line = [mine.clone(), theirs.clone()];
    // Named outright under the data folder: a starter's folder of its
    // line, given; not of its line, never.
    assert_eq!(folder_refused_for(&other, &data, Some(&mine), &line), None);
    assert!(folder_refused_for(&other, &data, Some(&mine), &[]).is_some_and(|why| why.contains("not one of its line")));
    // Its own, by any name.
    let to_own = work.join("own");
    symlink(moved.join(mine.as_str()), &to_own).unwrap();
    assert_eq!(folder_refused_for(&to_own, &data, Some(&mine), &[]), None);
    // Kept by the name the node gives it, never the other disk's.
    assert_eq!(checked_folder(&to_own, &data, &mine, &[]).unwrap(), data.join("threads").join(mine.as_str()));
    assert_eq!(checked_folder(&other.join("."), &data, &mine, &line).unwrap(), other);
    // Another's through a link from outside: never.
    let sneaky = work.join("sneaky");
    symlink(moved.join(theirs.as_str()), &sneaky).unwrap();
    for thread in [Some(&mine), None] {
        let why = folder_refused_for(&sneaky, &data, thread, &line).expect("a link to another thread's folder through a linked threads/ is given");
        assert!(why.contains("another thread's folder"), "{why}");
    }
    // `threads/` itself, by its name or through a link; secrets inside one.
    let to_threads = work.join("threads");
    symlink(&moved, &to_threads).unwrap();
    for named in [data.join("threads"), to_threads, moved.clone(), other.join(".ssh")] {
        let why = folder_refused_for(&named, &data, Some(&mine), &line).unwrap_or_else(|| panic!("{} is given", named.display()));
        assert!(why.contains("pill's own data") || why.contains("holds keys"), "{}: {why}", named.display());
    }
    // Review 1 v3 P2-B: a link, even from inside its own folder, to a
    // folder that holds the moved `threads/` holds every thread's folder.
    let up = data.join("threads").join(mine.as_str()).join("up");
    symlink(scratch.dir.join("other-disk"), &up).unwrap();
    let why = folder_refused_for(&up, &data, Some(&mine), &line).expect("a link to a folder that holds the moved threads/ is given");
    assert!(why.contains("holds pill's own data"), "{why}");
    assert!(checked_folder(&up, &data, &mine, &line).is_err());
}

/// Review 1 v3 P2-A: a node whose data folder is reached through a link
/// keeps a reader's folder in its starter's by the name the node gives
/// it, so removing the starter leaves the folder its reader still works
/// in. A starter no thread works in loses its folder, as before.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_starters_folder_its_reader_works_in_stays_when_the_data_folder_is_a_link() {
    use pill_proto::wire::ArchiveThread;
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("git-linked-data-reader");
    // The node's data, as the harness keeps it, reached through a link.
    let real_data = scratch.dir.join("node");
    std::fs::create_dir_all(&real_data).unwrap();
    let linked = scratch.dir.join("linked-node");
    symlink(&real_data, &linked).unwrap();
    let hub = Hub::start().await;
    let linked_env = linked.to_string_lossy().into_owned();
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PILL_NODE_DATA", linked_env.as_str())]);
    hub.hellos(1, SOON).await;
    let create = |id: &str, thread: &ThreadId, folder: Option<&Path>, folder_threads: Vec<ThreadId>| {
        HubFrame::CreateThread(CreateThread {
            id: id.into(),
            thread: thread.clone(),
            title: id.into(),
            harness: STAND_IN.into(),
            model: None,
            folder: folder.map(|folder| folder.to_string_lossy().into_owned()),
            ask_before: AskBefore::default(),
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads,
        })
    };
    let made = |applied: &pill_proto::wire::Applied, what: &str| assert!(applied.ok, "{what} was not made: {:?}", applied.error);
    // A starter in a folder of its own, with work in it; its reader made in
    // that folder by the name the node gives it.
    let starter = hub.new_thread_id();
    made(&hub.order("create-starter", &create("create-starter", &starter, None, vec![starter.clone()])).await, "the starter");
    let starters = linked.join("threads").join(starter.as_str());
    assert!(starters.is_dir(), "the starter's folder was not made");
    std::fs::write(starters.join("notes.md"), "kept").unwrap();
    let reader = hub.new_thread_id();
    made(&hub.order("create-reader", &create("create-reader", &reader, Some(&starters), vec![reader.clone(), starter.clone()])).await, "the reader");
    // A second starter no thread works in: the control.
    let alone = hub.new_thread_id();
    made(&hub.order("create-alone", &create("create-alone", &alone, None, vec![alone.clone()])).await, "the lone starter");
    let alones = linked.join("threads").join(alone.as_str());
    assert!(alones.is_dir(), "the lone starter's folder was not made");

    for (id, thread) in [("remove-starter", &starter), ("remove-alone", &alone)] {
        let order = HubFrame::ArchiveThread(ArchiveThread { id: id.into(), thread: thread.clone(), remove: true });
        let applied = hub.order(id, &order).await;
        assert!(applied.ok, "{id}: {:?}", applied.error);
    }
    assert!(!alones.exists(), "the premise: removing a starter no thread works in takes its folder");
    assert!(starters.join("notes.md").is_file(), "the starter's folder went while its reader still works in it");
    node.stop();
}
