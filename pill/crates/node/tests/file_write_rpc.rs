//! Files saved back through the node, against a stand-in hub: a stat, a
//! save staged in chunks and committed under the lease the hub minted (never
//! one the arguments name), a stale lease, the history and a restore; the
//! write authority the hub names, apart from what may be read; the node's
//! private history folder; a caller's saves dropped when its session ends;
//! and saves a node from before left swept when it starts again.
//!
//! Run with `cargo test -p pill-node --test file_write_rpc`.

mod common;

use std::path::Path;
use std::time::Duration;

use common::*;
use pill_proto::node_files::{FileCommitArgs, FileCommitOutcome, FileHistoryArgs, FileRestoreArgs, FileStageArgs, FileStatArgs};
use pill_proto::wire::{FileAbortStages, FileCommitOrder, FileHistoryOrder, FileRestoreOrder, FileStageOrder, FileStatOrder, FileWriteErrorKind, HubFrame, NodeFrame, WriteAuthority, FILE_WRITE_FEATURE};
use pill_proto::ThreadId;

const SOON: Duration = Duration::from_secs(60);
const MEMBER: &str = "member:ana";

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Sends `order` and waits for the node's answer under `id`.
async fn ask(hub: &Hub, id: &str, order: HubFrame) -> NodeFrame {
    assert!(hub.send(&order));
    hub.wait(id, SOON, |seen| seen.file_writes.get(id).cloned()).await
}

#[allow(clippy::too_many_arguments)]
fn stage_order(id: &str, actor: &str, authority: &WriteAuthority, path: &str, token: Option<String>, offset: u64, bytes: &[u8], last: bool) -> HubFrame {
    HubFrame::FileStage(FileStageOrder { id: id.into(), actor: actor.into(), authority: authority.clone(), args: FileStageArgs { path: path.into(), token, offset, base64: b64(bytes), last, ..FileStageArgs::default() } })
}

/// Stages `body` in chunks of `chunk` bytes: its token.
async fn staged(hub: &Hub, tag: &str, actor: &str, authority: &WriteAuthority, path: &str, body: &[u8], chunk: usize) -> String {
    let pieces: Vec<&[u8]> = body.chunks(chunk.max(1)).collect();
    let mut token = None;
    let mut offset = 0;
    for (n, piece) in pieces.iter().enumerate() {
        let id = format!("{tag}-stage-{n}");
        let NodeFrame::FileStageResult(result) = ask(hub, &id, stage_order(&id, actor, authority, path, token.clone(), offset, piece, n + 1 == pieces.len())).await else { panic!("not a stage's answer") };
        let reply = result.reply.unwrap_or_else(|| panic!("{:?}", result.error));
        offset = reply.received;
        token = Some(reply.token);
    }
    token.unwrap()
}

