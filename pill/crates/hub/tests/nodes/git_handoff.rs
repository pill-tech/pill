//! Branch handoffs through the hub's tools, end to end: a real hub, its
//! tool calls dispatched as any thread's are, and a stand-in node that
//! answers the hub's handoff orders with the same engine a node runs
//! (`pill_git_handoff`), in each thread's own repository.
//!
//! - A worker publishes its branch; the project's Hive lists it and fetches
//!   it (by branch and a commit prefix) into its own checkout.
//! - A worker pushes `wip/<slug>` and other unprotected branches: `main`,
//!   a release, a tag or a forced refspec is refused before anything is
//!   asked of the node or the forge; a `wip/<slug>` or `feat/*` passes that
//!   gate, as any branch does for the Hive, and both are told plainly the
//!   repository is not one of the project's.
//! - A routine never pushes `main`: on its own turn the Hive pushes
//!   nothing; what a live routine's turn began, a Hive's seat too, pushes
//!   as a worker does (`wip/<slug>` and other unprotected branches, never a
//!   protected one); once that routine is under test, nothing; and a
//!   helper of a routine's own thread nothing, each refusal saying why.
//! - A replace (`force_with_lease`) or a deletion (`branch_delete`, one or
//!   a batch) is never of a protected branch, the Hive's call too, and a
//!   worker's only of a branch Pill pushed for its line of work; a thread
//!   that only reads deletes nothing and tags nothing, but reads origin's
//!   refs and fetches from it (never checking out).
//! - A node from before handoffs is told to update, and asked nothing.
//! - A `wip/<slug>` another thread pushed passes the push gate for its line
//!   of work as the record has it: a playbook's Step 4 whose item waits on
//!   Step 1's (closed), the follow-up of a closed Step 1 under its outcome,
//!   and a helper of Step 1; never a sibling, nor the follow-up while Step 1
//!   is open.
//! - A worker's `feat/*` branch (a pull request's head) passes the push gate
//!   for a fix round holding a separate item tied to the same open pull
//!   request (the Hive's PR thing on both items), leased at Step 1's push
//!   alone when replaced, once Step 1's item is closed; never while it is
//!   open and claimed (whatever `pr.link`s and PR things say), never once
//!   the pull request is merged, never a branch the Hive pushed, nor for a
//!   thread tied to none.
//! - Step 1's item kept open for its merge, no one's, waiting on the fix
//!   round's: that branch passes the gate for the fix round as soon as its
//!   own `pr_link` answers (its head read from the forge by then, or as the
//!   push finds it unread); a worker never says itself that another's item
//!   waits on its own.
//!
//! Run with `cargo test -p pill-hub --test nodes git_handoff::`.

use crate::common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use common::*;
use pill_git_handoff::{unique_name, ApplyRequest, BridgeFiles, BridgePackFile, ExportRequest, Git};
use pill_proto::wire::{
    Carries, ForgeFrame, GitBundleApplied, GitBundleBaseChecked, GitBundleExported, GitBundlePiece, GitBundleStaged, GitPayload, HarnessState, HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome, GIT_BUNDLE_DISCARD_FEATURE, GIT_FETCH_REFS_FEATURE, GIT_HANDOFF_FEATURE,
    GIT_HANDOFF_INLINE_MOST,
};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);
/// What the hub says of a handoff whose `origin` is a local path, past
/// every gate: it never reaches one.
const LOCAL_ORIGIN: &str = "is a local path, not a repository URL the hub can reach";
const MODEL: &str = "test-model-x";

/// No upkeep left running behind a command: it would pack a repository's
/// loose objects and remove their folders while a test reads them.
const NO_UPKEEP: [&str; 4] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false"];

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
        .args(NO_UPKEEP)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A bare repository at `at` to push to. Its own config says it does no
/// upkeep after a push: git hands the other side none of a push's `-c`.
fn init_bare(at: &Path) {
    sh(at.parent().unwrap(), &["init", "-q", "--bare", "-b", "main", at.to_str().unwrap()]);
    sh(at, &["config", "receive.autogc", "false"]);
}

fn commit(repo: &Path, name: &str, body: &str, message: &str) -> String {
    std::fs::write(repo.join(name), body).unwrap();
    sh(repo, &["add", "--", name]);
    sh(repo, &["commit", "-q", "-m", message]);
    sh(repo, &["rev-parse", "HEAD"])
}

/// The stand-in node: every frame the hub sends it answered or let pass,
/// handoff orders by the engine in the thread's repository.
struct Node {
    stand: StandIn,
    repos: HashMap<ThreadId, PathBuf>,
    dir: PathBuf,
    exports: HashMap<String, Vec<u8>>,
    staged: HashMap<String, Vec<u8>>,
    /// Handoff orders it was sent, by kind.
    orders: Vec<String>,
    /// The folder each export was asked for.
    folders: Vec<Option<String>>,
    seqs: HashMap<ThreadId, u64>,
    /// The head branch its forge tool says of a pull request, by number: of
    /// any other it says nothing but an error.
    heads: HashMap<String, String>,
    /// The pull requests its forge tool was asked for.
    forge_asked: Vec<String>,
}

impl Node {
    /// Reads frames until `pick` takes one, answering the rest as a node does.
    async fn until<T>(&mut self, what: &str, mut pick: impl FnMut(&HubFrame) -> Option<T>) -> T {
        let deadline = Instant::now() + QUICK;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.stand.next(left).await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            if let Some(found) = pick(&frame) {
                return found;
            }
            match &frame {
                HubFrame::CreateThread(f) => self.stand.applied(&f.id).await,
                HubFrame::Settings(f) => self.stand.applied(&f.id).await,
                HubFrame::Tools(f) => self.stand.applied(&f.id).await,
                HubFrame::ThreadEntry(f) => self.stand.applied(&f.id).await,
                HubFrame::GitBundleExport(_) | HubFrame::GitBundleReadPiece(_) | HubFrame::GitBundleCheckBase(_) | HubFrame::GitBundleStagePiece(_) | HubFrame::GitBundleApply(_) => {
                    let answer = self.answer(frame);
                    self.stand.send(&answer).await;
                }
                HubFrame::ForgeCall(o) => {
                    let mut said = ForgeFrame { id: o.id.clone(), items: Vec::new(), error: None };
                    if o.call == "pr" {
                        self.forge_asked.push(o.pr.clone());
                        match self.heads.get(&o.pr) {
                            Some(head) => said.items.push(serde_json::from_value(json!({ "title": "A fix", "state": "OPEN", "head": head, "fork": false })).unwrap()),
                            None => said.error = Some("could not resolve to a PullRequest".into()),
                        }
                    }
                    self.stand.send(&NodeFrame::Forge(said)).await;
                }
                _ => {}
            }
        }
    }

    fn answer(&mut self, order: HubFrame) -> NodeFrame {
        let b64 = base64::engine::general_purpose::STANDARD;
        let git = Git::default();
        match order {
            HubFrame::GitBundleExport(o) => {
                self.orders.push("export".into());
                self.folders.push(o.folder.clone());
                let out = self.dir.join(unique_name("exp-"));
                let base = GitBundleExported { id: o.id.clone(), ..Default::default() };
                NodeFrame::GitBundleExported(match git.export(&ExportRequest { folder: &self.repos[&o.thread], branch: o.branch.as_deref(), commit: o.commit.as_deref(), base: o.base.as_deref(), max_bytes: o.max_bytes, skip_dirty: o.skip_dirty, out: &out }) {
                    Ok(info) => {
                        let bytes = std::fs::read(&out).unwrap();
                        if bytes.len() as u64 <= GIT_HANDOFF_INLINE_MOST {
                            GitBundleExported { info: Some(info), base64: Some(b64.encode(&bytes)), ..base }
                        } else {
                            let token = unique_name("gh-");
                            self.exports.insert(token.clone(), bytes);
                            GitBundleExported { info: Some(info), token: Some(token), ..base }
                        }
                    }
                    Err(why) => GitBundleExported { error: Some(why), ..base },
                })
            }
            HubFrame::GitBundleReadPiece(o) => {
                let bytes = self.exports.get(&o.token).cloned().unwrap_or_default();
                let end = ((o.offset + o.length) as usize).min(bytes.len());
                if o.release {
                    self.exports.remove(&o.token);
                }
                NodeFrame::GitBundlePiece(GitBundlePiece { id: o.id, offset: o.offset, size: bytes.len() as u64, base64: Some(b64.encode(&bytes[o.offset as usize..end])), error: None })
            }
            HubFrame::GitBundleCheckBase(o) => {
                self.orders.push("check".into());
                // As a node does: the folder named, under the thread's own;
                // what it cannot check said in its answer.
                let at = o.folder.as_deref().map_or_else(|| self.repos[&o.thread].clone(), |folder| self.repos[&o.thread].join(folder));
                // A folder with no repository yet (a named one not there, or
                // one there and empty, under none): nothing held, no
                // `origin`, never an error.
                match no_repository_yet(&git, &self.repos[&o.thread], &at, o.folder.is_some(), &o.base_commit, &o.prerequisites) {
                    Some(Ok((root_dir, wanted))) => return NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: o.id, is_shallow: true, missing_prerequisites: wanted, prerequisites_checked: true, root_dir, ..Default::default() }),
                    Some(Err(why)) => return NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: o.id, error: Some(why), ..Default::default() }),
                    None => {}
                }
                let c = match git.check_prerequisites(&at, &o.base_commit, &o.prerequisites) {
                    Ok(c) => c,
                    Err(why) => return NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked { id: o.id, error: Some(why), ..Default::default() }),
                };
                NodeFrame::GitBundleBaseChecked(GitBundleBaseChecked {
                    id: o.id,
                    has_base: c.has_base,
                    head_commit: c.head_commit,
                    is_shallow: c.is_shallow,
                    shallow_roots: c.shallow_roots,
                    known_commits: c.known_commits,
                    missing_prerequisites: c.missing_prerequisites,
                    prerequisites_checked: true,
                    origin_url: c.origin_url,
                    root_dir: c.root_dir,
                    error: None,
                })
            }
            HubFrame::GitBundleStagePiece(o) => {
                let token = o.token.clone().unwrap_or_else(|| unique_name("gh-"));
                let held = self.staged.entry(token.clone()).or_default();
                held.extend(b64.decode(&o.base64).unwrap());
                NodeFrame::GitBundleStaged(GitBundleStaged { id: o.id, token: Some(token), received: held.len() as u64, error: None })
            }
            HubFrame::GitBundleApply(o) => {
                self.orders.push("apply".into());
                let mut file = |payload: &GitPayload| -> PathBuf {
                    let bytes = match (&payload.base64, &payload.token) {
                        (Some(text), _) => b64.decode(text).unwrap(),
                        (None, Some(token)) => self.staged.remove(token).unwrap(),
                        _ => panic!("a payload is inline or staged"),
                    };
                    let path = self.dir.join(unique_name("in-"));
                    std::fs::write(&path, bytes).unwrap();
                    path
                };
                let bundle = file(&o.bundle);
                let pack = o.bridge.as_ref().map(|b| file(&b.pack));
                let extra: Vec<(PathBuf, &str)> = o.bridge.iter().flat_map(|b| &b.extra_packs).map(|payload| (file(payload), payload.sha256.as_str())).collect();
                let extra_packs: Vec<BridgePackFile<'_>> = extra.iter().map(|(pack, sha256)| BridgePackFile { pack, sha256 }).collect();
                let bridge = o.bridge.as_ref().zip(pack.as_ref()).map(|(b, pack)| BridgeFiles { pack, sha256: &b.pack.sha256, extra_packs: &extra_packs, new_shallow_roots: &b.new_shallow_roots, drop_shallow_roots: &b.drop_shallow_roots });
                if bridge.is_some() {
                    self.orders.push("bridge".into());
                }
                let at = o.folder.as_deref().map_or_else(|| self.repos[&o.thread].clone(), |folder| self.repos[&o.thread].join(folder));
                let request = ApplyRequest { folder: &at, branch: &o.branch, bundle: &bundle, bundle_sha256: &o.bundle.sha256, bridge, target_ref: &o.target_ref, expected_commit: &o.expected_commit, checkout: o.checkout, reads_only: false };
                let base = GitBundleApplied { id: o.id.clone(), ..Default::default() };
                NodeFrame::GitBundleApplied(match git.apply(&request) {
                    Ok(a) => GitBundleApplied { target_ref: a.target_ref, commit: a.commit, checked_out: a.checked_out, bridged: a.bridged, root_dir: a.root_dir, shallow: a.shallow, ..base },
                    Err(why) => GitBundleApplied { error: Some(why), ..base },
                })
            }
            other => panic!("not a handoff's order: {other:?}"),
        }
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seqs.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    /// A turn of `thread` runs on this node and ends: the hub then has the
    /// thread here.
    async fn turn(&mut self, client: &mut Client, thread: &ThreadId) {
        client.done("thread.send", json!({ "thread": thread, "text": "Get going" }));
        let turn: StartTurn = self.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await;
        self.stand.applied(&turn.id).await;
        let seq = self.next_seq(thread);
        self.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        self.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
        let seq = self.next_seq(thread);
        self.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        client.at_rest(thread.as_str(), seq - 1, QUICK);
    }

    /// A turn of `thread` the hub starts (a routine's run) begins here.
    async fn begin(&mut self, thread: &ThreadId) {
        let turn: StartTurn = self.until("a routine's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await;
        self.stand.applied(&turn.id).await;
        let seq = self.next_seq(thread);
        self.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
        self.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
    }

    /// The turn `begin` began ends.
    async fn end(&mut self, client: &mut Client, thread: &ThreadId) {
        let seq = self.next_seq(thread);
        self.stand.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
        client.at_rest(thread.as_str(), seq - 1, QUICK);
    }

    /// `thread` calls `tool`: the hub's answer to it.
    async fn call(&mut self, thread: &ThreadId, tool: &str, arguments: Value) -> ToolResult {
        let call = unique_name("call-");
        let frame = ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() };
        self.stand.send(&NodeFrame::ToolCall(frame)).await;
        self.until(&format!("{tool}'s result"), |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await
    }
}

