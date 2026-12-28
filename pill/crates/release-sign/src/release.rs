//! One draft release, from its check to its publication:
//!
//! 1. checked: it is a draft; its commit is the full one it was built from
//!    and is on the default branch or its `release/vX.Y.Z` branch; every
//!    file is in `SHA256SUMS` and as it says; every artifact's SLSA
//!    provenance is `release.yml`'s, of that commit, made on a GitHub-hosted
//!    runner; the commit's own What's New names the version. The checks on
//!    the files, and the manifest, are `pill-release sign`'s (`--unsigned`):
//!    the one program that makes a manifest, whoever signs it.
//! 2. its manifest signed, then its What's New: a tap of the YubiKey each,
//!    checked against the root as every install will check them before it is
//!    kept.
//! 3. published by `pill-release publish`, which checks both again.
//!
//! One release is open at a time, held by whoever started it (a random
//! session). It only moves forward: a signature is taken once, in its turn,
//! and a release is published once. A failed publication keeps its folder,
//! signed as it is, for `pill-release publish` by hand.

use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_release::manifest::{is_native_version, native_floor, web_ui_name, OTA_COMPAT, WEB_UI_KIND};
use pill_release::trust::{Check, TrustState};
use pill_release::{keys, Manifest, ProtocolRange, Version, WhatsNewFeed, MANIFEST_NAMESPACE, WHATS_NEW_NAMESPACE};
use serde_json::{json, Value};

use crate::progress::{downloaded, Phase, Tracker};
use crate::tools::{run, run_any, run_any_with_stdin, run_streaming, tail, WorkDir};
use crate::{challenge_of, now_secs, random_id, sign_with, App, Assertion, Refusal, TTL};

const QUICK: Duration = Duration::from_secs(60);
const LONG: Duration = Duration::from_secs(3600);
/// One try at a file: curl is told to stop at this, with what it has.
const ATTEMPT: Duration = Duration::from_secs(900);
/// Tries at a file in a row that brought none of it, and tries in all: a
/// file of hundreds of megabytes may be cut short many times and still come.
const MAX_STALLED_ATTEMPTS: u32 = 6;
const MAX_TOTAL_ATTEMPTS: u32 = 40;
/// Times a file is begun again from nothing, which costs all that came of it.
const MAX_RESTARTS: u32 = 3;
/// How often the files being downloaded are looked at.
const LOOK: Duration = Duration::from_millis(500);
/// Signatures that did not verify, before the release is started again.
const TRIES: u32 = 5;
/// The files of an earlier signing a draft may still hold: made again here.
const MADE_HERE: [&str; 5] = ["manifest.json", "manifest.json.sig", "node-manifest.json", "node-manifest.json.sig", "release-notes.md"];
/// The Sigstore bundle of the files' SLSA provenance. It attests
/// `SHA256SUMS`, so is not listed there: `pill-release` checks the one
/// against the other, and every file against it before publishing.
const SLSA_BUNDLE: &str = "slsa-provenance.sigstore.json";

pub struct Release {
    pub id: String,
    version: String,
    opened: Instant,
    stage: Stage,
    task: Option<tokio::task::AbortHandle>,
}

enum Stage {
    Checking(Tracker),
    Open(Box<Open>),
    Publishing(Tracker),
    Published,
    Failed { error: String, kept: Option<PathBuf> },
}

/// A release that passed its checks.
struct Open {
    dir: WorkDir,
    manifest: Vec<u8>,
    feed: Vec<u8>,
    summary: Value,
    /// The keys that signed, by id.
    manifest_by: Option<String>,
    feed_by: Option<String>,
    tries: u32,
}

