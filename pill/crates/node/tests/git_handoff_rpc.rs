//! Branch handoffs through the node, against a stand-in hub: a thread's
//! branch bundled and read back in pieces of at most 1 MiB, another
//! thread's shallow checkout asked for the base, the bundle staged there in
//! pieces and fetched onto `refs/pill/handoffs/<branch>` (and, as a fetch
//! from origin, onto `refs/remotes/origin/<branch>` and a tag); a reader
//! never checked out for; a folder outside the thread's own, and a name that
//! could be an option, refused. The sandbox server is this same node.
//!
//! Run with `cargo test --test git_handoff_rpc`.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use base64::Engine as _;
use common::*;
use pill_proto::wire::{
    AskBefore, CreateThread, GitBundleApply, GitBundleCheckBase, GitBundleDiscard, GitBundleExport, GitBundleReadPiece, GitBundleStagePiece, GitCheckpointBranches, GitPayload, GitStageKind, HubFrame, NodeFrame, ATTACHMENT_PIECE_MOST, GIT_HANDOFF_BUNDLE_MOST,
    GIT_BUNDLE_DISCARD_FEATURE, GIT_ORDER_REPLAY_FEATURE, GIT_CHECKPOINT_BRANCHES_FEATURE, GIT_FETCH_REFS_FEATURE, GIT_HANDOFF_FEATURE, GIT_HANDOFF_INLINE_MOST, GIT_HANDOFF_PREREQUISITES_MOST,
};
use pill_proto::ThreadId;
use sha2::Digest as _;

const SOON: Duration = Duration::from_secs(60);
const STAND_IN: &str = "mock";

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@t.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    git(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    git(at, &["config", "receive.autogc", "false"]);
}

async fn ask(hub: &Hub, id: &str, order: HubFrame) -> NodeFrame {
    assert!(hub.send(&order));
    hub.wait(id, SOON, |seen| seen.git_handoffs.get(id).cloned()).await
}