fn ok(result: &ToolResult) -> Value {
    assert_eq!(result.error, None, "refused: {}", result.content);
    serde_json::from_str(&result.content).expect("a tool's answer is JSON")
}

fn refused(result: &ToolResult) -> String {
    result.error.clone().unwrap_or_else(|| panic!("not refused: {}", result.content))
}

fn role_of(client: &mut Client, project: &str, kind: &str) -> String {
    let rows = client.get("rows", json!({ "kind": "role" }));
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| &r["row"])
        .find(|r| r["project_role"] == kind && r["scope"]["project"] == project)
        .and_then(|r| r["id"].as_str())
        .unwrap_or_else(|| panic!("no {kind} role in {rows}"))
        .to_owned()
}

/// A client speaking as `thread` on the hub's socket (a seat).
fn seat(hub: &HubProcess, thread: &ThreadId) -> Client {
    let key = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    Client::connect(&hub.socket(), json!({ "kind": "seat", "thread": thread, "key": key.trim() }))
}

async fn node_saying(hub: &HubProcess, name: &str, features: &[&str]) -> StandIn {
    let (id, key) = hub.pair(name);
    let installed = |name: &str| HarnessState { name: name.into(), installed: true, version: None };
    let carries = Carries { harnesses: vec![installed("claude-code")], ..Carries::default() };
    match StandIn::hello_carrying(&hub.address(), &id, &key, None, false, features, None, carries).await {
        Greeted::Welcomed(stand, _) => stand,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_publishes_the_hive_fetches_and_each_passes_its_own_push_gate() {
    let scratch = Scratch::new("git-handoff");
    // origin at B0 and two depth-1 checkouts of it, one per thread.
    let bare = scratch.dir.join("origin.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let (worker_repo, hive_repo) = (scratch.dir.join("worker"), scratch.dir.join("hive"));
    for at in [&worker_repo, &hive_repo] {
        sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, at.to_str().unwrap()]);
    }
    sh(&worker_repo, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&worker_repo, "x.txt", "x\n", "C1");

    // Seats (`PILL_HUB_DEMO_SEATS=1`): the Hive starts its worker as itself.
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_DEMO_SEATS", "1")]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let stand = node_saying(&hub, "the laptop", &["thread_entry", GIT_HANDOFF_FEATURE]).await;
    let (project, _) = client.project_with("Launch", json!({ "harness": "claude-code" }));
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    // The member's thread in the project is its discussion with the Hive;
    // the Hive starts the worker in the workhorse role.
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let worker = thread_id(&seat(&hub, &hive).created("thread.create", json!({ "project": project, "title": "Worker", "role": workhorse, "harness": "claude-code" })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let mut repos = HashMap::new();
    repos.insert(worker.clone(), worker_repo.clone());
    repos.insert(hive.clone(), hive_repo.clone());
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &hive).await;
    node.turn(&mut client, &worker).await;

    // The worker pushes wip/<slug> and other unprotected branches: a
    // protected one, a tag or a forced refspec refused before the node, the
    // store or the forge is reached, by name or through tool_run.
    for branch in ["main", "master", "release-1", "release/2", "refs/heads/trunk", "refs/tags/v1", "+wip/feat-x", "+feat/x", "wip/Feat"] {
        let why = refused(&node.call(&worker, "branch_push", json!({ "branch": "feat/x", "remote_branch": branch })).await);
        assert!(why.contains("wip") || why.contains("forced"), "{branch}: {why}");
    }
    let why = refused(&node.call(&worker, "tool_run", json!({ "name": "branch_push", "args": { "branch": "feat/x", "remote_branch": "main" } })).await);
    assert!(why.contains("unprotected branches"), "not through tool_run either: {why}");
    // Nor deletes a protected branch or a tag, nor names a lease that is
    // no commit id.
    for branch in ["main", "refs/tags/v1", "+wip/feat-x", "wip/main", "release/1"] {
        let why = refused(&node.call(&worker, "branch_delete", json!({ "remote_branch": branch })).await);
        assert!(why.contains("protected") || why.contains("wip") || why.contains("forced") || why.contains("not a branch"), "{branch}: {why}");
    }
    // A bare name is the branch it says, never read as a slug: it passes
    // the name gate and is refused only past it (this project links no
    // repository yet, so before its ledger is read; a worker's deletion of
    // a branch it never pushed is refused as "not pushed through Pill" in
    // the hub's flow tests).
    let why = refused(&node.call(&worker, "branch_delete", json!({ "remote_branch": "feat-x" })).await);
    assert_eq!(why, "this project has no repository: add one in the project's settings", "feat-x");
    let why = refused(&node.call(&worker, "branch_delete", json!({ "remote_branches": ["feat/a", "main"] })).await);
    assert!(why.contains("protected"), "a batch with main: {why}");
    let why = refused(&node.call(&worker, "tool_run", json!({ "name": "branch_delete", "args": { "remote_branch": "main" } })).await);
    assert!(why.contains("protected"), "not through tool_run either: {why}");
    for lease in [json!("abc1234"), json!(""), json!("0000000000000000000000000000000000000000"), json!(7)] {
        let why = refused(&node.call(&worker, "branch_push", json!({ "branch": "feat/x", "remote_branch": "wip/feat-x", "force_with_lease": lease })).await);
        assert!(why.contains("force_with_lease"), "{lease}: {why}");
        let why = refused(&node.call(&worker, "branch_delete", json!({ "remote_branch": "wip/feat-x", "expected_sha": lease })).await);
        assert!(why.contains("expected_sha"), "{lease}: {why}");
    }
    assert!(node.orders.is_empty(), "nothing was asked of the node: {:?}", node.orders);

    // The worker publishes; the project lists it.
    let published = ok(&node.call(&worker, "branch_publish", json!({ "note": "ready for review" })).await);
    assert_eq!((published["branch"].as_str(), published["commit"].as_str(), published["base_commit"].as_str()), (Some("feat/x"), Some(c1.as_str()), Some(b0.as_str())));
    assert_eq!(published["source_thread"].as_str(), Some(worker.as_str()));
    let handoff = published["handoff"].as_str().unwrap().to_owned();
    assert!(handoff.starts_with("gho_"), "{handoff}");
    let listed = ok(&node.call(&hive, "branch_list", json!({ "branch": "feat/x" })).await);
    assert_eq!(listed["handoffs"][0]["handoff"].as_str(), Some(handoff.as_str()), "{listed}");
    assert_eq!(listed["handoffs"][0]["note"].as_str(), Some("ready for review"));

    // The Hive fetches it by branch and a commit prefix: on its own ref,
    // never checked out.
    let fetched = ok(&node.call(&hive, "branch_fetch", json!({ "branch": "feat/x", "commit": &c1[..8] })).await);
    assert_eq!((fetched["ref"].as_str(), fetched["checked_out"].as_bool(), fetched["bridged"].as_bool()), (Some("refs/pill/handoffs/feat/x"), Some(false), Some(false)));
    assert_eq!(sh(&hive_repo, &["rev-parse", "refs/pill/handoffs/feat/x"]), c1);
    assert_eq!(sh(&hive_repo, &["rev-parse", "HEAD"]), b0);
    assert_eq!(node.orders, ["export", "check", "apply"]);

    // The Hive passes the push gate for main, and the worker for its wip
    // branch; both are told plainly the repository (its `origin` a local
    // path here) is not one the hub reaches.
    let why = refused(&node.call(&hive, "branch_push", json!({ "handoff": handoff, "remote_branch": "main" })).await);
    assert!(why.contains(LOCAL_ORIGIN), "{why}");
    let why = refused(&node.call(&worker, "branch_push", json!({ "handoff": handoff, "remote_branch": "wip/feat-x" })).await);
    assert!(why.contains(LOCAL_ORIGIN), "{why}");
    // A replace or a deletion: never a protected branch, the Hive's own
    // call too; an unprotected one passes the gate (and is told the
    // repository is not one the hub reaches).
    for branch in ["main", "release/1", "refs/heads/master"] {
        let why = refused(&node.call(&hive, "branch_push", json!({ "handoff": handoff, "remote_branch": branch, "force_with_lease": b0 })).await);
        assert!(why.contains("protected branch"), "{branch}: {why}");
        let why = refused(&node.call(&hive, "branch_delete", json!({ "remote_branch": branch })).await);
        assert!(why.contains("protected branch"), "{branch}: {why}");
    }
    let why = refused(&node.call(&hive, "branch_push", json!({ "handoff": handoff, "remote_branch": "feat/x", "force_with_lease": b0 })).await);
    assert!(why.contains(LOCAL_ORIGIN), "{why}");
    let why = refused(&node.call(&hive, "branch_delete", json!({ "remote_branches": ["feat/x", "fix/y"] })).await);
    assert!(why.contains("no repository"), "{why}");
    // Origin's refs, a fetch and a tag reach no repository here either.
    for (thread, tool, args) in [(&worker, "git_remote_refs", json!({})), (&worker, "git_fetch", json!({ "branch": "main" })), (&worker, "git_tag", json!({})), (&hive, "git_tag", json!({ "action": "push", "tag": "snap-1", "commit": b0 }))] {
        let why = refused(&node.call(thread, tool, args).await);
        assert!(why.contains("no repository"), "{tool}: {why}");
    }
    // A release tag is never the Hive's to push or delete, before origin is asked.
    for args in [json!({ "action": "push", "tag": "v1.4.0", "commit": b0 }), json!({ "action": "delete", "tag": "V2.0.0" })] {
        let why = refused(&node.call(&hive, "git_tag", args.clone()).await);
        assert!(why.contains("release tag"), "{args}: {why}");
    }
    // A worker tags nothing.
    let why = refused(&node.call(&worker, "git_tag", json!({ "action": "push", "tag": "v1", "commit": b0 })).await);
    assert!(why.contains("the project's Hive alone"), "{why}");
    // A wip/<slug> Pill never pushed is never the worker's to replace.
    let why = refused(&node.call(&worker, "branch_push", json!({ "handoff": handoff, "remote_branch": "wip/feat-x", "force_with_lease": b0 })).await);
    assert!(why.contains("not pushed through Pill"), "{why}");
    // A deletion names the project's repository: here it has none.
    for thread in [&hive, &worker] {
        let why = refused(&node.call(thread, "branch_delete", json!({ "remote_branch": "wip/feat-x" })).await);
        assert!(why.contains("no repository"), "{why}");
    }
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b0, "origin untouched");

    // Unsafe names never reach the node.
    let before = node.orders.len();
    for args in [json!({ "branch": "--upload-pack=touch /tmp/x" }), json!({ "base": "a..b" })] {
        refused(&node.call(&worker, "branch_publish", args).await);
    }
    refused(&node.call(&hive, "branch_fetch", json!({ "handoff": handoff, "ref_name": "refs/tags/v1" })).await);
    assert_eq!(node.orders.len(), before);

    // A role that only reads pushes nothing: its workhorse, nor a Hive
    // whose role only reads, whatever the branch.
    let hive_role = role_of(&mut client, &project, "hive");
    client.done("role.update", json!({ "role": workhorse, "reads_only": true }));
    let why = refused(&node.call(&worker, "branch_push", json!({ "handoff": handoff, "remote_branch": "wip/feat-x" })).await);
    assert!(why.contains("may push no branch"), "a reading workhorse: {why}");
    let why = refused(&node.call(&worker, "branch_delete", json!({ "remote_branch": "wip/feat-x" })).await);
    assert!(why.contains("may delete no branch"), "a reading workhorse: {why}");
    // It still reads origin (here the project has none), never checks out
    // a fetch, and tags nothing.
    let why = refused(&node.call(&worker, "git_remote_refs", json!({})).await);
    assert!(why.contains("no repository"), "a reader reads origin's refs: {why}");
    let why = refused(&node.call(&worker, "git_fetch", json!({ "branch": "main", "checkout": true })).await);
    assert!(why.contains("only reads"), "a reader never checks out: {why}");
    let why = refused(&node.call(&worker, "git_fetch", json!({ "branch": "main", "unshallow": true, "checkout": true })).await);
    assert!(why.contains("only reads"), "a reader never checks out, unshallowing or not: {why}");
    let why = refused(&node.call(&worker, "git_fetch", json!({ "branch": "main", "unshallow": true })).await);
    assert!(why.contains("no repository"), "a reader may unshallow its checkout: {why}");
    let why = refused(&node.call(&worker, "git_tag", json!({ "action": "push", "tag": "snap-1", "commit": b0 })).await);
    assert!(why.contains(pill_hub::git_handoff::TAG_REFUSED) && why.contains("read-only role"), "a reader tags nothing: {why}");
    client.done("role.update", json!({ "role": hive_role, "reads_only": true }));
    let why = refused(&node.call(&hive, "branch_push", json!({ "handoff": handoff, "remote_branch": "main" })).await);
    assert!(why.contains("may push no branch"), "a reading Hive: {why}");
    let why = refused(&node.call(&hive, "branch_delete", json!({ "remote_branch": "wip/feat-x" })).await);
    assert!(why.contains("may delete no branch"), "a reading Hive: {why}");
    assert_eq!(node.orders.len(), before, "nothing asked of the node");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_from_before_handoffs_is_told_to_update_and_asked_nothing() {
    let scratch = Scratch::new("git-handoff-old");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let stand = node_saying(&hub, "an old laptop", &["thread_entry"]).await;
    let (project, _) = client.project_with("Launch", json!({ "harness": "claude-code" }));
    let thread = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let mut node = Node { stand, repos: HashMap::new(), dir: scratch.dir.clone(), exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &thread).await;
    let why = refused(&node.call(&thread, "branch_publish", json!({})).await);
    assert!(why.contains("update it"), "{why}");
    assert!(node.orders.is_empty());
    // And no store was made for it.
    assert!(!hub.data.join("git_handoffs.sqlite3").exists(), "an old node's refusal makes no handoff store");
}

/// The hub with seats, a model, a node that takes handoffs, and a project
/// whose roles run on `claude-code`: (hub, member, node, project).
async fn launch(scratch: &Scratch) -> (HubProcess, Client, StandIn, String) {
    launch_on(scratch, &["thread_entry", GIT_HANDOFF_FEATURE]).await
}

/// [`launch`], its node one that says these features.
async fn launch_on(scratch: &Scratch, features: &[&str]) -> (HubProcess, Client, StandIn, String) {
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_DEMO_SEATS", "1")]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let stand = node_saying(&hub, "the laptop", features).await;
    let (project, _) = client.project_with("Launch", json!({ "harness": "claude-code" }));
    (hub, client, stand, project)
}

/// A hub that starts has each machine that takes it remove whatever the hub
/// before it left staged there, once: never again as the machine dials back,
/// when a fetch of this hub's may be under way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_just_started_has_a_machine_remove_what_the_last_one_left_staged() {
    let scratch = Scratch::new("git-handoff-left-staged");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let (id, key) = hub.pair("the laptop");
    let features = ["thread_entry", GIT_HANDOFF_FEATURE, GIT_BUNDLE_DISCARD_FEATURE];
    let mut told = Vec::new();
    for _ in 0..2 {
        let Greeted::Welcomed(mut stand, _) = StandIn::hello_carrying(&hub.address(), &id, &key, None, false, &features, None, Carries::default()).await else { panic!("welcomed") };
        let mut discards = 0;
        while let Ok(frame) = stand.next(Duration::from_secs(2)).await {
            if let HubFrame::GitBundleDiscard(order) = frame {
                assert!(order.all && order.tokens.is_empty(), "{order:?}");
                discards += 1;
            }
        }
        told.push(discards);
    }
    assert_eq!(told, [1, 0]);
}

/// A push that passed the gate is next told it has no such handoff: no
/// branch was published, and nothing was asked of the node.
fn past_the_gate(why: &str) -> bool {
    why.contains("publish it first")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_never_pushes_main_and_its_test_runs_and_own_threads_push_nothing() {
    let scratch = Scratch::new("git-handoff-routine");
    let (hub, mut client, stand, project) = launch(&scratch).await;
    let (workhorse, hive_role) = (role_of(&mut client, &project, "workhorse"), role_of(&mut client, &project, "hive"));
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let mut node = Node { stand, repos: HashMap::new(), dir: scratch.dir.clone(), exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &hive).await;
    let push = |remote_branch: &str| json!({ "branch": "feat/x", "remote_branch": remote_branch });
    // A plain worker, no routine's: wip/<slug> and other unprotected
    // branches.
    let plain = thread_id(&seat(&hub, &hive).created("thread.create", json!({ "project": project, "title": "Worker", "role": workhorse, "harness": "claude-code" })));
    node.turn(&mut client, &plain).await;
    assert!(past_the_gate(&refused(&node.call(&plain, "branch_push", push("wip/feat-x")).await)));
    assert!(refused(&node.call(&plain, "branch_push", push("main")).await).contains("unprotected branches alone"));

    // A routine of the project turns in the Hive's discussion: on its own
    // turn the Hive pushes nothing, whatever the branch.
    let routine = client.created(
        "routine.create",
        json!({
            "scope": { "kind": "project", "project": project },
            "name": "Nightly merge",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Merge what is ready.", "to": { "kind": "thread", "thread": hive } },
        }),
    );
    client.done("routine.run_now", json!({ "routine": routine }));
    node.begin(&hive).await;
    for branch in ["main", "wip/feat-x"] {
        let why = refused(&node.call(&hive, "branch_push", push(branch)).await);
        assert!(why.contains("may push no branch") && why.contains("routine run"), "the Hive on a routine's turn, {branch}: {why}");
    }
    // What it starts on that turn, a worker and a seat in the Hive's role,
    // is that routine's doing.
    let mut as_hive = seat(&hub, &hive);
    let worker = thread_id(&as_hive.created("thread.create", json!({ "project": project, "title": "Routine worker", "role": workhorse, "harness": "claude-code" })));
    let coordinator = thread_id(&as_hive.created("thread.create", json!({ "project": project, "title": "Routine coordinator", "role": hive_role, "harness": "claude-code" })));
    node.end(&mut client, &hive).await;
    for thread in [&worker, &coordinator] {
        assert_eq!(client.thread(thread.as_str()).0["from_routine_turn"].as_str(), Some(routine.as_str()), "{thread} is the routine's doing");
        node.turn(&mut client, thread).await;
    }
    // (a) A live routine's doing pushes wip/<slug>, the Hive's seat too;
    // never main. The Hive's seat is told it is capped, and by what; the
    // worker is told what every worker is.
    for (name, thread, capped) in [("a routine's worker", &worker, false), ("a routine's Hive seat", &coordinator, true)] {
        let why = refused(&node.call(thread, "branch_push", push("wip/feat-x")).await);
        assert!(past_the_gate(&why), "{name} pushes wip/<slug>: {why}");
        let why = refused(&node.call(thread, "branch_push", push("main")).await);
        assert!(why.contains("unprotected branches alone"), "{name} never main: {why}");
        assert_eq!(why.contains("routine provenance"), capped, "{name} says why it is capped, only if it is: {why}");
        assert_eq!(why.contains("are the Hive's"), !capped, "{name}: {why}");
    }
    // Past the gate too: a tag, and a replace of a branch Pill never
    // pushed (here a published handoff's, so the ledger is read). The
    // Hive's seat is told it is capped, and by what; the worker what every
    // worker is.
    assert!(node.orders.is_empty(), "nothing was asked of the node: {:?}", node.orders);
    let bare = scratch.dir.join("origin.git");
    init_bare(&bare);
    let (url, dev, checkout) = (format!("file://{}", bare.display()), scratch.dir.join("dev"), scratch.dir.join("coordinator"));
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, checkout.to_str().unwrap()]);
    sh(&checkout, &["checkout", "-q", "-b", "cap/x"]);
    commit(&checkout, "x.txt", "x\n", "C1");
    node.repos.insert(coordinator.clone(), checkout.clone());
    let handoff = ok(&node.call(&coordinator, "branch_publish", json!({})).await)["handoff"].as_str().unwrap().to_owned();
    node.orders.clear();
    for (name, thread, capped) in [("a routine's worker", &worker, false), ("a routine's Hive seat", &coordinator, true)] {
        let says_capped = |why: &str| why.contains("routine provenance") && why.contains("capped as a worker is");
        let why = refused(&node.call(thread, "git_tag", json!({ "action": "push", "tag": "snap-1", "commit": b0 })).await);
        assert!(why.contains("the project's Hive alone"), "{name} tags nothing: {why}");
        assert_eq!(says_capped(&why), capped, "{name} says why it is capped, only if it is: {why}");
        let why = refused(&node.call(thread, "branch_push", json!({ "handoff": handoff, "remote_branch": "feat/y", "force_with_lease": b0 })).await);
        assert!(why.contains("not pushed through Pill"), "{name} replaces no branch Pill never pushed: {why}");
        assert_eq!(says_capped(&why), capped, "{name} says why it is capped, only if it is: {why}");
        assert_eq!(why.contains(": only the Hive replaces or deletes it"), !capped, "{name}: {why}");
        assert!(!why.contains("rtn_"), "no routine is named: {why}");
    }
    // (b) Once its routine is under test, nothing, even wip/<slug>.
    client.done("routine.test", json!({ "routine": routine }));
    for thread in [&worker, &coordinator] {
        let why = refused(&node.call(thread, "branch_push", push("wip/feat-x")).await);
        assert!(why.contains("may push no branch: routine test mode"), "{thread}: {why}");
    }
    // The plain worker is no routine's: untouched.
    assert!(past_the_gate(&refused(&node.call(&plain, "branch_push", push("wip/feat-x")).await)));

    // (b) A routine's own thread, and a helper it starts: nothing.
    let opener = client.created(
        "routine.create",
        json!({ "scope": { "kind": "project", "project": project }, "name": "Opener", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look around." } }),
    );
    client.done("routine.run_now", json!({ "routine": opener }));
    let own = wait("the routine's own thread", QUICK, || {
        let rows = client.get("rows", json!({ "kind": "thread" }));
        rows.as_array()?.iter().map(|r| &r["row"]).find(|r| r["origin"]["kind"] == "routine" && r["origin"]["routine"] == opener.as_str()).and_then(|r| r["id"].as_str()).map(thread_id)
    });
    let helper = thread_id(&seat(&hub, &own).created("thread.create", json!({ "project": project, "title": "Routine helper", "role": workhorse, "harness": "claude-code" })));
    node.turn(&mut client, &helper).await;
    for branch in ["wip/feat-x", "main"] {
        let why = refused(&node.call(&helper, "branch_push", push(branch)).await);
        assert!(why.contains("may push no branch: helper of a routine run"), "a routine's helper, {branch}: {why}");
    }
    assert!(node.orders.is_empty(), "nothing was asked of the node: {:?}", node.orders);
}

/// The push gate, as the record has each thread's work: a playbook's Step 4
/// (its item waiting, through Step 2, on Step 1's, closed), a follow-up the
/// Hive filed under the same outcome once Step 1 closed, and a helper of
/// Step 1 (its parent Step 1, as a helper) pass it for Step 1's
/// `wip/<slug>`; a sibling holding nothing, and the follow-up while Step 1
/// is still open, are refused. (Past the gate the hub reaches only the
/// project's own repositories, so a pass is told this one is not; Step
/// 4's and a follow-up's commit are held to Step 1's push in the cache, as
/// the hub's own tests show.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_fours_thread_and_a_closed_items_follow_up_pass_the_push_gate_of_its_wip_branch_and_a_sibling_never() {
    let scratch = Scratch::new("git-handoff-lineage");
    let bare = scratch.dir.join("origin.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let worker_repo = scratch.dir.join("worker");
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, worker_repo.to_str().unwrap()]);
    sh(&worker_repo, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&worker_repo, "x.txt", "x\n", "C1");

    let (hub, mut client, stand, project) = launch(&scratch).await;
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    // The Hive starts each worker: siblings, every one.
    let mut hive_seat = seat(&hub, &hive);
    let mut worker = |title: &str| thread_id(&hive_seat.created("thread.create", json!({ "project": project, "title": title, "role": workhorse, "harness": "claude-code" })));
    let (step1, step4, follow, sibling) = (worker("Step 1"), worker("Step 4"), worker("Follow-up"), worker("Sibling"));
    // Step 1's helper: Step 1 starts it, as its helper.
    let helper = thread_id(&seat(&hub, &step1).created("thread.create", json!({ "project": project, "title": "Step 1's helper", "role": workhorse, "harness": "claude-code", "parent": { "thread": step1, "as": "helper" } })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &step1, &step4, &follow, &sibling, &helper].into_iter().map(|t| (t.clone(), worker_repo.clone())).collect();
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    for thread in [&hive, &step1, &step4, &follow, &sibling, &helper] {
        node.turn(&mut client, thread).await;
    }

    // The outcome's items: Step 1 (claimed by its thread), Step 2 waiting
    // on it, Step 4 waiting on Step 2, and a follow-up with no waits.
    let outcome = client.created("outcome.create", json!({ "project": project, "title": "Search route" }));
    let mut file = |title: &str, waits_on: Option<&str>, claim: Option<&ThreadId>| -> String {
        let mut args = json!({ "outcome": outcome, "title": title, "holder": { "kind": "agent" }, "auto_dispatch": false });
        if let Some(on) = waits_on {
            args["waits_on"] = json!([{ "on": { "kind": "item", "item": on } }]);
        }
        if let Some(thread) = claim {
            args["claim"] = json!({ "thread": thread, "lease": 3_600_000 });
        }
        client.done("item.file", args)["output"]["item"].as_str().unwrap().to_owned()
    };
    let s1 = file("Step 1: build the search route", None, Some(&step1));
    let s2 = file("Step 2: review the search route", Some(&s1), None);
    let s4 = file("Step 4: fix the search route", Some(&s2), None);
    let later = file("A follow-up fix to the search route", None, Some(&follow));

    // Step 1 publishes; the ledger has it pushing wip/feat-x for its item.
    let published = ok(&node.call(&step1, "branch_publish", json!({})).await);
    assert_eq!(published["item"].as_str(), Some(s1.as_str()));
    let handoff = published["handoff"].as_str().unwrap().to_owned();
    pill_hub::git_handoff::Store::open(&hub.data)
        .unwrap()
        .record_push(&pill_hub::git_handoff::PushRecord {
            id: "ghp_step1".into(),
            project: project.clone(),
            thread: step1.to_string(),
            parent: Some(hive.to_string()),
            item: Some(s1.clone()),
            handoff: handoff.clone(),
            repo: published["repo"].as_str().unwrap().to_owned(),
            remote_ref: "refs/heads/wip/feat-x".into(),
            old: None,
            new: c1.clone(),
            at: 1,
            any_branch: Some(false),
            pusher_seen: false,
            item_seen: false,
        })
        .unwrap();
    let push = json!({ "handoff": handoff, "remote_branch": "wip/feat-x" });
    let gated = |why: &str| why.contains("another line of work");
    let passed = |why: &str| why.contains(LOCAL_ORIGIN);

    // While Step 1 is open: its sibling and the follow-up are refused.
    for thread in [&sibling, &follow, &step4] {
        let why = refused(&node.call(thread, "branch_push", push.clone()).await);
        assert!(gated(&why), "{thread} while Step 1 is open: {why}");
    }
    // Step 1's helper (holding nothing itself) passes.
    let why = refused(&node.call(&helper, "branch_push", push.clone()).await);
    assert!(passed(&why), "Step 1's helper: {why}");

    // Step 1's helper, holding nothing itself, publishing as a relay: left
    // out, `item` is its parent's one item; `null` (or an empty string)
    // links none; any other type is refused before the node is asked.
    let relayed = ok(&node.call(&helper, "branch_publish", json!({})).await);
    assert_eq!(relayed["item"].as_str(), Some(s1.as_str()), "inherited from Step 1: {relayed}");
    for unlinked in [json!(null), json!(""), json!("  ")] {
        let published = ok(&node.call(&helper, "branch_publish", json!({ "item": unlinked, "note": "relay" })).await);
        assert_eq!(published["item"], Value::Null, "{unlinked}: {published}");
        assert_eq!(published["source_thread"].as_str(), Some(helper.as_str()));
    }
    let before = node.orders.len();
    for other in [json!(false), json!(7), json!([s1]), json!({ "id": s1 })] {
        let why = refused(&node.call(&helper, "branch_publish", json!({ "item": other })).await);
        assert!(why.contains("`item` must be an item id string or `null`") && why.contains("`item: null`"), "{other}: {why}");
    }
    // An item neither it nor Step 1 holds: refused saying where it stands,
    // and that `item: null` publishes without one.
    let why = refused(&node.call(&helper, "branch_publish", json!({ "item": later })).await);
    assert!(why.contains(&format!("held by {follow}")) && why.contains("or pass `item: null` to publish without linking an item"), "{why}");
    assert!(!why.contains("leave `item` out"), "{why}");
    assert_eq!(node.orders.len(), before, "nothing asked of the node: {:?}", &node.orders[before..]);
    let unlinked = ok(&node.call(&step1, "branch_list", json!({ "thread": helper.as_str() })).await);
    let items: Vec<Value> = unlinked["handoffs"].as_array().unwrap().iter().map(|h| h["item"].clone()).collect();
    assert_eq!(items.iter().filter(|item| item.is_null()).count(), 3, "{unlinked}");
    assert_eq!(items.iter().filter(|item| item.as_str() == Some(s1.as_str())).count(), 1, "{unlinked}");

    // Step 1 and Step 2 close; Step 4 is claimed by its thread.
    for item in [&s1, &s2] {
        client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "done" } }));
    }
    client.done("item.claim", json!({ "item": s4, "thread": step4, "lease": 3_600_000 }));
    // Step 4 (through Step 2's wait) and the follow-up under the same
    // outcome pass the gate; the sibling holding nothing never does.
    for (thread, who) in [(&step4, "Step 4"), (&follow, "the follow-up")] {
        let why = refused(&node.call(thread, "branch_push", push.clone()).await);
        assert!(passed(&why), "{who}: {why}");
    }
    let why = refused(&node.call(&sibling, "branch_push", push.clone()).await);
    assert!(gated(&why), "the sibling, after Step 1 closed: {why}");
    // An item it does not hold is still never one it may name: Step 1's,
    // closed, is refused saying so.
    let why = refused(&node.call(&step4, "branch_publish", json!({ "item": s1 })).await);
    assert!(why.contains("is closed, no longer open, so no thread holds it"), "{why}");
    assert!(!later.is_empty());
}