impl Drop for Release {
    fn drop(&mut self) {
        // What it runs is killed, and its folder removed, with it.
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// What the owner may say of the manifest.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub seq: Option<u64>,
    pub expires_days: Option<u64>,
    /// The oldest iOS or Android app the release's web UI runs in, `X.Y.Z`.
    /// Left out, the one the release's own commit says; never below that.
    pub min_native_version: Option<String>,
}

/// A stable release's version, as it is in a tag and in a path.
pub fn version_of(text: &str) -> Result<String, Refusal> {
    let bad = || Refusal::not_found("that is not a stable release's version (X.Y.Z)");
    let plain = text.len() <= 64 && text.starts_with(|c: char| c.is_ascii_digit()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    if !plain || text.contains("redpill") || !Version::parse(text).and_then(|v| v.check_channel(keys::STABLE_CHANNEL)).is_ok() {
        return Err(bad());
    }
    Ok(text.to_owned())
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Release {
    /// As if it had been opened `by` sooner, for the tests of its age.
    pub(crate) fn age(&mut self, by: Duration) {
        self.opened = self.opened.checked_sub(by).unwrap_or(self.opened);
    }

    pub fn is_publishing(&self) -> bool {
        matches!(self.stage, Stage::Publishing(_))
    }

    /// Follows what is being done now, if anything is.
    fn follow(&mut self, change: impl FnOnce(&mut Tracker, Instant)) {
        if let Stage::Checking(tracker) | Stage::Publishing(tracker) = &mut self.stage {
            change(tracker, Instant::now());
        }
    }

    fn said(&self, app: &App) -> Value {
        let mut out = json!({ "session": self.id, "version": self.version });
        let mut say = |key: &str, value: Value| {
            out[key] = value;
        };
        match &self.stage {
            Stage::Checking(tracker) | Stage::Publishing(tracker) => {
                let progress = tracker.progress(Instant::now());
                say("stage", json!(if self.is_publishing() { "publishing" } else { "checking" }));
                say("step", json!(progress.label));
                say("progress", json!(progress));
            }
            Stage::Open(open) => {
                let next = if open.manifest_by.is_none() { "sign_manifest" } else if open.feed_by.is_none() { "sign_whats_new" } else { "signed" };
                say("stage", json!(next));
                say("summary", open.summary.clone());
                say("signed_by", json!({ "manifest": open.manifest_by, "whats_new": open.feed_by }));
                let ask = match next {
                    "sign_manifest" => Some(challenge_of(MANIFEST_NAMESPACE, &open.manifest)),
                    "sign_whats_new" => Some(challenge_of(WHATS_NEW_NAMESPACE, &open.feed)),
                    _ => None,
                };
                if let Some(challenge) = ask {
                    say("ask", json!({ "challenge": challenge, "credentials": app.credentials() }));
                }
            }
            Stage::Published => say("stage", json!("published")),
            Stage::Failed { error, kept } => {
                say("stage", json!("failed"));
                say("error", json!(error));
                say("kept", json!(kept));
            }
        }
        out
    }
}

/// Starts a release's checks, in place of any release open but one being
/// published.
pub fn open(app: &Arc<App>, version: &str, wanted: Wanted) -> Result<Value, Refusal> {
    if app.keys().is_empty() {
        return Err(Refusal::conflict("no YubiKey is enrolled for this site yet"));
    }
    if wanted.expires_days.is_some_and(|days| !(1..=90).contains(&days)) {
        return Err(Refusal::bad("a manifest is good for 1 to 90 days"));
    }
    if wanted.min_native_version.as_deref().is_some_and(|v| !is_native_version(v)) {
        return Err(Refusal::bad("the oldest app is a version of the iOS and Android apps (X.Y.Z)"));
    }
    let id = random_id()?;
    let mut held = app.release();
    if held.as_ref().is_some_and(Release::is_publishing) {
        return Err(Refusal::conflict("a release is being published: wait for it to end"));
    }
    // The one before goes first: its programs stop and its folder with them.
    *held = None;
    let mut release = Release { id: id.clone(), version: version.to_owned(), opened: Instant::now(), stage: Stage::Checking(Tracker::check(Phase::Draft, Instant::now())), task: None };
    let (app2, version) = (app.clone(), version.to_owned());
    let task = tokio::spawn(async move {
        let stage = match check(&app2, &id, &version, wanted).await {
            Ok(open) => Stage::Open(Box::new(open)),
            Err(error) => Stage::Failed { error, kept: None },
        };
        app2.with_release(&id, |release| {
            release.stage = stage;
            // The time to sign it in starts now, not with the download.
            release.opened = Instant::now();
        });
        // Left unsigned, it goes, and its files with it.
        tokio::time::sleep(TTL).await;
        let mut held = app2.release();
        if held.as_ref().is_some_and(|r| r.id == id && matches!(r.stage, Stage::Open(_))) {
            *held = None;
        }
    });
    release.task = Some(task.abort_handle());
    let said = release.said(app);
    *held = Some(release);
    Ok(said)
}

/// Where the release of `session` is.
pub fn status(app: &App, version: &str, session: &str) -> Result<Value, Refusal> {
    let held = app.release();
    let release = held.as_ref().filter(|r| r.id == session && r.version == version).ok_or_else(Refusal::gone)?;
    Ok(release.said(app))
}

/// The release of `session` past its checks, not yet too old. Only one
/// waiting to be signed grows old: one being published is never let go of
/// until it has ended, nor is how it ended.
fn open_of<'a>(held: &'a mut Option<Release>, version: &str, session: &str) -> Result<&'a mut Open, Refusal> {
    let release = held.as_mut().filter(|r| r.id == session && r.version == version).ok_or_else(Refusal::gone)?;
    if matches!(release.stage, Stage::Open(_)) && release.opened.elapsed() > TTL {
        *held = None;
        return Err(Refusal::gone());
    }
    match &mut held.as_mut().ok_or_else(Refusal::gone)?.stage {
        Stage::Open(open) => Ok(open),
        _ => Err(Refusal::conflict("the release is not waiting for this")),
    }
}

/// What a tap signs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    Manifest,
    WhatsNew,
}