async fn thread_in(hub: &Hub, id: &str, folder: &Path, reads_only: bool) -> ThreadId {
    let thread = hub.new_thread_id();
    let frame = HubFrame::CreateThread(CreateThread {
        id: id.into(),
        thread: thread.clone(),
        title: id.into(),
        harness: STAND_IN.into(),
        model: None,
        folder: Some(folder.to_string_lossy().into_owned()),
        ask_before: AskBefore::default(),
        worktree: false,
        reads_only,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    let applied = hub.order(id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    thread
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_branch_travels_between_two_threads_in_pieces_through_the_node() {
    let scratch = Scratch::new("git-handoff-rpc");
    let work = scratch.dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    // origin at B0, and two depth-1 checkouts of it.
    let origin = scratch.dir.join("origin.git");
    init_bare(&origin);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", origin.display());
    git(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    git(&dev, &["checkout", "-q", "-b", "main"]);
    std::fs::write(dev.join("README.md"), "hi\n").unwrap();
    git(&dev, &["add", "README.md"]);
    git(&dev, &["commit", "-q", "-m", "B0"]);
    let b0 = git(&dev, &["rev-parse", "HEAD"]);
    git(&dev, &["push", "-q", "origin", "main"]);
    let src = work.join("src");
    let dst = work.join("dst");
    git(&work, &["clone", "-q", "--depth=1", &url, src.to_str().unwrap()]);
    git(&work, &["clone", "-q", "--depth=1", &url, dst.to_str().unwrap()]);
    // A branch whose bundle is past a mebibyte: it goes in pieces.
    git(&src, &["checkout", "-q", "-b", "feat/big"]);
    let mut seed = 0x9e3779b97f4a7c15u64;
    let blob: Vec<u8> = (0..(2 << 20) + 4321)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect();
    std::fs::write(src.join("blob.bin"), &blob).unwrap();
    git(&src, &["add", "blob.bin"]);
    git(&src, &["commit", "-q", "-m", "big"]);
    let head = git(&src, &["rev-parse", "HEAD"]);

    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == GIT_HANDOFF_FEATURE)), "the node says it takes handoffs");
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == GIT_FETCH_REFS_FEATURE)), "and lands a fetch from origin on its tracking refs and tags");
    let a = thread_in(&hub, "create-a", &src, false).await;
    let b = thread_in(&hub, "create-b", &dst, true).await;

    // Bundled on A's side: too large to come inline.
    let export = |id: &str, folder: Option<&str>, branch: Option<&str>| HubFrame::GitBundleExport(GitBundleExport { id: id.into(), thread: a.clone(), folder: folder.map(str::to_owned), branch: branch.map(str::to_owned), commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false });
    let NodeFrame::GitBundleExported(exported) = ask(&hub, "exp-1", export("exp-1", None, None)).await else { panic!("not an export's answer") };
    assert!(exported.error.is_none(), "{:?}", exported.error);
    let info = exported.info.unwrap();
    assert_eq!((info.branch.as_str(), info.commit.as_str(), info.base_commit.as_str()), ("feat/big", head.as_str(), b0.as_str()));
    assert!(info.bundle_bytes > GIT_HANDOFF_INLINE_MOST.max(ATTACHMENT_PIECE_MOST));
    assert!(exported.base64.is_none());
    let token = exported.token.unwrap();

    // Read back in pieces of at most 1 MiB, the last one releasing it.
    let mut bundle = Vec::new();
    let mut n = 0;
    while (bundle.len() as u64) < info.bundle_bytes {
        n += 1;
        let id = format!("read-{n}");
        let length = ATTACHMENT_PIECE_MOST.min(info.bundle_bytes - bundle.len() as u64);
        let release = bundle.len() as u64 + length >= info.bundle_bytes;
        let order = HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: id.clone(), token: token.clone(), offset: bundle.len() as u64, length, release });
        let NodeFrame::GitBundlePiece(piece) = ask(&hub, &id, order).await else { panic!("not a piece") };
        assert!(piece.error.is_none(), "{:?}", piece.error);
        let bytes = base64::engine::general_purpose::STANDARD.decode(piece.base64.unwrap()).unwrap();
        assert!(bytes.len() as u64 <= ATTACHMENT_PIECE_MOST);
        bundle.extend(bytes);
    }
    assert!(n >= 3, "{n} pieces");
    assert_eq!(sha_hex(&bundle), info.bundle_sha256);
    let gone = HubFrame::GitBundleReadPiece(GitBundleReadPiece { id: "read-gone".into(), token: token.clone(), offset: 0, length: 1, release: false });
    let NodeFrame::GitBundlePiece(gone) = ask(&hub, "read-gone", gone).await else { panic!() };
    assert!(gone.error.is_some(), "a released bundle is gone");

    // B holds the base already: nothing to bridge.
    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-1".into(), thread: b.clone(), folder: None, base_commit: b0.clone(), prerequisites: vec![] });
    let NodeFrame::GitBundleBaseChecked(checked) = ask(&hub, "check-1", check).await else { panic!() };
    assert!(checked.error.is_none(), "{:?}", checked.error);
    assert!(checked.has_base && checked.is_shallow);
    assert_eq!(checked.shallow_roots, std::slice::from_ref(&b0));
    assert!(checked.prerequisites_checked && checked.missing_prerequisites.is_empty(), "{checked:?}");

    // Every prerequisite a bundle names is checked, each once: the base it
    // holds is not missing, a commit it never saw is.
    let unseen = "1".repeat(40);
    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-pre".into(), thread: b.clone(), folder: None, base_commit: b0.clone(), prerequisites: vec![b0.clone(), unseen.clone(), unseen.clone()] });
    let NodeFrame::GitBundleBaseChecked(checked) = ask(&hub, "check-pre", check).await else { panic!() };
    assert!(checked.error.is_none(), "{:?}", checked.error);
    assert!(checked.has_base && checked.prerequisites_checked, "{checked:?}");
    assert_eq!(checked.missing_prerequisites, std::slice::from_ref(&unseen));

    // Staged on B's side in pieces, then fetched; never checked out for a reader.
    let mut staged: Option<String> = None;
    let mut offset = 0u64;
    for (n, piece) in bundle.chunks(ATTACHMENT_PIECE_MOST as usize).enumerate() {
        let id = format!("stage-{n}");
        let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: id.clone(), thread: b.clone(), kind: GitStageKind::Bundle, token: staged.clone(), offset, base64: base64::engine::general_purpose::STANDARD.encode(piece) });
        let NodeFrame::GitBundleStaged(done) = ask(&hub, &id, order).await else { panic!() };
        assert!(done.error.is_none(), "{:?}", done.error);
        offset = done.received;
        staged = done.token;
    }
    assert_eq!(offset, bundle.len() as u64);
    let apply = |id: &str, token: Option<String>, checkout: bool| {
        HubFrame::GitBundleApply(GitBundleApply {
            id: id.into(),
            thread: b.clone(),
            folder: None,
            branch: "feat/big".into(),
            bundle: GitPayload { base64: None, token, sha256: info.bundle_sha256.clone() },
            bridge: None,
            target_ref: "refs/pill/handoffs/feat/big".into(),
            expected_commit: head.clone(),
            checkout,
        })
    };
    let NodeFrame::GitBundleApplied(refused) = ask(&hub, "apply-checkout", apply("apply-checkout", staged.clone(), true)).await else { panic!() };
    assert!(refused.error.as_deref().unwrap_or_default().contains("only reads"), "{:?}", refused.error);
    // A refusal drops what was staged for it: stage again.
    let mut staged: Option<String> = None;
    let mut offset = 0u64;
    for (n, piece) in bundle.chunks(ATTACHMENT_PIECE_MOST as usize).enumerate() {
        let id = format!("restage-{n}");
        let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: id.clone(), thread: b.clone(), kind: GitStageKind::Bundle, token: staged.clone(), offset, base64: base64::engine::general_purpose::STANDARD.encode(piece) });
        let NodeFrame::GitBundleStaged(done) = ask(&hub, &id, order).await else { panic!() };
        assert!(done.error.is_none(), "{:?}", done.error);
        offset = done.received;
        staged = done.token;
    }
    let NodeFrame::GitBundleApplied(applied) = ask(&hub, "apply-1", apply("apply-1", staged.clone(), false)).await else { panic!() };
    assert!(applied.error.is_none(), "{:?}", applied.error);
    assert_eq!(applied.commit, head);
    assert!(!applied.checked_out && !applied.bridged);
    assert_eq!(git(&dst, &["rev-parse", "refs/pill/handoffs/feat/big"]), head);
    assert_eq!(git(&dst, &["rev-parse", "refs/pill/handoffs/feat/big:blob.bin"]), git(&src, &["rev-parse", "HEAD:blob.bin"]));
    assert_eq!(git(&dst, &["rev-parse", "HEAD"]), b0, "a reader's checkout is left as it was");
    // The staged file went with the apply.
    let NodeFrame::GitBundleApplied(again) = ask(&hub, "apply-2", apply("apply-2", staged, false)).await else { panic!() };
    assert!(again.error.as_deref().unwrap_or_default().contains("gone"), "{:?}", again.error);

    // `git_fetch`: the same bundle, as the hub sends a fetch from origin,
    // lands on origin's tracking ref and on a tag for the reader; never on
    // another remote's ref.
    for (n, target) in ["refs/remotes/origin/feat/big", "refs/tags/big-1", "refs/remotes/upstream/feat/big"].into_iter().enumerate() {
        let mut staged: Option<String> = None;
        let mut offset = 0u64;
        for (p, piece) in bundle.chunks(ATTACHMENT_PIECE_MOST as usize).enumerate() {
            let id = format!("fetch-stage-{n}-{p}");
            let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: id.clone(), thread: b.clone(), kind: GitStageKind::Bundle, token: staged.clone(), offset, base64: base64::engine::general_purpose::STANDARD.encode(piece) });
            let NodeFrame::GitBundleStaged(done) = ask(&hub, &id, order).await else { panic!() };
            assert!(done.error.is_none(), "{:?}", done.error);
            offset = done.received;
            staged = done.token;
        }
        let id = format!("fetch-apply-{n}");
        let HubFrame::GitBundleApply(mut order) = apply(&id, staged, false) else { panic!() };
        order.target_ref = target.into();
        let NodeFrame::GitBundleApplied(landed) = ask(&hub, &id, HubFrame::GitBundleApply(order)).await else { panic!() };
        if target.contains("upstream") {
            assert!(landed.error.as_deref().unwrap_or_default().contains("not a ref a handoff lands on"), "{:?}", landed.error);
        } else {
            assert!(landed.error.is_none(), "{target}: {:?}", landed.error);
            assert_eq!(git(&dst, &["rev-parse", target]), head);
        }
    }
    assert_eq!(git(&dst, &["rev-parse", "HEAD"]), b0, "a reader's checkout is left as it was");

    // Staged, then given up by the hub: gone, with no answer.
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == GIT_BUNDLE_DISCARD_FEATURE)));
    let first = |id: &str| HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: id.into(), thread: b.clone(), kind: GitStageKind::Bundle, token: None, offset: 0, base64: "YWJj".into() });
    let NodeFrame::GitBundleStaged(given_up) = ask(&hub, "given-up", first("given-up")).await else { panic!() };
    let NodeFrame::GitBundleStaged(kept) = ask(&hub, "kept", first("kept")).await else { panic!() };
    assert!(hub.send(&HubFrame::GitBundleDiscard(GitBundleDiscard { tokens: vec![given_up.token.clone().unwrap()], all: false })));
    let mut offset = 3;
    for n in 0.. {
        let id = format!("after-discard-{n}");
        let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: id.clone(), thread: b.clone(), kind: GitStageKind::Bundle, token: given_up.token.clone(), offset, base64: "YWJj".into() });
        let NodeFrame::GitBundleStaged(piece) = ask(&hub, &id, order).await else { panic!() };
        if let Some(why) = piece.error {
            assert!(why.contains("gone"), "{why}");
            break;
        }
        offset = piece.received;
        assert!(n < 200, "never discarded");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let order = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "kept-on".into(), thread: b.clone(), kind: GitStageKind::Bundle, token: kept.token, offset: 3, base64: "YWJj".into() });
    let NodeFrame::GitBundleStaged(kept) = ask(&hub, "kept-on", order).await else { panic!() };
    assert_eq!((kept.received, kept.error), (6, None), "another's is left alone");

    // Orders heard again, as the hub sends them once a line dropped: done
    // once, and answered as before.
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == GIT_ORDER_REPLAY_FEATURE)));
    let NodeFrame::GitBundleStaged(once) = ask(&hub, "once", first("once")).await else { panic!() };
    let more = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "once-more".into(), thread: b.clone(), kind: GitStageKind::Bundle, token: once.token.clone(), offset: 3, base64: "YWJj".into() });
    ask(&hub, "once-more", more.clone()).await;
    assert!(hub.send(&more) && hub.send(&first("once")) && hub.send(&more));
    ask(&hub, "after-again", first("after-again")).await;
    let on = HubFrame::GitBundleStagePiece(GitBundleStagePiece { id: "once-on".into(), thread: b.clone(), kind: GitStageKind::Bundle, token: once.token.clone(), offset: 6, base64: "YWJj".into() });
    let NodeFrame::GitBundleStaged(on) = ask(&hub, "once-on", on).await else { panic!() };
    assert_eq!((on.received, on.error), (9, None), "each piece added once");
    let said = |id: &str| hub.seen(|seen| seen.git_handoffs.get(id).cloned());
    assert_eq!(said("once"), Some(NodeFrame::GitBundleStaged(once)), "the same file, never another");
    assert!(matches!(said("once-more"), Some(NodeFrame::GitBundleStaged(more)) if more.received == 6 && more.error.is_none()));

    // A folder outside the thread's own, and names that could be options.
    let NodeFrame::GitBundleExported(outside) = ask(&hub, "exp-out", export("exp-out", Some("../dst"), None)).await else { panic!() };
    assert!(outside.error.as_deref().unwrap_or_default().contains("outside"), "{:?}", outside.error);
    let NodeFrame::GitBundleExported(option) = ask(&hub, "exp-opt", export("exp-opt", None, Some("--upload-pack=touch /tmp/pwned"))).await else { panic!() };
    assert!(option.error.is_some());
    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-bad".into(), thread: b.clone(), folder: None, base_commit: "--all".into(), prerequisites: vec![] });
    let NodeFrame::GitBundleBaseChecked(bad) = ask(&hub, "check-bad", check).await else { panic!() };
    assert!(bad.error.is_some());
    // A prerequisite that could be an option, and more than a check takes.
    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-bad-pre".into(), thread: b.clone(), folder: None, base_commit: b0.clone(), prerequisites: vec![b0.clone(), "--all".into()] });
    let NodeFrame::GitBundleBaseChecked(bad) = ask(&hub, "check-bad-pre", check).await else { panic!() };
    assert!(bad.error.is_some() && !bad.prerequisites_checked, "{bad:?}");
    let many: Vec<String> = (0..=GIT_HANDOFF_PREREQUISITES_MOST).map(|n| format!("{n:040x}")).collect();
    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-many".into(), thread: b.clone(), folder: None, base_commit: b0.clone(), prerequisites: many });
    let NodeFrame::GitBundleBaseChecked(bad) = ask(&hub, "check-many", check).await else { panic!() };
    assert!(bad.error.as_deref().unwrap_or_default().contains("prerequisite"), "{:?}", bad.error);
}

