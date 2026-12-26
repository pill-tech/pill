//! `git-handoff-retry`: a branch handed from one cloud sandbox's checkout
//! to another and pushed by the hub, through the real `pill-git-handoff`
//! (`Git::export`, `check_prerequisites`, `sync_cache`, `build_bridge_for`,
//! `apply`, `import_bundle`, `push_fast_forward_with`) and the system's git, in
//! a folder of the trial's own.
//!
//! A bare `origin`; a publisher and a receiver, each a `--depth=1` clone of
//! it as a sandbox's; and the hub's cache. The publisher commits on `feat`,
//! rewrites its last commit (a fix round), and publishes bundles. Each
//! bundle travels to the receiver, whole or cut short by a crash mid-copy
//! ([`CrashInjector`]), and is fetched there onto its handoff ref, bridged
//! from the hub's cache when the receiver's history drifted past the base
//! (`origin` moves on, and the receiver catches up at depth 1). The hub
//! pushes a bundle's commit to `origin`'s `wip/feat`, again and again, and
//! once with a forge key, to an address that never answers.
//!
//! What the crate promises:
//!
//! - a fetched handoff is the published commit, carrying exactly the
//!   commits published past its base, the base itself present (bridged
//!   when it was missing), and fetching it again changes nothing
//!   (`handoff-idempotent`);
//! - a bundle cut short is refused, and the handoff ref stays where it was
//!   (`handoff-refusal-atomic`);
//! - `wip/feat` only ever moves forward: a push makes it, fast-forwards it,
//!   or leaves it as it was (a commit already there, a rewritten one
//!   refused), never forced (`push-fast-forward-only`);
//! - a push with a key leaves no key behind: no askpass folder and no file
//!   holding the key anywhere under the trial's folder (the hub's cache's
//!   folder, where the askpass is made, among them), and no key in what it
//!   says (`push-creds-scrubbed`).
//!
//! Commits are made at fixed times, and replies name them `c1`, `c2`, … in
//! the order a trial first saw them, never by their hashes or paths.
//!
//! Planted bug `push-forced`: the hub pushes with `git push --force`, not
//! `push_fast_forward_with`, so a fix round's rewritten commit replaces the one
//! `wip/feat` was at.

use std::path::{Path, PathBuf};
use std::process::Command;

use pill_git_handoff::{bundle_header, unique_name, ApplyRequest, Auth, BridgeFiles, ExportRequest, Git, PushOptions, Remote, BRIDGE_COMMITS_MOST};
use pill_proto::wire::{GitExportInfo, GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_BUNDLE_MOST};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::sim::CrashInjector;
use crate::world::Names;