/// Takes one tap's signature, in its turn.
pub fn sign(app: &App, version: &str, session: &str, tap: Tap, assertion: &Assertion) -> Result<Value, Refusal> {
    let mut held = app.release();
    let open = open_of(&mut held, version, session)?;
    let turn = match (&open.manifest_by, &open.feed_by) {
        (None, _) => Tap::Manifest,
        (Some(_), None) => Tap::WhatsNew,
        (Some(_), Some(_)) => return Err(Refusal::conflict("both are signed already")),
    };
    if tap != turn {
        return Err(Refusal::conflict("the manifest is signed first, then What's New, once each"));
    }
    let state = TrustState::with_channel_root(keys::STABLE_CHANNEL, app.config.root.clone()).map_err(|e| Refusal::failed(e.to_string()))?;
    let (namespace, message, file) = match tap {
        Tap::Manifest => (MANIFEST_NAMESPACE, &open.manifest, "dist/manifest.json.sig"),
        Tap::WhatsNew => (WHATS_NEW_NAMESPACE, &open.feed, "stable.json.sig"),
    };
    // Checked as every install will check it, before it is kept.
    let checked = sign_with(&app.keys(), &app.config.rp_id, namespace, message, assertion, |sig| match tap {
        Tap::Manifest => state.verify(message, &[sig], &Check { channel: keys::STABLE_CHANNEL, now: now_secs(), current: None, allow_downgrade: false }).map(|_| ()),
        Tap::WhatsNew => state.verify_whats_new(keys::STABLE_CHANNEL, message, &[sig]).map(|_| ()),
    });
    let (by, sig) = match checked {
        Ok(signed) => signed,
        Err(error) => {
            open.tries += 1;
            if open.tries >= TRIES {
                *held = None;
                return Err(Refusal::bad(format!("{error}. That was the last try: check the release again")));
            }
            return Err(Refusal::bad(error));
        }
    };
    let path = open.dir.path().join(file);
    std::fs::write(&path, sig).map_err(|err| Refusal::failed(format!("{}: {err}", path.display())))?;
    match tap {
        Tap::Manifest => open.manifest_by = Some(by),
        Tap::WhatsNew => open.feed_by = Some(by),
    }
    held.as_ref().map(|r| r.said(app)).ok_or_else(Refusal::gone)
}

/// Publishes the release of `session`, both taps given; or with `dry_run`
/// answers what that would run.
pub async fn publish(app: &Arc<App>, version: &str, session: &str, dry_run: bool) -> Result<Value, Refusal> {
    let args = |dir: &Path| {
        let (dist, feed) = (dir.join("dist"), dir.join("stable.json"));
        let mut args: Vec<String> = ["publish", &format!("v{version}"), "--dist", &dist.display().to_string(), "--whats-new", &feed.display().to_string(), "--repo", &app.config.repo, "--deny-self-hosted-runners"].map(str::to_owned).into();
        if let Some(root) = &app.config.root_file {
            args.extend(["--root".to_owned(), root.display().to_string()]);
        }
        args
    };
    let (dir, said) = {
        let mut held = app.release();
        let open = open_of(&mut held, version, session)?;
        if open.manifest_by.is_none() || open.feed_by.is_none() {
            return Err(Refusal::conflict("it is not signed yet"));
        }
        let dir = open.dir.path().to_owned();
        if dry_run {
            (dir, None)
        } else {
            // `publish` makes the GitHub release public before it uploads to
            // R2, so what the second needs is asked for before the first.
            if !app.config.can_publish {
                return Err(Refusal::conflict("R2_ENDPOINT is not set for this service: nothing was published"));
            }
            let release = held.as_mut().ok_or_else(Refusal::gone)?;
            // From here the session holds nothing to publish a second time.
            let Stage::Open(mut open) = std::mem::replace(&mut release.stage, Stage::Publishing(Tracker::publish(Phase::Verify, Instant::now()))) else { return Err(Refusal::gone()) };
            let (app2, id, args, tag) = (app.clone(), release.id.clone(), args(&dir), format!("v{version}"));
            // Not the release's to stop: once begun, it is let end.
            tokio::spawn(async move {
                let args: Vec<&str> = args.iter().map(String::as_str).chain(["--progress"]).collect();
                let hear = |line: &str| app2.with_release(&id, |release| release.follow(|tracker, now| tracker.hear(line, now)));
                // GitHub is asked again: the draft may have changed in the
                // time it took to sign, and publishing one of another commit
                // would tag that commit for good.
                let stage = match draft_commit(&app2, &tag).await {
                    Ok(commit) if open.summary["commit"] == commit.as_str() => match run_streaming(&app2.config.pill_release, &args, open.dir.path(), LONG, hear).await {
                        Ok(_) => Stage::Published,
                        Err(error) => Stage::Failed { error, kept: Some(open.dir.keep()) },
                    },
                    Ok(commit) => Stage::Failed { error: format!("nothing was published: the draft is now of {commit}, not the commit signed for"), kept: None },
                    Err(error) => Stage::Failed { error: format!("nothing was published: {error}"), kept: None },
                };
                // Its folder goes, unless kept, before its end is said.
                drop(open);
                app2.with_release(&id, |release| release.stage = stage);
            });
            (dir, Some(release.said(app)))
        }
    };
    if let Some(said) = said {
        return Ok(said);
    }
    let mut args = args(&dir);
    args.push("--dry-run".into());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run(&app.config.pill_release, &args, &dir, QUICK).await.map_err(Refusal::bad)?;
    Ok(json!({ "dry_run": String::from_utf8_lossy(&out) }))
}