/// A project's two repositories cloned side by side, on a Git account whose
/// CLI is on a machine that is away (paired, never connected), origin out
/// of reach (`forge.invalid`), and the hub's cache of it warm:
///
/// - `branch_fetch` with no `folder` lands in the repository's own folder
///   (`site`), its missing base bridged from the cache, origin never asked;
/// - `git_fetch` of origin's default branch is served from the cache, said
///   stale; a tag never is;
/// - once its machine is revoked, or the account no longer reaches the
///   project, the cache is never taken: origin's failure and why are
///   said, and nothing lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_its_cli_away_a_warm_cache_serves_the_repositorys_own_folder_and_never_out_of_reach() {
    let scratch = Scratch::new("git-handoff-away");
    // origin's history, kept here: B0, then B1.
    let bare = scratch.dir.join("site.git");
    let local = format!("file://{}", bare.display());
    let url = "https://forge.invalid/acme/site.git";
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    sh(&scratch.dir, &["clone", "-q", &local, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B-root");
    let b0 = commit(&dev, "lib.txt", "one\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let publisher_repo = scratch.dir.join("publisher");
    sh(&scratch.dir, &["clone", "-q", &local, publisher_repo.to_str().unwrap()]);
    sh(&publisher_repo, &["remote", "set-url", "origin", url]);
    sh(&publisher_repo, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&publisher_repo, "lib.txt", "ONE\n", "C1");
    let b1 = commit(&dev, "other.txt", "b1\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // The receiver's folder: `site` and `api` side by side, `site` cloned at B1.
    let ws = scratch.dir.join("ws");
    let reclone_site = || {
        let _ = std::fs::remove_dir_all(ws.join("site"));
        std::fs::create_dir_all(&ws).unwrap();
        sh(&ws, &["clone", "-q", "--depth=1", &local, "site"]);
        sh(&ws.join("site"), &["remote", "set-url", "origin", url]);
    };
    reclone_site();
    std::fs::create_dir_all(ws.join("api")).unwrap();
    sh(&ws.join("api"), &["init", "-q"]);
    sh(&ws.join("api"), &["remote", "add", "origin", "https://forge.invalid/acme/api.git"]);

    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let stand = node_saying(&hub, "the box", &["thread_entry", GIT_HANDOFF_FEATURE, GIT_FETCH_REFS_FEATURE]).await;
    // The CLI's machine: paired, never connected.
    let (laptop, _) = hub.pair("the laptop");
    let account = client.created("git_account.add", json!({ "forge": "github", "host": "forge.invalid", "login": "octo", "sign_in": { "kind": "cli", "node": laptop, "program": "gh" } }));
    let (project, _) = client.project_with("Site", json!({ "harness": "claude-code" }));
    client.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }, { "repo": "acme/api", "git_account": account }] }));
    let publisher = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Publisher", "harness": "claude-code" })));
    let receiver = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Receiver", "harness": "claude-code" })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let repos = HashMap::from([(publisher.clone(), publisher_repo.clone()), (receiver.clone(), ws.clone())]);
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &publisher).await;
    node.turn(&mut client, &receiver).await;

    // The hub's cache of origin, warm at B1, origin's default branch known.
    let cache = pill_hub::git_handoff::Store::open(&hub.data).unwrap().cache_path(&project, url);
    std::fs::create_dir_all(&cache).unwrap();
    sh(&cache, &["init", "-q", "--bare"]);
    sh(&cache, &["fetch", "-q", &local, "+refs/heads/*:refs/remotes/origin/*"]);
    sh(&cache, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);

    let published = ok(&node.call(&publisher, "branch_publish", json!({})).await);
    assert_eq!((published["commit"].as_str(), published["base_commit"].as_str()), (Some(c1.as_str()), Some(b0.as_str())), "{published}");

    // No folder: the repository's own, its base bridged from the cache.
    node.orders.clear();
    let fetched = ok(&node.call(&receiver, "branch_fetch", json!({ "branch": "feat/x" })).await);
    assert_eq!((fetched["bridged"].as_bool(), fetched["commit"].as_str()), (Some(true), Some(c1.as_str())), "{fetched}");
    assert!(fetched["root_dir"].as_str().unwrap().ends_with("/ws/site"), "{fetched}");
    assert!(fetched.get("warning").is_none(), "warm: nothing stale: {fetched}");
    assert_eq!(node.orders, ["check", "check", "apply", "bridge"], "the folder found, then bridged");
    assert_eq!(sh(&ws.join("site"), &["rev-parse", "refs/pill/handoffs/feat/x"]), c1);
    assert_eq!(sh(&ws.join("site"), &["merge-base", &b1, &c1]), b0);
    assert!(sh(&ws.join("api"), &["for-each-ref"]).is_empty(), "the other repository untouched");

    // Origin's default branch, as the cache holds it: said stale.
    let fetched = ok(&node.call(&receiver, "git_fetch", json!({ "repo": "acme/site" })).await);
    assert_eq!((fetched["commit"].as_str(), fetched["stale_cache"].as_bool(), fetched["target_ref"].as_str()), (Some(b1.as_str()), Some(true), Some("refs/pill/handoffs/origin/main")), "{fetched}");
    let warning = fetched["warning"].as_str().unwrap();
    assert!(warning.contains("is offline") && warning.contains("cached origin/main"), "{warning}");
    // Unshallowed from the cache, which holds every boundary commit of the
    // checkout: B-root, under its boundary at B0, carried.
    let fetched = ok(&node.call(&receiver, "git_fetch", json!({ "repo": "acme/site", "unshallow": true })).await);
    assert_eq!((fetched["unshallowed"].as_bool(), fetched["stale_cache"].as_bool(), fetched["bridged_commits"].as_u64()), (Some(true), Some(true), Some(1)), "{fetched}");
    assert_eq!(sh(&ws.join("site"), &["rev-parse", "--is-shallow-repository"]), "false");
    assert_eq!(sh(&ws.join("site"), &["rev-list", "--count", "refs/pill/handoffs/origin/main"]), "3");
    let why = refused(&node.call(&receiver, "git_fetch", json!({ "repo": "acme/site", "unshallow": "yes" })).await);
    assert!(why.contains("must be a boolean"), "{why}");
    // Never a tag.
    let why = refused(&node.call(&receiver, "git_fetch", json!({ "repo": "acme/site", "tag": "v1" })).await);
    assert!(why.contains("could not fetch") && why.contains("is offline"), "{why}");

    // Its machine revoked: the cache is never taken, warm or not.
    client.done("node.revoke", json!({ "node": laptop }));
    reclone_site();
    let why = refused(&node.call(&receiver, "branch_fetch", json!({ "branch": "feat/x" })).await);
    assert!(why.contains("is revoked") && why.contains("could not fetch"), "{why}");
    let why = refused(&node.call(&receiver, "git_fetch", json!({ "repo": "acme/site" })).await);
    assert!(why.contains("is revoked") && why.contains("could not read"), "{why}");
    assert!(sh(&ws.join("site"), &["for-each-ref", "refs/pill/"]).is_empty(), "nothing landed");

    // Out of the project's reach: the cache is never taken, warm or not.
    {
        let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let body: String = db.query_row("SELECT body FROM r_git_account WHERE id = ?1", [&account], |row| row.get(0)).unwrap();
        let mut row: Value = serde_json::from_str(&body).unwrap();
        row["reach"] = json!({ "projects": { "kind": "none" } });
        db.execute("UPDATE r_git_account SET body = ?1 WHERE id = ?2", rusqlite::params![row.to_string(), account]).unwrap();
    }
    reclone_site();
    let why = refused(&node.call(&receiver, "branch_fetch", json!({ "branch": "feat/x" })).await);
    assert!(why.contains("does not reach this project") && why.contains("could not fetch"), "{why}");
    assert!(sh(&ws.join("site"), &["for-each-ref", "refs/pill/"]).is_empty(), "nothing landed");
}