pub const BUG: &str = "push-forced";
const HOST: &str = "git";
const BRANCH: &str = "feat";
const TARGET: &str = "refs/pill/handoffs/feat";
const WIP: &str = "wip/feat";
const CACHE_REF: &str = "refs/pill/push/feat";
/// The forge key of the keyed push: it must never be left on disk or said.
const KEY: &str = "pill-tear-forge-key-7f3c9a";
const CUT_AT: &str = "transfer:copy";
/// Tuesday 17 Nov 2026, 09:00 UTC, in seconds: every commit is made a
/// minute after the one before.
const EPOCH_S: u64 = 1_794_873_600 + 9 * 3_600;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// The bundle published last.
    Latest,
    /// The one before it.
    Older,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GitAct {
    /// The publisher commits on `feat`.
    Commit,
    /// The publisher rewrites its last commit (a fix round).
    Amend,
    /// The publisher exports `feat` as a bundle.
    Publish,
    /// `origin`'s `main` moves on.
    AdvanceMain,
    /// A new sandbox replaces the receiver: `origin`'s `main` at depth 1.
    ReceiverCatchUp,
    /// A bundle reaches the receiver (cut short with `cut`) and is fetched.
    Fetch { which: Which, cut: bool },
    /// The hub pushes a bundle's commit to `origin`'s `wip/feat`.
    Push { which: Which },
    /// The hub pushes with a forge key, to an address that never answers.
    PushKeyed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GitReply {
    pub ok: bool,
    /// What it said when it failed, with no path in it.
    pub refused: bool,
    /// The bundle acted on: its number, commit and commits past its base.
    pub bundle: Option<usize>,
    pub commit: Option<String>,
    pub count: Option<u64>,
    /// The receiver's handoff ref, before and after.
    pub ref_before: Option<String>,
    pub ref_after: Option<String>,
    /// Commits past the base on the handoff ref, and whether the base is
    /// held, after a fetch.
    pub ref_count: Option<u64>,
    pub base_held: bool,
    pub bridged: bool,
    /// The same bundle was fetched whole before.
    pub again: bool,
    pub cut: bool,
    /// `origin`'s `wip/feat`, before and after; whether before is an
    /// ancestor of after.
    pub wip_before: Option<String>,
    pub wip_after: Option<String>,
    pub forward: bool,
    pub pushed: Option<bool>,
    /// After a keyed push: askpass folders left, and whether the key was
    /// said.
    pub askpass_left: usize,
    /// Files under the trial's folder holding the key.
    pub key_files: usize,
    pub key_said: bool,
    pub published: usize,
}

/// A bundle the publisher made.
struct Bundle {
    info: GitExportInfo,
    path: PathBuf,
    fetched_whole: bool,
}

pub struct GitApp {
    root: PathBuf,
    origin: PathBuf,
    dev: PathBuf,
    publisher: PathBuf,
    receiver: PathBuf,
    cache: PathBuf,
    git: Git,
    bundles: Vec<Bundle>,
    names: Names<String>,
    /// Commits made, for their times.
    made: u64,
    /// Commits on `feat` past its base.
    ahead: u64,
    crash: CrashInjector,
    bug: bool,
}

impl Drop for GitApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// What a keyed push may have left behind anywhere under `root` (the hub's
/// cache's folder among them, where `with_remote` makes its one-shot
/// askpass folder): askpass folders, and files holding `key`. Links are
/// never followed.
fn creds_left(root: &Path, key: &[u8]) -> (usize, usize) {
    let (mut folders, mut files) = (0, 0);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if entry.file_name().to_string_lossy().starts_with(".pill-askpass-") {
                    folders += 1;
                }
                stack.push(entry.path());
            } else if kind.is_file() && std::fs::read(entry.path()).is_ok_and(|bytes| bytes.windows(key.len()).any(|w| w == key)) {
                files += 1;
            }
        }
    }
    (folders, files)
}

/// The repository rule the hub pushes under (`hub/src/git_handoff.rs`):
/// no AI attribution on the handoff's own commits.
const PUSH_RULES: PushOptions = PushOptions { no_ai_attribution: true };