/// A thread that cloned its project's repository into a folder of its own
/// (`git clone /own/repo /own/wt`) publishes, and is checked, with the
/// network remote that repository came from, never the local path; one
/// outside the thread's own is never read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_clones_origin_is_said_as_the_network_remote_it_came_from() {
    let scratch = Scratch::new("git-handoff-rpc-local-origin");
    let own = scratch.dir.join("own");
    let repo = own.join("repo");
    let net = "https://github.com/org/repo.git";
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["remote", "add", "origin", net]);
    std::fs::write(repo.join("README.md"), "hi\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-q", "-m", "B0"]);
    let b0 = git(&repo, &["rev-parse", "HEAD"]);
    let wt = own.join("wt");
    git(&own, &["clone", "-q", repo.to_str().unwrap(), wt.to_str().unwrap()]);
    git(&wt, &["checkout", "-q", "-b", "feat/local"]);
    std::fs::write(wt.join("x"), "x\n").unwrap();
    git(&wt, &["add", "x"]);
    git(&wt, &["commit", "-q", "-m", "x"]);
    let head = git(&wt, &["rev-parse", "HEAD"]);
    let wt2 = own.join("wt2");
    git(&own, &["clone", "-q", wt.to_str().unwrap(), wt2.to_str().unwrap()]);
    // A clone inside `own` of a repository outside it.
    let outside = scratch.dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    git(&outside, &["init", "-q", "-b", "main"]);
    git(&outside, &["remote", "add", "origin", "https://github.com/secret/outside.git"]);
    let leak = own.join("leak");
    std::fs::create_dir_all(&leak).unwrap();
    git(&leak, &["init", "-q", "-b", "main"]);
    git(&leak, &["remote", "add", "origin", outside.to_str().unwrap()]);

    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let a = thread_in(&hub, "create-local-a", &own, false).await;

    let export = HubFrame::GitBundleExport(GitBundleExport { id: "exp-local".into(), thread: a.clone(), folder: Some("wt".into()), branch: None, commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false });
    let NodeFrame::GitBundleExported(exported) = ask(&hub, "exp-local", export).await else { panic!("not an export's answer") };
    assert!(exported.error.is_none(), "{:?}", exported.error);
    let info = exported.info.unwrap();
    assert_eq!((info.branch.as_str(), info.commit.as_str(), info.base_commit.as_str()), ("feat/local", head.as_str(), b0.as_str()));
    assert_eq!(info.origin_url.as_deref(), Some(net), "the local clone's origin is followed to the network remote");
    assert_eq!(git(&wt, &["config", "--get", "remote.origin.url"]), repo.to_str().unwrap(), "and the clone is left as it was");

    for (id, folder) in [("check-local-wt", "wt"), ("check-local-wt2", "wt2")] {
        let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: id.into(), thread: a.clone(), folder: Some(folder.into()), base_commit: b0.clone(), prerequisites: vec![] });
        let NodeFrame::GitBundleBaseChecked(checked) = ask(&hub, id, check).await else { panic!() };
        assert!(checked.error.is_none(), "{:?}", checked.error);
        assert!(checked.has_base);
        assert_eq!(checked.origin_url.as_deref(), Some(net), "{folder}: checked with the network remote");
    }

    let check = HubFrame::GitBundleCheckBase(GitBundleCheckBase { id: "check-leak".into(), thread: a.clone(), folder: Some("leak".into()), base_commit: b0.clone(), prerequisites: vec![] });
    let NodeFrame::GitBundleBaseChecked(checked) = ask(&hub, "check-leak", check).await else { panic!() };
    assert!(checked.error.is_none(), "{:?}", checked.error);
    assert_eq!(checked.origin_url.as_deref(), outside.to_str(), "a repository outside the thread's own is never read: the local path is kept");
}