/// The commit `tag`'s draft is of, once the draft is what is published here:
/// the one release of that tag, still a draft, no prerelease, and of one
/// commit whichever way it is asked for.
async fn draft_commit(app: &App, tag: &str) -> Result<String, String> {
    let config = &app.config;
    let (gh, repo) = (config.gh.as_path(), config.repo.as_str());
    // GitHub lets drafts share a tag's name, and `gh` answers with whichever
    // it finds first: an older build's, perhaps.
    let all = run(gh, &["api", "--paginate", &format!("repos/{repo}/releases?per_page=100"), "--jq", ".[].tag_name"], &config.work, QUICK).await?;
    match String::from_utf8_lossy(&all).lines().filter(|name| *name == tag).count() {
        1 => {}
        0 => return Err(format!("{repo} lists no release {tag} (a draft is listed only to a token that may write)")),
        n => return Err(format!("{n} releases are named {tag}: delete all but the one to publish")),
    }
    let seen = run(gh, &["release", "view", tag, "--repo", repo, "--json", "tagName,isDraft,isPrerelease,targetCommitish"], &config.work, QUICK).await?;
    let seen: Value = serde_json::from_slice(&seen).map_err(|err| format!("gh release view: {err}"))?;
    if seen["tagName"] != tag {
        return Err(format!("gh answered with another release than {tag}"));
    }
    if seen["isDraft"] != true {
        return Err(format!("{tag} is not a draft: it is published already"));
    }
    // Publishing leaves a prerelease one, which app.pill.link never takes.
    if seen["isPrerelease"] != false {
        return Err(format!("{tag} is marked a prerelease, which a stable release is not"));
    }
    // release.yml tags the commit before it drafts, and the draft then names
    // a branch; one drafted with no tag names its commit. Where there are
    // both, they must be the same.
    let target = seen["targetCommitish"].as_str().unwrap_or_default().to_owned();
    let at_tag = run_any(gh, &["api", &format!("repos/{repo}/commits/tags/{tag}"), "--jq", ".sha"], &config.work, QUICK).await?;
    let tagged = match at_tag.code {
        Some(0) => Some(String::from_utf8_lossy(&at_tag.stdout).trim().to_owned()),
        // No such tag. Any other failure is no answer.
        _ if ["HTTP 404", "HTTP 422"].iter().any(|none| at_tag.stderr.contains(none)) => None,
        _ => return Err(format!("could not ask GitHub whether {tag} is a tag: {}", at_tag.stderr.trim())),
    };
    let commit = match (tagged, is_commit(&target)) {
        (Some(tagged), true) if tagged != target => return Err(format!("the draft is of {target}, but {tag} is {tagged}")),
        (Some(tagged), _) => tagged,
        (None, true) => target,
        (None, false) => return Err(format!("the draft names no full commit (`{target}`), and {tag} is not a tag")),
    };
    if !is_commit(&commit) {
        return Err(format!("`{commit}` is not a full commit"));
    }
    Ok(commit)
}

/// Whether `commit` is on the default branch, `main`, or on the protected
/// branch `release/<tag>`, which carries a release cut from an earlier commit
/// of `main`. GitHub is asked of `refs/heads/…` alone: a bare name could be a
/// tag's.
async fn on_a_release_line(app: &App, commit: &str, main: &str, tag: &str) -> Result<(), String> {
    let (gh, repo, work) = (app.config.gh.as_path(), &app.config.repo, app.config.work.as_path());
    let compare = |branch: &str| format!("repos/{repo}/compare/{commit}...refs%2Fheads%2F{}", branch.replace('/', "%2F"));
    let neither = || format!("{commit} is not on {main} or release/{tag}");
    // With no history in common GitHub answers 404, which ends it here: no
    // release branch makes up for that.
    let status = run(gh, &["api", &compare(main), "--jq", ".status"], work, QUICK).await?;
    match String::from_utf8_lossy(&status).trim() {
        "ahead" | "identical" => return Ok(()),
        "diverged" | "behind" => {}
        _ => return Err(neither()),
    }
    let on_branch = run_any(gh, &["api", &compare(&format!("release/{tag}")), "--jq", ".status"], work, QUICK).await?;
    match on_branch.code {
        Some(0) if matches!(String::from_utf8_lossy(&on_branch.stdout).trim(), "ahead" | "identical") => Ok(()),
        Some(0) => Err(neither()),
        // No such branch. Any other failure is no answer.
        _ if ["HTTP 404", "HTTP 422"].iter().any(|none| on_branch.stderr.contains(none)) => Err(neither()),
        _ => Err(format!("could not ask GitHub whether {commit} is on release/{tag}: {}", on_branch.stderr.trim())),
    }
}