impl GitApp {
    /// Runs git as a person in a sandbox would, at the next fixed time:
    /// its output's first line.
    fn sh(&mut self, dir: &Path, args: &[&str]) -> Result<String, String> {
        self.made += 1;
        let date = format!("{} +0000", EPOCH_S + self.made * 60);
        let out = Command::new("git")
            .args(["-c", "user.name=Pill Tear", "-c", "user.email=tear@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .env("LC_ALL", "C")
            .output()
            .map_err(|e| format!("git {args:?}: {e}"))?;
        if !out.status.success() {
            return Err(format!("git {:?} failed: {}", args.first(), String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or_default()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    fn commit_file(&mut self, repo: &Path, name: &str, body: &str, message: &str, amend: bool) -> Result<(), String> {
        std::fs::write(repo.join(name), body).map_err(|e| format!("{name}: {e}"))?;
        self.sh(repo, &["add", "--", name])?;
        if amend {
            self.sh(repo, &["commit", "-q", "--amend", "-m", message])?;
        } else {
            self.sh(repo, &["commit", "-q", "-m", message])?;
        }
        Ok(())
    }

    fn name(&mut self, sha: Option<String>) -> Option<String> {
        sha.map(|sha| self.names.name(&sha))
    }

    fn resolve(&self, dir: &Path, rev: &str) -> Option<String> {
        self.git.resolve(dir, rev)
    }

    fn remote(&self) -> Remote {
        Remote { url: file_url(&self.origin), auth: None, allow_local: true }
    }

    fn wip(&self) -> Option<String> {
        self.resolve(&self.origin, &format!("refs/heads/{WIP}"))
    }

    fn pick(&self, which: Which) -> Option<usize> {
        match (which, self.bundles.len()) {
            (_, 0) => None,
            (Which::Latest, n) => Some(n - 1),
            (Which::Older, 1) => Some(0),
            (Which::Older, n) => Some(n - 2),
        }
    }


    fn fetch(&mut self, b: usize, cut: bool, reply: &mut GitReply) -> Result<(), String> {
        let info = self.bundles[b].info.clone();
        reply.again = self.bundles[b].fetched_whole;
        let before = self.resolve(&self.receiver, TARGET);
        reply.ref_before = self.name(before);
        // The bundle reaches the receiver's side: whole, or cut short.
        let arrived = self.root.join(unique_name("arrived-"));
        let bytes = std::fs::read(&self.bundles[b].path).map_err(|e| format!("the bundle: {e}"))?;
        if cut {
            self.crash.arm(CUT_AT);
        }
        let short = self.crash.check(CUT_AT);
        reply.cut = short;
        std::fs::write(&arrived, if short { &bytes[..bytes.len() / 2] } else { &bytes[..] }).map_err(|e| format!("the copy: {e}"))?;
        let done = (|| -> Result<bool, String> {
            let (needs, _) = bundle_header(&arrived)?;
            let checked = self.git.check_prerequisites(&self.receiver, &info.base_commit, &needs)?;
            let pack = self.root.join(unique_name("bridge-"));
            let plan = if checked.missing_prerequisites.is_empty() {
                None
            } else {
                self.git.sync_cache(&self.cache, &self.remote())?;
                Some(self.git.build_bridge_for(&self.cache, &checked.missing_prerequisites, Some(&info.base_commit), &checked, BRIDGE_COMMITS_MOST, GIT_HANDOFF_BRIDGE_MOST, &pack)?)
            };
            let bridge = plan.as_ref().map(|plan| BridgeFiles { pack: &pack, sha256: &plan.sha256, extra_packs: &[], new_shallow_roots: &plan.new_shallow_roots, drop_shallow_roots: &plan.drop_shallow_roots });
            let applied = self.git.apply(&ApplyRequest { folder: &self.receiver, branch: BRANCH, bundle: &arrived, bundle_sha256: &info.bundle_sha256, bridge, target_ref: TARGET, expected_commit: &info.commit, checkout: false, reads_only: true });
            let _ = std::fs::remove_file(&pack);
            applied.map(|applied| applied.bridged)
        })();
        let _ = std::fs::remove_file(&arrived);
        match done {
            Ok(bridged) => {
                reply.ok = true;
                reply.bridged = bridged;
                if !short {
                    self.bundles[b].fetched_whole = true;
                }
            }
            Err(_) => reply.refused = true,
        }
        let after = self.resolve(&self.receiver, TARGET);
        if reply.ok {
            reply.base_held = self.git.has_commit(&self.receiver, &info.base_commit);
            reply.ref_count = after.as_ref().and_then(|after| self.sh(&self.receiver.clone(), &["rev-list", "--count", &format!("{}..{after}", info.base_commit)]).ok()).and_then(|n| n.parse().ok());
        }
        reply.ref_after = self.name(after);
        Ok(())
    }

    fn push(&mut self, b: usize, reply: &mut GitReply) -> Result<(), String> {
        let info = self.bundles[b].info.clone();
        let before = self.wip();
        let remote = self.remote();
        let path = self.bundles[b].path.clone();
        let pushed = (|| -> Result<bool, String> {
            // As the hub does: its cache brought up to origin first, so the
            // bundle's base is there to take it in on.
            self.git.sync_cache(&self.cache, &remote)?;
            self.git.import_bundle(&self.cache, &path, BRANCH, CACHE_REF, &info.commit)?;
            let pushed = if self.bug {
                let refspec = format!("{}:refs/heads/{WIP}", info.commit);
                let cache = self.cache.to_string_lossy().into_owned();
                let url = remote.url.clone();
                let root = self.root.clone();
                self.sh(&root, &["--git-dir", &cache, "push", "--force", "--quiet", &url, &refspec]).map(|_| true)
            } else {
                self.git.push_fast_forward_with(&self.cache, &remote, &info.commit, WIP, PUSH_RULES).map(|p| p.pushed)
            };
            let _ = self.git.delete_ref(&self.cache, CACHE_REF);
            pushed
        })();
        match pushed {
            Ok(pushed) => {
                reply.ok = true;
                reply.pushed = Some(pushed);
            }
            Err(_) => reply.refused = true,
        }
        let after = self.wip();
        reply.forward = match (&before, &after) {
            (Some(b), Some(a)) => self.git.is_ancestor(&self.origin, b, a),
            (None, _) => true,
            (Some(_), None) => false,
        };
        reply.wip_before = self.name(before);
        reply.wip_after = self.name(after);
        Ok(())
    }

    fn apply(&mut self, action: GitAct) -> Result<GitReply, String> {
        let mut reply = GitReply::default();
        match action {
            GitAct::Commit => {
                self.ahead += 1;
                let n = self.made;
                let publisher = self.publisher.clone();
                self.commit_file(&publisher, &format!("f{}.txt", self.ahead), &format!("work {n}\n"), &format!("feat: step {}", self.ahead), false)?;
                reply.ok = true;
            }
            GitAct::Amend => {
                if self.ahead > 0 {
                    let n = self.made;
                    let publisher = self.publisher.clone();
                    self.commit_file(&publisher, &format!("f{}.txt", self.ahead), &format!("fixed {n}\n"), &format!("feat: step {} (fixed)", self.ahead), true)?;
                    reply.ok = true;
                }
            }
            GitAct::Publish => {
                let path = self.root.join(format!("bundle-{}", self.bundles.len() + 1));
                match self.git.export(&ExportRequest { folder: &self.publisher, branch: Some(BRANCH), commit: None, base: None, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &path }) {
                    Ok(info) => {
                        reply.ok = true;
                        reply.commit = self.name(Some(info.commit.clone()));
                        reply.count = Some(info.commit_count);
                        self.bundles.push(Bundle { info, path, fetched_whole: false });
                        reply.bundle = Some(self.bundles.len());
                    }
                    Err(_) => reply.refused = true,
                }
            }
            GitAct::AdvanceMain => {
                let n = self.made;
                let dev = self.dev.clone();
                self.commit_file(&dev, "main.txt", &format!("main {n}\n"), "main moves on", false)?;
                self.sh(&dev, &["push", "-q", "origin", "main"])?;
                reply.ok = true;
            }
            GitAct::ReceiverCatchUp => {
                // A new sandbox takes the receiver's place: a `--depth=1`
                // clone of origin as it is now, holding no handoff yet.
                let (root, receiver) = (self.root.clone(), self.receiver.clone());
                std::fs::remove_dir_all(&receiver).map_err(|e| format!("the receiver: {e}"))?;
                self.sh(&root, &["clone", "-q", "--depth=1", &file_url(&self.origin), &receiver.to_string_lossy()])?;
                for bundle in &mut self.bundles {
                    bundle.fetched_whole = false;
                }
                reply.ok = true;
            }
            GitAct::Fetch { which, cut } => {
                if let Some(b) = self.pick(which) {
                    reply.bundle = Some(b + 1);
                    let info = self.bundles[b].info.clone();
                    reply.commit = self.name(Some(info.commit));
                    reply.count = Some(info.commit_count);
                    self.fetch(b, cut, &mut reply)?;
                }
            }
            GitAct::Push { which } => {
                if let Some(b) = self.pick(which) {
                    reply.bundle = Some(b + 1);
                    reply.commit = self.name(Some(self.bundles[b].info.commit.clone()));
                    self.push(b, &mut reply)?;
                }
            }
            GitAct::PushKeyed => {
                if let Some(b) = self.pick(Which::Latest) {
                    let info = self.bundles[b].info.clone();
                    let path = self.bundles[b].path.clone();
                    let keyed = Remote { url: "https://127.0.0.1:9/pill/never.git".into(), auth: Some(Auth { user: "pill".into(), token: KEY.into() }), allow_local: false };
                    let synced = self.git.sync_cache(&self.cache, &self.remote());
                    let said = match synced.and_then(|()| self.git.import_bundle(&self.cache, &path, BRANCH, CACHE_REF, &info.commit)) {
                        Ok(()) => match self.git.push_fast_forward_with(&self.cache, &keyed, &info.commit, WIP, PUSH_RULES) {
                            Ok(_) => String::new(),
                            Err(why) => why,
                        },
                        Err(why) => why,
                    };
                    let _ = self.git.delete_ref(&self.cache, CACHE_REF);
                    reply.ok = true;
                    reply.key_said = said.contains(KEY);
                    (reply.askpass_left, reply.key_files) = creds_left(&self.root, KEY.as_bytes());
                }
            }
        }
        reply.published = self.bundles.len();
        Ok(reply)
    }
}

pub struct GitHost;

impl Host for GitHost {
    type App = GitApp;
    type Action = GitAct;
    type Reply = GitReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<GitApp, Failure> {
        let root = std::env::temp_dir().join(unique_name("pill-tear-gho-"));
        let scene = |root: PathBuf| -> Result<GitApp, String> {
            std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
            let mut app = GitApp {
                origin: root.join("origin.git"),
                dev: root.join("dev"),
                publisher: root.join("publisher"),
                receiver: root.join("receiver"),
                cache: root.join("hub").join("cache.git"),
                root,
                git: Git::default(),
                bundles: Vec::new(),
                names: Names::new("c"),
                made: 0,
                ahead: 0,
                crash: CrashInjector::new(),
                bug: ctx.bug.as_deref() == Some(BUG),
            };
            let (root, origin, dev, publisher, receiver) = (app.root.clone(), app.origin.clone(), app.dev.clone(), app.publisher.clone(), app.receiver.clone());
            let at = |p: &Path| p.to_string_lossy().into_owned();
            app.sh(&root, &["init", "-q", "--bare", "-b", "main", &at(&origin)])?;
            app.sh(&root, &["clone", "-q", &file_url(&origin), &at(&dev)])?;
            app.sh(&dev, &["checkout", "-q", "-b", "main"])?;
            app.commit_file(&dev, "README.md", "hello\n", "B-root", false)?;
            app.commit_file(&dev, "lib.txt", "one\ntwo\n", "B0", false)?;
            app.sh(&dev, &["push", "-q", "origin", "main"])?;
            app.sh(&root, &["clone", "-q", "--depth=1", &file_url(&origin), &at(&publisher)])?;
            app.sh(&publisher, &["checkout", "-q", "-b", BRANCH])?;
            app.sh(&root, &["clone", "-q", "--depth=1", &file_url(&origin), &at(&receiver)])?;
            let cache = app.cache.clone();
            app.git.ensure_cache(&cache)?;
            Ok(app)
        };
        scene(root.clone()).map_err(|e| {
            let _ = std::fs::remove_dir_all(&root);
            Failure::assert("scene", e)
        })
    }

    fn act(&self, app: &mut GitApp, action: GitAct, _ctx: &HostCtx) -> Result<GitReply, Failure> {
        app.apply(action).map_err(|e| Failure::assert("scene", e))
    }

    fn observe(&self, app: &GitApp, _ctx: &HostCtx) -> Option<Value> {
        let name = |sha: Option<String>| sha.and_then(|sha| app.names.known(&sha)).unwrap_or_else(|| "-".into());
        Some(json!({
            "ahead": app.ahead,
            "published": app.bundles.len(),
            "handoff": name(app.resolve(&app.receiver, TARGET)),
            "wip": name(app.wip()),
            "cuts": app.crash.crashes().len(),
        }))
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct GitState {
    ahead: u64,
    published: usize,
    /// The commit `wip/feat` was last seen at.
    wip: Option<String>,
    reached: Vec<(usize, &'static str)>,
}

/// Each label, with the share of trials (in %) it must reach: the
/// 12-seed floors `tear-cover-calibrate.mjs` recommends (lowest share less
/// three binomial SDs), held on seeds 13..24.
const REACHED: [(&str, f64); 7] = [("fetch-again", 17.0), ("fetch-bridged", 14.0), ("fetch-cut-refused", 41.0), ("push-made", 90.0), ("push-forward", 2.0), ("push-already-there", 66.0), ("push-rewrite-refused", 5.0)];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

pub struct GitTest;

impl Test for GitTest {
    type State = GitState;
    type Action = GitAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "git-handoff-retry".to_owned(),
            description: Some("A branch handed between depth-1 sandboxes and pushed by the hub through the real pill-git-handoff: retried fetches change nothing, cut transfers are refused atomically, wip pushes only fast-forward, keys never left behind".to_owned()),
            max_steps: Some(16),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, GitHost)
    }

    fn state(&self) -> GitState {
        GitState::default()
    }

    fn choices(&self, w: &World<'_, GitState>) -> Vec<Choice<GitAct>> {
        let s = &w.state;
        let mut choices = vec![Choice::exact(GitAct::Commit).weight(if s.ahead == 0 { 6 } else { 2 })];
        if s.ahead > 0 {
            choices.push(Choice::exact(GitAct::Amend).weight(2));
            choices.push(Choice::exact(GitAct::Publish).weight(4));
        }
        choices.push(Choice::exact(GitAct::AdvanceMain).weight(2));
        choices.push(Choice::exact(GitAct::ReceiverCatchUp).weight(2));
        if s.published > 0 {
            for which in [Which::Latest, Which::Older] {
                let weight = if which == Which::Latest { 3 } else { 1 };
                choices.push(Choice::exact(GitAct::Fetch { which, cut: false }).weight(weight));
                choices.push(Choice::exact(GitAct::Fetch { which, cut: true }).weight(1));
                choices.push(Choice::exact(GitAct::Push { which }).weight(weight * 2));
            }
            choices.push(Choice::exact(GitAct::PushKeyed));
        }
        choices
    }

    fn act(&self, w: &mut World<'_, GitState>, action: GitAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, GitState>, sent: &Sent, reply: Value) -> Result<(), Failure> {
        let action: GitAct = sent.decode()?;
        let r: GitReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        let s = &mut w.state;
        s.reached.retain(|(at, _)| *at == step);
        let bundle = r.bundle.map_or_else(|| "no bundle".to_owned(), |b| format!("bundle {b}"));
        match action {
            GitAct::Commit if r.ok => s.ahead += 1,
            GitAct::Fetch { .. } if r.bundle.is_some() => {
                if r.cut {
                    if r.ok {
                        return fail("handoff-refusal-atomic", format!("{bundle}, cut short on its way, was fetched"));
                    }
                    s.reached.push((step, "fetch-cut-refused"));
                }
                if r.ok {
                    if r.ref_after != r.commit {
                        return fail("handoff-idempotent", format!("{bundle} fetched, yet the handoff ref is at {:?}, not its {:?}", r.ref_after, r.commit));
                    }
                    if !r.base_held || r.ref_count != r.count {
                        return fail("handoff-idempotent", format!("{bundle}: {:?} commits past the base on the handoff ref, {:?} published; base held: {}", r.ref_count, r.count, r.base_held));
                    }
                    if r.again {
                        s.reached.push((step, "fetch-again"));
                    }
                    if r.bridged {
                        s.reached.push((step, "fetch-bridged"));
                    }
                } else {
                    if r.ref_after != r.ref_before {
                        return fail("handoff-refusal-atomic", format!("{bundle} was refused, yet the handoff ref moved from {:?} to {:?}", r.ref_before, r.ref_after));
                    }
                    if r.again && !r.cut {
                        return fail("handoff-idempotent", format!("{bundle}, fetched whole before, was refused when fetched again"));
                    }
                }
            }
            GitAct::Push { .. } if r.bundle.is_some() => {
                if !r.forward {
                    return fail("push-fast-forward-only", format!("{bundle}: wip/feat went from {:?} to {:?}, not forward", r.wip_before, r.wip_after));
                }
                if r.ok && r.wip_after != r.commit {
                    return fail("push-fast-forward-only", format!("{bundle} pushed, yet wip/feat is at {:?}, not {:?}", r.wip_after, r.commit));
                }
                if !r.ok && r.wip_after != r.wip_before {
                    return fail("push-fast-forward-only", format!("{bundle}'s push was refused, yet wip/feat moved from {:?} to {:?}", r.wip_before, r.wip_after));
                }
                if r.ok && r.wip_before == r.commit && r.pushed != Some(false) {
                    return fail("push-fast-forward-only", format!("{bundle}: wip/feat was at {:?} already, yet it was pushed again", r.commit));
                }
                match (r.ok, r.pushed, r.wip_before.is_some()) {
                    (true, Some(true), false) => s.reached.push((step, "push-made")),
                    (true, Some(true), true) => s.reached.push((step, "push-forward")),
                    (true, Some(false), _) => s.reached.push((step, "push-already-there")),
                    (false, _, true) => s.reached.push((step, "push-rewrite-refused")),
                    _ => {}
                }
                s.wip = r.wip_after.clone();
            }
            GitAct::PushKeyed if r.ok && (r.askpass_left > 0 || r.key_files > 0 || r.key_said) => {
                return fail("push-creds-scrubbed", format!("a keyed push left {} askpass folder(s) and {} file(s) holding its key, and said it: {}", r.askpass_left, r.key_files, r.key_said));
            }
            _ => {}
        }
        s.published = r.published;
        Ok(())
    }

    fn check(&self, w: &World<'_, GitState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The detector finds what a keyed push that dropped its `Scratch`
    /// guard would leave: the askpass folder beside the hub's cache, and
    /// the key file in it.
    #[test]
    fn creds_left_finds_an_askpass_folder_and_its_key_beside_the_cache() {
        let root = std::env::temp_dir().join(unique_name("pill-tear-creds-"));
        let askpass = root.join("hub").join(".pill-askpass-x");
        std::fs::create_dir_all(&askpass).unwrap();
        std::fs::create_dir_all(root.join("hub").join("cache.git")).unwrap();
        std::fs::write(root.join("hub").join("cache.git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(creds_left(&root, KEY.as_bytes()), (1, 0), "the folder alone");
        std::fs::write(askpass.join("key"), KEY).unwrap();
        assert_eq!(creds_left(&root, KEY.as_bytes()), (1, 1), "the folder and the key in it");
        std::fs::remove_dir_all(&askpass).unwrap();
        std::fs::write(root.join("receiver-note"), format!("said: {KEY}")).unwrap();
        assert_eq!(creds_left(&root, KEY.as_bytes()), (0, 1), "a key anywhere under the root");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(creds_left(&root, KEY.as_bytes()), (0, 0), "nothing at all");
    }
}