/// A thread that cloned the project's checkout into a folder of its own
/// (`git clone /own/site wt`) has a local path for `origin`. In a project
/// with no repository it publishes with a warning, and a fetch needing a
/// bridge or a push is told plainly the hub reaches no local path. Once the
/// project has a repository, such a publish is refused saying how to point
/// it at it, or put in place by `repo`; and a handoff kept with a local
/// `origin` is bridged from the receiver's own `origin`, still held to the
/// project's repositories.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_clones_origin_is_warned_of_refused_or_resolved_and_a_fetch_bridges_from_the_receivers() {
    let scratch = Scratch::new("git-handoff-local-origin");
    let net = "https://github.com/acme/site.git";
    // origin at B0; the Hive's depth-1 checkout of it then; origin at B1.
    let bare = scratch.dir.join("origin.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let hive_repo = scratch.dir.join("hive");
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, hive_repo.to_str().unwrap()]);
    let b1 = commit(&dev, "lib.txt", "one\n", "B1");
    sh(&dev, &["push", "-q", "origin", "main"]);
    // The worker's checkout of the project's repository, and its local clone.
    let own = scratch.dir.join("own");
    std::fs::create_dir_all(&own).unwrap();
    let site = own.join("site");
    sh(&own, &["clone", "-q", &url, site.to_str().unwrap()]);
    sh(&site, &["remote", "set-url", "origin", net]);
    let wt = own.join("wt-1512");
    sh(&own, &["clone", "-q", site.to_str().unwrap(), wt.to_str().unwrap()]);
    sh(&wt, &["checkout", "-q", "-b", "kit/1512-replay"]);
    let c1 = commit(&wt, "x.txt", "x\n", "C1");

    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_DEMO_SEATS", "1")]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let stand = node_saying(&hub, "the laptop", &["thread_entry", GIT_HANDOFF_FEATURE]).await;
    let (project, _) = client.project_with("Orbix", json!({ "harness": "claude-code" }));
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let worker = thread_id(&seat(&hub, &hive).created("thread.create", json!({ "project": project, "title": "Worker", "role": workhorse, "harness": "claude-code" })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let mut repos = HashMap::new();
    repos.insert(worker.clone(), wt.clone());
    repos.insert(hive.clone(), hive_repo.clone());
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &hive).await;
    node.turn(&mut client, &worker).await;

    // 1. No repository in the project: published, with a warning.
    let published = ok(&node.call(&worker, "branch_publish", json!({})).await);
    assert_eq!((published["branch"].as_str(), published["commit"].as_str(), published["base_commit"].as_str()), (Some("kit/1512-replay"), Some(c1.as_str()), Some(b1.as_str())));
    assert_eq!(published["repo"].as_str(), site.to_str(), "{published}");
    let warning = published["warning"].as_str().unwrap_or_default();
    assert!(warning.contains("is a local path") && warning.contains("already hold its base commit"), "{published}");
    let local = published["handoff"].as_str().unwrap().to_owned();
    // The Hive's checkout lacks its base, and its own `origin` is a local
    // path too: nothing to bridge from, said plainly.
    let why = refused(&node.call(&hive, "branch_fetch", json!({ "handoff": local })).await);
    assert!(why.contains(LOCAL_ORIGIN) && !why.contains("add it in the project's settings"), "{why}");
    let why = refused(&node.call(&hive, "branch_push", json!({ "handoff": local, "remote_branch": "wip/kit-1512" })).await);
    assert!(why.contains(LOCAL_ORIGIN), "{why}");

    // 2. The project links its repository: a local `origin` is refused,
    //    saying how to point it there; `repo` puts it in place.
    let account = client.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo" } }));
    client.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let why = refused(&node.call(&worker, "branch_publish", json!({})).await);
    assert!(why.contains("local path") && why.contains(site.to_str().unwrap()), "{why}");
    assert!(why.contains("git remote set-url origin https://github.com/acme/site") && why.contains("passing `folder: \".\"` and `repo: \"site\"`"), "{why}");
    let kept = ok(&node.call(&hive, "branch_list", json!({ "branch": "kit/1512-replay" })).await);
    assert_eq!(kept["handoffs"].as_array().map(Vec::len), Some(1), "the refused publish kept nothing: {kept}");
    let resolved = ok(&node.call(&worker, "branch_publish", json!({ "folder": ".", "repo": "site" })).await);
    assert_eq!(node.folders.last().cloned().flatten().as_deref(), Some("."), "the folder the hint said is sent, never the one `repo` alone names");
    assert_eq!(resolved["repo"].as_str(), Some("https://github.com/acme/site"), "{resolved}");
    assert!(resolved.get("warning").is_none(), "{resolved}");
    assert_eq!(resolved["commit"].as_str(), Some(c1.as_str()));

    // 3. A handoff kept with a local `origin` is bridged from the
    //    receiver's own `origin`: one not the project's is still refused,
    //    named as the receiver's (never the local path).
    sh(&hive_repo, &["remote", "set-url", "origin", "https://github.com/acme/other.git"]);
    let why = refused(&node.call(&hive, "branch_fetch", json!({ "handoff": local })).await);
    assert!(why.contains("https://github.com/acme/other.git") && why.contains("not one of this project's repositories"), "{why}");
    assert!(!why.contains(LOCAL_ORIGIN), "{why}");
    assert_eq!(sh(&bare, &["rev-parse", "refs/heads/main"]), b1, "origin untouched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fix_rounds_item_tied_to_step_ones_pull_request_passes_the_push_gate_of_its_branch_and_never_once_merged_nor_the_hives() {
    let scratch = Scratch::new("git-handoff-pr-tie");
    // origin as `.../acme/site.git`, so a handoff of it is of `acme/site`.
    std::fs::create_dir_all(scratch.dir.join("acme")).unwrap();
    let bare = scratch.dir.join("acme").join("site.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let worker_repo = scratch.dir.join("worker");
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, worker_repo.to_str().unwrap()]);
    sh(&worker_repo, &["checkout", "-q", "-b", "feat/pr-7"]);
    let c1 = commit(&worker_repo, "x.txt", "x\n", "C1");

    let (hub, mut client, stand, project) = launch(&scratch).await;
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let mut hive_seat = seat(&hub, &hive);
    let mut worker = |title: &str| thread_id(&hive_seat.created("thread.create", json!({ "project": project, "title": title, "role": workhorse, "harness": "claude-code" })));
    let (step1, step4, stranger) = (worker("Step 1"), worker("Step 4: fix round"), worker("A stranger"));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &step1, &step4, &stranger].into_iter().map(|t| (t.clone(), worker_repo.clone())).collect();
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    for thread in [&hive, &step1, &step4, &stranger] {
        node.turn(&mut client, thread).await;
    }

    // Step 1 and the fix round each hold an item of their own, under no
    // outcome and waiting on nothing: no chain ties them.
    let mut file = |title: &str, claim: &ThreadId| -> String {
        let args = json!({ "project": project, "title": title, "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": claim, "lease": 3_600_000 } });
        client.done("item.file", args)["output"]["item"].as_str().unwrap().to_owned()
    };
    let s1 = file("Step 1: build the KYC cleanup", &step1);
    let s4 = file("Step 4: fix the KYC cleanup", &step4);

    // Step 1 publishes; the ledger has it pushing feat/pr-7 for its item.
    let published = ok(&node.call(&step1, "branch_publish", json!({})).await);
    assert_eq!(published["item"].as_str(), Some(s1.as_str()));
    let handoff = published["handoff"].as_str().unwrap().to_owned();
    let repo = published["repo"].as_str().unwrap().to_owned();
    assert!(repo.ends_with("/acme/site"), "{repo}");
    let ledger = pill_hub::git_handoff::Store::open(&hub.data).unwrap();
    let pushed = |id: &str, thread: &ThreadId, branch: &str, any_branch: bool| pill_hub::git_handoff::PushRecord {
        id: id.into(),
        project: project.clone(),
        thread: thread.to_string(),
        parent: Some(hive.to_string()),
        item: Some(s1.clone()),
        handoff: handoff.clone(),
        repo: repo.clone(),
        remote_ref: format!("refs/heads/{branch}"),
        old: None,
        new: c1.clone(),
        at: 1,
        any_branch: Some(any_branch),
        pusher_seen: false,
        item_seen: false,
    };
    ledger.record_push(&pushed("ghp_step1", &step1, "feat/pr-7", false)).unwrap();
    ledger.record_push(&pushed("ghp_hive", &hive, "feat/hive", true)).unwrap();
    let push = |branch: &str| json!({ "handoff": handoff, "remote_branch": branch });
    let replace = |lease: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-7", "force_with_lease": lease });
    let gated = |why: &str| why.contains("another line of work");
    let passed = |why: &str| why.contains(LOCAL_ORIGIN);

    // Nothing ties the fix round yet: refused, a fast-forward or replaced.
    for args in [push("feat/pr-7"), replace(&c1)] {
        let why = refused(&node.call(&step4, "branch_push", args).await);
        assert!(gated(&why), "untied: {why}");
    }

    // Step 1's item tied to the pull request (`pr.link`, its head never
    // read here), and links a worker may make of its own: its item, Step 1's
    // item and thread to a pull request no forge reads. The Hive's PR thing
    // of the same pull request on both items.
    let account = client.created("git_account.add", json!({ "forge": "github", "login": "acme", "sign_in": { "kind": "app", "secret_ref": "git:acme" } }));
    client.created("pr.link", json!({ "repo": "acme/site", "number": 7, "git_account": account, "item": s1 }));
    for (item, thread) in [(&s4, None), (&s1, Some(&step1))] {
        let mut args = json!({ "repo": "acme/site", "number": 999_999, "git_account": account, "item": item });
        if let Some(thread) = thread {
            args["thread"] = json!(thread);
        }
        client.created("pr.link", args);
    }
    let pr = "https://github.com/acme/site/pull/7";
    let thing = client.created("thing.upsert", json!({ "key": pr, "kind": "pr", "url": pr, "state": "open" }));
    for item in [&s4, &s1] {
        client.done("thing.link", json!({ "item": item, "thing": thing }));
    }

    // While Step 1's item is open and its thread holds its claim: refused,
    // a fast-forward or replaced at Step 1's push, whatever links say.
    for args in [push("feat/pr-7"), replace(&c1)] {
        let why = refused(&node.call(&step4, "branch_push", args).await);
        assert!(gated(&why), "Step 1 at work: {why}");
    }

    // Step 1's item closed: the fix round passes the gate of Step 1's
    // branch, a fast-forward or replaced leased at Step 1's push; at
    // another commit, never.
    client.done("item.close", json!({ "item": s1, "proof": { "kind": "manual", "note": "done" } }));
    for (what, args) in [("a fast-forward", push("feat/pr-7")), ("replaced at Step 1's push", replace(&c1))] {
        let why = refused(&node.call(&step4, "branch_push", args).await);
        assert!(passed(&why), "{what}: {why}");
    }
    let why = refused(&node.call(&step4, "branch_push", replace(&b0)).await);
    assert!(gated(&why) && why.contains("a follow-up replaces or deletes it only leased at its last push through Pill") && why.contains(&c1[..12]) && !why.contains(c1.as_str()), "{why}");
    // A thread tied to no pull request never; the Hive's branch never.
    let why = refused(&node.call(&stranger, "branch_push", push("feat/pr-7")).await);
    assert!(gated(&why), "a stranger: {why}");
    let why = refused(&node.call(&step4, "branch_push", push("feat/hive")).await);
    assert!(why.contains("as the Hive"), "the Hive's branch: {why}");

    // The pull request merged (its PR thing says so): the tie is gone.
    client.done("thing.upsert", json!({ "key": pr, "kind": "pr", "url": pr, "state": "merged" }));
    for args in [push("feat/pr-7"), replace(&c1)] {
        let why = refused(&node.call(&step4, "branch_push", args).await);
        assert!(gated(&why), "once merged: {why}");
    }
}