/// Every check of a draft release, and its unsigned manifest.
async fn check(app: &App, id: &str, version: &str, wanted: Wanted) -> Result<Open, String> {
    let config = &app.config;
    let (gh, repo, tag) = (config.gh.as_path(), config.repo.as_str(), format!("v{version}"));
    let begin = |phase: Phase| app.with_release(id, |release| release.stage = Stage::Checking(Tracker::check(phase, Instant::now())));

    begin(Phase::Draft);
    let commit = draft_commit(app, &tag).await?;
    let main = run(gh, &["api", &format!("repos/{repo}"), "--jq", ".default_branch"], &config.work, QUICK).await?;
    let main = String::from_utf8_lossy(&main).trim().to_owned();
    if main.is_empty() || main.contains("..") || !main.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/')) {
        return Err("GitHub named no default branch".into());
    }
    on_a_release_line(app, &commit, &main, &tag).await?;

    let dir = WorkDir::new(&config.work, &format!("{tag}-{}", &random_id().map_err(|e| e.error)?[..12]))?;
    begin(Phase::Live);
    let seq = next_seq(app, &dir, wanted.seq).await?;

    begin(Phase::Download);
    let dist = dir.path().join("dist");
    download_assets(app, id, &tag, dir.path()).await?;
    let dist_text = dist.display().to_string();
    only_listed_files(&dist)?;

    begin(Phase::Notes);
    let raw = "Accept: application/vnd.github.raw+json";
    let feed = run(gh, &["api", "-H", raw, &format!("repos/{repo}/contents/pill/changelog/stable.json?ref={commit}")], dir.path(), QUICK).await?;
    // The protocol the release's own programs speak, not the one this console
    // was built with.
    let wire = run(gh, &["api", "-H", raw, &format!("repos/{repo}/contents/pill/crates/proto/src/wire.rs?ref={commit}")], dir.path(), QUICK).await?;
    let protocol = ProtocolRange::from_wire_source(&String::from_utf8_lossy(&wire)).map_err(|err| format!("the commit's wire.rs: {err}"))?;
    let said = WhatsNewFeed::parse(&feed).map_err(|err| format!("the commit's stable.json: {err}"))?;
    if said.channel != keys::STABLE_CHANNEL {
        return Err(format!("the commit's stable.json is the `{}` channel's", said.channel));
    }
    let notes = said.render_markdown(version).map_err(|err| format!("the commit's stable.json: {err}"))?;
    let feed_path = dir.path().join("stable.json");
    std::fs::write(&feed_path, &feed).map_err(|err| format!("{}: {err}", feed_path.display()))?;

    let oldest = oldest_app(app, &dir, &commit, wanted.min_native_version).await?;

    begin(Phase::Verify);
    let (seq_text, days, feed_text) = (seq.to_string(), wanted.expires_days.unwrap_or(30).to_string(), feed_path.display().to_string());
    let protocol_text = format!("{}..{}", protocol.min, protocol.max);
    let mut args = vec!["sign", &tag, "--unsigned", "--protocol", &protocol_text, "--dist", &dist_text, "--seq", &seq_text, "--expires-days", &days, "--commit", &commit, "--whats-new", &feed_text, "--repo", repo, "--deny-self-hosted-runners", "--progress"];
    let root = config.root_file.as_ref().map(|p| p.display().to_string());
    if let Some(root) = &root {
        args.extend(["--root", root]);
    }
    if let Some(min) = &oldest {
        args.extend(["--min-native-version", min]);
    }
    run_streaming(&config.pill_release, &args, dir.path(), LONG, |line| app.with_release(id, |release| release.follow(|tracker, now| tracker.hear(line, now)))).await?;

    let path = dist.join("manifest.json");
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let manifest = Manifest::parse(&bytes).map_err(|err| err.to_string())?;
    if manifest.version != version || manifest.channel != keys::STABLE_CHANNEL || manifest.commit != commit || manifest.manifest_seq != seq || manifest.protocol_range != protocol || manifest.min_native_version != oldest || manifest.artifacts.is_empty() {
        return Err("pill-release made another manifest than the one asked for".into());
    }
    names_the_web_ui(&manifest)?;
    // Everything the tap signs for: the artifacts, then the installers
    // pill.dev serves, which the manifest names apart from them.
    let mut files: Vec<Value> = manifest.artifacts.iter().map(|a| json!({ "name": a.name, "size": a.size, "sha256": a.sha256 })).collect();
    for (name, sha256) in &manifest.installers {
        let path = dist.join(name);
        let size = std::fs::metadata(&path).map_err(|err| format!("{}: {err}", path.display()))?.len();
        files.push(json!({ "name": name, "size": size, "sha256": sha256 }));
    }
    let summary = json!({ "commit": commit, "seq": seq, "expires_at": manifest.expires_at, "protocol_range": manifest.protocol_range, "min_native_version": manifest.min_native_version, "files": files, "notes": notes });
    Ok(Open { dir, manifest: bytes, feed, summary, manifest_by: None, feed_by: None, tries: 0 })
}

/// Refuses a manifest without the mobile apps' web UI, once and for every
/// system: they would be offered no update by this release. `pill-release sign`
/// leaves a file it does not know out of the manifest and still succeeds, so
/// only the manifest says what a release ships (`pill-redpill-release` holds
/// Redpill's to the same).
fn names_the_web_ui(manifest: &Manifest) -> Result<(), String> {
    let want = web_ui_name(&manifest.version);
    let named: Vec<_> = manifest.artifacts.iter().filter(|a| a.kind == WEB_UI_KIND).collect();
    match named[..] {
        [one] if one.name == want && one.os == "any" && one.arch == "any" => Ok(()),
        [] => Err(format!("the manifest leaves out {want}, which the mobile apps update from: it is not in the draft, or this console's pill-release does not know it")),
        _ => Err(format!("the manifest's web UI is not {want} for every system, once")),
    }
}

/// The oldest app the release's web UI is offered to: what its own commit says
/// (`pill/mobile/ota-compat.json`), or a later one asked for. One below that is
/// refused: phones would be offered screens that call what their app lacks. Any
/// app (`None`) is only for a commit from before that file, which GitHub answers
/// with 404; any other failure is no answer. Asked once the commit's other files
/// were read, so 404 is that file's and not a repository this may not see.
async fn oldest_app(app: &App, dir: &WorkDir, commit: &str, wanted: Option<String>) -> Result<Option<String>, String> {
    let path = format!("repos/{}/contents/{OTA_COMPAT}?ref={commit}", app.config.repo);
    let ran = run_any(&app.config.gh, &["api", "-H", "Accept: application/vnd.github.raw+json", &path], dir.path(), QUICK).await?;
    match ran.code {
        Some(0) => {}
        _ if ran.stderr.contains("HTTP 404") => return Ok(wanted),
        _ => return Err(format!("could not read the commit's {OTA_COMPAT}: {}", ran.stderr.trim())),
    }
    native_floor(&ran.stdout, "the commit's", wanted.as_deref()).map(Some)
}