fn sha_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a cloud sandbox's checkpoint asks of the node: every branch and
/// detached worktree with commits origin lacks listed, `origin` as an
/// export says it, a detached commit bundled with no ref written; never of
/// a folder outside the thread's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checkpoints_branches_are_listed_and_a_detached_commit_bundled() {
    let scratch = Scratch::new("git-checkpoint-rpc");
    let origin = scratch.dir.join("origin.git");
    init_bare(&origin);
    let own = scratch.dir.join("own");
    let repo = own.join("repo");
    std::fs::create_dir_all(&own).unwrap();
    git(&own, &["clone", "-q", &format!("file://{}", origin.display()), repo.to_str().unwrap()]);
    let made = |at: &std::path::Path, name: &str| {
        std::fs::write(at.join(name), "x\n").unwrap();
        git(at, &["add", name]);
        git(at, &["commit", "-q", "-m", name]);
        git(at, &["rev-parse", "HEAD"])
    };
    git(&repo, &["checkout", "-q", "-b", "main"]);
    let b0 = made(&repo, "base");
    git(&repo, &["push", "-q", "origin", "main"]);
    git(&repo, &["remote", "set-url", "origin", "https://x:KEY@github.com/org/repo.git"]);
    git(&repo, &["worktree", "add", "-q", "-b", "wip/wt", own.join("wt").to_str().unwrap()]);
    let branch = made(&own.join("wt"), "wt");
    git(&repo, &["worktree", "add", "-q", "--detach", own.join("loose").to_str().unwrap()]);
    let loose = made(&own.join("loose"), "loose");
    let refs = git(&repo, &["for-each-ref"]);

    let hub = Hub::start().await;
    let _node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    assert!(hub.seen(|seen| seen.hellos[0].features.iter().any(|f| f == GIT_CHECKPOINT_BRANCHES_FEATURE)));
    let a = thread_in(&hub, "create-cp", &own, false).await;
    let list = |id: &str, folder: &str| HubFrame::GitCheckpointBranches(GitCheckpointBranches { id: id.into(), thread: a.clone(), folder: Some(folder.into()) });
    let NodeFrame::GitCheckpointBranchesResult(listed) = ask(&hub, "cp-1", list("cp-1", "repo")).await else { panic!("not a list") };
    assert_eq!(listed.error, None);
    assert_eq!(listed.origin_url.as_deref(), Some("https://github.com/org/repo.git"));
    assert!(listed.omitted.is_empty() && !listed.partial);
    let name = format!("detached-{}", &loose[..12]);
    let mut said: Vec<_> = listed.branches.iter().map(|b| (b.branch.as_str(), b.commit.as_str(), b.base_commit.as_str(), b.detached)).collect();
    said.sort();
    assert_eq!(said, vec![(name.as_str(), loose.as_str(), b0.as_str(), true), ("wip/wt", branch.as_str(), b0.as_str(), false)]);

    let export = HubFrame::GitBundleExport(GitBundleExport { id: "cp-exp".into(), thread: a.clone(), folder: Some("repo".into()), branch: Some(name.clone()), commit: Some(loose.clone()), base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false });
    let NodeFrame::GitBundleExported(exported) = ask(&hub, "cp-exp", export).await else { panic!("not an export's answer") };
    assert_eq!(exported.error, None);
    let info = exported.info.unwrap();
    assert_eq!((info.branch.as_str(), info.commit.as_str(), info.base_commit.as_str(), info.commit_count), (name.as_str(), loose.as_str(), b0.as_str(), 1));
    assert_eq!(git(&repo, &["for-each-ref"]), refs, "no ref written");

    let NodeFrame::GitCheckpointBranchesResult(outside) = ask(&hub, "cp-out", list("cp-out", "../origin.git")).await else { panic!() };
    assert!(outside.error.as_deref().unwrap_or_default().contains("outside"), "{outside:?}");
    let NodeFrame::GitCheckpointBranchesResult(none) = ask(&hub, "cp-none", list("cp-none", ".")).await else { panic!() };
    assert!(none.error.as_deref().unwrap_or_default().contains("is in no Git working tree"), "{none:?}");
}