/// Through a real hub: the thread that holds an item, or pushed a branch
/// last, is named in the refusal of a `branch_publish`, `branch_push` or
/// `branch_delete` only while the caller sees it. Here it is a thread of
/// the same project started from another project's, sealed midway.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_names_the_thread_holding_an_item_or_a_branch_only_while_the_caller_sees_it() {
    let scratch = Scratch::new("git-handoff-sight");
    std::fs::create_dir_all(scratch.dir.join("acme")).unwrap();
    let bare = scratch.dir.join("acme").join("site.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let worker_repo = scratch.dir.join("worker");
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, worker_repo.to_str().unwrap()]);
    sh(&worker_repo, &["checkout", "-q", "-b", "feat/x"]);
    let c1 = commit(&worker_repo, "x.txt", "x\n", "C1");

    let (hub, mut client, stand, project) = launch(&scratch).await;
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let worker = thread_id(&seat(&hub, &hive).created("thread.create", json!({ "project": project, "title": "Worker", "role": workhorse, "harness": "claude-code" })));
    let vault = client.created("project.create", json!({ "name": "Client A" }));
    let vault_hive = client.created("thread.create", json!({ "project": vault, "title": "Client A's Hive", "harness": "claude-code" }));
    let walled = thread_id(&client.created("thread.create", json!({ "project": project, "title": "From Client A", "harness": "claude-code", "parent": { "thread": vault_hive, "as": "helper" } })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let repos: HashMap<ThreadId, PathBuf> = [(worker.clone(), worker_repo.clone())].into_iter().collect();
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    node.turn(&mut client, &worker).await;

    let filed = client.done("item.file", json!({ "project": project, "title": "Held from Client A", "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": walled, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().unwrap().to_owned();
    let published = ok(&node.call(&worker, "branch_publish", json!({})).await);
    let handoff = published["handoff"].as_str().unwrap().to_owned();
    // The project links its repository: a deletion names one of its own (its
    // ledger read before origin is asked), a push the handoff's.
    let account = client.created("git_account.add", json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo" } }));
    client.done("project.set_repos", json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": account }] }));
    let ledger = pill_hub::git_handoff::Store::open(&hub.data).unwrap();
    for (id, repo) in [("ghp_walled_local", published["repo"].as_str().unwrap()), ("ghp_walled_linked", "https://github.com/acme/site")] {
        let push = pill_hub::git_handoff::PushRecord {
            id: id.into(),
            project: project.clone(),
            thread: walled.to_string(),
            parent: None,
            item: None,
            handoff: handoff.clone(),
            repo: repo.to_owned(),
            remote_ref: "refs/heads/feat/theirs".into(),
            old: None,
            new: c1.clone(),
            at: 1,
            any_branch: Some(false),
            pusher_seen: false,
            item_seen: false,
        };
        ledger.record_push(&push).unwrap();
    }
    let calls = [
        ("branch_publish", json!({ "item": item }), "held by "),
        ("branch_push", json!({ "handoff": handoff, "remote_branch": "feat/theirs" }), "was pushed by thread "),
        ("branch_delete", json!({ "remote_branch": "feat/theirs", "repo": "acme/site" }), "was pushed by thread "),
    ];
    for (tool, args, by) in &calls {
        let why = refused(&node.call(&worker, tool, args.clone()).await);
        assert!(why.contains(&format!("{by}{walled}")), "{tool}, seen: {why}");
    }
    let compartment = client.created("compartment.create", json!({ "name": "Client A work", "sealed": true }));
    client.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    for (tool, args, _) in &calls {
        let why = refused(&node.call(&worker, tool, args.clone()).await);
        assert!(why.contains(" by another thread, ") && !why.contains("thr_"), "{tool}, sealed: {why}");
    }
}

/// Through a real hub: `branch_list` and `branch_fetch` name the thread that
/// published a handoff, and the item it is for, only while the caller sees
/// them, else null; a list narrowed to one it does not see is empty, and a
/// publish for such an item is refused as for one there is none of. Here a
/// thread started from another project's, sealed midway (from either side),
/// one removed since, and the owner's assistant's own conversation, each
/// owing an item of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handoffs_thread_and_item_are_named_only_while_the_caller_sees_them() {
    let scratch = Scratch::new("git-handoff-source");
    let bare = scratch.dir.join("origin.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);

    let (hub, mut client, stand, project) = launch(&scratch).await;
    client.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let assistant = client.get("row", json!({ "kind": "workspace", "id": "workspace" }))["row"]["assistant_thread"].as_str().expect("the owner's assistant thread").to_owned();
    let worker = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Worker", "harness": "claude-code" })));
    let leaver = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Short-lived", "harness": "claude-code" })));
    let vault = client.created("project.create", json!({ "name": "Client A" }));
    let vault_hive = client.created("thread.create", json!({ "project": vault, "title": "Client A's Hive", "harness": "claude-code" }));
    let walled = thread_id(&client.created("thread.create", json!({ "project": project, "title": "From Client A", "harness": "claude-code", "parent": { "thread": vault_hive, "as": "helper" } })));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let mut repos = HashMap::new();
    for (thread, name) in [(&worker, "worker"), (&leaver, "leaver"), (&walled, "walled")] {
        let at = scratch.dir.join(name);
        sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, at.to_str().unwrap()]);
        sh(&at, &["checkout", "-q", "-b", &format!("feat/{name}")]);
        commit(&at, &format!("{name}.txt"), "x\n", name);
        repos.insert(thread.clone(), at);
    }
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    let mut made = HashMap::new();
    let mut items = HashMap::new();
    for thread in [&worker, &leaver, &walled] {
        // An item of the project each owes itself, and holds.
        let filed = client.done("item.file", json!({ "project": project, "thread": thread, "title": format!("Owed by {thread}"), "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": thread, "lease": 3_600_000 } }));
        let item = filed["output"]["item"].as_str().unwrap().to_owned();
        node.turn(&mut client, thread).await;
        let published = ok(&node.call(thread, "branch_publish", json!({})).await);
        assert_eq!(published["source_thread"].as_str(), Some(thread.as_str()), "its own, always");
        assert_eq!(published["item"].as_str(), Some(item.as_str()), "and the item it holds");
        items.insert(thread.to_string(), item);
        made.insert(thread.to_string(), published["handoff"].as_str().unwrap().to_owned());
    }
    // One the owner's assistant published, as the store keeps it.
    let store = pill_hub::git_handoff::Store::open(&hub.data).unwrap();
    let own = pill_hub::git_handoff::resolve(&store, &project, Some(&made[worker.as_str()]), None, None, now_ms()).unwrap();
    let bundle = scratch.dir.join("assistant.bundle");
    std::fs::copy(store.bundle_path(&project, &own.id), &bundle).unwrap();
    // For an item of no project, owed by that conversation.
    let filed = client.done("item.file", json!({ "thread": assistant, "title": "Owed by the assistant", "auto_dispatch": false }));
    items.insert(assistant.clone(), filed["output"]["item"].as_str().unwrap().to_owned());
    let kept = pill_hub::git_handoff::Handoff { id: "gho_01JD00000000000000000000AS".into(), source_thread: assistant.clone(), item: Some(items[&assistant].clone()), ..own };
    store.insert(&kept, &bundle).unwrap();
    made.insert(assistant.clone(), kept.id);

    // Whom `caller`'s list says published each, and the item it is for, by
    // handoff.
    async fn listed(node: &mut Node, caller: &ThreadId, args: Value) -> HashMap<String, (Value, Value)> {
        let page = ok(&node.call(caller, "branch_list", args).await);
        page["handoffs"].as_array().unwrap().iter().map(|row| (row["handoff"].as_str().unwrap().to_owned(), (row["source_thread"].clone(), row["item"].clone()))).collect()
    }
    // Each named where the thread is among `seen`, and its item where that
    // is among `items_of`.
    let expected = |seen: &[&ThreadId], items_of: &[&ThreadId]| -> HashMap<String, (Value, Value)> {
        let among = |these: &[&ThreadId], by: &str, name: &str| if these.iter().any(|this| this.as_str() == by) { json!(name) } else { Value::Null };
        made.iter().map(|(by, id)| (id.clone(), (among(seen, by, by), among(items_of, by, &items[by])))).collect()
    };
    // What a publish for an item says to a thread that does not hold it.
    let unheld = async |node: &mut Node, item: &str| refused(&node.call(&worker, "branch_publish", json!({ "item": item })).await).replace(item, "<item>");

    let open = [&worker, &leaver, &walled];
    assert_eq!(listed(&mut node, &worker, json!({})).await, expected(&open, &open), "all but the assistant's");
    for by in [&leaver, &walled] {
        let row = HashMap::from([(made[by.as_str()].clone(), (json!(by), json!(items[by.as_str()])))]);
        assert_eq!(listed(&mut node, &worker, json!({ "thread": by })).await, row);
        assert_eq!(listed(&mut node, &worker, json!({ "item": items[by.as_str()] })).await, row);
        let fetched = ok(&node.call(&worker, "branch_fetch", json!({ "handoff": made[by.as_str()] })).await);
        assert_eq!((&fetched["source_thread"], &fetched["item"]), (&json!(by), &json!(items[by.as_str()])));
    }
    assert!(unheld(&mut node, &items[walled.as_str()]).await.contains(&format!("held by {walled}")), "seen, its holder is said");

    client.done("thread.remove", json!({ "thread": leaver }));
    let compartment = client.created("compartment.create", json!({ "name": "Client A work", "sealed": true }));
    client.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    // An item whose thread is removed is its project's still: seen as every
    // read of items has it.
    assert_eq!(listed(&mut node, &worker, json!({})).await, expected(&[&worker], &[&worker, &leaver]), "nor one removed, or sealed from it");
    let of_leaver = HashMap::from([(made[leaver.as_str()].clone(), (Value::Null, json!(items[leaver.as_str()])))]);
    assert_eq!(listed(&mut node, &worker, json!({ "item": items[leaver.as_str()] })).await, of_leaver);
    let across = listed(&mut node, &walled, json!({})).await;
    // Its own item is the project's, which it no longer sees: not named to
    // it either, nor a list narrowed to it.
    assert_eq!(across[&made[walled.as_str()]], (json!(walled), Value::Null), "its own, for an item it does not see");
    assert!(listed(&mut node, &walled, json!({ "item": items[walled.as_str()] })).await.is_empty(), "narrowed to its own item");
    assert!(across.iter().all(|(id, (by, _))| *id == made[walled.as_str()] || by.is_null()), "nor from the other side: {across:?}");
    assert_eq!(across[&made[worker.as_str()]].1, Value::Null, "nor the item of one it does not see");
    let never = "itm_01JD0000000000000000000009";
    let none = unheld(&mut node, never).await;
    for item in [items[walled.as_str()].as_str(), items[&assistant].as_str(), never] {
        assert!(listed(&mut node, &worker, json!({ "item": item })).await.is_empty(), "narrowed to {item}");
        assert_eq!(unheld(&mut node, item).await, none, "said as an item there is none of");
    }
    for by in [walled.as_str(), assistant.as_str()] {
        let fetched = node.call(&worker, "branch_fetch", json!({ "handoff": made[by] })).await;
        assert!(!fetched.content.contains(&items[by]), "{}", fetched.content);
        assert_eq!(ok(&fetched)["item"], Value::Null);
    }
    for by in [leaver.as_str(), walled.as_str(), assistant.as_str(), "thr_01JD0000000000000000000009"] {
        assert!(listed(&mut node, &worker, json!({ "thread": by })).await.is_empty(), "narrowed to {by}");
        if let Some(handoff) = made.get(by) {
            let fetched = node.call(&worker, "branch_fetch", json!({ "handoff": handoff })).await;
            assert!(!fetched.content.contains(by), "{}", fetched.content);
            assert_eq!(ok(&fetched)["source_thread"], Value::Null);
        }
    }
    assert_eq!(listed(&mut node, &worker, json!({ "thread": worker })).await.len(), 1, "its own");
}

/// Through a real hub: a thread names, in its `branch_publish`, an item the
/// thread that started it holds only while it sees that item. One owed
/// across a sealed wall is refused in the very words of one there is none
/// of, before anything is said of its machine (one from before handoffs is
/// told to update only for an item it sees); left out, it is linked and
/// never said, unless the thread claims one of its own: that one, when it
/// sees it, else none. One it sees is published for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_publish_for_an_item_its_starter_holds_is_refused_as_for_none_unless_the_caller_sees_it() {
    for (hands_over, features) in [(false, &["thread_entry"][..]), (true, &["thread_entry", GIT_HANDOFF_FEATURE][..])] {
        let scratch = Scratch::new(if hands_over { "git-handoff-starter" } else { "git-handoff-starter-old" });
        let bare = scratch.dir.join("origin.git");
        init_bare(&bare);
        let dev = scratch.dir.join("dev");
        let url = format!("file://{}", bare.display());
        sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
        sh(&dev, &["checkout", "-q", "-b", "main"]);
        commit(&dev, "README.md", "hi\n", "B0");
        sh(&dev, &["push", "-q", "origin", "main"]);
        let repo = scratch.dir.join("child");
        sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, repo.to_str().unwrap()]);
        sh(&repo, &["checkout", "-q", "-b", "feat/x"]);
        commit(&repo, "x.txt", "x\n", "C1");

        let (hub, mut client, stand, project) = launch_on(&scratch, features).await;
        let starter = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Starter", "harness": "claude-code" })));
        let child = thread_id(&seat(&hub, &starter).created("thread.create", json!({ "project": project, "title": "Child", "harness": "claude-code" })));
        let vault = client.created("project.create", json!({ "name": "Client A" }));
        let vault_hive = client.created("thread.create", json!({ "project": vault, "title": "Client A's Hive", "harness": "claude-code" }));
        let walled = thread_id(&client.created("thread.create", json!({ "project": project, "title": "From Client A", "harness": "claude-code", "parent": { "thread": vault_hive, "as": "helper" } })));
        let node_dir = scratch.dir.join("node");
        std::fs::create_dir_all(&node_dir).unwrap();
        let repos = HashMap::from([(child.clone(), repo)]);
        let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
        for thread in [&starter, &child] {
            node.turn(&mut client, thread).await;
        }
        // Owed by the walled thread, its claim the starter's.
        let filed = client.done("item.file", json!({ "project": project, "thread": walled, "title": "Owed from Client A", "holder": { "kind": "agent" }, "auto_dispatch": false }));
        let hidden = filed["output"]["item"].as_str().unwrap().to_owned();
        client.done("item.claim", json!({ "item": hidden, "thread": starter, "lease": 3_600_000 }));
        let named = |item: &str| json!({ "item": item });

        // Seen, its starter's is its to name: past the item, on to its machine.
        let seen = node.call(&child, "branch_publish", named(&hidden)).await;
        if hands_over {
            assert_eq!(ok(&seen)["item"], json!(hidden));
        } else {
            assert!(refused(&seen).contains("update it"), "{:?}", seen.error);
        }
        let compartment = client.created("compartment.create", json!({ "name": "Client A work", "sealed": true }));
        client.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));

        let (never, before) = ("itm_01JD0000000000000000000009", node.orders.len());
        let none = refused(&node.call(&child, "branch_publish", named(never)).await);
        assert!(none.contains("is no item of this thread's project"), "{none}");
        // To the starter too, which holds it and sees it no more than the
        // child does.
        for caller in [&child, &starter] {
            let why = refused(&node.call(caller, "branch_publish", named(&hidden)).await);
            assert_eq!(why, none.replace(never, &hidden), "{caller}, its machine hands over: {hands_over}");
        }
        assert_eq!(node.orders.len(), before, "no bundle asked for: {:?}", node.orders);
        if !hands_over {
            continue;
        }

        // Left out, the one its starter holds is linked, and never said.
        let left_out = node.call(&child, "branch_publish", json!({})).await;
        assert!(!left_out.content.contains("itm_"), "{}", left_out.content);
        let left_out = ok(&left_out);
        assert_eq!(left_out["item"], Value::Null, "{left_out}");
        let store = pill_hub::git_handoff::Store::open(&hub.data).unwrap();
        let kept_for = |published: &Value| pill_hub::git_handoff::resolve(&store, &project, published["handoff"].as_str(), None, None, now_ms()).unwrap().item;
        assert_eq!(kept_for(&left_out).as_ref(), Some(&hidden), "kept for it");

        // Its own claim, which it sees, comes before the one its starter
        // holds, which is not said.
        let filed = client.done("item.file", json!({ "project": project, "thread": child, "title": "Owed by the child", "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": child, "lease": 3_600_000 } }));
        let own = filed["output"]["item"].as_str().unwrap().to_owned();
        let left_out = node.call(&child, "branch_publish", json!({})).await;
        assert!(!left_out.content.contains(&hidden), "{}", left_out.content);
        let left_out = ok(&left_out);
        assert_eq!((&left_out["item"], kept_for(&left_out)), (&json!(own), Some(own.clone())), "{left_out}");

        // Its one claim an item it sees no more, walled off since it claimed
        // it: for none, its starter's no more than its own.
        client.done("item.release", json!({ "item": own }));
        let vault = client.created("project.create", json!({ "name": "Client B" }));
        let vault_hive = client.created("thread.create", json!({ "project": vault, "title": "Client B's Hive", "harness": "claude-code" }));
        let walled = thread_id(&client.created("thread.create", json!({ "project": project, "title": "From Client B", "harness": "claude-code", "parent": { "thread": vault_hive, "as": "helper" } })));
        let filed = client.done("item.file", json!({ "project": project, "thread": walled, "title": "Owed from Client B", "holder": { "kind": "agent" }, "auto_dispatch": false }));
        let unseen = filed["output"]["item"].as_str().unwrap().to_owned();
        client.done("item.claim", json!({ "item": unseen, "thread": child, "lease": 3_600_000 }));
        let compartment = client.created("compartment.create", json!({ "name": "Client B work", "sealed": true }));
        client.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
        let left_out = node.call(&child, "branch_publish", json!({})).await;
        assert!(!left_out.content.contains("itm_"), "{}", left_out.content);
        let left_out = ok(&left_out);
        assert_eq!((&left_out["item"], kept_for(&left_out)), (&Value::Null, None), "{left_out}");

        // Another its starter holds, on this side of the wall.
        let filed = client.done("item.file", json!({ "project": project, "thread": starter, "title": "Owed by the starter", "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": starter, "lease": 3_600_000 } }));
        let ours = filed["output"]["item"].as_str().unwrap();
        let published = ok(&node.call(&child, "branch_publish", named(ours)).await);
        assert_eq!((&published["item"], &published["source_thread"]), (&json!(ours), &json!(child)), "{published}");
    }
}

