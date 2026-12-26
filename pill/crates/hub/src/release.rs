//! Releases, as the hub finds, checks and keeps them.
//!
//! The hub looks for the newest release of its channel on the mirror
//! (`PILL_RELEASE_URL`, `https://releases.pill.dev` by default: a CDN in
//! front of the GitHub Release), falling back to the GitHub Release itself.
//! It takes a manifest only once [`pill_release::TrustState::verify`] has
//! passed it: signed by the pinned YubiKey root, of its channel, not
//! expired, not older than the newest it has taken, not a downgrade. What
//! it took is kept under `<data>/releases/v<ver>/`.
//!
//! Each release file is fetched **once** for the whole fleet
//! ([`Releases::artifact`]): however many nodes ask for it at once, one
//! download, checked against the manifest's SHA-256 and size before it is
//! kept, and relayed from disk to every node after. Every node checks the
//! signature and the digest again itself.
//!
//! A `redpill` hub looks on the mirror alone: the GitHub Release's
//! `latest` is always the public `stable` one, so it is never a fallback
//! for the internal track.
//!
//! Beside each check, the hub fetches its channel's What's New feed
//! (`channels/<channel>-whats-new.json` and its `.sig`), verified by that
//! channel's root ([`pill_release::TrustState::verify_whats_new`]) and kept
//! at `<data>/releases/whats-new-<channel>.json`. A feed that does not
//! verify (the two files read across a CDN refresh, say) or that is older
//! than the one held never replaces it. [`Releases::whats_new`] merges it
//! with the feed the app ships (`<app>/whats-new-<channel>.json`): what
//! `/whats-new.json` answers ([`crate::front`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use pill_proto::fleet::{DownloadThrottle, FailureCode, UpdateProgress, UpdateStage};
use pill_release::{Check, Manifest, TrustState, Version, WhatsNewFeed, WhatsNewRelease, WHATS_NEW_SCHEMA};
use serde::Serialize;
use tokio::sync::OnceCell;

/// The mirror releases are fetched from first.
pub const DEFAULT_BASE: &str = "https://releases.pill.dev";
/// The GitHub Release, the canonical store and the fallback.
pub const GITHUB_BASE: &str = "https://github.com/pill-tech/pill/releases";
/// The most a manifest or a signature may be.
const SMALL_MOST: u64 = 1 << 20;
/// The most a release file may be.
const ARTIFACT_MOST: u64 = 1 << 30;
const WITHIN: Duration = Duration::from_secs(30);
const ARTIFACT_WITHIN: Duration = Duration::from_secs(600);
/// The last look for a release, kept beside the manifests it may have
/// kept: a restarted hub says when it last looked, never that it has not.
pub const LAST_CHECK_FILE: &str = "last-check.json";

/// The node build a hub-only release names, re-signed by its publisher to
/// expire no sooner than the release: in that release's folder
/// (`v<release>/node-manifest.json`), as `pill-release publish` uploads it.
pub const NODE_MANIFEST: &str = "node-manifest.json";

/// How long a node build named by a release must still have before it
/// expires to be ordered as it is (an hour: a rollout's deadline is 15
/// minutes, and a node checks the expiry again when it takes it). One with
/// less is a last resort: the copy the release carries, which expires with
/// it, is looked for first.
pub const NODE_BUILD_MARGIN_S: u64 = 3600;

/// [`LAST_CHECK_FILE`]: when the hub last looked, and what went wrong if
/// it did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
struct LastCheck {
    at: pill_proto::Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// A manifest the hub verified, with its exact bytes and signatures.
#[derive(Clone, Debug)]
pub struct Release {
    pub manifest: Manifest,
    pub bytes: Vec<u8>,
    pub signatures: Vec<String>,
}

/// A channel's What's New feed the hub verified, with its exact bytes as
/// kept on disk (beside their signature).
#[derive(Clone, Debug)]
struct HeldFeed {
    feed: WhatsNewFeed,
    bytes: Vec<u8>,
}

/// What `/whats-new.json` answers: the feed of the workspace's channel, and
/// the version the hub runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WhatsNewResponse {
    pub schema: u32,
    pub channel: String,
    pub current_version: String,
    /// Newest first, each version once.
    pub releases: Vec<WhatsNewRelease>,
}

/// Where the hub looks for releases, and what it holds of them.
pub struct Releases {
    data: PathBuf,
    base: String,
    /// The GitHub Release fallback; none for a mirror of one's own.
    github: Option<String>,
    /// The version this hub runs.
    pub running: String,
    /// Plain `http://` allowed (`PILL_RELEASE_ALLOW_HTTP=1`, a mirror on the
    /// local network), read once when made.
    allow_http: bool,
    /// The `User-Agent` every release fetch sends: the release this hub was
    /// built as ([`crate::config::VERSION`], which never names the commit),
    /// through [`release_user_agent`] too. Never the running version, which
    /// may carry the commit or anything `PILL_APP_VERSION` says.
    user_agent: String,
    trust: Mutex<TrustState>,
    client: OnceCell<Result<crate::decisions::Https, String>>,
    /// One fetch of each release file at a time, shared by every asker.
    files: Mutex<HashMap<String, Arc<FileFetch>>>,
    /// How many times each file was fetched from where it is published.
    fetches: Mutex<HashMap<String, u64>>,
    /// The last look: when, and what went wrong if it did.
    last_check: Mutex<Option<(pill_proto::Millis, Option<String>)>>,
    /// The verified releases held, by version.
    held: Mutex<HashMap<String, Release>>,
    /// Each channel's newest release, as the last look that verified it
    /// found it: newer than this hub or not.
    latest: Mutex<HashMap<String, Release>>,
    /// The channels the hub's disk was read for the release it runs
    /// ([`Releases::certified_node_version`]): read once, never at every
    /// status read, whatever it found.
    certified_read: Mutex<std::collections::HashSet<String>>,
    /// Each channel's verified What's New feed, the last good one.
    feeds: Mutex<HashMap<String, HeldFeed>>,
    /// The app's own feeds as last read, by file: read again only when the
    /// file changed (its time or size), so a request never parses one anew.
    bundled: Mutex<HashMap<PathBuf, BundledFeed>>,
}

/// One release file being fetched, or on the hub's disk.
struct FileFetch {
    got: OnceCell<Result<PathBuf, (FailureCode, String)>>,
    /// How its fetch goes, for those who wait on another's: None before it
    /// begins and once it is over.
    said: tokio::sync::watch::Sender<Option<UpdateProgress>>,
}

impl Default for FileFetch {
    fn default() -> FileFetch {
        FileFetch { got: OnceCell::new(), said: tokio::sync::watch::channel(None).0 }
    }
}

/// An app's feed file as last read: what it was, and what it held (none
/// when it was not a good feed of its channel).
#[derive(Clone, Debug)]
struct BundledFeed {
    modified: Option<std::time::SystemTime>,
    size: u64,
    feed: Option<WhatsNewFeed>,
}

/// The file `path` of a mirror on disk, whole. Refused: one that is not in
/// any of `roots` once every link and `..` on the way to it is followed, one
/// that is no regular file (a device or a pipe would never end), and one of
/// more than `most` bytes, of which no more than that is ever read.
fn read_in_mirror(roots: &[PathBuf], path: &Path, most: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let at = path.canonicalize().map_err(|err| err.to_string())?;
    if !roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| at.starts_with(root)) {
        return Err("outside the mirror `PILL_RELEASE_URL` names".into());
    }
    // Before it is opened: opening a pipe waits for its other end.
    if !std::fs::symlink_metadata(&at).map_err(|err| err.to_string())?.is_file() {
        return Err("not a file".into());
    }
    let file = std::fs::File::open(&at).map_err(|err| err.to_string())?;
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    let too_large = || format!("larger than {most} bytes");
    if size > most {
        return Err(too_large());
    }
    let mut read = Vec::with_capacity(size as usize);
    // One that grows meanwhile is no larger for it.
    file.take(most.saturating_add(1)).read_to_end(&mut read).map_err(|err| err.to_string())?;
    if read.len() as u64 > most {
        return Err(too_large());
    }
    Ok(read)
}

/// What hears a fetch's bytes: how many came, of how many when known.
type OnBytes<'a> = dyn Fn(u64, Option<u64>) + Sync + 'a;

impl Releases {
    pub fn new(data: &Path, running: &str) -> Releases {
        let base = std::env::var("PILL_RELEASE_URL").ok().map(|b| b.trim().trim_end_matches('/').to_owned()).filter(|b| !b.is_empty());
        let github = match std::env::var("PILL_RELEASE_GITHUB").ok().map(|g| g.trim().trim_end_matches('/').to_owned()) {
            Some(off) if off == "off" || off.is_empty() => None,
            Some(other) => Some(other),
            // A mirror of one's own has no GitHub fallback unless named.
            None if base.is_some() => None,
            None => Some(GITHUB_BASE.to_owned()),
        };
        let trust_path = data.join(pill_release::trust::TRUST_FILE);
        let trust = TrustState::load(&trust_path).unwrap_or_else(|err| {
            eprintln!("pill-hub: {}: {err}; starting from the pinned release root", trust_path.display());
            TrustState::pinned()
        });
        let releases = Releases {
            data: data.to_path_buf(),
            base: base.unwrap_or_else(|| DEFAULT_BASE.to_owned()),
            github,
            running: release_version(running),
            allow_http: std::env::var("PILL_RELEASE_ALLOW_HTTP").ok().as_deref() == Some("1"),
            user_agent: release_user_agent(crate::config::VERSION),
            trust: Mutex::new(trust),
            client: OnceCell::new(),
            files: Mutex::default(),
            fetches: Mutex::default(),
            last_check: Mutex::new(load_last_check(data)),
            held: Mutex::default(),
            latest: Mutex::default(),
            certified_read: Mutex::default(),
            feeds: Mutex::default(),
            bundled: Mutex::default(),
        };
        releases.load_feeds();
        releases
    }

    /// Reads plain http too, as a test's server on this computer speaks.
    #[cfg(test)]
    pub(crate) fn over_http(&mut self) {
        self.allow_http = true;
    }

    /// Looks on `base` alone (a `file://` mirror in a test), never GitHub.
    #[cfg(test)]
    pub(crate) fn on_mirror(&mut self, base: String) {
        self.base = base;
        self.github = None;
    }

    /// The GitHub Release fallback for `channel`: `stable`'s alone. GitHub's
    /// `latest` is the public release, never a Redpill build nor any other
    /// channel's.
    fn github_for(&self, channel: &str) -> Option<&str> {
        self.github.as_deref().filter(|_| channel == pill_release::keys::STABLE_CHANNEL)
    }

    fn feed_path(&self, channel: &str) -> PathBuf {
        self.data.join("releases").join(format!("whats-new-{channel}.json"))
    }

    /// The feeds kept on disk, verified again against the roots held now:
    /// one that no longer verifies is not shown.
    fn load_feeds(&self) {
        for channel in pill_release::keys::CHANNELS {
            let path = self.feed_path(channel);
            let (Ok(bytes), Ok(signature)) = (std::fs::read(&path), std::fs::read_to_string(sig_path(&path))) else { continue };
            match self.verify_feed(channel, &bytes, &signature) {
                Ok(feed) => {
                    self.feeds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(channel.to_string(), HeldFeed { feed, bytes });
                }
                Err(err) => eprintln!("pill-hub: the {channel} What's New kept here does not verify, so it is not shown: {err}"),
            }
        }
    }

    fn verify_feed(&self, channel: &str, bytes: &[u8], signature: &str) -> Result<WhatsNewFeed, pill_release::Error> {
        let trust = self.trust.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        trust.verify_whats_new(channel, bytes, &[signature.to_owned()])
    }

    fn dir(&self, version: &str) -> PathBuf {
        self.data.join("releases").join(format!("v{}", version.trim_start_matches('v')))
    }

    /// Fetches one URL: `https://`, `file://` only inside the mirror on disk
    /// this hub was given for a base ([`read_in_mirror`]; for a machine with
    /// no way out: a manifest from anywhere else never names a file here), or `http://` only when
    /// `PILL_RELEASE_ALLOW_HTTP=1` (a mirror on the local network). The
    /// signature makes the bytes trustworthy, not the transport.
    async fn fetch(&self, url: &str, most: u64, within: Duration) -> Result<Vec<u8>, String> {
        self.fetch_saying(url, most, within, None, &|_, _| {}).await
    }