/// A file of the draft, as GitHub names it.
#[derive(Debug, PartialEq, Eq)]
struct Asset {
    name: String,
    size: u64,
    url: String,
}

/// The files `gh release view --json assets` names. Each is written under its
/// name and asked for with the owner's token, so a name that is no plain
/// file's, or an address that is not one of `repo`'s assets, ends it here.
/// The files made again here are left out, however an earlier signing left
/// them: one half uploaded does not stand in the way of the next.
fn assets_of(view: &[u8], repo: &str) -> Result<Vec<Asset>, String> {
    let view: Value = serde_json::from_slice(view).map_err(|err| format!("gh release view: {err}"))?;
    let all = view["assets"].as_array().filter(|all| !all.is_empty()).ok_or("the draft holds no files")?;
    let base = format!("https://api.github.com/repos/{repo}/releases/assets/");
    let (mut out, mut names) = (Vec::new(), HashSet::new());
    for asset in all {
        let name = asset["name"].as_str().unwrap_or_default();
        if matches!(name, "" | "." | "..") || name.contains(|c: char| c.is_ascii_control() || matches!(c, '/' | '\\')) {
            return Err(format!("the draft holds a file named {name:?}, which is not a file's name"));
        }
        if !names.insert(name) {
            return Err(format!("the draft holds two files named {name}"));
        }
        if MADE_HERE.contains(&name) {
            continue;
        }
        if !asset["state"].is_null() && asset["state"] != "uploaded" {
            return Err(format!("{name} is not all uploaded to the draft (GitHub says {})", asset["state"]));
        }
        let size = asset["size"].as_u64().ok_or_else(|| format!("GitHub gives no size for {name}"))?;
        let url = asset["apiUrl"].as_str().unwrap_or_default();
        if !url.strip_prefix(&base).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())) {
            return Err(format!("GitHub gives {url:?} as the address of {name}, which is not one of {repo}'s files"));
        }
        out.push(Asset { name: name.to_owned(), size, url: url.to_owned() });
    }
    Ok(out)
}

/// What curl reads (`-K -`) to ask GitHub for the file at `url`: the token is
/// given on its stdin, never as an argument or in a file. curl keeps it from
/// the host GitHub redirects to, unless told `--location-trusted`: run with
/// `-q`, so that no `.curlrc` tells it.
fn curl_config(token: &str, url: &str) -> Result<String, String> {
    // Anything else could end the quoted value and begin an option.
    if !token.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\')) {
        return Err("the GitHub token holds a character that no token has".into());
    }
    let mut out = String::from("header = \"Accept: application/octet-stream\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\n");
    if !token.is_empty() {
        out += &format!("header = \"Authorization: Bearer {token}\"\n");
    }
    Ok(out + &format!("url = \"{url}\"\n"))
}

/// The token `gh` asks GitHub with.
async fn github_token(app: &App) -> Result<String, String> {
    let given = ["GH_TOKEN", "GITHUB_TOKEN"].iter().filter_map(|name| std::env::var(name).ok()).map(|token| token.trim().to_owned()).find(|token| !token.is_empty());
    if let Some(token) = given {
        return Ok(token);
    }
    let said = run(&app.config.gh, &["auth", "token", "--hostname", "github.com"], &app.config.work, QUICK).await?;
    Ok(String::from_utf8_lossy(&said).trim().to_owned())
}

/// `text` with no `token` in it.
fn redacted(text: &str, token: &str) -> String {
    if token.is_empty() { text.to_owned() } else { text.replace(token, "[redacted]") }
}