/// The production case (reporting#343): the Hive keeps Step 1's item open
/// for its merge, no one's, waiting on the fix round's. The fix round ties
/// its own item to the pull request and pushes at once. Each refusal on the
/// way says what is missing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fix_round_pushes_as_soon_as_it_ties_its_item_while_step_ones_stays_open_waiting_on_it() {
    let scratch = Scratch::new("git-handoff-pr-now");
    std::fs::create_dir_all(scratch.dir.join("acme")).unwrap();
    let bare = scratch.dir.join("acme").join("site.git");
    init_bare(&bare);
    let dev = scratch.dir.join("dev");
    let url = format!("file://{}", bare.display());
    sh(&scratch.dir, &["clone", "-q", &url, dev.to_str().unwrap()]);
    sh(&dev, &["checkout", "-q", "-b", "main"]);
    let b0 = commit(&dev, "README.md", "hi\n", "B0");
    sh(&dev, &["push", "-q", "origin", "main"]);
    let worker_repo = scratch.dir.join("worker");
    sh(&scratch.dir, &["clone", "-q", "--depth=1", &url, worker_repo.to_str().unwrap()]);
    sh(&worker_repo, &["checkout", "-q", "-b", "feat/pr-7"]);
    let c1 = commit(&worker_repo, "x.txt", "x\n", "C1");

    let (hub, mut client, stand, project) = launch(&scratch).await;
    let workhorse = role_of(&mut client, &project, "workhorse");
    client.done("role.update", json!({ "role": workhorse, "harness": "claude-code" }));
    let hive = thread_id(&client.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "claude-code" })));
    let mut hive_seat = seat(&hub, &hive);
    let mut worker = |title: &str| thread_id(&hive_seat.created("thread.create", json!({ "project": project, "title": title, "role": workhorse, "harness": "claude-code" })));
    let (step1, step4) = (worker("Step 1"), worker("Step 4: fix round"));
    let node_dir = scratch.dir.join("node");
    std::fs::create_dir_all(&node_dir).unwrap();
    let repos: HashMap<ThreadId, PathBuf> = [&hive, &step1, &step4].into_iter().map(|t| (t.clone(), worker_repo.clone())).collect();
    let mut node = Node { stand, repos, dir: node_dir, exports: HashMap::new(), staged: HashMap::new(), orders: Vec::new(), folders: Vec::new(), seqs: HashMap::new(), heads: HashMap::new(), forge_asked: Vec::new() };
    for thread in [&hive, &step1, &step4] {
        node.turn(&mut client, thread).await;
    }
    let mut file = |title: &str, claim: &ThreadId| -> String {
        let args = json!({ "project": project, "title": title, "holder": { "kind": "agent" }, "auto_dispatch": false, "claim": { "thread": claim, "lease": 3_600_000 } });
        client.done("item.file", args)["output"]["item"].as_str().unwrap().to_owned()
    };
    let s1 = file("Step 1: build the KYC cleanup", &step1);
    let s4 = file("Step 4: fix the KYC cleanup", &step4);
    let handoff = ok(&node.call(&step1, "branch_publish", json!({})).await);
    let (handoff, repo) = (handoff["handoff"].as_str().unwrap().to_owned(), handoff["repo"].as_str().unwrap().to_owned());
    let ledger = pill_hub::git_handoff::Store::open(&hub.data).unwrap();
    for branch in ["feat/pr-7", "feat/pr-8", "feat/pr-9"] {
        let push = pill_hub::git_handoff::PushRecord {
            id: format!("ghp_{branch}"),
            project: project.clone(),
            thread: step1.to_string(),
            parent: Some(hive.to_string()),
            item: Some(s1.clone()),
            handoff: handoff.clone(),
            repo: repo.clone(),
            remote_ref: format!("refs/heads/{branch}"),
            old: None,
            new: c1.clone(),
            at: 1,
            any_branch: Some(false),
            pusher_seen: false,
            item_seen: false,
        };
        ledger.record_push(&push).unwrap();
    }
    // Step 1 done: its item left open for the merge, no one's.
    client.done("item.release", json!({ "item": s1 }));
    let laptop = client.get("rows", json!({ "kind": "node" })).as_array().unwrap().iter().map(|r| &r["row"]).find(|r| r["name"] == "the laptop").and_then(|r| r["id"].as_str()).unwrap().to_owned();
    let account = client.created("git_account.add", json!({ "forge": "github", "login": "acme", "sign_in": { "kind": "cli", "node": laptop, "program": "gh" } }));
    let tie = |number: u64| json!({ "repo": "acme/site", "number": number, "git_account": account, "item": s4 });
    let push = |branch: &str| json!({ "handoff": handoff, "remote_branch": branch });
    let waits = |item: &str, on: &str| json!({ "item": item, "on": [{ "on": { "kind": "item", "item": on } }] });
    let gated = |why: &str| why.contains(&format!("was pushed by thread {step1}, another line of work: "));

    // The fix round never says itself that Step 1's item waits on its own,
    // by either command; its own item's waits are its to say.
    const NOT_ITS_LINE: &str = "only the thread holding a claim on this item";
    let why = refused(&node.call(&step4, "item_wait", waits(&s1, &s4)).await);
    assert!(why.contains(NOT_ITS_LINE), "{why}");
    for (name, args) in [("item.wait", waits(&s1, &s4)), ("wait.add", json!({ "waiter": { "kind": "item", "item": s1 }, "on": { "kind": "item", "item": s4 } }))] {
        let why = seat(&hub, &step4).cmd(name, args).expect_err("another line's item").to_string();
        assert!(why.contains(NOT_ITS_LINE), "{name}: {why}");
    }
    ok(&node.call(&step4, "item_wait", json!({ "item": s4, "on": [{ "on": { "kind": "event", "pattern": "ci.passed" } }] })).await);

    // Tied, but its forge could not say its head: refused, saying so, the
    // forge asked again by the push itself.
    ok(&node.call(&step4, "pr_link", tie(7)).await);
    let before = node.forge_asked.len();
    assert!(before >= 1, "read before `pr_link` answered");
    let why = refused(&node.call(&step4, "branch_push", push("feat/pr-7")).await);
    assert!(gated(&why) && why.contains("pull request #7, but its head branch was not read from the forge yet"), "{why}");
    assert!(node.forge_asked.len() > before, "asked again as the push needs it");
    // It can now: read by the push, whose tie then stands. Step 1's item is
    // still another line's while it waits on nothing.
    node.heads.insert("7".into(), "feat/pr-7".into());
    let why = refused(&node.call(&step4, "branch_push", push("feat/pr-7")).await);
    assert!(gated(&why) && why.contains(&format!("`{s1}`, which its last push was for, is still owed")), "{why}");
    // The Hive has it wait on the fix round's: passed, a fast-forward or
    // leased at Step 1's push, and only there.
    ok(&node.call(&hive, "item_wait", waits(&s1, &s4)).await);
    let leased = |lease: &str| json!({ "handoff": handoff, "remote_branch": "feat/pr-7", "force_with_lease": lease });
    for args in [push("feat/pr-7"), leased(&c1)] {
        let why = refused(&node.call(&step4, "branch_push", args).await);
        assert!(why.contains(LOCAL_ORIGIN), "past the gate: {why}");
    }
    let why = refused(&node.call(&step4, "branch_push", leased(&b0)).await);
    assert!(gated(&why) && why.contains("only leased at its last push through Pill"), "{why}");

    // Another pull request, its forge answering: its head is kept as
    // `pr_link` answers, so the very next push passes. Tied again, it is
    // tied already.
    let why = refused(&node.call(&step4, "branch_push", push("feat/pr-8")).await);
    assert!(gated(&why) && why.contains("pull request #7, but its head branch is feat/pr-7, not feat/pr-8"), "{why}");
    node.heads.insert("8".into(), "feat/pr-8".into());
    ok(&node.call(&step4, "pr_link", tie(8)).await);
    let row = client.get("rows", json!({ "kind": "pr_link" })).as_array().unwrap().iter().map(|r| r["row"].clone()).find(|r| r["number"] == 8).unwrap();
    assert_eq!((&row["branch"], &row["fork"], row["checked_at"].is_number()), (&json!("feat/pr-8"), &json!(false), true), "{row}");
    let why = refused(&node.call(&step4, "branch_push", push("feat/pr-8")).await);
    assert!(why.contains(LOCAL_ORIGIN), "past the gate: {why}");
    ok(&node.call(&step4, "pr_link", tie(8)).await);
    assert_eq!(node.forge_asked.iter().filter(|pr| *pr == "8").count(), 1, "read once: {:?}", node.forge_asked);

    // One its forge could not read as it was tied: a replace leased at the
    // last push reads it as a fast-forward does, and passes.
    ok(&node.call(&step4, "pr_link", tie(9)).await);
    let replace = json!({ "handoff": handoff, "remote_branch": "feat/pr-9", "force_with_lease": c1 });
    let why = refused(&node.call(&step4, "branch_push", replace.clone()).await);
    assert!(gated(&why) && why.contains("pull request #9, but its head branch was not read from the forge yet"), "{why}");
    node.heads.insert("9".into(), "feat/pr-9".into());
    let why = refused(&node.call(&step4, "branch_push", replace).await);
    assert!(why.contains(LOCAL_ORIGIN), "past the gate: {why}");
    // One never read, tied again: read before that answers too.
    ok(&node.call(&step4, "pr_link", tie(10)).await);
    node.heads.insert("10".into(), "feat/pr-10".into());
    ok(&node.call(&step4, "pr_link", tie(10)).await);
    let row = client.get("rows", json!({ "kind": "pr_link" })).as_array().unwrap().iter().map(|r| r["row"].clone()).find(|r| r["number"] == 10).unwrap();
    assert_eq!(row["branch"], "feat/pr-10", "{row}");

    // A member's is answered at once, its forge silent (its node reads
    // nothing meanwhile): only a thread waits on the read.
    let begun = Instant::now();
    client.created("pr.link", tie(11));
    assert!(begun.elapsed() < Duration::from_secs(8), "answered after {:?}", begun.elapsed());

    // The waits the fix round set on its own item while it held it, told
    // again under the same id once it let go: answered as they were the
    // first time; under a new id, refused.
    let mut fixer = seat(&hub, &step4);
    let mut told = |id: &str| fixer.ask(json!({ "do": "command", "id": id, "name": "item.wait", "args": { "item": s4, "on": [{ "on": { "kind": "event", "pattern": "ci.green" } }] } }));
    let first = told("fix-round-waits-1");
    assert_eq!(first["ok"], true, "{first}");
    client.done("item.release", json!({ "item": s4 }));
    let again = told("fix-round-waits-1");
    assert_eq!((&again["ok"], &again["result"]["output"]), (&json!(true), &first["result"]["output"]), "{again}");
    let new = told("fix-round-waits-2");
    assert!(new["ok"] != true && new.to_string().contains(NOT_ITS_LINE), "{new}");
}