    /// [`Releases::fetch`], telling `bytes` how many have come, and of how
    /// many: the length the answer said, else `expected` (a chunked answer
    /// says none): at the start, the end and between as [`DownloadThrottle`]
    /// lets it, never at every frame.
    async fn fetch_saying(&self, url: &str, most: u64, within: Duration, expected: Option<u64>, bytes: &OnBytes<'_>) -> Result<Vec<u8>, String> {
        let began = std::time::Instant::now();
        let mut throttle = DownloadThrottle::new();
        let mut say = |done: u64, total: Option<u64>| {
            if throttle.due(done, total, began.elapsed().as_millis() as pill_proto::Millis) {
                bytes(done, total);
            }
        };
        if let Some(path) = url.strip_prefix("file://") {
            if !self.base.starts_with("file://") {
                return Err(format!("{url}: a release is read from this machine's disk only where `PILL_RELEASE_URL` is a `file://` mirror"));
            }
            // Both are the owner's to name: the mirror, and what stands in
            // for GitHub beside it.
            let roots: Vec<PathBuf> = std::iter::once(self.base.as_str()).chain(self.github.as_deref()).filter_map(|root| root.strip_prefix("file://")).map(PathBuf::from).collect();
            let path = PathBuf::from(path);
            let read = tokio::task::spawn_blocking(move || read_in_mirror(&roots, &path, most)).await.map_err(|err| err.to_string()).and_then(|read| read).map_err(|err| format!("{url}: {err}"))?;
            say(read.len() as u64, Some(read.len() as u64));
            return Ok(read);
        }
        let plain = url.starts_with("http://");
        if plain && !self.allow_http {
            return Err(format!("{url}: releases are fetched over https"));
        }
        if !plain && !url.starts_with("https://") {
            return Err(format!("{url}: not an address releases are fetched from"));
        }
        let client = self.client.get_or_init(|| async { crate::decisions::https(&[]) }).await.as_ref().map_err(Clone::clone)?;
        let mut at = url.to_owned();
        for _ in 0..6 {
            let uri: hyper::Uri = at.parse().map_err(|err| format!("{at}: {err}"))?;
            let request = hyper::Request::get(uri).header("user-agent", self.user_agent.as_str()).body(Full::new(Bytes::new())).map_err(|err| err.to_string())?;
            let answer = tokio::time::timeout(within, client.request(request)).await.map_err(|_| format!("{at}: no answer in {}s", within.as_secs()))?.map_err(|err| format!("{at}: {err}"))?;
            let status = answer.status();
            if status.is_redirection() {
                let next = answer.headers().get("location").and_then(|l| l.to_str().ok()).ok_or(format!("{at}: a redirect with nowhere to go"))?;
                let next = if next.starts_with("http") { next.to_owned() } else { format!("{}{next}", origin_of(&at)) };
                // An https release is never sent on over plain http.
                if at.starts_with("https://") && !next.starts_with("https://") {
                    return Err(format!("{at}: redirected away from https"));
                }
                at = next;
                continue;
            }
            if !status.is_success() {
                return Err(format!("{at}: answered {status}"));
            }
            let said = answer.headers().get("content-length").and_then(|l| l.to_str().ok()).and_then(|l| l.parse::<u64>().ok());
            if said.is_some_and(|n| n > most) {
                return Err(format!("{at}: larger than {most} bytes"));
            }
            let length = said.or(expected);
            let mut body = answer.into_body();
            let mut out = Vec::new();
            say(0, length);
            while let Some(frame) = tokio::time::timeout(within, body.frame()).await.map_err(|_| format!("{at}: stalled"))? {
                let frame = frame.map_err(|err| format!("{at}: {err}"))?;
                if let Some(data) = frame.data_ref() {
                    out.extend_from_slice(data);
                    if out.len() as u64 > most {
                        return Err(format!("{at}: larger than {most} bytes"));
                    }
                    say(out.len() as u64, length);
                }
            }
            say(out.len() as u64, length);
            return Ok(out);
        }
        Err(format!("{url}: too many redirects"))
    }

    /// A manifest and its signature, from the mirror, else from GitHub.
    async fn fetch_signed(&self, mirror: &str, github: Option<String>) -> Result<(Vec<u8>, Vec<String>), String> {
        let mut errors = Vec::new();
        for url in std::iter::once(mirror.to_owned()).chain(github) {
            let got = async {
                let bytes = self.fetch(&url, SMALL_MOST, WITHIN).await?;
                let sig = self.fetch(&format!("{url}.sig"), SMALL_MOST, WITHIN).await?;
                Ok::<_, String>((bytes, vec![String::from_utf8_lossy(&sig).into_owned()]))
            }
            .await;
            match got {
                Ok(found) => return Ok(found),
                Err(err) => errors.push(err),
            }
        }
        Err(errors.join("; "))
    }

    fn verify(&self, bytes: &[u8], signatures: &[String], channel: &str, accept: bool) -> Result<Manifest, pill_release::Error> {
        let mut trust = self.trust.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = (crate::now_ms() / 1000) as u64;
        let manifest = trust.verify(bytes, signatures, &Check { channel, now, current: None, allow_downgrade: true })?;
        if accept {
            trust.accept(&manifest, bytes);
            if let Err(err) = trust.save(&self.data.join(pill_release::trust::TRUST_FILE)) {
                eprintln!("pill-hub: the release trust state was not kept: {err}");
            }
        }
        Ok(manifest)
    }

    fn keep(&self, release: &Release) {
        let manifest = &release.manifest;
        let dir = self.dir(&manifest.version);
        // A node build is re-signed (a hub-only release carries it, to
        // expire later): a copy kept never gives way to one of the same
        // version that expires sooner, and one expired (a rollout's old pin)
        // never overwrites what the disk keeps.
        {
            let held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if held.get(&manifest.version).is_some_and(|h| h.manifest.channel == manifest.channel && h.manifest.expires_at > manifest.expires_at) {
                return;
            }
        }
        if (crate::now_ms() / 1000) as u64 >= manifest.expires_at && dir.join("manifest.json").is_file() {
            return;
        }
        let _ = std::fs::create_dir_all(&dir);
        let _ = pill_release::trust::write_atomic(&dir.join("manifest.json"), &release.bytes);
        let _ = pill_release::trust::write_atomic(&dir.join("manifest.json.sig"), release.signatures.join("").as_bytes());
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(release.manifest.version.clone(), release.clone());
    }

    /// Looks for the newest release of `channel`. Answers it when it is
    /// newer than this hub.
    pub async fn check(&self, channel: &str) -> Result<Option<Release>, String> {
        let release = self.check_latest(channel).await?;
        Ok(self.newer_than_running(&release.manifest.version).then_some(release))
    }

    /// Whether `version` is newer than the release this hub runs.
    pub fn newer_than_running(&self, version: &str) -> bool {
        pill_release::Version::parse(version).ok() > pill_release::Version::parse(&self.running).ok()
    }

    /// Looks for the newest release of `channel` and answers it, verified,
    /// whether or not it is newer than this hub: a hub that runs it already
    /// still reads the node build it names (`node_version`) for machines
    /// behind it. It is kept, the trust state moves on to it, and it is
    /// [`Releases::held_latest`] after.
    pub async fn check_latest(&self, channel: &str) -> Result<Release, String> {
        let mirror = format!("{}/channels/{channel}.json", self.base);
        let github = self.github_for(channel).map(|g| format!("{g}/latest/download/manifest.json"));
        let manifest = async {
            let (bytes, signatures) = self.fetch_signed(&mirror, github).await?;
            let manifest = self.verify(&bytes, &signatures, channel, true).map_err(|err| format!("the release found does not verify: {err}"))?;
            let release = Release { manifest, bytes, signatures };
            self.keep(&release);
            self.latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(channel.to_owned(), release.clone());
            Ok(release)
        };
        // The feed beside it: a feed that fails never fails the check.
        let (result, ()) = tokio::join!(manifest, async {
            if let Err(err) = self.fetch_whats_new(channel).await {
                eprintln!("pill-hub: the {channel} What's New was not refreshed (the last good one is kept): {err}");
            }
        });
        let looked = LastCheck { at: crate::now_ms(), error: result.as_ref().err().cloned() };
        // Kept on disk as the manifest and the trust state are: a restart
        // never leaves a release kept with no word of when it was found.
        let path = self.data.join("releases").join(LAST_CHECK_FILE);
        let kept = serde_json::to_vec(&looked).map_err(|err| err.to_string()).and_then(|bytes| pill_release::trust::write_atomic(&path, &bytes).map_err(|err| err.to_string()));
        if let Err(err) = kept {
            eprintln!("pill-hub: {}: when the hub last looked was not kept: {err}", path.display());
        }
        *self.last_check.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((looked.at, looked.error));
        result
    }

    /// The newest release of `channel` the last good look found and
    /// verified, newer than this hub or not: never fetched. None before a
    /// look on `channel` got one.
    pub fn held_latest(&self, channel: &str) -> Option<Release> {
        self.latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(channel).filter(|held| held.manifest.channel == channel).cloned()
    }

    /// The node build a channel's release names (its `node_version`),
    /// verified: held, on the hub's disk, or fetched (`v<version>/` on the
    /// mirror, then GitHub for `stable`). Taken only when its caller holds a
    /// verified, current manifest of `channel` that names `version` as its
    /// `node_version` (a hub-only release jumping it, or the newest release
    /// when this hub runs it already): an older release than the newest
    /// seen, so never checked against the newest seq taken, and **nothing
    /// of the trust state changes**. Checked as a pinned one is (signed by
    /// `channel`'s root, of `channel`, of a root held), of exactly
    /// `version`, and not expired: a node checks the same expiry, and is
    /// never sent a manifest it would refuse. One held that expired since is
    /// looked for again: a newer release may carry it re-signed
    /// ([`Releases::named_node_release`]).
    pub async fn node_release(&self, version: &str, channel: &str) -> Result<Release, String> {
        self.node_release_via(version, None, channel).await
    }

    /// The node build `naming` (a verified release of `channel`) names, as
    /// [`Releases::node_release`] has it, but taken as it is only with more
    /// than [`NODE_BUILD_MARGIN_S`] left: held, on the disk, its own
    /// (`v<version>/manifest.json`), then where `naming` carries it
    /// (`v<naming>/node-manifest.json`: the build's manifest re-signed by the
    /// publisher, under a later seq, to expire no sooner than `naming`;
    /// `pill-release sign --node-manifest`). A build named so is never
    /// stranded by its own manifest's expiry while the release naming it is
    /// offered. With none roomy, the good one with the most time left.
    /// Releases published before carried none: the build's own manifest
    /// then, as before.
    pub async fn named_node_release(&self, naming: &Manifest, channel: &str) -> Result<Release, String> {
        self.node_release_via(&naming.node_version, Some(&naming.version), channel).await
    }