#[allow(clippy::too_many_arguments)]
async fn commit(hub: &Hub, id: &str, actor: &str, authority: &WriteAuthority, path: &str, token: &str, lease: u64, expected: Option<pill_proto::node_files::FileVersion>) -> pill_proto::wire::FileCommitResult {
    // The arguments name the highest lease there is: the node takes the hub's.
    let args = FileCommitArgs { path: path.into(), token: token.into(), lease_epoch: u64::MAX, expected_version: expected, ..FileCommitArgs::default() };
    match ask(hub, id, HubFrame::FileCommit(FileCommitOrder { id: id.into(), actor: actor.into(), authority: authority.clone(), lease_epoch: lease, args })).await {
        NodeFrame::FileCommitResult(result) => result,
        other => panic!("not a commit's answer: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_goes_through_the_node_fenced_by_the_hubs_lease_and_held_to_the_hubs_authority() {
    let scratch = Scratch::new("file-write-rpc");
    let work = scratch.dir.join("work");
    let other = scratch.dir.join("other");
    std::fs::create_dir_all(work.join(".git").join("hooks")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let path = text(&work.join("q3 plan.xlsx"));
    std::fs::write(&path, b"version one").unwrap();
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == FILE_WRITE_FEATURE)), "the node says it saves files");

    // The node's history folder: its own, only its user may enter it.
    let history = scratch.dir.join("node").join("file-history");
    let member = WriteAuthority::Member;
    let NodeFrame::FileStatResult(stat) = ask(&hub, "stat-1", HubFrame::FileStat(FileStatOrder { id: "stat-1".into(), authority: member.clone(), args: FileStatArgs { path: path.clone(), ..FileStatArgs::default() } })).await else { panic!() };
    let seen = stat.reply.expect("a version");
    assert!(seen.writable && seen.version.exists && seen.version.size == 11 && seen.lease_epoch == Some(0), "{seen:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&history).unwrap().permissions().mode() & 0o777, 0o700);
    }

    // Staged in chunks, committed under the hub's lease.
    let token = staged(&hub, "a", MEMBER, &member, &path, b"version two, longer", 4).await;
    let done = commit(&hub, "commit-1", MEMBER, &member, &path, &token, 3, Some(seen.version.clone())).await;
    let Some(FileCommitOutcome::Committed { lease_epoch, snapshot_id: Some(kept), .. }) = done.outcome else { panic!("{done:?}") };
    assert_eq!(lease_epoch, 3, "the hub's lease, never the arguments'");
    assert_eq!(std::fs::read(&path).unwrap(), b"version two, longer");

    // An older lease never writes; the version the saver saw is gone too.
    let token = staged(&hub, "b", MEMBER, &member, &path, b"late", 64).await;
    let stale = commit(&hub, "commit-2", MEMBER, &member, &path, &token, 2, None).await;
    assert_eq!(stale.outcome, Some(FileCommitOutcome::StaleLease { current_epoch: 3 }));
    let token = staged(&hub, "c", MEMBER, &member, &path, b"conflict", 64).await;
    let conflict = commit(&hub, "commit-3", MEMBER, &member, &path, &token, 3, Some(seen.version.clone())).await;
    assert!(matches!(conflict.outcome, Some(FileCommitOutcome::Conflict { .. })), "{conflict:?}");
    // Only the caller that staged it commits it.
    let theirs = commit(&hub, "commit-4", "thread:someone", &member, &path, &token, 3, None).await;
    assert_eq!(theirs.error.map(|e| e.kind), Some(FileWriteErrorKind::NoStage));

    // The history, and a version put back as a save of its own.
    let NodeFrame::FileHistoryResult(listed) = ask(&hub, "history-1", HubFrame::FileHistory(FileHistoryOrder { id: "history-1".into(), authority: WriteAuthority::Member, args: FileHistoryArgs { path: path.clone(), ..FileHistoryArgs::default() } })).await else { panic!() };
    let listed = listed.reply.unwrap();
    assert_eq!((listed.entries.len(), listed.entries[0].snapshot_id.as_str(), listed.entries[0].actor.as_str(), listed.lease_epoch), (1, kept.as_str(), MEMBER, 3));
    let restore = HubFrame::FileRestore(FileRestoreOrder { id: "restore-1".into(), actor: MEMBER.into(), authority: member.clone(), lease_epoch: 4, args: FileRestoreArgs { path: path.clone(), snapshot_id: kept, lease_epoch: u64::MAX, ..FileRestoreArgs::default() } });
    let NodeFrame::FileRestoreResult(restored) = ask(&hub, "restore-1", restore).await else { panic!() };
    assert!(matches!(restored.outcome, Some(FileCommitOutcome::Committed { lease_epoch: 4, .. })), "{restored:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"version one");
    // Kept in the node's own folder, never beside the file.
    assert!(std::fs::read_dir(&history).unwrap().flatten().any(|e| e.path().join("snapshots").is_dir()));
    assert!(std::fs::read_dir(&work).unwrap().flatten().all(|e| !e.path().join("snapshots").exists()));

    // An agent writes only where the hub said it may: its roots, never
    // what it may only read, never hooks, nor with no authority at all.
    let thread = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
    let agent = WriteAuthority::Scoped { roots: vec![text(&work)], thread: Some(thread) };
    let outside = text(&other.join("notes.md"));
    let hook = text(&work.join(".git").join("hooks").join("pre-commit"));
    for (n, (authority, target)) in [(&agent, &outside), (&agent, &hook), (&member, &hook), (&WriteAuthority::None, &path)].into_iter().enumerate() {
        let id = format!("refused-{n}");
        let NodeFrame::FileStageResult(refused) = ask(&hub, &id, stage_order(&id, "thread:t", authority, target, None, 0, b"x", true)).await else { panic!() };
        assert_eq!(refused.error.as_ref().map(|e| e.kind), Some(FileWriteErrorKind::Refused), "{n}: {refused:?}");
    }
    assert!(!other.join("notes.md").exists() && !work.join(".git/hooks/pre-commit").exists());
    // It is told of what lies in its roots, written or not; of nothing else.
    std::fs::write(work.join(".env"), b"A=1").unwrap();
    for (id, path, told) in [("stat-2", work.join(".env"), Some(false)), ("stat-3", other.join("readable.txt"), None)] {
        let NodeFrame::FileStatResult(stat) = ask(&hub, id, HubFrame::FileStat(FileStatOrder { id: id.into(), authority: agent.clone(), args: FileStatArgs { path: text(&path), ..FileStatArgs::default() } })).await else { panic!() };
        assert_eq!(stat.reply.map(|reply| reply.writable), told, "{}", path.display());
    }
    let agents_own = text(&work.join("draft.md"));
    let token = staged(&hub, "d", "thread:t", &agent, &agents_own, b"draft", 64).await;
    assert!(matches!(commit(&hub, "commit-5", "thread:t", &agent, &agents_own, &token, 1, None).await.outcome, Some(FileCommitOutcome::Committed { .. })));

    // A caller's session ends: its saves go, files and all.
    staged(&hub, "e", "thread:t", &agent, &agents_own, b"one", 64).await;
    staged(&hub, "f", "thread:t", &agent, &text(&work.join("other.md")), b"two", 64).await;
    let NodeFrame::FileStagesAborted(aborted) = ask(&hub, "abort-1", HubFrame::FileAbortStages(FileAbortStages { id: "abort-1".into(), actor: "thread:t".into(), token: None })).await else { panic!() };
    assert_eq!(aborted.aborted, 2);
    let left = std::fs::read_dir(&work).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".pill-stage-")).count();
    assert_eq!(left, 1, "the conflicting member's save alone, kept to reconcile");
}