/// As a node answers a folder with no repository yet (its
/// `within_for_fetch` -> `FetchTarget::EmptyDir` or `NewDir`, then
/// `check_target`): `None` when `at` is not one (there and not empty, or
/// under a repository); else its real path (the nearest folder there,
/// canonical, and the names missing under it) and the prerequisites as
/// `checked_prerequisites` takes them, or why it is refused. Only a folder
/// named may be missing: the thread's own, gone, is refused as a node's
/// `within_for_fetch` says it ("is gone"); a node's `own_of` mostly says it
/// first ("this thread's folder <f>: No such file or directory"), and
/// both begin "this thread's folder".
fn no_repository_yet(git: &Git, own: &Path, at: &Path, named: bool, base_commit: &str, prerequisites: &[String]) -> Option<Result<(String, Vec<String>), String>> {
    if !named && at.symlink_metadata().is_err() {
        return Some(Err(format!("this thread's folder {} is gone", own.display())));
    }
    if at.symlink_metadata().is_ok() && !std::fs::read_dir(at).is_ok_and(|mut entries| entries.next().is_none()) {
        return None;
    }
    // Up to the nearest folder that is there, every missing name a plain
    // one (no `..`, no root), and it inside the thread's own.
    let mut nearest = at.to_path_buf();
    let mut tail = Vec::new();
    while nearest.symlink_metadata().is_err() {
        match nearest.components().next_back() {
            Some(std::path::Component::Normal(name)) => tail.push(name.to_owned()),
            _ => return Some(Err(format!("{}: a new folder's names are plain ones (no `..`)", at.display()))),
        }
        if !nearest.pop() {
            return None;
        }
    }
    let (real, own) = (nearest.canonicalize().ok()?, own.canonicalize().ok()?);
    if !real.starts_with(&own) {
        return Some(Err(format!("`folder` {} is outside this thread's folder {}", at.display(), own.display())));
    }
    if !real.is_dir() || !matches!(git.toplevel(&real), Ok(None)) || !matches!(git.in_repository(&real), Ok(false)) {
        return None;
    }
    let wanted = pill_proto::wire::check_commit_sha(base_commit).and_then(|()| pill_git_handoff::checked_prerequisites(prerequisites));
    Some(wanted.map(|wanted| (tail.iter().rev().fold(real, |at, name| at.join(name)).to_string_lossy().into_owned(), wanted)))
}