/// Downloads the draft's files into `<dir>/dist`, three at a time. Each comes
/// in `<dir>/parts`, and is moved only once it is all there. How far they are
/// is seen in the two folders, not asked of curl.
async fn download_assets(app: &App, id: &str, tag: &str, dir: &Path) -> Result<(), String> {
    let config = &app.config;
    let view = run(&config.gh, &["release", "view", tag, "--repo", &config.repo, "--json", "assets"], dir, QUICK).await?;
    let assets = assets_of(&view, &config.repo)?;
    let token = github_token(app).await?;
    let files = assets.iter().map(|asset| Ok((asset, curl_config(&token, &asset.url)?))).collect::<Result<Vec<_>, String>>()?;
    let (parts, dist) = (dir.join("parts"), dir.join("dist"));
    for folder in [&parts, &dist] {
        std::fs::create_dir(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
    }
    let next = AtomicUsize::new(0);
    let some = || async {
        while let Some((asset, ask)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            download(app, dir, asset, ask, &token).await?;
        }
        Ok::<(), String>(())
    };
    let sizes: Vec<(&str, u64)> = assets.iter().map(|asset| (asset.name.as_str(), asset.size)).collect();
    let look = || {
        let seen = downloaded(&parts, &dist, &sizes);
        app.with_release(id, |release| release.follow(|tracker, now| tracker.see(seen, now)));
    };
    // Not tasks of their own: when one fails, or the release is let go of,
    // every curl is sent SIGKILL (`kill_on_drop`) before the folder they write
    // in is removed. Their end is not waited for.
    looking(look, async { tokio::try_join!(some(), some(), some()) }).await?;
    std::fs::remove_dir(&parts).map_err(|err| format!("{}: {err}", parts.display()))
}

/// Does `work`, calling `look` every [`LOOK`] until it ends.
async fn looking<T>(look: impl Fn(), work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut every = tokio::time::interval(LOOK);
    loop {
        tokio::select! {
            done = &mut work => return done,
            _ = every.tick() => look(),
        }
    }
}

/// Downloads one file, going on from what it has each time it is cut short.
async fn download(app: &App, dir: &Path, asset: &Asset, ask: &str, token: &str) -> Result<(), String> {
    let Asset { name, size, .. } = asset;
    // curl runs in `dir`.
    let to = format!("parts/{name}");
    let part = dir.join(&to);
    let limit = ATTEMPT.as_secs().to_string();
    let (mut have, mut stalled, mut http1, mut attempts, mut restarts) = (0, 0, false, 0, 0);
    let why = loop {
        // `-q` is only heard first: what a `.curlrc` says is not for this.
        let mut args = vec!["-q", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2", "--location", "--fail", "--silent", "--show-error"];
        args.extend(["--connect-timeout", "30", "--speed-time", "60", "--speed-limit", "1024", "--max-time", &limit, "-o", &to, "-w", "%{http_code}"]);
        if have > 0 {
            args.extend(["-C", "-"]);
        }
        if http1 {
            args.push("--http1.1");
        }
        args.extend(["-K", "-"]);
        attempts += 1;
        let ran = run_any_with_stdin(&app.config.curl, &args, ask.as_bytes(), dir, ATTEMPT + Duration::from_secs(30)).await;
        let (code, status, said) = match ran {
            Ok(ran) => (ran.code, String::from_utf8_lossy(&ran.stdout).trim().to_owned(), ran.stderr),
            Err(error) => (None, String::new(), error),
        };
        // It is shown in the browser. curl has no reason to say the token.
        let said = if said.trim().is_empty() { format!("it did not come whole, and GitHub answered {status}") } else { redacted(&said, token) };
        let mut got = std::fs::metadata(&part).map_or(0, |file| file.len());
        // Cut short after its last byte, it is whole all the same.
        if got == *size && (code == Some(0) || got > 0) {
            let whole = dir.join("dist").join(name);
            return std::fs::rename(&part, &whole).map_err(|err| format!("{}: {err}", whole.display()));
        }
        if matches!(status.as_str(), "401" | "403" | "404") {
            return Err(format!("download {name} failed: GitHub answered {status}: {}", tail(&said)));
        }
        // More than the file, or a part there is no going on from: GitHub has
        // no such range (416, of which curl makes no error), or takes none
        // (33). It starts again.
        if got > 0 && (got > *size || status == "416" || code == Some(33)) {
            restarts += 1;
            if restarts > MAX_RESTARTS {
                break format!("begun again {MAX_RESTARTS} times already: {said}");
            }
            std::fs::remove_file(&part).map_err(|err| format!("{}: {err}", part.display()))?;
            got = 0;
        }
        stalled = if got > have { 0 } else { stalled + 1 };
        have = got;
        if stalled >= MAX_STALLED_ATTEMPTS || attempts >= MAX_TOTAL_ATTEMPTS {
            break said;
        }
        http1 |= stalled >= 2 || code == Some(92) || ["HTTP/2", "RST_STREAM"].iter().any(|h2| said.contains(h2));
        tokio::time::sleep(app.config.retry_pause * (1 << stalled).min(30)).await;
    };
    Err(format!("download {name} failed ({have}/{size} bytes after {attempts} attempts): {}", tail(&why)))
}

/// The manifest's sequence: one past the live release's, or as asked when
/// that is higher. The live manifest is checked before its number is read,
/// so a mirror that lies cannot use up the sequence.
async fn next_seq(app: &App, dir: &WorkDir, wanted: Option<u64>) -> Result<u64, String> {
    let url = format!("{}/channels/stable.json", app.config.releases_url);
    let mut got = Vec::new();
    for (url, name) in [(url.clone(), "live.json"), (format!("{url}.sig"), "live.json.sig")] {
        // Plain http only from this machine (`crate::check_releases_url`).
        let proto = if url.starts_with("http://") { "=http" } else { "=https" };
        let args = ["-q", "--proto", proto, "--tlsv1.2", "-sS", "--max-time", "30", "-o", name, "-w", "%{http_code}", &url];
        let code = run(&app.config.curl, &args, dir.path(), QUICK).await?;
        match String::from_utf8_lossy(&code).trim() {
            "200" => {
                let path = dir.path().join(name);
                got.push(std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?);
            }
            // The first release of all: there is no live one.
            "404" if got.is_empty() => return Ok(wanted.unwrap_or(1).max(1)),
            other => return Err(format!("{url} answered {other}")),
        }
    }
    let sig = String::from_utf8_lossy(&got[1]).into_owned();
    let live = TrustState::with_channel_root(keys::STABLE_CHANNEL, app.config.root.clone())
        .and_then(|state| state.verify_pinned(keys::STABLE_CHANNEL, &got[0], &[sig]))
        .map_err(|err| format!("the live release at {url} does not verify: {err}"))?;
    let next = live.manifest_seq.checked_add(1).ok_or("the live sequence is the last there is")?;
    match wanted {
        Some(seq) if seq < next => Err(format!("the live release is of sequence {}: {seq} is not past it", live.manifest_seq)),
        Some(seq) => Ok(seq),
        None => Ok(next),
    }
}

/// The draft holds what `SHA256SUMS` lists, the bundle of their provenance
/// and nothing else: a file beside them would be published with the release
/// and checked by no one. (`pill-release sign` then checks each against its
/// sum, and the sums against the bundle.)
fn only_listed_files(dist: &Path) -> Result<(), String> {
    let sums = std::fs::read_to_string(dist.join("SHA256SUMS")).map_err(|err| format!("the draft's SHA256SUMS: {err}"))?;
    let listed: Vec<&str> = sums.lines().filter_map(|l| l.split_once("  ")).map(|(_, name)| name.trim_start_matches('*').trim()).collect();
    for entry in std::fs::read_dir(dist).map_err(|err| format!("{}: {err}", dist.display()))? {
        let entry = entry.map_err(|err| err.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if MADE_HERE.contains(&name.as_str()) {
            std::fs::remove_file(entry.path()).map_err(|err| format!("{name}: {err}"))?;
        } else if name != "SHA256SUMS" && name != SLSA_BUNDLE && !listed.contains(&name.as_str()) {
            return Err(format!("the draft holds {name}, which its SHA256SUMS does not list"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "https://api.github.com/repos/pill-tech/pill/releases/assets/";

    fn asset(name: &str, url: &str) -> Value {
        json!({ "name": name, "size": 7, "apiUrl": url, "state": "uploaded" })
    }

    fn read(assets: Value) -> Result<Vec<Asset>, String> {
        assets_of(json!({ "assets": assets }).to_string().as_bytes(), "pill-tech/pill")
    }

    #[test]
    fn a_drafts_files_are_plain_names_at_its_own_addresses() {
        let url = format!("{AT}12");
        assert_eq!(read(json!([asset("a.dmg", &url)])).unwrap(), [Asset { name: "a.dmg".into(), size: 7, url: url.clone() }]);
        // An older `gh` says nothing of its state.
        read(json!([{ "name": "a", "size": 7, "apiUrl": url }])).unwrap();

        for name in ["", ".", "..", "../evil", "/etc/passwd", "a/b", "a\\b", "a\0b", "a\nb", "a\x1b[2Jb", "a\x7f"] {
            assert!(read(json!([asset(name, &url)])).unwrap_err().contains("not a file's name"), "{name:?}");
        }
        for bad in ["", "12", &format!("{AT}12/../13"), &format!("{AT}12?x"), &format!("{AT}12\"\nurl = \"x"), AT, "http://api.github.com/repos/pill-tech/pill/releases/assets/12", "https://api.github.com/repos/pill-tech/other/releases/assets/12", "https://evil.example/repos/pill-tech/pill/releases/assets/12", "https://api.github.com.evil.example/repos/pill-tech/pill/releases/assets/12"] {
            assert!(read(json!([asset("a", bad)])).unwrap_err().contains("not one of pill-tech/pill's files"), "{bad:?}");
        }
        let with = |key: &str, value: Value| {
            let mut one = asset("a", &url);
            one[key] = value;
            read(json!([one])).unwrap_err()
        };
        assert!(with("state", json!("starter")).contains("not all uploaded"));
        for size in [Value::Null, json!(-1), json!("7")] {
            assert!(with("size", size).contains("no size"));
        }
        assert!(read(json!([asset("a", &url), asset("b", &url), asset("a", &url)])).unwrap_err().contains("two files named a"));
        // What an earlier signing left is not asked for, so may be half there;
        // its name is still held to the rest.
        let left = json!({ "name": "manifest.json", "state": "starter" });
        assert_eq!(read(json!([left, asset("a", &url)])).unwrap().iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["a"]);
        assert!(read(json!([left, asset("a", &url), left])).unwrap_err().contains("two files named manifest.json"));
        for none in [json!([]), Value::Null] {
            assert!(read(none).unwrap_err().contains("no files"));
        }
    }

    #[test]
    fn a_token_is_one_quoted_header_or_none() {
        let url = format!("{AT}12");
        let ask = curl_config("ghp_a1-b.c", &url).unwrap();
        assert!(ask.contains("\nheader = \"Authorization: Bearer ghp_a1-b.c\"\n") && ask.ends_with(&format!("\nurl = \"{url}\"\n")), "{ask}");
        assert!(!curl_config("", &url).unwrap().contains("Authorization"));
        for bad in ["a\nurl = x", "a\rb", "a\"b", "a\\b", "a b", "a\0b", "é"] {
            let error = curl_config(bad, &url).unwrap_err();
            assert!(!error.contains(bad), "{error}");
        }
        assert_eq!((redacted("> Bearer ghp_a1, ghp_a1", "ghp_a1"), redacted("as it is", "")), ("> Bearer [redacted], [redacted]".into(), "as it is".into()));
    }
}