/// An agent's writes on the owner's machine through a running node
/// (`files_*_on_node`): the node says it takes them; a file written whole
/// under `WriteAuthority::Agent`, then edited, a folder made, the file moved
/// into it over an older one (kept first), and deleted (kept first), each
/// answered under its own id; a secret's name, a hook and the node's own
/// state refused, and nothing changed there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_writes_go_through_the_node_and_keep_what_they_replace() {
    use pill_proto::node_files::{EntryKind, FileDeleteArgs, FileEditArgs, FileMkdirArgs, FileMoveArgs};
    use pill_proto::wire::{FileDeleteOrder, FileEditOrder, FileMkdirOrder, FileMoveOrder, FILES_AGENT_WRITES_FEATURE};
    let scratch = Scratch::new("file-write-rpc-agent");
    let work = scratch.dir.join("work");
    std::fs::create_dir_all(work.join(".git").join("hooks")).unwrap();
    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == FILES_AGENT_WRITES_FEATURE)), "the node says it writes for agents");
    let agent = WriteAuthority::agent(Vec::new());
    let actor = "thread:thr_01JD0000000000000000000009";

    // Written whole, as a save is, under the agent's authority.
    let path = text(&work.join("plan.md"));
    let token = staged(&hub, "w", actor, &agent, &path, b"step one\n", 64).await;
    let done = commit(&hub, "w-commit", actor, &agent, &path, &token, 1, Some(pill_proto::node_files::FileVersion::absent())).await;
    assert!(matches!(done.outcome, Some(FileCommitOutcome::Committed { .. })), "{done:?}");

    // Edited in one go, under the hub's lease, what it replaced kept.
    let edit = HubFrame::FileEdit(FileEditOrder { id: "e-1".into(), actor: actor.into(), authority: agent.clone(), lease_epoch: 2, args: FileEditArgs { path: path.clone(), old_text: "one".into(), new_text: "two".into(), ..FileEditArgs::default() } });
    let NodeFrame::FileEditResult(edited) = ask(&hub, "e-1", edit).await else { panic!("not an edit's answer") };
    let edited = edited.reply.unwrap_or_else(|| panic!("{:?}", edited.error));
    assert_eq!((edited.replacements, edited.lease_epoch), (1, 2));
    assert!(edited.snapshot_id.is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "step two\n");

    // A folder made, the file moved into it over an older one.
    let folder = text(&work.join("done").join("2027"));
    let NodeFrame::FileMkdirResult(made) = ask(&hub, "m-1", HubFrame::FileMkdir(FileMkdirOrder { id: "m-1".into(), actor: actor.into(), authority: agent.clone(), args: FileMkdirArgs { path: folder.clone(), parents: true } })).await else { panic!() };
    assert!(made.reply.expect("made").created);
    let moved_to = text(&work.join("done").join("2027").join("plan.md"));
    std::fs::write(&moved_to, b"older").unwrap();
    let mv = |id: &str, overwrite: bool| HubFrame::FileMove(FileMoveOrder { id: id.into(), actor: actor.into(), authority: agent.clone(), args: FileMoveArgs { from: path.clone(), to: moved_to.clone(), overwrite, ..FileMoveArgs::default() } });
    let NodeFrame::FileMoveResult(refused) = ask(&hub, "v-1", mv("v-1", false)).await else { panic!() };
    assert!(refused.error.expect("refused").message.contains("overwrite"));
    let NodeFrame::FileMoveResult(moved) = ask(&hub, "v-2", mv("v-2", true)).await else { panic!() };
    let moved = moved.reply.unwrap_or_else(|| panic!("{:?}", moved.error));
    assert!(moved.kind == EntryKind::File && moved.snapshot_id.is_some());
    assert_eq!(std::fs::read_to_string(&moved_to).unwrap(), "step two\n");

    // Deleted, kept first.
    let NodeFrame::FileDeleteResult(deleted) = ask(&hub, "d-1", HubFrame::FileDelete(FileDeleteOrder { id: "d-1".into(), actor: actor.into(), authority: agent.clone(), args: FileDeleteArgs { path: moved_to.clone(), ..FileDeleteArgs::default() } })).await else { panic!() };
    assert!(deleted.reply.expect("deleted").snapshot_id.is_some());
    assert!(!Path::new(&moved_to).exists());

    // Never a secret's name, a hook, or the node's own state.
    for (n, target) in [text(&work.join(".env")), text(&work.join(".git").join("hooks").join("pre-commit")), text(&scratch.dir.join("node").join("x.txt"))].iter().enumerate() {
        let id = format!("agent-refused-{n}");
        let NodeFrame::FileStageResult(refused) = ask(&hub, &id, stage_order(&id, actor, &agent, target, None, 0, b"x", true)).await else { panic!() };
        assert_eq!(refused.error.as_ref().map(|e| e.kind), Some(FileWriteErrorKind::Refused), "{n}: {refused:?}");
    }
    let NodeFrame::FileMkdirResult(state) = ask(&hub, "m-2", HubFrame::FileMkdir(FileMkdirOrder { id: "m-2".into(), actor: actor.into(), authority: agent.clone(), args: FileMkdirArgs { path: text(&scratch.dir.join("node").join("threads").join("x")), parents: true } })).await else { panic!() };
    assert!(state.error.is_some());
    assert!(!work.join(".env").exists() && !scratch.dir.join("node").join("x.txt").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saves_a_node_from_before_left_beside_their_files_are_swept_when_it_starts_again() {
    let scratch = Scratch::new("file-write-sweep");
    let work = scratch.dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let path = text(&work.join("deck.pptx"));
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    staged(&hub, "left", MEMBER, &WriteAuthority::Member, &path, b"cut off", 64).await;
    node.kill();
    let stage = std::fs::read_dir(&work).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with(".pill-stage-")).expect("a staged file left");
    std::fs::write(work.join("keep.txt"), b"mine").unwrap();
    // Older than the grace a younger one (another node's, still going) gets.
    std::fs::File::options().write(true).open(&stage).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    node.start_again(&[]);
    let deadline = std::time::Instant::now() + SOON;
    while stage.exists() {
        assert!(std::time::Instant::now() < deadline, "the staged file a node from before left is swept");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(work.join("keep.txt").exists(), "nothing else");
}