    async fn node_release_via(&self, version: &str, carrier: Option<&str>, channel: &str) -> Result<Release, String> {
        let version = version.trim_start_matches('v').to_owned();
        let now = (crate::now_ms() / 1000) as u64;
        let fits = |manifest: &Manifest| -> Result<(), String> {
            if manifest.version != version {
                return Err(format!("the manifest at v{version} is of {}", manifest.version));
            }
            if manifest.channel != channel {
                return Err(format!("v{version} is of {}, not {channel}", manifest.channel));
            }
            if now >= manifest.expires_at {
                return Err(format!("v{version} expired: it is no longer offered to machines"));
            }
            Ok(())
        };
        let check = |bytes: &[u8], signatures: &[String]| -> Result<Manifest, String> {
            let manifest = self
                .trust
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .verify_pinned(channel, bytes, signatures)
                .map_err(|err| format!("v{version} does not verify: {err}"))?;
            fits(&manifest)?;
            Ok(manifest)
        };
        // A copy of the build a release names with less than the margin
        // left is a last resort: a rollout ordering it could outlast it.
        let margin = if carrier.is_some() { NODE_BUILD_MARGIN_S } else { 0 };
        let roomy = |manifest: &Manifest| manifest.expires_at > now.saturating_add(margin);
        // The good copy with the most time left that had too little, kept
        // for the last.
        let mut spare: Option<Release> = None;
        let later = |spare: Option<Release>, found: Release| match spare {
            Some(spare) if spare.manifest.expires_at >= found.manifest.expires_at => Some(spare),
            _ => Some(found),
        };
        // Held, or kept on the disk, and with room left: taken. One that
        // expired since is looked for again, never the last word.
        let held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&version).filter(|held| held.manifest.channel == channel).cloned();
        if let Some(held) = held.filter(|held| fits(&held.manifest).is_ok()) {
            if roomy(&held.manifest) {
                return Ok(held);
            }
            spare = Some(held);
        }
        let dir = self.dir(&version);
        if let (Ok(bytes), Ok(sig)) = (std::fs::read(dir.join("manifest.json")), std::fs::read_to_string(dir.join("manifest.json.sig"))) {
            if let Ok(manifest) = check(&bytes, std::slice::from_ref(&sig)) {
                let release = Release { manifest, bytes, signatures: vec![sig] };
                if roomy(&release.manifest) {
                    self.keep(&release);
                    return Ok(release);
                }
                spare = later(spare, release);
            }
        }
        // Its own first, while it has room: the one a machine's own fetch of
        // that build checks against (`pill-node vm image install
        // --release`), which a later seq taken would refuse. Then the copy
        // the release naming it carries, re-signed to expire with it.
        let mut errors = Vec::new();
        let mut places = vec![(
            format!("{}/v{version}/manifest.json", self.base),
            self.github_for(channel).map(|g| format!("{g}/download/v{version}/manifest.json")),
            format!("v{version}'s own"),
        )];
        if let Some(carrier) = carrier.map(|c| c.trim_start_matches('v')).filter(|c| *c != version) {
            places.push((
                format!("{}/v{carrier}/{NODE_MANIFEST}", self.base),
                self.github_for(channel).map(|g| format!("{g}/download/v{carrier}/{NODE_MANIFEST}")),
                format!("carried by v{carrier}"),
            ));
        }
        for (mirror, github, what) in places {
            match self.fetch_signed(&mirror, github).await.and_then(|(bytes, signatures)| Ok((check(&bytes, &signatures)?, bytes, signatures))) {
                Ok((manifest, bytes, signatures)) => {
                    let release = Release { manifest, bytes, signatures };
                    if roomy(&release.manifest) {
                        self.keep(&release);
                        return Ok(release);
                    }
                    spare = later(spare, release);
                }
                Err(err) => errors.push((what, err)),
            }
        }
        // Good still, with too little room: better than none.
        if let Some(spare) = spare {
            self.keep(&spare);
            return Ok(spare);
        }
        // The one place's error alone when nothing was carried: as it always read.
        match errors.as_slice() {
            [(_, only)] => Err(only.clone()),
            all => Err(all.iter().map(|(what, err)| format!("{what}: {err}")).collect::<Vec<_>>().join("; ")),
        }
    }

    /// The node build `release` names, when it is a hub-only release (its
    /// manifest says it does not interrupt threads) whose `node_version` is
    /// older than it: that build's verified release ([`Releases::node_release`]).
    /// None for any other release, or when that build cannot be had: the
    /// caller then goes on with `release` itself.
    pub async fn resolve_node_release(&self, release: &Release, channel: &str) -> Option<Release> {
        let manifest = &release.manifest;
        if !manifest.names_older_node_build() {
            return None;
        }
        match self.named_node_release(manifest, channel).await {
            Ok(found) => Some(found),
            Err(err) => {
                eprintln!("pill-hub: the node build v{} that v{} names could not be had: {err}", manifest.node_version, manifest.version);
                None
            }
        }
    }

    /// The node build the release this hub runs certifies, when it is a
    /// hub-only release naming an older one (its `node_version`): a machine
    /// that runs that build (or newer) runs all of this release there is
    /// for it. Read from the manifest held (the newest the last look found,
    /// or one held of this version), else from the hub's disk
    /// (`releases/v<running>/`), checked against `channel`'s root
    /// ([`TrustState::verify_pinned`]); never fetched, and nothing of the
    /// trust state changes. None for any other release, or none held.
    pub fn certified_node_version(&self, channel: &str) -> Option<String> {
        let running = self.running.split('+').next().unwrap_or_default().to_owned();
        let same = |m: &Manifest| Version::parse(&m.version).ok().zip(Version::parse(&running).ok()).is_some_and(|(a, b)| a == b);
        let held = self.held_latest(channel).filter(|l| same(&l.manifest)).or_else(|| self.held_release(&running, channel));
        let manifest = match held {
            Some(held) => held.manifest,
            None => {
                // Read from the disk once per channel: found, it is held
                // after; not found (or not of this channel), never read again
                // at the next status read.
                if !self.certified_read.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(channel.to_owned()) {
                    return None;
                }
                self.stored_release(&running, channel)?.manifest
            }
        };
        (manifest.channel == channel && same(&manifest) && manifest.names_older_node_build()).then_some(manifest.node_version)
    }

    /// The verified release of a version of `channel`, held now or kept on
    /// the hub's disk (`releases/v<version>/`), checked against `channel`'s
    /// root ([`TrustState::verify_pinned`]), of that version and channel:
    /// never fetched, and nothing of the trust state changes. Held after.
    pub fn stored_release(&self, version: &str, channel: &str) -> Option<Release> {
        let version = version.trim_start_matches('v');
        if let Some(held) = self.held_release(version, channel) {
            return Some(held);
        }
        let dir = self.dir(version);
        let (bytes, sig) = (std::fs::read(dir.join("manifest.json")).ok()?, std::fs::read_to_string(dir.join("manifest.json.sig")).ok()?);
        let manifest = self.trust.lock().unwrap_or_else(std::sync::PoisonError::into_inner).verify_pinned(channel, &bytes, std::slice::from_ref(&sig)).ok()?;
        if manifest.version != version || manifest.channel != channel {
            return None;
        }
        let release = Release { manifest, bytes, signatures: vec![sig] };
        self.keep(&release);
        Some(release)
    }

    /// The verified release of a version of `channel`, if one is held now:
    /// never fetched.
    pub fn held_release(&self, version: &str, channel: &str) -> Option<Release> {
        let version = version.trim_start_matches('v');
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(version).filter(|held| held.manifest.channel == channel).cloned()
    }

    /// The verified release of a version: held, or fetched and verified.
    pub async fn release(&self, version: &str, channel: &str) -> Result<Release, String> {
        let version = version.trim_start_matches('v').to_owned();
        // Only one of `channel`'s: never a release held for another.
        if let Some(held) = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&version).filter(|held| held.manifest.channel == channel).cloned() {
            return Ok(held);
        }
        let dir = self.dir(&version);
        if let (Ok(bytes), Ok(sig)) = (std::fs::read(dir.join("manifest.json")), std::fs::read_to_string(dir.join("manifest.json.sig"))) {
            if let Ok(manifest) = self.verify(&bytes, std::slice::from_ref(&sig), channel, false) {
                if manifest.version == version && manifest.channel == channel {
                    let release = Release { manifest, bytes, signatures: vec![sig] };
                    self.keep(&release);
                    return Ok(release);
                }
            }
        }
        let mirror = format!("{}/v{version}/manifest.json", self.base);
        let github = self.github_for(channel).map(|g| format!("{g}/download/v{version}/manifest.json"));
        let (bytes, signatures) = self.fetch_signed(&mirror, github).await?;
        let manifest = self.verify(&bytes, &signatures, channel, true).map_err(|err| format!("v{version} does not verify: {err}"))?;
        if manifest.version != version {
            return Err(format!("the manifest at v{version} is of {}", manifest.version));
        }
        let release = Release { manifest, bytes, signatures };
        self.keep(&release);
        Ok(release)
    }

    /// The verified manifest of the hub's own release, `version` on
    /// `channel`: held, on the hub's disk, or fetched. Checked as a pinned
    /// one is ([`Releases::pinned`]): signed by `channel`'s root, of
    /// `channel`, of a root held, and of exactly `version`. Never refused
    /// for a newer manifest taken since, nor for having expired: the hub
    /// already runs this release, so neither is a downgrade or a replay.
    /// Nothing of the trust state is changed.
    pub async fn own_release(&self, version: &str, channel: &str) -> Result<Release, String> {
        let version = version.trim_start_matches('v').to_owned();
        if let Some(held) = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&version).filter(|held| held.manifest.channel == channel).cloned() {
            return Ok(held);
        }
        let check = |bytes: &[u8], signatures: &[String]| -> Result<Manifest, String> {
            let manifest = self
                .trust
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .verify_pinned(channel, bytes, signatures)
                .map_err(|err| format!("v{version} does not verify: {err}"))?;
            if manifest.version != version {
                return Err(format!("the manifest at v{version} is of {}", manifest.version));
            }
            Ok(manifest)
        };
        let dir = self.dir(&version);
        if let (Ok(bytes), Ok(sig)) = (std::fs::read(dir.join("manifest.json")), std::fs::read_to_string(dir.join("manifest.json.sig"))) {
            if let Ok(manifest) = check(&bytes, std::slice::from_ref(&sig)) {
                let release = Release { manifest, bytes, signatures: vec![sig] };
                self.keep(&release);
                return Ok(release);
            }
        }
        let mirror = format!("{}/v{version}/manifest.json", self.base);
        let github = self.github_for(channel).map(|g| format!("{g}/download/v{version}/manifest.json"));
        let (bytes, signatures) = self.fetch_signed(&mirror, github).await?;
        let manifest = check(&bytes, &signatures)?;
        let release = Release { manifest, bytes, signatures };
        self.keep(&release);
        Ok(release)
    }

    /// Fetches `channel`'s What's New feed and its signature from the
    /// mirror, verifies them by `channel`'s root, and keeps the feed when it
    /// is good and not older than the one held. On any failure the feed held
    /// stays as it was. Answers whether the feed held changed.
    pub async fn fetch_whats_new(&self, channel: &str) -> Result<bool, String> {
        pill_release::keys::pinned_root_for(channel).map_err(|err| err.to_string())?;
        let url = format!("{}/channels/{channel}-whats-new.json", self.base);
        let bytes = self.fetch(&url, SMALL_MOST, WITHIN).await?;
        let signature = String::from_utf8_lossy(&self.fetch(&format!("{url}.sig"), SMALL_MOST, WITHIN).await?).into_owned();
        self.take_whats_new(channel, bytes, signature)
    }

    /// [`Releases::fetch_whats_new`]'s check of the bytes fetched.
    fn take_whats_new(&self, channel: &str, bytes: Vec<u8>, signature: String) -> Result<bool, String> {
        // Two files behind a cache may be read from two publishes: this one
        // does not verify, and the last good one is kept.
        let feed = self.verify_feed(channel, &bytes, &signature).map_err(|err| format!("it does not verify: {err}"))?;
        // An older feed replayed (or a cache serving one): never taken over
        // a newer one.
        let replaces = |held: Option<&HeldFeed>| -> Result<bool, String> {
            let Some(held) = held else { return Ok(true) };
            if held.bytes == bytes {
                return Ok(false);
            }
            let (got, have) = (newest(&feed), newest(&held.feed));
            if got < have {
                let shown = |v: Option<Version>| v.map(|v| format!("v{v}")).unwrap_or_else(|| "no release".into());
                return Err(format!("its newest release is {}, older than {} held", shown(got), shown(have)));
            }
            Ok(true)
        };
        if !replaces(self.feeds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(channel))? {
            return Ok(false);
        }
        // Kept on disk without the lock held: a slow disk never holds up a
        // request for `/whats-new.json`.
        let path = self.feed_path(channel);
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&self.data));
        // The signature first: a feed is never left beside another's.
        pill_release::trust::write_atomic(&sig_path(&path), signature.as_bytes()).map_err(|err| format!("not kept: {err}"))?;
        pill_release::trust::write_atomic(&path, &bytes).map_err(|err| format!("not kept: {err}"))?;
        let mut feeds = self.feeds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Asked again now that it is kept: one taken meanwhile still wins
        // if it is newer.
        if !replaces(feeds.get(channel))? {
            return Ok(false);
        }
        feeds.insert(channel.to_owned(), HeldFeed { feed, bytes });
        Ok(true)
    }

    /// The app's feed of `channel` ([`bundled_whats_new`]), parsed again
    /// only when its file changed. A file that is not a good feed of its
    /// channel is said in the log once, then left out.
    fn bundled(&self, channel: &str, app: Option<&Path>) -> Option<WhatsNewFeed> {
        if !pill_release::keys::CHANNELS.contains(&channel) {
            return None;
        }
        let path = app?.join(format!("whats-new-{channel}.json"));
        let meta = std::fs::metadata(&path).ok()?;
        let (modified, size) = (meta.modified().ok(), meta.len());
        let mut cache = self.bundled.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(held) = cache.get(&path).filter(|held| held.modified == modified && held.size == size) {
            return held.feed.clone();
        }
        let feed = std::fs::read(&path).ok().and_then(|bytes| match WhatsNewFeed::parse_structural(&bytes) {
            Ok(feed) if feed.channel == channel => Some(feed),
            Ok(feed) => {
                eprintln!("pill-hub: the app's What's New for {channel} is of {}, so it is not shown", feed.channel);
                None
            }
            Err(err) => {
                eprintln!("pill-hub: the app's What's New for {channel} is not shown: {err}");
                None
            }
        });
        cache.insert(path, BundledFeed { modified, size, feed: feed.clone() });
        feed
    }

    /// What `/whats-new.json` answers for `channel`: the feed the app ships
    /// (`<app>/whats-new-<channel>.json`) and the verified one held, merged.
    pub fn whats_new(&self, channel: &str, app: Option<&Path>) -> WhatsNewResponse {
        let remote = self.feeds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(channel).map(|held| held.feed.clone());
        merge_whats_new(channel, &self.running, self.bundled(channel, app), remote)
    }

    /// A rollout's pinned release, checked again from the bytes it was
    /// pinned with: signed by the root held, of its channel, of its
    /// version, and the very bytes pinned (their SHA-256). Not refused for
    /// a newer manifest taken since, nor for having expired since: its
    /// rollout began while it was the newest and good.
    pub fn pinned(&self, version: &str, bytes: &[u8], signatures: &[String], sha256: &str, channel: &str) -> Result<Release, String> {
        use sha2::Digest;
        let version = version.trim_start_matches('v');
        if pill_release::trust::hex(&sha2::Sha256::digest(bytes)) != sha256 {
            return Err(format!("the manifest pinned for v{version} is not the one that was pinned"));
        }
        if let Some(held) = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(version).filter(|held| held.bytes == bytes && held.manifest.channel == channel) {
            return Ok(held.clone());
        }
        // Against the pinned channel's own root alone: a redpill pin by the
        // Redpill key, a stable one by the YubiKeys, never one for the other.
        let manifest = self
            .trust
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .verify_pinned(channel, bytes, signatures)
            .map_err(|err| format!("the manifest pinned for v{version} does not verify: {err}"))?;
        if manifest.version != version {
            return Err(format!("the manifest pinned for v{version} is of {}", manifest.version));
        }
        let release = Release { manifest, bytes: bytes.to_vec(), signatures: signatures.to_vec() };
        self.keep(&release);
        Ok(release)
    }

    /// A release file on the hub's disk, fetched once for every asker and
    /// checked against the manifest first.
    pub async fn artifact(&self, release: &Release, name: &str) -> Result<PathBuf, String> {
        self.artifact_saying(release, name, &|_| {}).await
    }

    /// [`Releases::artifact`], telling `progress` how its fetch goes: the
    /// bytes as they come (of the length the answer said, else the
    /// manifest's), then its check. One that waits on another's fetch hears
    /// where that is, from where it has come; one that finds the file on
    /// disk hears nothing.
    pub async fn artifact_saying(&self, release: &Release, name: &str, progress: &(dyn Fn(UpdateProgress) + Sync)) -> Result<PathBuf, String> {
        self.artifact_coded(release, name, progress).await.map_err(|(_, err)| err)
    }

    /// [`Releases::artifact_saying`], its failure with a code: `no_artifact`
    /// for a name the manifest does not list, `verify_failed` when bytes
    /// came from any address but did not check (never the network's
    /// fault), else `fetch_failed` (refused, cut, no answer, an error
    /// status, or not written to disk).
    pub async fn artifact_coded(&self, release: &Release, name: &str, progress: &(dyn Fn(UpdateProgress) + Sync)) -> Result<PathBuf, (FailureCode, String)> {
        let artifact = release.manifest.artifacts.iter().find(|a| a.name == name).cloned().ok_or((FailureCode::NoArtifact, format!("{name} is not in v{}", release.manifest.version)))?;
        let key = format!("{}/{name}", release.manifest.version);
        let file = self.files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key.clone()).or_default().clone();
        let mut heard = file.said.subscribe();
        // Where a fetch under way has come is heard at once.
        heard.mark_changed();
        // Whether this asker fetches it: then it is told directly, every
        // word, and not again by `said`.
        let mine = std::sync::atomic::AtomicBool::new(false);
        let told = |now: UpdateProgress| {
            file.said.send_replace(Some(now.clone()));
            progress(now);
        };
        let dir = self.dir(&release.manifest.version);
        let fetch = file
            .got
            .get_or_init(|| async {
                mine.store(true, std::sync::atomic::Ordering::Relaxed);
                // What a fetch cut short said last is no word of this one.
                file.said.send_replace(None);
                let path = dir.join(&artifact.name);
                if pill_release::verify_file(&path, &artifact).is_ok() {
                    return Ok(path);
                }
                let mut errors = Vec::new();
                let mut unchecked = false;
                for url in std::iter::once(artifact.url.clone()).chain(artifact.mirrors.iter().cloned()) {
                    *self.fetches.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(artifact.name.clone()).or_default() += 1;
                    let bytes = |done: u64, total: Option<u64>| told(UpdateProgress::downloading(done, total));
                    let fetched = self.fetch_saying(&url, artifact.size.min(ARTIFACT_MOST), ARTIFACT_WITHIN, Some(artifact.size), &bytes).await;
                    if fetched.is_ok() {
                        told(UpdateProgress::at(UpdateStage::Verifying));
                    }
                    match fetched {
                        Ok(bytes) => match pill_release::verify_bytes(&bytes, &artifact) {
                            Ok(()) => {
                                let _ = std::fs::create_dir_all(&dir);
                                return pill_release::trust::write_atomic(&path, &bytes).map(|()| path.clone()).map_err(|e| (FailureCode::FetchFailed, e.to_string()));
                            }
                            Err(err) => {
                                unchecked = true;
                                errors.push(format!("{url}: {err}"));
                            }
                        },
                        Err(err) => errors.push(err),
                    }
                }
                let code = if unchecked { FailureCode::VerifyFailed } else { FailureCode::FetchFailed };
                Err((code, format!("{name} could not be fetched: {}", errors.join("; "))))
            });
        tokio::pin!(fetch);
        let got = loop {
            tokio::select! {
                biased;
                got = &mut fetch => break got.clone(),
                Ok(()) = heard.changed() => {
                    let now = heard.borrow_and_update().clone();
                    if let Some(now) = now.filter(|_| !mine.load(std::sync::atomic::Ordering::Relaxed)) {
                        progress(now);
                    }
                }
            }
        };
        file.said.send_replace(None);
        // A failure is not kept: the next asker tries again.
        if got.is_err() {
            self.files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
        }
        got
    }

    /// A file of a held release, for the relay: only names a verified
    /// manifest lists, and only once the hub has it whole.
    pub fn held_file(&self, name: &str) -> Option<(PathBuf, pill_release::Artifact)> {
        let held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.values().find_map(|release| {
            let artifact = release.manifest.artifacts.iter().find(|a| a.name == name)?;
            let path = self.dir(&release.manifest.version).join(name);
            pill_release::verify_file(&path, artifact).ok().map(|()| (path, artifact.clone()))
        })
    }

    /// Whether a release file is on the hub's disk, by its name alone (its
    /// bytes are checked as it is asked for: [`Releases::artifact_coded`]).
    pub fn has_file(&self, version: &str, name: &str) -> bool {
        self.dir(version).join(name).is_file()
    }

    /// Lets go of the release files (never the manifests) of the versions
    /// between the one that runs and `newest`, downloaded ahead of an update
    /// that `newest` took the place of. Not those of `keep`. One wanted
    /// again is fetched again.
    pub fn drop_superseded(&self, newest: &str, keep: &[String]) {
        let (Ok(from), Ok(to)) = (Version::parse(&self.running), Version::parse(newest)) else { return };
        let kept: Vec<Version> = keep.iter().filter_map(|v| Version::parse(v).ok()).collect();
        let Ok(folders) = std::fs::read_dir(self.data.join("releases")) else { return };
        for folder in folders.flatten() {
            let name = folder.file_name();
            let Some(said) = name.to_str().and_then(|n| n.strip_prefix('v')) else { continue };
            let Ok(version) = Version::parse(said) else { continue };
            if version <= from || version >= to || kept.contains(&version) || !folder.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Some(manifest) = std::fs::read(folder.path().join("manifest.json")).ok().and_then(|b| Manifest::parse(&b).ok()) else { continue };
            for artifact in &manifest.artifacts {
                // A plain name of this folder alone, whatever the manifest says.
                if Path::new(&artifact.name).file_name().is_none_or(|n| n != artifact.name.as_str()) {
                    continue;
                }
                // Nor ever the manifest or its signature.
                if matches!(artifact.name.as_str(), "manifest.json" | "manifest.json.sig") {
                    continue;
                }
                let key = format!("{}/{}", manifest.version, artifact.name);
                self.files.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
                let _ = std::fs::remove_file(folder.path().join(&artifact.name));
            }
        }
    }

    /// How many times each release file was fetched from where it is published.
    pub fn fetches(&self) -> HashMap<String, u64> {
        self.fetches.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn last_check(&self) -> Option<(pill_proto::Millis, Option<String>)> {
        self.last_check.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

/// A build's version as releases compare it: the commit a build names
/// (`0.2.0-1a2b3c4d5e6f`, as `build.rs` appends `git rev-parse --short=12`)
/// is build metadata (`0.2.0+1a2b3c4d5e6f`), not a pre-release that would
/// sort below its own release. Only that form: a release's own
/// pre-release (`1.0.0-1234567`, `0.3.0-rc.1`) stays one.
pub fn release_version(built: &str) -> String {
    let built = built.trim().trim_start_matches('v');
    if let Some((core, tail)) = built.split_once('-') {
        let plain = core.split('.').count() == 3 && core.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let commit = tail.len() >= 12 && tail.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if plain && commit {
            return format!("{core}+{tail}");
        }
    }
    built.to_owned()
}

/// The `User-Agent` a hub sends where releases are published:
/// `pill-hub/<version>`, the release alone. Build metadata (`+…`) is
/// dropped, and so is a commit in the pre-release (12 or more hex digits,
/// either case, `git describe`'s `g` before them or not) with everything
/// after it, a `.dirty` behind it too. A
/// pre-release that names no such commit (`-dirty`, `-abc1234`) is kept as
/// it is: it cannot be told from a release's own. A version that is no
/// release's sends `pill-hub` alone. The hub passes it
/// [`crate::config::VERSION`], which names no commit; this is the second
/// safeguard.
pub fn release_user_agent(version: &str) -> String {
    let normal = release_version(version);
    let release = normal.split_once('+').map_or(normal.as_str(), |(release, _)| release).trim();
    // A commit left in a pre-release (`0.2.0-1a2b3c4d5e6f.dirty`,
    // `0.2.0-rc.1-1a2b3c4d5e6f`): it and all after it go.
    let release = match release.split_once('-') {
        Some((core, pre)) => match without_commit(pre) {
            "" => core.to_owned(),
            pre => format!("{core}-{pre}"),
        },
        None => release.to_owned(),
    };
    let token = !release.is_empty() && release.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if token && pill_release::Version::parse(&release).is_ok() {
        format!("pill-hub/{release}")
    } else {
        "pill-hub".to_owned()
    }
}

/// A pre-release up to the first commit it names, and the `.` or `-`
/// before it: `rc.1-1a2b3c4d5e6f.dirty` is `rc.1`.
fn without_commit(pre: &str) -> &str {
    let mut start: usize = 0;
    for part in pre.split(['.', '-']) {
        if looks_like_commit(part) {
            return &pre[..start.saturating_sub(1)];
        }
        start += part.len() + 1;
    }
    pre
}

/// A commit as `build.rs` names one (`--short=12`) or longer: 12 or more
/// hex digits, either case, `git describe`'s `g` before them or not.
fn looks_like_commit(part: &str) -> bool {
    let hex = part.strip_prefix('g').unwrap_or(part);
    hex.len() >= 12 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The last look kept on disk ([`LAST_CHECK_FILE`]), if any.
fn load_last_check(data: &Path) -> Option<(pill_proto::Millis, Option<String>)> {
    let bytes = std::fs::read(data.join("releases").join(LAST_CHECK_FILE)).ok()?;
    let kept: LastCheck = serde_json::from_slice(&bytes).ok()?;
    Some((kept.at, kept.error))
}

/// `<file>.sig`.
fn sig_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".sig");
    PathBuf::from(name)
}

/// A feed's newest release's version: none for an empty feed.
fn newest(feed: &WhatsNewFeed) -> Option<Version> {
    feed.releases.iter().filter_map(|r| Version::parse(&r.version).ok()).max()
}

/// The What's New the app ships for `channel`
/// (`<app>/whats-new-<channel>.json`), when there is one of a good shape
/// and of that channel.
pub fn bundled_whats_new(channel: &str, app: Option<&Path>) -> Option<WhatsNewFeed> {
    if !pill_release::keys::CHANNELS.contains(&channel) {
        return None;
    }
    let bytes = std::fs::read(app?.join(format!("whats-new-{channel}.json"))).ok()?;
    WhatsNewFeed::parse_structural(&bytes).ok().filter(|feed| feed.channel == channel)
}

/// The feed the app ships and the verified one fetched, as one: each
/// version once (the fetched one's when both list it), in its normal form
/// (`1.2.0`, never `v1.2.0+build`), newest first.
pub fn merge_whats_new(channel: &str, running: &str, bundled: Option<WhatsNewFeed>, remote: Option<WhatsNewFeed>) -> WhatsNewResponse {
    let mut by_version: Vec<(Version, WhatsNewRelease)> = Vec::new();
    for feed in [remote, bundled].into_iter().flatten().filter(|feed| feed.channel == channel) {
        for mut release in feed.releases {
            let Ok(version) = Version::parse(&release.version) else { continue };
            // The same release however written (`rc.01` is `rc.1`): as
            // versions order, not as their parts are spelled.
            if !by_version.iter().any(|(v, _)| v.cmp(&version) == std::cmp::Ordering::Equal) {
                release.version = version.to_string();
                by_version.push((version, release));
            }
        }
    }
    by_version.sort_by(|a, b| b.0.cmp(&a.0));
    let current_version = Version::parse(running).map(|v| v.to_string()).unwrap_or_else(|_| running.trim().trim_start_matches('v').to_owned());
    WhatsNewResponse { schema: WHATS_NEW_SCHEMA, channel: channel.to_owned(), current_version, releases: by_version.into_iter().map(|(_, r)| r).collect() }
}

fn origin_of(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    url[..scheme_end + host_end].to_owned()
}

/// `bytes` served to each asker over plain http, in `pieces` with a `gap`
/// between: its address, and the server's task.
#[cfg(test)]
pub(crate) async fn slow_file(bytes: Vec<u8>, pieces: usize, gap: Duration) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let body = bytes.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes()).await;
                for piece in body.chunks((body.len() / pieces).max(1)) {
                    if socket.write_all(piece).await.is_err() {
                        return;
                    }
                    let _ = socket.flush().await;
                    tokio::time::sleep(gap).await;
                }
            });
        }
    });
    (format!("http://127.0.0.1:{port}/file"), server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_named_by_its_commit_is_its_release() {
        assert_eq!(release_version("0.2.0-1a2b3c4d5e6f"), "0.2.0+1a2b3c4d5e6f");
        assert_eq!(release_version("0.2.0-0123456789ab0"), "0.2.0+0123456789ab0", "git may name more than 12");
        assert_eq!(release_version("v0.2.0"), "0.2.0");
        assert_eq!(release_version("0.3.0-rc.1"), "0.3.0-rc.1");
        let built = pill_release::Version::parse(&release_version("0.2.0-1a2b3c4d5e6f")).unwrap();
        assert!(built >= pill_release::Version::parse("0.2.0").unwrap());
    }

    #[test]
    fn the_release_user_agent_names_the_release_alone() {
        for (version, agent) in [
            ("0.2.0", "pill-hub/0.2.0"),
            ("v0.2.0", "pill-hub/0.2.0"),
            ("  0.2.0\n", "pill-hub/0.2.0"),
            ("0.2.0+77d269b5ae32", "pill-hub/0.2.0"),
            ("0.2.0+77d269b5ae32.dirty", "pill-hub/0.2.0"),
            ("0.2.0-1a2b3c4d5e6f", "pill-hub/0.2.0"),
            ("0.2.0-1a2b3c4d5e6f.dirty", "pill-hub/0.2.0"),
            ("0.1.1-redpill.2+84ecce2ba9ab", "pill-hub/0.1.1-redpill.2"),
            ("0.1.1-redpill.2", "pill-hub/0.1.1-redpill.2"),
            ("0.3.0-rc.1+abc123456789", "pill-hub/0.3.0-rc.1"),
            ("0.3.0-rc.1.84ecce2ba9ab", "pill-hub/0.3.0-rc.1"),
            ("1.0.0-1234567", "pill-hub/1.0.0-1234567"),
            // A commit in either case, after `g`, or after a pre-release.
            ("0.1.0-ABCDEF123456", "pill-hub/0.1.0"),
            ("0.1.0-1A2b3C4d5E6f", "pill-hub/0.1.0"),
            ("0.2.0-g1a2b3c4d5e6f", "pill-hub/0.2.0"),
            ("0.2.0-5-g1a2b3c4d5e6f", "pill-hub/0.2.0-5"),
            ("0.2.0-rc.1-1a2b3c4d5e6f", "pill-hub/0.2.0-rc.1"),
            ("0.2.0-rc.1-1a2b3c4d5e6f.dirty", "pill-hub/0.2.0-rc.1"),
            // What cannot be told from a release's own pre-release is kept:
            // the hub never passes it one (it passes `config::VERSION`).
            ("0.1.0-abc1234", "pill-hub/0.1.0-abc1234"),
            ("0.2.0-1a2b3c4d5e6", "pill-hub/0.2.0-1a2b3c4d5e6"),
            ("0.2.0-dirty", "pill-hub/0.2.0-dirty"),
            ("0.2.0-rc.1.dirty", "pill-hub/0.2.0-rc.1.dirty"),
            ("", "pill-hub"),
            ("   ", "pill-hub"),
            ("+77d269b5ae32", "pill-hub"),
            ("0.2.0\r\nx-instance: 42", "pill-hub"),
            ("0.2.0\u{0}", "pill-hub"),
            ("0.2.0-caf\u{e9}", "pill-hub"),
            ("my-laptop", "pill-hub"),
            ("0.2.0 (host-7)", "pill-hub"),
        ] {
            let got = release_user_agent(version);
            assert_eq!(got, agent, "{version:?}");
            assert!(hyper::header::HeaderValue::from_str(&got).is_ok(), "{got:?}");
        }
        // The hub sends the release it was built as, never the version it
        // runs (which may name the commit, or be anything
        // `PILL_APP_VERSION` says).
        let data = scratch("user-agent");
        let built = release_user_agent(crate::config::VERSION);
        assert!(built.starts_with("pill-hub/"), "{built}");
        for running in ["0.1.0-ABCDEF123456", "0.1.0-abc1234", "0.2.0-host-7", "0.4.0-1a2b3c4d5e6f"] {
            let releases = Releases::new(&data, running);
            assert_eq!(releases.user_agent, built, "{running}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test]
    async fn a_release_check_sends_the_release_user_agent_and_nothing_that_names_the_hub() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // (running, the User-Agent set on it if any, what is sent, commits never sent)
        let built = release_user_agent(crate::config::VERSION);
        let cases: [(&str, Option<String>, String, &[&str]); 2] = [
            ("0.2.0-1a2b3c4d5e6f", None, built.clone(), &["1a2b3c4d5e6f"]),
            ("0.1.0", Some(release_user_agent("0.1.1-redpill.2+84ecce2ba9ab")), "pill-hub/0.1.1-redpill.2".to_owned(), &["84ecce2ba9ab"]),
        ];
        for (running, set, agent, commits) in cases {
            let data = scratch("user-agent-http");
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let heads = Arc::new(Mutex::new(Vec::<String>::new()));
            let seen = heads.clone();
            let server = tokio::spawn(async move {
                loop {
                    let Ok((mut socket, _)) = listener.accept().await else { return };
                    let seen = seen.clone();
                    tokio::spawn(async move {
                        let mut head = Vec::new();
                        let mut buf = [0u8; 1024];
                        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                            match socket.read(&mut buf).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => head.extend_from_slice(&buf[..n]),
                            }
                        }
                        let head = String::from_utf8_lossy(&head).into_owned();
                        // The manifest moved, by a relative redirect: the
                        // request made again sends the same headers.
                        let answer: &[u8] = if head.starts_with("GET /channels/stable.json ") {
                            b"HTTP/1.1 302 Found\r\nlocation: /moved/stable.json\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        } else {
                            b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                        };
                        seen.lock().unwrap().push(head);
                        let _ = socket.write_all(answer).await;
                    });
                }
            });
            let mut releases = Releases::new(&data, running);
            if let Some(set) = set {
                releases.user_agent = set;
            }
            releases.base = format!("http://127.0.0.1:{port}");
            releases.github = None;
            releases.allow_http = true;
            let err = releases.check("stable").await.unwrap_err();
            assert!(err.contains("/moved/stable.json") && err.contains("404"), "{err}");
            server.abort();

            let heads = heads.lock().unwrap().clone();
            // The manifest, where it moved to, and the What's New feed.
            for asked in ["GET /channels/stable.json ", "GET /moved/stable.json ", "GET /channels/stable-whats-new.json "] {
                assert!(heads.iter().any(|h| h.starts_with(asked)), "{asked}: {heads:?}");
            }
            for head in &heads {
                let headers: Vec<(String, String)> = head
                    .split("\r\n")
                    .skip(1)
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        let (name, value) = line.split_once(':').unwrap();
                        (name.trim().to_ascii_lowercase(), value.trim().to_owned())
                    })
                    .collect();
                let names: Vec<&str> = headers.iter().map(|(name, _)| name.as_str()).collect();
                assert!(names.iter().all(|name| ["host", "user-agent"].contains(name)), "only host and user-agent: {head}");
                let agents: Vec<&str> = headers.iter().filter(|(name, _)| name == "user-agent").map(|(_, value)| value.as_str()).collect();
                assert_eq!(agents, [agent.as_str()], "{head}");
                for commit in commits {
                    assert!(!head.to_ascii_lowercase().contains(commit), "no commit: {head}");
                }
            }
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    #[test]
    fn a_releases_own_pre_release_stays_one() {
        // All hex, but shorter than the commit a build names.
        assert_eq!(release_version("1.0.0-1234567"), "1.0.0-1234567");
        assert_eq!(release_version("1.0.0-abcdef1"), "1.0.0-abcdef1");
        // A commit's length, but not of a plain release, or not hex.
        assert_eq!(release_version("1.0.0-rc.1-1a2b3c4d5e6f"), "1.0.0-rc.1-1a2b3c4d5e6f");
        assert_eq!(release_version("1.0.0-1A2B3C4D5E6F"), "1.0.0-1A2B3C4D5E6F");
        assert_eq!(release_version("1.0.0-1a2b3c4d5e6g"), "1.0.0-1a2b3c4d5e6g");
        let pre = pill_release::Version::parse(&release_version("1.0.0-1234567")).unwrap();
        assert!(pre < pill_release::Version::parse("1.0.0").unwrap());
    }

    /// A pinned manifest, checked again from its bytes with nothing held
    /// (a hub restarted mid-rollout, the mirror out of reach): against the
    /// pinned channel's root alone.
    #[test]
    fn a_pinned_manifest_is_checked_against_its_own_channels_root() {
        use pill_release::keys::test;
        use pill_release::manifest::{Artifact, ProtocolRange};
        use sha2::Digest;
        let data = std::env::temp_dir().join(format!("pill-hub-release-pinned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        test::seed_trust(&data).unwrap();
        let releases = Releases::new(&data, "0.1.0");
        let manifest = |channel: &str, version: &str| Manifest {
            schema: 1,
            channel: channel.into(),
            version: version.into(),
            manifest_seq: 3,
            published_at: 1,
            // Expired long ago: a pin is not refused for having expired since.
            expires_at: 2,
            root_version: 1,
            commit: String::new(),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            artifacts: vec![Artifact {
                name: format!("pill-v{version}-linux-x86_64.tar.gz"),
                os: "linux".into(),
                arch: "x86_64".into(),
                kind: "cli".into(),
                sha256: "00".repeat(32),
                size: 1,
                url: "https://releases.pill.dev/x".into(),
                mirrors: vec![],
            }],
        };
        let pin = |m: &Manifest, key: &str, channel: &str| {
            let bytes = m.render().into_bytes();
            let sig = pill_release::sshsig::sign_ed25519(&test::by_name(key).unwrap(), &bytes, pill_release::MANIFEST_NAMESPACE);
            let sha = pill_release::trust::hex(&sha2::Sha256::digest(&bytes));
            releases.pinned(&m.version, &bytes, &[sig], &sha, channel)
        };
        let red = manifest("redpill", "0.2.0-redpill.1");
        // The Redpill key: taken, with nothing held for it.
        assert!(releases.held.lock().unwrap().is_empty());
        let got = pin(&red, "redpill-primary", "redpill").unwrap();
        assert_eq!(got.manifest.version, "0.2.0-redpill.1");
        // A stable key on a redpill pin: refused (asked again, nothing held
        // for these bytes).
        releases.held.lock().unwrap().clear();
        let err = pin(&red, "primary", "redpill").unwrap_err();
        assert!(err.contains("does not name"), "{err}");
        // And the other way: the Redpill key never pins a stable release.
        let stable = manifest("stable", "0.2.0");
        let err = pin(&stable, "redpill-primary", "stable").unwrap_err();
        assert!(err.contains("does not name"), "{err}");
        pin(&stable, "primary", "stable").unwrap();
        // Held now, as stable's: never answered as a redpill pin.
        assert!(pin(&stable, "primary", "redpill").is_err(), "a held stable release is never a redpill pin");
        // Of another channel than the rollout's: refused.
        releases.held.lock().unwrap().clear();
        assert!(pin(&red, "redpill-primary", "stable").is_err());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A Redpill manifest of `version` (seq `seq`, expiring at `expires_at`)
    /// written into `mirror` under `v<version>/`, and as the channel's newest
    /// when `newest`.
    fn publish_redpill(mirror: &Path, version: &str, seq: u64, node_version: &str, expires_at: u64, newest: bool) {
        let (text, sig) = signed_redpill(version, seq, node_version, expires_at);
        let dir = mirror.join(format!("v{version}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), &text).unwrap();
        std::fs::write(dir.join("manifest.json.sig"), &sig).unwrap();
        if newest {
            std::fs::create_dir_all(mirror.join("channels")).unwrap();
            std::fs::write(mirror.join("channels/redpill.json"), &text).unwrap();
            std::fs::write(mirror.join("channels/redpill.json.sig"), &sig).unwrap();
        }
    }

    /// The node build `version` (seq `seq`) re-signed to expire at
    /// `expires_at`, carried in `carrier`'s folder as `pill-release publish`
    /// puts it.
    fn carry_redpill(mirror: &Path, carrier: &str, version: &str, seq: u64, expires_at: u64) {
        let (text, sig) = signed_redpill(version, seq, version, expires_at);
        let dir = mirror.join(format!("v{carrier}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(NODE_MANIFEST), &text).unwrap();
        std::fs::write(dir.join(format!("{NODE_MANIFEST}.sig")), &sig).unwrap();
    }

    /// A Redpill manifest's text and its signature by the test key.
    fn signed_redpill(version: &str, seq: u64, node_version: &str, expires_at: u64) -> (String, String) {
        let manifest = Manifest {
            schema: 1,
            channel: "redpill".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: 1,
            expires_at,
            root_version: 1,
            commit: String::new(),
            protocol_range: pill_release::manifest::ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: Some(false),
            node_version: node_version.into(),
            schema_version: 0,
            notes: String::new(),
            artifacts: vec![],
        };
        let text = manifest.render();
        let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::by_name("redpill-primary").unwrap(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
        (text, sig)
    }

    /// A stable release signed on a YubiKey in a browser (WebAuthn): fetched
    /// whole, taken, and read back from what the hub kept of it; not when
    /// its `.sig` is not as it was signed.
    #[tokio::test]
    async fn a_release_signed_in_a_browser_is_fetched_verified_and_kept() {
        use pill_release::keys::test;
        const SITE: &str = "release-sign.pill.dev";
        let data = scratch("webauthn");
        let mirror = data.join("mirror/channels");
        std::fs::create_dir_all(&mirror).unwrap();
        let mut root = test::root();
        root.test = false;
        root.keys = vec![pill_release::RootKey { id: "yubikey-ipad".into(), key: test::webauthn_line(&test::webauthn_primary(), SITE), require_uv: true }];
        let (text, _) = signed_redpill("0.2.0", 7, "", 4_000_000_000);
        let text = text.replace("\"channel\": \"redpill\"", "\"channel\": \"stable\"");
        let sig = pill_release::webauthn::sign_webauthn_for_tests(&test::webauthn_primary(), SITE, 5, text.as_bytes(), pill_release::MANIFEST_NAMESPACE, true).to_armored();
        let mut releases = Releases::new(&data, "0.1.0");
        releases.on_mirror(format!("file://{}", data.join("mirror").display()));
        *releases.trust.lock().unwrap() = TrustState::with_root(root);
        let url = format!("file://{}/stable.json", mirror.display());
        std::fs::write(mirror.join("stable.json"), &text).unwrap();
        for spoiled in [sig.replace('\n', "\r\n"), format!("{sig}x\n"), String::new()] {
            std::fs::write(mirror.join("stable.json.sig"), &spoiled).unwrap();
            let (bytes, signatures) = releases.fetch_signed(&url, None).await.unwrap();
            assert!(releases.verify(&bytes, &signatures, "stable", false).is_err(), "{spoiled}");
        }
        std::fs::write(mirror.join("stable.json.sig"), &sig).unwrap();
        let (bytes, signatures) = releases.fetch_signed(&url, None).await.unwrap();
        assert_eq!(signatures, std::slice::from_ref(&sig));
        let manifest = releases.verify(&bytes, &signatures, "stable", true).unwrap();
        assert_eq!((manifest.version.as_str(), manifest.manifest_seq), ("0.2.0", 7));
        releases.keep(&Release { manifest, bytes, signatures });
        let kept = releases.dir("0.2.0");
        let (bytes, sig) = (std::fs::read(kept.join("manifest.json")).unwrap(), std::fs::read_to_string(kept.join("manifest.json.sig")).unwrap());
        releases.verify(&bytes, &[sig], "stable", false).unwrap();
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The `.13` → `.15` incident: `.15` names `.14` as its node build. A hub
    /// that took `.15` (seq 16) refuses `.14` (seq 15) as a release to run,
    /// but has it as the node build `.15` names: verified, of its version and
    /// channel, unexpired, and without the trust state moving back or on.
    #[tokio::test]
    async fn the_node_build_a_newer_release_names_is_had_without_moving_the_trust_state() {
        let data = scratch("node-release");
        let mirror = data.join("mirror");
        let later = (crate::now_ms() / 1000) as u64 + 86_400;
        publish_redpill(&mirror, "0.1.1-redpill.14", 15, "0.1.1-redpill.14", later, false);
        publish_redpill(&mirror, "0.1.1-redpill.15", 16, "0.1.1-redpill.14", later, true);
        let mut releases = Releases::new(&data, "0.1.1-redpill.15");
        releases.on_mirror(format!("file://{}", mirror.display()));

        // The hub runs the newest: `check` offers nothing, `check_latest`
        // answers it all the same, and holds it.
        assert!(releases.check("redpill").await.unwrap().is_none());
        let latest = releases.check_latest("redpill").await.unwrap();
        assert_eq!((latest.manifest.version.as_str(), latest.manifest.node_version.as_str()), ("0.1.1-redpill.15", "0.1.1-redpill.14"));
        assert_eq!(releases.held_latest("redpill").unwrap().manifest.version, "0.1.1-redpill.15");
        assert!(releases.held_latest("stable").is_none(), "a channel's newest is its own");
        assert!(latest.manifest.names_older_node_build());
        let seen = || releases.trust.lock().unwrap().seen.get("redpill").map(|s| s.seq);
        assert_eq!(seen(), Some(16));
        // `.15` certifies `.14` as its node build; read again from the disk
        // by a hub started anew, never fetched, never of another channel.
        assert_eq!(releases.certified_node_version("redpill").as_deref(), Some("0.1.1-redpill.14"));
        assert_eq!(releases.certified_node_version("stable"), None);
        let restarted = Releases::new(&data, "0.1.1-redpill.15");
        assert_eq!(restarted.certified_node_version("redpill").as_deref(), Some("0.1.1-redpill.14"));
        assert_eq!(Releases::new(&data, "0.1.1-redpill.16").certified_node_version("redpill"), None, "no manifest held of the release it runs");
        // Kept on the disk, read without a fetch: of its version and channel alone.
        assert_eq!(restarted.stored_release("v0.1.1-redpill.15", "redpill").map(|r| r.manifest.manifest_seq), Some(16));
        assert!(restarted.stored_release("0.1.1-redpill.15", "stable").is_none());
        assert!(restarted.stored_release("0.1.1-redpill.9", "redpill").is_none());
        assert_eq!(seen(), Some(16));

        // As a release to run: older than the newest seq taken, refused.
        let err = releases.release("0.1.1-redpill.14", "redpill").await.unwrap_err();
        assert!(err.contains("does not verify"), "{err}");
        // As the node build `.15` names: had, and the trust state as it was.
        let node = releases.resolve_node_release(&latest, "redpill").await.expect("the node build");
        assert_eq!((node.manifest.version.as_str(), node.manifest.manifest_seq), ("0.1.1-redpill.14", 15));
        assert_eq!(seen(), Some(16), "never moved back");
        let kept = TrustState::load(&data.join(pill_release::trust::TRUST_FILE)).unwrap();
        assert_eq!(kept.seen.get("redpill").map(|s| s.seq), Some(16), "nor kept moved back");
        assert!(data.join("releases/v0.1.1-redpill.14/manifest.json").is_file(), "kept for the relay");
        // Read again from the disk by a hub started anew.
        let mut again = Releases::new(&data, "0.1.1-redpill.15");
        again.on_mirror(format!("file://{}", data.join("nowhere").display()));
        assert_eq!(again.node_release("v0.1.1-redpill.14", "redpill").await.unwrap().manifest.manifest_seq, 15);

        // Of another channel, of another version, or expired: refused.
        assert!(releases.node_release("0.1.1-redpill.14", "stable").await.is_err());
        let fresh = scratch("node-release-expired");
        let old = data.join("old-mirror");
        publish_redpill(&old, "0.1.1-redpill.14", 15, "0.1.1-redpill.14", 2, false);
        std::fs::create_dir_all(old.join("v0.1.1-redpill.13")).unwrap();
        std::fs::copy(old.join("v0.1.1-redpill.14/manifest.json"), old.join("v0.1.1-redpill.13/manifest.json")).unwrap();
        std::fs::copy(old.join("v0.1.1-redpill.14/manifest.json.sig"), old.join("v0.1.1-redpill.13/manifest.json.sig")).unwrap();
        let mut expired = Releases::new(&fresh, "0.1.1-redpill.15");
        expired.on_mirror(format!("file://{}", old.display()));
        let err = expired.node_release("0.1.1-redpill.14", "redpill").await.unwrap_err();
        assert!(err.contains("expired"), "{err}");
        let err = expired.node_release("0.1.1-redpill.13", "redpill").await.unwrap_err();
        assert!(err.contains("is of 0.1.1-redpill.14"), "{err}");
        // Held but expired since: never the last word. Looked for again (the
        // disk's copy, good still), and refused when none is good.
        releases.held.lock().unwrap().get_mut("0.1.1-redpill.14").unwrap().manifest.expires_at = 2;
        assert_eq!(releases.node_release("0.1.1-redpill.14", "redpill").await.unwrap().manifest.expires_at, later);
        assert_eq!(releases.held_release("0.1.1-redpill.14", "redpill").unwrap().manifest.expires_at, later, "the good one held again");
        let (text, sig) = signed_redpill("0.1.1-redpill.14", 15, "0.1.1-redpill.14", 2);
        expired.keep(&Release { manifest: Manifest::parse(text.as_bytes()).unwrap(), bytes: text.into_bytes(), signatures: vec![sig] });
        assert!(expired.node_release("0.1.1-redpill.14", "redpill").await.unwrap_err().contains("expired"));

        // A release that interrupts threads, or names itself: none to resolve.
        let mut own = latest.clone();
        own.manifest.node_version = own.manifest.version.clone();
        assert!(releases.resolve_node_release(&own, "redpill").await.is_none());
        let mut interrupting = latest.clone();
        interrupting.manifest.interrupts_threads = Some(true);
        assert!(!interrupting.manifest.names_older_node_build());
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&fresh);
    }

    /// The build a hub-only release names, its own manifest expired, is
    /// still had while the release is offered: the release carries it
    /// re-signed (`v<release>/node-manifest.json`), looked for first. With
    /// none carried (a release from before), its own, refused expired.
    #[tokio::test]
    async fn the_node_build_a_release_carries_outlives_its_own_manifest() {
        let data = scratch("node-release-carried");
        let mirror = data.join("mirror");
        let later = (crate::now_ms() / 1000) as u64 + 86_400;
        // `.14`'s own manifest expired; `.15` names it and carries it, good
        // until `.15` expires. `.16` names it too, carrying nothing.
        publish_redpill(&mirror, "0.1.1-redpill.14", 15, "0.1.1-redpill.14", 2, false);
        publish_redpill(&mirror, "0.1.1-redpill.16", 19, "0.1.1-redpill.14", later, false);
        publish_redpill(&mirror, "0.1.1-redpill.15", 17, "0.1.1-redpill.14", later, true);
        carry_redpill(&mirror, "0.1.1-redpill.15", "0.1.1-redpill.14", 16, later);
        let mut releases = Releases::new(&data, "0.1.1-redpill.15");
        releases.on_mirror(format!("file://{}", mirror.display()));
        let latest = releases.check_latest("redpill").await.unwrap();
        let seen = || releases.trust.lock().unwrap().seen.get("redpill").map(|s| s.seq);
        assert_eq!(seen(), Some(17));

        // Its own alone: expired, refused.
        let err = releases.node_release("0.1.1-redpill.14", "redpill").await.unwrap_err();
        assert!(err.contains("expired"), "{err}");
        // As `.15` names it: the carried one, under its own seq between the
        // copy's and the release's, the trust state as it was.
        let node = releases.resolve_node_release(&latest, "redpill").await.expect("the carried build");
        assert_eq!((node.manifest.version.as_str(), node.manifest.manifest_seq, node.manifest.expires_at), ("0.1.1-redpill.14", 16, later));
        assert_eq!(seen(), Some(17), "never moved");
        // Kept: a hub started anew has it from its disk, with no mirror.
        let mut again = Releases::new(&data, "0.1.1-redpill.15");
        again.on_mirror(format!("file://{}", data.join("nowhere").display()));
        assert_eq!(again.node_release("0.1.1-redpill.14", "redpill").await.unwrap().manifest.expires_at, later);

        // A release that carries none (published before) falls back to the
        // build's own: expired, and both places are said.
        let fresh = scratch("node-release-uncarried");
        let mut other = Releases::new(&fresh, "0.1.1-redpill.16");
        other.on_mirror(format!("file://{}", mirror.display()));
        let (text, _) = signed_redpill("0.1.1-redpill.16", 19, "0.1.1-redpill.14", later);
        let err = other.named_node_release(&Manifest::parse(text.as_bytes()).unwrap(), "redpill").await.unwrap_err();
        assert!(err.contains("carried by v0.1.1-redpill.16") && err.contains("expired"), "{err}");
        // A carried copy of another build than the one named: refused.
        carry_redpill(&mirror, "0.1.1-redpill.16", "0.1.1-redpill.13", 14, later);
        let err = other.named_node_release(&Manifest::parse(text.as_bytes()).unwrap(), "redpill").await.unwrap_err();
        assert!(err.contains("is of 0.1.1-redpill.13"), "{err}");
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&fresh);
    }

    /// The build a release names is its own manifest while that has more
    /// than [`NODE_BUILD_MARGIN_S`] left (what a machine's own fetch of the
    /// build checks against), the copy the release carries once it has
    /// less, and the copy with less still when none other is had. An old
    /// pin of it, checked again, never overwrites the copy kept.
    #[tokio::test]
    async fn a_named_node_build_is_its_own_while_it_has_room_then_the_carried_copy() {
        let now = (crate::now_ms() / 1000) as u64;
        let (roomy, tight, later) = (now + 2 * NODE_BUILD_MARGIN_S, now + NODE_BUILD_MARGIN_S / 2, now + 20 * 86_400);
        let naming = |carrier: &str| Manifest::parse(signed_redpill(carrier, 19, "0.1.1-redpill.14", later).0.as_bytes()).unwrap();

        // Room left: its own, though a copy is carried.
        let data = scratch("node-release-room");
        let mirror = data.join("mirror");
        publish_redpill(&mirror, "0.1.1-redpill.14", 15, "0.1.1-redpill.14", roomy, false);
        carry_redpill(&mirror, "0.1.1-redpill.15", "0.1.1-redpill.14", 16, later);
        let mut releases = Releases::new(&data, "0.1.1-redpill.15");
        releases.on_mirror(format!("file://{}", mirror.display()));
        assert_eq!(releases.named_node_release(&naming("0.1.1-redpill.15"), "redpill").await.unwrap().manifest.manifest_seq, 15);

        // Less than the margin left: the carried copy, kept in its place.
        publish_redpill(&mirror, "0.1.1-redpill.14", 15, "0.1.1-redpill.14", tight, false);
        let mut releases = Releases::new(&scratch("node-release-tight"), "0.1.1-redpill.15");
        releases.on_mirror(format!("file://{}", mirror.display()));
        // As a build alone (no release naming it), its own, good still.
        assert_eq!(releases.node_release("0.1.1-redpill.14", "redpill").await.unwrap().manifest.expires_at, tight);
        let carried = releases.named_node_release(&naming("0.1.1-redpill.15"), "redpill").await.unwrap();
        assert_eq!((carried.manifest.manifest_seq, carried.manifest.expires_at), (16, later));
        assert_eq!(releases.held_release("0.1.1-redpill.14", "redpill").unwrap().manifest.manifest_seq, 16, "the copy held");
        let on_disk = |r: &Releases| Manifest::parse(&std::fs::read(r.dir("0.1.1-redpill.14").join("manifest.json")).unwrap()).unwrap().manifest_seq;
        assert_eq!(on_disk(&releases), 16, "and kept");
        // A release that carries none: its own, with too little room, rather than nothing.
        let none = releases.named_node_release(&naming("0.1.1-redpill.16"), "redpill").await.unwrap();
        assert_eq!(none.manifest.manifest_seq, 16, "the copy held has the most time left");
        let mut bare = Releases::new(&scratch("node-release-bare"), "0.1.1-redpill.16");
        bare.on_mirror(format!("file://{}", mirror.display()));
        assert_eq!(bare.named_node_release(&naming("0.1.1-redpill.16"), "redpill").await.unwrap().manifest.expires_at, tight);

        // An old pin of the build, expired, or with less time left, checked
        // again as a rollout does: answered, never kept over the copy held.
        use sha2::Digest;
        for expires_at in [2, tight] {
            let (text, sig) = signed_redpill("0.1.1-redpill.14", 15, "0.1.1-redpill.14", expires_at);
            let sha = pill_release::trust::hex(&sha2::Sha256::digest(text.as_bytes()));
            let pinned = releases.pinned("0.1.1-redpill.14", text.as_bytes(), &[sig], &sha, "redpill").unwrap();
            assert_eq!(pinned.manifest.expires_at, expires_at);
            assert_eq!(releases.held_release("0.1.1-redpill.14", "redpill").unwrap().manifest.manifest_seq, 16);
            assert_eq!(on_disk(&releases), 16);
        }
        // Nor, expired, over what the disk keeps for a hub started anew.
        let restarted = Releases::new(&releases.data, "0.1.1-redpill.15");
        let (text, sig) = signed_redpill("0.1.1-redpill.14", 15, "0.1.1-redpill.14", 2);
        let sha = pill_release::trust::hex(&sha2::Sha256::digest(text.as_bytes()));
        restarted.pinned("0.1.1-redpill.14", text.as_bytes(), &[sig], &sha, "redpill").unwrap();
        assert_eq!(on_disk(&restarted), 16);
        assert_eq!(restarted.stored_release("0.1.1-redpill.14", "redpill").unwrap().manifest.manifest_seq, 16);
        for dir in [&data, &releases.data, &bare.data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The record orders `member.whats_new_seen` by `pill_proto`'s reading
    /// of a release version, the release crate by its own: the same rules.
    #[test]
    fn the_record_and_the_release_crate_read_versions_alike() {
        use pill_proto::release_version::ReleaseVersion;
        let all = [
            "1.2.3", "v1.2.3", " 1.2.3 ", "1.2.3-rc.1", "1.2.3-rc.10", "1.2.3-rc.2", "1.2.3-alpha", "1.2.3-alpha.1", "1.2.3+build.5", "1.7.0-redpill.6",
            "1.7.0-redpill.10", "1.7.0", "0.2.0+1a2b3c4d5e6f", "1.0.0-1234567", "1.2.3-x-y.7", "", "v", "1", "1.2", "1..2", "9_9", "1.2.3-", "1.2.3-<b>",
            "1.2.3+", "+1.2.3", "1.2.3.4", "vv1.2.3", "1.6 .0", "1.2.3-a..b", "99999999999999999999.0.0", "1.0.0-rc.01", "1.0.0-01", "1.0.0-0",
            "1.0.0-rc.0", "1.0.0-0a", "1.2.3+001",
        ];
        for a in all {
            let (p, r) = (ReleaseVersion::parse(a), pill_release::Version::parse(a));
            assert_eq!(p.is_ok(), r.is_ok(), "{a:?}");
            if let (Ok(p), Ok(r)) = (&p, &r) {
                assert_eq!(p.to_string(), r.to_string(), "{a:?}");
                for b in all {
                    if let (Ok(pb), Ok(rb)) = (ReleaseVersion::parse(b), pill_release::Version::parse(b)) {
                        assert_eq!(p.cmp(&pb), r.cmp(&rb), "{a:?} vs {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_relative_redirect_keeps_its_origin() {
        assert_eq!(origin_of("https://releases.pill.dev/channels/stable.json"), "https://releases.pill.dev");
        assert_eq!(origin_of("http://127.0.0.1:9/x"), "http://127.0.0.1:9");
    }

    /// A release of `version` holding one file, `bytes`, fetched from `url`.
    fn release_of_file(version: &str, name: &str, bytes: &[u8], url: String) -> Release {
        use sha2::{Digest, Sha256};
        let artifact = pill_release::Artifact {
            name: name.to_owned(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: pill_release::trust::hex(&Sha256::digest(bytes)),
            size: bytes.len() as u64,
            url,
            mirrors: Vec::new(),
        };
        let manifest = Manifest {
            schema: pill_release::manifest::MANIFEST_SCHEMA,
            channel: "stable".into(),
            version: version.into(),
            manifest_seq: 1,
            published_at: 1,
            expires_at: u64::MAX,
            root_version: 1,
            commit: String::new(),
            protocol_range: pill_release::ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.0.0".into(),
            min_native_version: None,
            schema_version: 0,
            notes: String::new(),
            interrupts_threads: None,
            node_version: String::new(),
            artifacts: vec![artifact],
        };
        Release { manifest, bytes: Vec::new(), signatures: Vec::new() }
    }

    fn downloads(said: &[UpdateProgress]) -> Vec<(u64, Option<u64>)> {
        said.iter().filter(|p| p.stage == Some(UpdateStage::Downloading)).map(|p| (p.bytes_done.unwrap(), p.bytes_total)).collect()
    }

    /// The hub's own fetch of a release file says its bytes as they come,
    /// rising to the file's size, then its check; a chunked answer that
    /// says no length is measured against the manifest's size, still in 5%
    /// steps with its end said; a file the hub holds already says nothing.
    #[tokio::test]
    async fn the_hubs_fetch_of_a_release_file_says_its_bytes_then_its_check_and_nothing_once_held() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let bytes: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        let size = bytes.len() as u64;
        let name = "pill-v0.9.0-linux-x86_64.tar.gz";

        // From a file:// mirror: read whole, said at its end, then checked.
        let data = scratch("artifact-saying-file");
        let mirror = data.join("mirror");
        std::fs::create_dir_all(&mirror).unwrap();
        std::fs::write(mirror.join(name), &bytes).unwrap();
        let release = release_of_file("0.9.0", name, &bytes, format!("file://{}", mirror.join(name).display()));
        let mut releases = Releases::new(&data, "0.1.0");
        releases.on_mirror(format!("file://{}", mirror.display()));
        let said = Mutex::new(Vec::new());
        let path = releases.artifact_saying(&release, name, &|p| said.lock().unwrap().push(p)).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let first = said.into_inner().unwrap();
        assert_eq!(downloads(&first), [(size, Some(size))], "{first:?}");
        assert_eq!(first.last(), Some(&UpdateProgress::at(UpdateStage::Verifying)), "{first:?}");

        // Asked again, of the same hub or of one started anew on the same
        // folder: held, checked on disk, nothing said.
        let again = Mutex::new(Vec::new());
        releases.artifact_saying(&release, name, &|p| again.lock().unwrap().push(p)).await.unwrap();
        let restarted = Releases::new(&data, "0.1.0");
        restarted.artifact_saying(&release, name, &|p| again.lock().unwrap().push(p)).await.unwrap();
        assert!(again.lock().unwrap().is_empty(), "{:?}", again.lock().unwrap());
        let _ = std::fs::remove_dir_all(&data);

        // Over http, chunked by a close of the line: no Content-Length.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = bytes.clone();
        let server = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n").await;
            for piece in body.chunks(body.len() / 20) {
                let _ = socket.write_all(piece).await;
                let _ = socket.flush().await;
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            let _ = socket.shutdown().await;
        });
        let data = scratch("artifact-saying-http");
        let release = release_of_file("0.9.0", name, &bytes, format!("http://127.0.0.1:{port}/{name}"));
        let mut releases = Releases::new(&data, "0.1.0");
        releases.allow_http = true;
        let said = Mutex::new(Vec::new());
        let path = releases.artifact_saying(&release, name, &|p| said.lock().unwrap().push(p)).await.unwrap();
        server.abort();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let said = said.into_inner().unwrap();
        let got = downloads(&said);
        assert_eq!(got.first(), Some(&(0, Some(size))), "{said:?}");
        assert_eq!(got.last(), Some(&(size, Some(size))), "the end is said: {said:?}");
        assert!(got.windows(2).all(|w| w[0].0 < w[1].0), "strictly rising: {got:?}");
        assert!(got.iter().all(|(_, total)| *total == Some(size)), "measured against the manifest's size: {got:?}");
        assert!(got.len() >= 5, "5% steps though no length was said: {got:?}");
        assert!(got.len() <= 24, "throttled: {got:?}");
        assert_eq!(said.last(), Some(&UpdateProgress::at(UpdateStage::Verifying)), "{said:?}");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// One who asks for a file another is fetching hears that fetch: where it
    /// has come at once, then its bytes to the end. The fetch cut short, the
    /// one who waits takes it over and still hears it.
    #[tokio::test]
    async fn one_who_waits_on_anothers_fetch_hears_it_and_takes_it_over_if_it_is_cut_short() {
        for cut in [false, true] {
            let bytes: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
            let size = bytes.len() as u64;
            let name = "pill-v0.9.0-linux-x86_64.tar.gz";
            let (url, server) = slow_file(bytes.clone(), 20, Duration::from_millis(20)).await;
            let data = scratch(if cut { "joined-cut" } else { "joined" });
            let release = release_of_file("0.9.0", name, &bytes, url);
            let mut releases = Releases::new(&data, "0.1.0");
            releases.over_http();
            let releases = Arc::new(releases);
            let halfway = Arc::new(tokio::sync::Notify::new());
            let first = {
                let (releases, release, halfway) = (releases.clone(), release.clone(), halfway.clone());
                tokio::spawn(async move {
                    let said = |p: UpdateProgress| {
                        if p.bytes_done.is_some_and(|done| done >= size / 4) {
                            halfway.notify_one();
                        }
                    };
                    releases.artifact_saying(&release, name, &said).await
                })
            };
            halfway.notified().await;
            let said = Mutex::new(Vec::new());
            let hear = |p: UpdateProgress| {
                said.lock().unwrap().push(p);
                if cut {
                    first.abort();
                }
            };
            let path = releases.artifact_saying(&release, name, &hear).await.unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            let said = said.into_inner().unwrap();
            let got = downloads(&said);
            assert!(got.first().is_some_and(|(done, total)| *done >= size / 4 && *total == Some(size)), "heard at once, from where it had come: {got:?}");
            assert!(got.len() >= 3, "and on: {got:?}");
            if cut {
                assert_eq!(got.last(), Some(&(size, Some(size))), "its own fetch, to the end: {got:?}");
                assert_eq!(releases.fetches()[name], 2);
            } else {
                assert!(got.windows(2).all(|w| w[0].0 < w[1].0), "rising: {got:?}");
                assert_eq!(releases.fetches()[name], 1, "one fetch for both");
                assert!(first.await.unwrap().is_ok());
            }
            server.abort();
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    /// L-6: only a hub given a mirror on disk reads a release from it: a
    /// manifest from anywhere else that names a file of this machine is told
    /// no, whatever the file holds.
    #[tokio::test]
    async fn a_file_of_this_machine_is_read_only_for_a_mirror_on_disk() {
        let data = scratch("file-refused");
        let name = "pill-v0.9.0-linux-x86_64.tar.gz";
        std::fs::write(data.join(name), b"the real release").unwrap();
        let url = format!("file://{}", data.join(name).display());
        let release = release_of_file("0.9.0", name, b"the real release", url.clone());
        let mut releases = Releases::new(&data, "0.1.0");
        for base in ["https://releases.example.com", "http://127.0.0.1:9"] {
            releases.on_mirror(base.into());
            assert!(releases.fetch(&url, SMALL_MOST, WITHIN).await.unwrap_err().contains("`file://` mirror"), "{base}");
            let (code, err) = releases.artifact_coded(&release, name, &|_| {}).await.unwrap_err();
            assert_eq!(code, FailureCode::FetchFailed, "{err}");
        }
        releases.on_mirror(format!("file://{}", data.display()));
        assert_eq!(releases.fetch(&url, SMALL_MOST, WITHIN).await.unwrap(), b"the real release");
    }

    /// Blind audit P2-4: of a mirror on disk, only a regular file really
    /// inside it is read, and no more of one than was asked for.
    #[tokio::test]
    async fn a_mirror_on_disk_is_read_no_further_than_its_folder_and_the_size_asked() {
        let data = scratch("mirror-bounds");
        let mirror = data.join("mirror");
        std::fs::create_dir_all(mirror.join("channels")).unwrap();
        std::fs::write(mirror.join("channels/stable.json"), b"12345").unwrap();
        std::fs::write(data.join("theirs"), b"theirs").unwrap();
        // One whose name only begins as the mirror's does.
        std::fs::create_dir_all(data.join("mirror-other")).unwrap();
        std::fs::write(data.join("mirror-other/x"), b"other").unwrap();
        let mut releases = Releases::new(&data, "0.1.0");
        releases.on_mirror(format!("file://{}", mirror.display()));
        let url = |path: &str| format!("file://{}/{path}", mirror.display());
        let fetch = |url: String, most: u64| {
            let releases = &releases;
            async move { releases.fetch(&url, most, WITHIN).await }
        };
        assert_eq!(fetch(url("channels/stable.json"), 5).await.unwrap(), b"12345", "just the size asked");
        assert_eq!(fetch(url("channels/../channels/stable.json"), 5).await.unwrap(), b"12345");
        assert!(fetch(url("channels/stable.json"), 4).await.unwrap_err().contains("larger than 4 bytes"));
        for outside in [url("../theirs"), url("channels/../../theirs"), format!("file://{}", data.join("theirs").display()), format!("file://{}", data.join("mirror-other/x").display())] {
            assert!(fetch(outside.clone(), 100).await.unwrap_err().contains("outside the mirror"), "{outside}");
        }
        assert!(fetch(url("channels"), 100).await.unwrap_err().contains("not a file"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(data.join("theirs"), mirror.join("out")).unwrap();
            symlink(&data, mirror.join("up")).unwrap();
            symlink("channels/stable.json", mirror.join("in")).unwrap();
            for outside in ["out", "up/theirs"] {
                assert!(fetch(url(outside), 100).await.unwrap_err().contains("outside the mirror"), "{outside}");
            }
            assert_eq!(fetch(url("in"), 5).await.unwrap(), b"12345", "a link that stays inside");
            // The mirror itself named through a link.
            symlink(&mirror, data.join("linked")).unwrap();
            let mut linked = Releases::new(&data, "0.1.0");
            linked.on_mirror(format!("file://{}", data.join("linked").display()));
            assert_eq!(linked.fetch(&format!("file://{}/channels/stable.json", data.join("linked").display()), 5, WITHIN).await.unwrap(), b"12345");
            // What would never end is not opened.
            assert!(std::process::Command::new("mkfifo").arg(mirror.join("pipe")).status().unwrap().success());
            let pipe = tokio::time::timeout(Duration::from_secs(10), fetch(url("pipe"), 100)).await.expect("not waited on");
            assert!(pipe.unwrap_err().contains("not a file"));
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The hub's own fetch says why it failed, so its rollout tries again
    /// only what the network may cure: no answer is `fetch_failed`; bytes
    /// that came but did not check are `verify_failed`, even when another
    /// address gave no answer; a name the manifest lacks is `no_artifact`.
    /// A failure is not kept: the next ask fetches again.
    #[tokio::test]
    async fn the_hubs_fetch_of_a_release_file_says_whether_the_network_or_the_bytes_failed() {
        let bytes = b"the real release".to_vec();
        let name = "pill-v0.9.0-linux-x86_64.tar.gz";
        let data = scratch("artifact-coded");
        let mirror = data.join("mirror");
        std::fs::create_dir_all(&mirror).unwrap();
        let at = mirror.join(name);
        let mut releases = Releases::new(&data, "0.1.0");
        releases.on_mirror(format!("file://{}", mirror.display()));

        // Nothing there yet (no answer): fetch_failed.
        let release = release_of_file("0.9.0", name, &bytes, format!("file://{}", at.display()));
        let (code, err) = releases.artifact_coded(&release, name, &|_| {}).await.unwrap_err();
        assert_eq!(code, FailureCode::FetchFailed, "{err}");
        assert_eq!(releases.artifact_saying(&release, name, &|_| {}).await.unwrap_err(), err, "the words are the same as before");

        // Other bytes than the manifest's: verify_failed, the first address
        // giving no answer or not.
        std::fs::write(mirror.join("other"), b"something else").unwrap();
        let mut tampered = release_of_file("0.9.0", name, &bytes, format!("file://{}", mirror.join("other").display()));
        let (code, err) = releases.artifact_coded(&tampered, name, &|_| {}).await.unwrap_err();
        assert_eq!(code, FailureCode::VerifyFailed, "{err}");
        tampered.manifest.artifacts[0].url = format!("file://{}", at.display());
        tampered.manifest.artifacts[0].mirrors = vec![format!("file://{}", mirror.join("other").display())];
        assert_eq!(releases.artifact_coded(&tampered, name, &|_| {}).await.unwrap_err().0, FailureCode::VerifyFailed);

        assert_eq!(releases.artifact_coded(&release, "pill-v0.9.0-plan9.tar.gz", &|_| {}).await.unwrap_err().0, FailureCode::NoArtifact);

        // Published since: the next ask has it.
        std::fs::write(&at, &bytes).unwrap();
        let path = releases.artifact_coded(&release, name, &|_| {}).await.unwrap();
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&data);
    }

    fn scratch(name: &str) -> PathBuf {
        let data = std::env::temp_dir().join(format!("pill-hub-release-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        data
    }

    fn feed_json(channel: &str, versions: &[&str], title: &str) -> Vec<u8> {
        let releases: Vec<serde_json::Value> = versions
            .iter()
            .map(|v| {
                serde_json::json!({
                    "version": v, "released_at": "2026-12-09", "title": title, "summary": "Plain words.",
                    "highlights": [{ "id": "fast", "title": "Fast", "description": "Quicker to open." }],
                })
            })
            .collect();
        serde_json::to_vec(&serde_json::json!({ "schema": 1, "channel": channel, "releases": releases })).unwrap()
    }

    fn signed(bytes: &[u8], key: &str) -> String {
        pill_release::sshsig::sign_ed25519(&pill_release::keys::test::by_name(key).unwrap(), bytes, pill_release::WHATS_NEW_NAMESPACE)
    }

    fn versions(r: &WhatsNewResponse) -> Vec<&str> {
        r.releases.iter().map(|r| r.version.as_str()).collect()
    }

    #[test]
    fn a_feed_is_kept_only_verified_by_its_channels_key_and_never_replaced_by_an_older_one() {
        let data = scratch("feeds");
        let releases = Releases::new(&data, "0.2.0-redpill.2");
        assert!(releases.whats_new("redpill", None).releases.is_empty(), "nothing held yet");

        let first = feed_json("redpill", &["0.2.0-redpill.2", "0.2.0-redpill.1"], "First");
        assert!(releases.take_whats_new("redpill", first.clone(), signed(&first, "redpill-primary")).unwrap());
        assert!(!releases.take_whats_new("redpill", first.clone(), signed(&first, "redpill-primary")).unwrap(), "the same feed again: no change");
        assert_eq!(versions(&releases.whats_new("redpill", None)), ["0.2.0-redpill.2", "0.2.0-redpill.1"]);
        assert!(releases.whats_new("stable", None).releases.is_empty(), "a channel's feed is its own");

        // A pair read across two publishes, a stable key, a stranger: none
        // replaces the last good one.
        let next = feed_json("redpill", &["0.2.0-redpill.3", "0.2.0-redpill.2"], "Next");
        for sig in [signed(&first, "redpill-primary"), signed(&next, "primary"), signed(&next, "stranger"), String::new()] {
            assert!(releases.take_whats_new("redpill", next.clone(), sig).is_err());
        }
        // A stable feed offered as redpill's.
        let stable = feed_json("stable", &["0.3.0"], "Stable");
        assert!(releases.take_whats_new("redpill", stable.clone(), signed(&stable, "redpill-primary")).is_err());
        assert_eq!(versions(&releases.whats_new("redpill", None))[0], "0.2.0-redpill.2", "the last good one stays");

        // A newer one is taken, then an older one replayed is refused.
        assert!(releases.take_whats_new("redpill", next.clone(), signed(&next, "redpill-primary")).unwrap());
        let err = releases.take_whats_new("redpill", first.clone(), signed(&first, "redpill-primary")).unwrap_err();
        assert!(err.contains("older"), "{err}");
        let empty = feed_json("redpill", &[], "Empty");
        assert!(releases.take_whats_new("redpill", empty.clone(), signed(&empty, "redpill-primary")).is_err(), "an empty feed never replaces one with releases");
        assert_eq!(versions(&releases.whats_new("redpill", None)), ["0.2.0-redpill.3", "0.2.0-redpill.2"]);

        // Kept on disk, and read back (verified again) by a hub started anew.
        assert_eq!(std::fs::read(data.join("releases/whats-new-redpill.json")).unwrap(), next);
        let again = Releases::new(&data, "0.2.0-redpill.3");
        assert_eq!(versions(&again.whats_new("redpill", None)), ["0.2.0-redpill.3", "0.2.0-redpill.2"]);
        // A feed on disk that no longer verifies is not shown.
        std::fs::write(data.join("releases/whats-new-redpill.json"), &first).unwrap();
        assert!(Releases::new(&data, "0.2.0-redpill.3").whats_new("redpill", None).releases.is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_signed_feed_is_never_refused_for_its_wording() {
        let data = scratch("feed-wording");
        let releases = Releases::new(&data, "0.3.0");
        let worded = String::from_utf8(feed_json("stable", &["0.3.0"], "The [B87] follow-up")).unwrap().into_bytes();
        assert!(WhatsNewFeed::parse(&worded).is_err(), "today's linter refuses it");
        assert!(releases.take_whats_new("stable", worded.clone(), signed(&worded, "primary")).unwrap());
        assert_eq!(releases.whats_new("stable", None).releases[0].title, "The [B87] follow-up");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_shipped_and_the_fetched_feeds_are_merged_newest_first_each_version_once() {
        let data = scratch("feed-merge");
        let app = data.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("whats-new-stable.json"), feed_json("stable", &["0.3.0", "0.2.0", "0.1.0"], "Shipped")).unwrap();
        // A stable feed under redpill's name is never shown as redpill's.
        std::fs::write(app.join("whats-new-redpill.json"), feed_json("stable", &["0.3.0"], "Misnamed")).unwrap();
        let releases = Releases::new(&data, "0.3.0-1a2b3c4d5e6f");
        let fetched = feed_json("stable", &["0.4.0", "v0.3.0+build.1"], "Fetched");
        releases.take_whats_new("stable", fetched.clone(), signed(&fetched, "primary")).unwrap();

        let got = releases.whats_new("stable", Some(&app));
        assert_eq!((got.schema, got.channel.as_str(), got.current_version.as_str()), (1, "stable", "0.3.0"));
        assert_eq!(versions(&got), ["0.4.0", "0.3.0", "0.2.0", "0.1.0"], "each in its normal form, never `v…+build`");
        assert_eq!(got.releases[1].title, "Fetched", "the verified feed's entry wins");
        assert_eq!(got.releases[2].title, "Shipped");
        assert!(releases.whats_new("redpill", Some(&app)).releases.is_empty());
        assert!(releases.whats_new("beta", Some(&app)).releases.is_empty());
        // The app's file is read again once it changes, and one that is not
        // a good feed is left out.
        std::fs::write(app.join("whats-new-stable.json"), feed_json("stable", &["0.3.1", "0.3.0"], "Shipped again")).unwrap();
        assert_eq!(versions(&releases.whats_new("stable", Some(&app))), ["0.4.0", "0.3.1", "0.3.0"]);
        std::fs::write(app.join("whats-new-stable.json"), b"{not json").unwrap();
        assert_eq!(versions(&releases.whats_new("stable", Some(&app))), ["0.4.0", "0.3.0"]);
        std::fs::write(app.join("whats-new-stable.json"), feed_json("stable", &["0.3.0", "0.2.0", "0.1.0"], "Shipped")).unwrap();
        // The app's alone, with no feed fetched.
        assert_eq!(versions(&releases.whats_new("stable", Some(&app))), ["0.4.0", "0.3.0", "0.2.0", "0.1.0"]);
        let shipped = merge_whats_new("stable", "0.3.0", bundled_whats_new("stable", Some(&app)), None);
        assert_eq!(versions(&shipped), ["0.3.0", "0.2.0", "0.1.0"]);
        // The contract's shape.
        let json = serde_json::to_value(&got).unwrap();
        let keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys.len(), 4, "{json}");
        for key in ["schema", "channel", "current_version", "releases"] {
            assert!(json.get(key).is_some(), "{key}: {json}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[tokio::test]
    async fn redpill_looks_on_the_mirror_alone_and_never_takes_another_channels_release() {
        let data = scratch("redpill-mirror");
        let mut releases = Releases::new(&data, "0.1.0");
        let mirror = data.join("mirror");
        let github = data.join("github");
        std::fs::create_dir_all(mirror.join("channels")).unwrap();
        std::fs::create_dir_all(github.join("latest/download")).unwrap();
        releases.base = format!("file://{}", mirror.display());
        releases.github = Some(format!("file://{}", github.display()));
        assert!(releases.github_for("stable").is_some());
        assert!(releases.github_for("redpill").is_none(), "GitHub's latest is the public release");
        let err = releases.check("redpill").await.unwrap_err();
        assert!(!err.contains(&github.display().to_string()), "never looked on GitHub: {err}");
        let err = releases.check("stable").await.unwrap_err();
        assert!(err.contains(&github.display().to_string()), "stable falls back to GitHub: {err}");
        let err = releases.release("0.2.0-redpill.1", "redpill").await.unwrap_err();
        assert!(!err.contains(&github.display().to_string()), "{err}");

        // A feed on the mirror is fetched beside the check, even when the
        // manifest is not there.
        let feed = feed_json("redpill", &["0.2.0-redpill.1"], "Mirror");
        std::fs::write(mirror.join("channels/redpill-whats-new.json"), &feed).unwrap();
        std::fs::write(mirror.join("channels/redpill-whats-new.json.sig"), signed(&feed, "redpill-primary")).unwrap();
        assert!(releases.check("redpill").await.is_err(), "no manifest yet");
        assert_eq!(versions(&releases.whats_new("redpill", None)), ["0.2.0-redpill.1"]);
        // A feed whose signature is of another publish keeps the last good one.
        let newer = feed_json("redpill", &["0.2.0-redpill.2"], "Newer");
        std::fs::write(mirror.join("channels/redpill-whats-new.json"), &newer).unwrap();
        assert!(releases.fetch_whats_new("redpill").await.is_err());
        assert_eq!(versions(&releases.whats_new("redpill", None)), ["0.2.0-redpill.1"]);

        // A release held for stable is never answered for redpill.
        let manifest = Manifest {
            schema: 1,
            channel: "stable".into(),
            version: "0.2.0".into(),
            manifest_seq: 1,
            published_at: 1,
            expires_at: u64::MAX / 2,
            root_version: 1,
            commit: String::new(),
            protocol_range: pill_release::manifest::ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            artifacts: vec![],
        };
        releases.held.lock().unwrap().insert("0.2.0".into(), Release { manifest, bytes: vec![], signatures: vec![] });
        assert!(releases.release("0.2.0", "stable").await.is_ok());
        assert!(releases.release("0.2.0", "redpill").await.is_err());
        let _ = std::fs::remove_dir_all(&data);
    }
}
