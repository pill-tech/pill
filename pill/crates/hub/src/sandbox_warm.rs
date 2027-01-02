//! Warm bases for threads' sandboxes (Wave S3): a provider that keeps warm
//! bases (`fields.warm_bases`, `create --from`) boots a thread's sandbox
//! from one the hub saved, so it starts with `pill-node` ready instead of
//! from a bare image.
//!
//! - **One base per release and staging.** Named
//!   `pill-sandbox-base-v<version>-s<staging>` (in the letters every
//!   provider takes: lowercase, digits and `-`), `<staging>` a digest of
//!   what readies it (the Antigravity staging among it; the harnesses'
//!   pins are the release's own `pill-node`'s), so a new release, or new
//!   staging, makes its own and never boots an old one.
//! - **Older ones retired.** Once a provider's base of this release is
//!   ready, the bases the hub made there under another name before
//!   (noted on its disk), and any named as hubs named them before staging
//!   was in the name whose release is older than this hub's, are deleted
//!   there, off the threads' way, once per provider while the hub runs
//!   (again later where they could not be listed). Never one being saved,
//!   nor a base some other hub of this kind made under its own name.
//! - **The one before serves meanwhile.** While the base of a new release
//!   is made (or waits out a failure), threads boot from the last one this
//!   hub made that is still ready there: its harnesses are in it, and the
//!   sandboxes' `pill-node` is put in before the first turn, as into any
//!   sandbox of another release. Never one of a newer release than the one
//!   followed, nor one that gave sandboxes that do not run (as this hub
//!   knows since it started: a hub started again learns it anew, by at most
//!   [`BOOT_FAILURES_MOST`] boots); retired once the new one is ready.
//! - **Made lazily, once.** The first thread that would boot from it finds
//!   it missing (or [`Warm::ensure_in_background`], before any does) and
//!   asks for it; the base is made off the thread's way, one at a time per
//!   provider, and that thread, and any that come meanwhile, boot from the
//!   one before it, else cold. Never a thread held for it, never two made
//!   at once.
//! - **Made clean.** In an isolated staging sandbox (closed where the
//!   provider names its mode), with nothing of anyone's: no secret, no
//!   repository, no thread. The staging command readies it, it is saved,
//!   and the staging sandbox is always destroyed, saved or not.
//! - **Never in the way.** A provider without warm bases, a plan that
//!   lacks them, a base still saving or one that failed: the thread boots
//!   cold, as before warm bases. A base that could not be made, or gave a
//!   sandbox that would not run, is not tried again for a while, longer
//!   each time it fails ([`WarmConfig::backoff_first`]), and each failure
//!   is said.
//! - **Never hollow.** A base whose staging installed too few harnesses
//!   ([`hollow`]: a provider whose network is failing) is not saved: it
//!   counts as one that failed, and the bases there before stay.
//! - **Never left behind.** Each staging sandbox is noted on the hub's
//!   disk as soon as it is made, and made to expire by itself where the
//!   provider can; one a hub that stopped left is destroyed when it starts
//!   again ([`Warm::reap_leftovers`]). So is one whose make was let go part
//!   way, at the next sweep.
//! - **A project's own, on top.** A project's threads boot from a base with
//!   its repositories in it already, made from the base above
//!   ([`Warm::ensure_repos_in_background`]), so they are sent only what
//!   changed since. Never waited for: missing, they boot from the base above,
//!   and it is made after. It holds the repositories and nothing else of
//!   anyone's: no key, and no person's identity
//!   ([`crate::sandbox_git::seed_warm_base`]). Beside them go the skills the
//!   project's threads are given there ([`bake_skills`]), which are never in
//!   the base above, that every project boots from.
//! - **Never another project's.** Which may boot from one is told by the
//!   hub's own note of it alone ([`RepoBase`]): the base it was made from,
//!   the project, its repositories and what they are reached with, all of
//!   them the same ([`RepoScope`]). Never by its name, nor by what a
//!   provider lists. One of a project whose repositories or accounts changed
//!   is booted from no more.
//! - **One at a time, and few.** One is made at a provider at once. A newer
//!   one takes the place of a project's last, which is deleted; so is the
//!   one longest unused past [`REPO_BASES_MOST`] at a provider, any unused
//!   for [`REPO_BASE_UNUSED`], those of
//!   a release's base that is no longer booted from, and all those of a
//!   provider that is removed.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use pill_proto::{Millis, SandboxProvider, SandboxProviderId};

use crate::sandbox_git::RepoScope;
use crate::sandboxes::{Leased, Ledger, PluginError, Sandboxes, ThreadSandbox};

/// How long a staging sandbox may live, where its provider takes `--ttl`.
pub const STAGING_TTL_S: u64 = 1800;

/// What warm bases are made with: the hub's config, smaller in tests.
#[derive(Clone, Debug)]
pub struct WarmConfig {
    /// Off: every sandbox boots cold.
    pub enabled: bool,
    /// The base's name.
    pub base_name: String,
    /// The shell the staging sandbox runs before it is saved. None: the
    /// hub's own ([`STAGING`]).
    pub staging: Option<String>,
    /// The sandbox server's port, which the staging command readies.
    pub port: u16,
    /// The hub's own release: the staging sandbox's `pill-node` must be
    /// it, unless its sandboxes follow a newer one ([`Warm::follow`]).
    pub version: String,
    /// How long a provider whose base failed waits before one is made
    /// again: doubled each time it fails again, up to `backoff_most`.
    pub backoff_first: Duration,
    pub backoff_most: Duration,
    /// How long a provider with no ready base is not asked again.
    pub miss_quiet: Duration,
    /// Where staging sandboxes are noted until destroyed.
    pub ledger: Option<PathBuf>,
    /// Where the bases this hub made are noted, by provider, until they
    /// are retired. Projects' own ([`RepoBase`]) are noted beside it.
    pub made: Option<PathBuf>,
}

impl WarmConfig {
    pub fn of(config: &crate::config::Config) -> WarmConfig {
        WarmConfig {
            enabled: config.sandbox_warm_bases,
            base_name: base_name_for(crate::config::VERSION, config.sandbox_warm_staging.as_deref().unwrap_or(STAGING)),
            staging: config.sandbox_warm_staging.clone(),
            port: config.sandbox_port,
            version: crate::config::VERSION.to_owned(),
            backoff_first: Duration::from_millis(config.sandbox_warm_backoff_ms),
            backoff_most: Duration::from_secs(6 * 3600),
            miss_quiet: Duration::from_secs(30),
            ledger: Some(config.data.join("sandbox-warm-staging.json")),
            made: Some(config.data.join("sandbox-warm-bases.json")),
        }
    }
}

/// The base a release boots from: `pill-sandbox-base-v<version>`, its
/// version in lowercase letters, digits and `-` alone.
pub fn base_name(version: &str) -> String {
    let mut out = String::from("pill-sandbox-base-v");
    for c in version.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out: String = out.trim_end_matches('-').chars().take(63).collect();
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The prefix every base a hub makes is named with.
pub const BASE_PREFIX: &str = "pill-sandbox-base-v";

/// The harness pins the release's `pill-node` installs a warm base's
/// harnesses at (`pill/packaging/harness-pins.json`, embedded in both).
pub const HARNESS_PINS_JSON: &str = include_str!("../../../packaging/harness-pins.json");

/// The base a release boots from, readied by `staging` with this build's
/// harness pins ([`base_name_for_pins`]).
pub fn base_name_for(version: &str, staging: &str) -> String {
    base_name_for_pins(version, staging, HARNESS_PINS_JSON)
}

/// The base a release boots from, readied by `staging` at `pins`:
/// [`base_name`]`-s<the first 8 hex digits of the SHA-256 of the version,
/// a NUL, staging, a NUL and the pins>`, the version cut where the whole
/// would pass 63 letters (the digest keeps two long versions cut alike
/// apart). A pin changed makes a base of its own.
pub fn base_name_for_pins(version: &str, staging: &str, pins: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(version.trim().as_bytes());
    hasher.update([0u8]);
    hasher.update(staging.as_bytes());
    hasher.update([0u8]);
    hasher.update(pins.as_bytes());
    let digest = hasher.finalize();
    let suffix: String = format!("-s{}", digest.iter().take(4).map(|b| format!("{b:02x}")).collect::<String>());
    let mut out = base_name(version);
    out.truncate(63 - suffix.len());
    while out.ends_with('-') {
        out.pop();
    }
    out.push_str(&suffix);
    out
}

/// `name` without the digest of its staging ([`base_name_for_pins`]): None
/// where it ends in none.
fn unstaged(name: &str) -> Option<&str> {
    let (release, digest) = name.rsplit_once("-s")?;
    (digest.len() == 8 && digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some(release)
}

/// Whether `name` is a base as hubs named them before staging was in the
/// name ([`base_name`] alone): a hub of this kind never boots one again.
fn legacy_base(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(BASE_PREFIX) else { return false };
    !rest.is_empty() && unstaged(name).is_none() && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The release a base named as hubs named them before staging was in the
/// name ([`legacy_base`]) is of, read back from its name: its first three
/// parts the version, the rest its pre-release. None when it cannot be.
fn legacy_release(name: &str) -> Option<pill_release::Version> {
    let rest = name.strip_prefix(BASE_PREFIX)?;
    let parts: Vec<&str> = rest.split('-').collect();
    let (core, pre) = parts.split_at_checked(3)?;
    let mut text = core.join(".");
    if !pre.is_empty() {
        text.push('-');
        text.push_str(&pre.join("."));
    }
    pill_release::Version::parse(&text).ok()
}

/// Whether the base `name` ([`base_name_for`]) may stand in for the one of
/// `version` while that is made: of the same release (staged otherwise) or
/// an older one. Never a newer one's, whose `pill-node` is never
/// downgraded, nor one whose release cannot be read, or named without its
/// staging's digest.
fn may_stand_in(name: &str, version: &str) -> bool {
    let ours = pill_release::Version::parse(&crate::sandbox_bin::release_of(version));
    match (unstaged(name).and_then(legacy_release), ours) {
        (Some(theirs), Ok(ours)) => theirs <= ours,
        _ => false,
    }
}

/// Whether the base `name` named as hubs named them before is of a release
/// older than `version`: only such a one is retired, never a newer hub's.
fn legacy_older(name: &str, version: &str) -> bool {
    let ours = pill_release::Version::parse(&crate::sandbox_bin::release_of(version));
    match (legacy_release(name), ours) {
        (Some(theirs), Ok(ours)) => theirs < ours,
        _ => false,
    }
}

/// The bases this hub made, by provider, noted on its disk until retired.
struct Made {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Made {
    fn read(&self) -> HashMap<String, Vec<String>> {
        std::fs::read(&self.path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn write(&self, all: &HashMap<String, Vec<String>>) {
        let tmp = self.path.with_extension("json.tmp");
        let written = serde_json::to_vec_pretty(all).map_err(std::io::Error::other).and_then(|bytes| std::fs::write(&tmp, bytes)).and_then(|()| std::fs::rename(&tmp, &self.path));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("pill-hub: the warm bases made could not be noted at {}: {err}", self.path.display());
        }
    }

    fn add(&self, provider: &str, name: &str) {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut all = self.read();
        let names = all.entry(provider.to_owned()).or_default();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
            self.write(&all);
        }
    }

    fn remove(&self, provider: &str, name: &str) {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut all = self.read();
        if let Some(names) = all.get_mut(provider) {
            names.retain(|n| n != name);
            if names.is_empty() {
                all.remove(provider);
            }
            self.write(&all);
        }
    }

    fn of(&self, provider: &str) -> Vec<String> {
        let _held = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read().remove(provider).unwrap_or_default()
    }
}

/// The prefix every base of a project's repositories is named with: never
/// one a release's is ([`BASE_PREFIX`]).
pub const REPO_PREFIX: &str = "pill-sandbox-repo-";

/// The most bases of projects' repositories kept at one provider: each is a
/// disk of its own there. Past it, the one longest unused goes.
pub const REPO_BASES_MOST: usize = 8;

/// How old a base of a project's repositories may be before a thread booting
/// from it has a newer one made.
const REPO_BASE_OLD: Duration = Duration::from_secs(6 * 3600);

/// How long one no thread boots from is kept: a project's work is not left
/// on a provider's disk for good once no one is at it.
const REPO_BASE_UNUSED: Duration = Duration::from_secs(7 * 24 * 3600);

/// How old one must be before it is made anew for a repository sent whole all
/// the same, or for more than [`REPO_DELTA_MOST`] of what changed: one that is
/// so each time never has a base made after each thread.
const REPO_AGAIN: Duration = Duration::from_secs(15 * 60);

/// How long none is made anew of repositories a base spares nothing of
/// ([`crate::sandbox_git::NOTHING_SPARED`]): they may be others by then.
const REPO_NO_USE: Duration = Duration::from_secs(7 * 24 * 3600);

/// How long after one was begun its save may still show at its provider, though
/// it was said to fail or never answered: past the longest a make and its save
/// take. Until then it is looked for, to be deleted.
const REPO_SAVE_SHOWS: Duration = Duration::from_secs(3600);

/// How long those left at a provider that was removed are tried to be deleted:
/// its key may be gone with it.
const REPO_LEFT_TRIED: Duration = Duration::from_secs(24 * 3600);

/// How long a provider's removal may wait for them to be deleted, and how often
/// that is tried meanwhile.
const REPO_LEAVE_WITHIN: Duration = Duration::from_secs(60);
const REPO_LEAVE_TRIES: u32 = 3;

/// How much a thread booting from one may be sent of what changed since,
/// before it has a newer one made: what one call still carries
/// ([`crate::sandbox_git::PIECE`]).
const REPO_DELTA_MOST: u64 = 2 * 1024 * 1024;

/// The most of a project's skills put in its base ([`bake_skills`]), packed:
/// each sandbox from it has them on its disk, used there or not.
const SKILLS_BAKED_MOST: usize = 16 * 1024 * 1024;

/// How long one call that puts some of them in may take.
const BAKE_WITHIN: Duration = Duration::from_secs(60);

/// How long all the calls that put them in may take together, but for the
/// one that then cleans up ([`BAKE_CLEAN`]).
const SKILLS_WITHIN: Duration = Duration::from_secs(120);

/// How long a staging sandbox may take to be given a project's repositories
/// and skills, whatever any step of it waits for: what its seeding
/// ([`crate::sandbox_git::SeedLimits::for_warm_base`]), its sealing and its
/// skills ([`SKILLS_WITHIN`]) may take one after the other, and under what it
/// may live ([`STAGING_TTL_S`]).
const REPOS_WITHIN: Duration = Duration::from_secs(1500);

/// Where the bases of projects' repositories are noted, beside
/// [`WarmConfig::made`].
const REPO_NOTES: &str = "sandbox-repo-bases.json";

/// A base of one project's repositories, as this hub noted it when it made
/// it: what alone says who may boot from it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RepoBase {
    provider: String,
    name: String,
    /// The release's base it was made from.
    release: String,
    /// [`RepoScope::project`] and [`RepoScope::all`], whole: a name holds
    /// only their beginnings.
    project: String,
    scope: String,
    made_at: Millis,
    used_at: Millis,
    /// Booted from by no one: not saved yet, or to be deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    retired: bool,
    /// Its save was asked for, and not known to be done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    saving: bool,
}

impl RepoBase {
    /// One to be made at `now`, not booted from before it is saved. Its name
    /// is its own, whatever was made of the same before, in letters every
    /// provider takes: lowercase letters, digits and `-`, 59 of them.
    fn new(provider: &SandboxProviderId, release: &str, scope: &RepoScope, now: Millis) -> RepoBase {
        use sha2::{Digest, Sha256};
        let of = crate::keys::hex(&Sha256::digest(format!("{release}\0{}", scope.all)));
        let name = format!("{REPO_PREFIX}{}-{}-{:011x}", &scope.project[..12], &of[..16], now.max(0));
        RepoBase { provider: provider.to_string(), name, release: release.to_owned(), project: scope.project.clone(), scope: scope.all.clone(), made_at: now, used_at: now, retired: true, saving: false }
    }

    /// Whether `scope`'s threads may boot from it at `provider`, whose
    /// release's base is `release`.
    fn serves(&self, provider: &SandboxProviderId, release: &str, scope: &RepoScope) -> bool {
        !self.retired && self.provider == provider.as_str() && self.release == release && self.project == scope.project && self.scope == scope.all
    }
}

/// The bases noted at `path`: none where there is no such file. One that
/// cannot be read is said and kept aside, never written over: it alone names
/// the bases left at the providers.
fn read_repo_notes(path: &std::path::Path) -> Vec<RepoBase> {
    let read = std::fs::read(path);
    let why = match read.map(|bytes| serde_json::from_slice(&bytes)) {
        Ok(Ok(repos)) => return repos,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => err.to_string(),
        Ok(Err(err)) => err.to_string(),
    };
    let aside = path.with_extension(format!("json.unreadable-{}", crate::now_ms()));
    let kept = match std::fs::rename(path, &aside) {
        Ok(()) => format!("it is kept at {}", aside.display()),
        Err(err) => format!("nor could it be kept aside: {err}"),
    };
    eprintln!("pill-hub: WARNING: the note of projects' warm bases at {} could not be read ({why}), so none of them is booted from, and those still at their providers (named {REPO_PREFIX}...) are to be deleted by hand; {kept}", path.display());
    Vec::new()
}

/// How far behind a base of a project's repositories was, as a thread booted
/// from it ([`crate::sandbox_git::SeedTimes`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct RepoLag {
    /// What was sent of what changed since, in bytes.
    pub delta_bytes: u64,
    /// One of its repositories was sent whole all the same.
    pub sent_whole: bool,
    /// It holds a skill its project is given no more: deleted, switched off or
    /// narrowed since.
    pub revoked: bool,
}

/// A base of a project's repositories to be made
/// ([`Warm::ensure_repos_in_background`]).
pub struct RepoWork {
    pub provider: SandboxProviderId,
    /// The release's base it is made from.
    pub release: String,
    pub scope: RepoScope,
    /// The one a newer is made in place of. None: there was none.
    pub instead_of: Option<String>,
    /// The provider as it is once its turn comes, where one is to be made
    /// there still.
    pub look: Box<dyn Fn() -> BoxFuture<'static, Option<SandboxProvider>> + Send + Sync>,
    /// Puts the repositories of `scope`, and the skills its project is given
    /// there ([`bake_skills`]), and nothing else, in the sandbox named at that
    /// provider: an error where the repositories are others by then. Skills
    /// that could not be put in are left out.
    pub seed: SeedRepos,
}

type SeedRepos = Box<dyn Fn(SandboxProvider, String) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

/// Whether a `create` from a base refused with `error` says that base is of
/// no use: gone (`not_found`), or made of an image its host has since
/// replaced (`conflict`). In the latter case (true) it is listed as ready
/// still.
pub fn base_lost(error: &PluginError) -> Option<bool> {
    match error.code.as_deref().map(|code| code.trim().to_ascii_lowercase()).as_deref() {
        Some("not_found") => Some(false),
        Some("conflict") => Some(true),
        _ => None,
    }
}

/// What each of staging's scripts begins with: `pill-node` found and of its
/// release (`$2`), the adapters' folder (`$a`) and the harnesses' (`$h`).
macro_rules! staging_head {
    () => {
        r#"set -e
d="${PILL_SANDBOX_HOME:-$HOME/.pill}"
PATH="$d/bin:$PATH"
if ! command -v pill-node >/dev/null 2>&1; then
  echo "pill-node is not installed in this sandbox" >&2
  exit 127
fi
if [ -n "${2:-}" ]; then
  v="$(pill-node --version 2>/dev/null || true)"
  case " $v " in
    *" $2 "*|*" $2+"*) ;;
    *) echo "this sandbox's pill-node is \"$v\", not release $2" >&2; exit 2 ;;
  esac
fi
node="$(command -v pill-node)"
mkdir -p "$d"
s="${PILL_SYSTEM_ADAPTERS_DIR:-/opt/pill-harnesses/adapters}"
if mkdir -p "$s" 2>/dev/null && [ -w "$s" ]; then a="$s"; else a="${PILL_NODE_DATA:-$HOME/.pill/node}/engine/adapters"; fi
m="${PILL_SYSTEM_HARNESSES_DIR:-/opt/pill-harnesses/managed}"
if mkdir -p "$m" 2>/dev/null && [ -w "$m" ]; then h="$m"; else h="${PILL_NODE_DATA:-$HOME/.pill/node}/engine/harnesses"; fi
"#
    };
}

/// Lets go of what a harness's install that failed, or was cut off, left
/// half-made (`sweep <harness>`), others' installs running beside it: in the
/// harnesses' folder, never what a process still there is at (its number as
/// `pill-node` names them: before the UUID, or at a link's end); in the
/// adapters', Antigravity's alone. What cannot be removed is left, and the
/// rest let go all the same.
macro_rules! staging_sweep {
    () => {
        r#"sweep() {
  if [ "$1" = antigravity ]; then rm -rf "$a"/.tmp-* "$a"/*/.link-* || true; fi
  for f in "$h"/.tmp-* "$h"/*/.tmp-* "$h"/*/.link-* "$h"/bin/.tmp-* "$h"/bin/.verify-*; do
    if [ ! -e "$f" ] && [ ! -L "$f" ]; then continue; fi
    by="${f##*/}"
    case "$by" in
      .link-*-*) by="${by##*-}" ;;
      *-????????????????????????????????*) by="${by%-????????????????????????????????*}"; by="${by##*-}" ;;
      *) by="" ;;
    esac
    case "$by" in
      ''|*[!0-9]*) ;;
      *) if kill -0 "$by" 2>/dev/null; then continue; fi ;;
    esac
    rm -rf "$f" || true
  done
}
"#
    };
}

/// Staging's end: its server enabled where the sandbox runs systemd, and its
/// `pill-node` stamped beside the harnesses' folder, where that is the
/// image's (`/opt/pill-harnesses/.pill-node-release`): its release, its size
/// and when it was written, the port its unit listens at (`-`: none was
/// written) and its path. A sandbox booted from the base takes its release
/// from there, with nothing run, for as long as the file is that one
/// ([`crate::sandbox_links`]'s bootstrap); with no stamp it asks the
/// `pill-node`, as it does where this cannot be written.
macro_rules! staging_unit {
    () => {
        r#"unit=-
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ] && [ -d /etc/systemd/system ] && [ -w /etc/systemd/system ]; then
  cat > /etc/systemd/system/pill-sandboxd.service <<UNIT
[Unit]
Description=pill sandbox server
After=network.target
ConditionPathExists=$d/sandbox-secret

[Service]
User=$(id -un)
ExecStart=$node sandbox-server --listen 127.0.0.1:$1 --secret-file $d/sandbox-secret
Restart=on-failure

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload >/dev/null 2>&1 || true
  systemctl enable pill-sandboxd >/dev/null 2>&1 || true
  unit="$1"
fi
p="${m%/*}/.pill-node-release"
rm -f "$p" 2>/dev/null || true
if [ -n "${2:-}" ] && [ "$h" = "$m" ] && [ -w "${m%/*}" ] && is="$(stat -L -c '%s %Y' "$node" 2>/dev/null)" && [ -n "$is" ]; then
  if (umask 022; printf '%s %s %s %s\n' "$2" "$is" "$unit" "$node" > "$p.$$") 2>/dev/null && mv -f "$p.$$" "$p" 2>/dev/null; then :; else rm -f "$p.$$" 2>/dev/null || true; fi
fi
exit 0
"#
    };
}

/// What readies a staging sandbox before it is saved, with the sandbox
/// server's port as `$1` and the base's release as `$2` (the hub's own, or
/// a newer one its machines took): `pill-node` is
/// there and of that release (nothing is installed here: the sandbox's own
/// image has it, or one the hub put in, `$d/bin`, found first; with none,
/// 127, or one of another release, 2, the hub puts one in and runs this
/// again), and where the sandbox runs systemd and may write its
/// units, a `pill-sandboxd` unit is enabled, so a sandbox booted from the
/// base starts its server once its secret is put in. Every shipped CLI
/// harness (Claude Code, Codex, Codex Security, OpenCode, Pi, Muse) is
/// installed at its pinned, digest-checked build (`pill-node
/// install-harness <h>`, [`STAGING_CONCURRENCY`] at once, at most 90 s
/// each, within a budget of 780 s for all of staging's installs, so that the
/// base is saved within the 900 s its staging command may take: one with
/// under 30 s left is skipped, and said) into the image's managed
/// harnesses folder (`/opt/pill-harnesses/managed`, made where it may be;
/// else the node's own), which the server links in at its start; one that
/// fails is said with its exit, in one piece, what it left half-made
/// removed, and the rest go on.
/// Antigravity's adapter
/// is installed where that server's harnesses find it (`pill-node
/// install-harness`): into the image's own adapters folder
/// (`/opt/pill-harnesses/adapters`, made where it may be), which a
/// provider's isolated boot leaves as it is and
/// the server links in at its start, else into the node's folder, so a sandbox
/// from the base runs its first Antigravity turn with nothing to fetch; at
/// best: offline, slow or refused, it is said and the base is saved without
/// it (the sandbox server installs it before its first such turn), with
/// nothing half-installed left in it. What `install-harness` writes beside
/// the harnesses for the server's own start (`.versions.json`, a
/// `compile-cache`) is in the base as it wrote it: nothing here sweeps or
/// rewrites it. The `pill-node` that readied it is stamped, so a sandbox
/// from the base need not run it to know its release. No secret is written
/// here, nor any node's id or store: the base holds none.
///
/// The whole of it in one script, as the base is named for
/// ([`base_name_for`]). The hub runs it in steps, none of them longer than
/// a provider lets one command run: [`STAGING_READY`], then
/// [`STAGING_INSTALL`] for each of [`STAGED_HARNESSES`], those that failed
/// once more ([`Warm::stage_harnesses`]). A change to what a step alone
/// does changes no name: change this with it.
pub const STAGING: &str = concat!(
    staging_head!(),
    staging_sweep!(),
    r#"start="$(date +%s 2>/dev/null || echo 0)"
budget="${PILL_WARM_STAGING_BUDGET_S:-780}"
stage() {
  now="$(date +%s 2>/dev/null || echo 0)"
  r=$((budget - (now - start)))
  if [ "$1" != antigravity ] && [ "$r" -lt 30 ]; then
    echo "warning: $1 is not in this warm base (staging ran out of time; a sandbox installs it before its first $1 turn)" >&2
    return 1
  fi
  if [ "$1" = antigravity ]; then
    name=Antigravity; to="$a"; c=360
  else
    name="$1"; to="$h"; c=90; export PILL_INSTALL_VERIFY_ISOLATED_HOME=1
    if [ "$r" -lt "$c" ]; then c="$r"; fi
  fi
  u=""
  if command -v timeout >/dev/null 2>&1; then u="timeout $c"; fi
  e=0
  said="$($u "$node" install-harness "$1" --dir "$to" 2>&1)" || e=$?
  if [ "$e" -ne 0 ]; then
    sweep "$1" 2>/dev/null || true
    echo "warning: $name is not in this warm base (its install exited $e; a sandbox installs it before its first $name turn): $said" >&2
  fi
  return "$e"
}
running=""
missing=""
reap() {
  first="${running%% *}"
  running="${running#* }"
  wait "${first%%:*}" || missing="$missing ${first#*:}"
}
n=0
for x in antigravity claude-code codex codex-security opencode pi muse; do
  if [ "$n" -ge 3 ]; then reap; n=$((n - 1)); fi
  stage "$x" &
  running="$running$!:$x "
  n=$((n + 1))
done
while [ -n "$running" ]; do reap; done
if [ -n "$missing" ]; then echo "warning: this warm base is made without$missing" >&2; fi
"#,
    staging_unit!()
);

/// Staging's first step: [`STAGING`] without its installs.
const STAGING_READY: &str = concat!(staging_head!(), staging_unit!());

/// Staging's step for one harness, `$3`, ended after `$4` seconds:
/// installed as [`STAGING`] installs it, exiting as its install did.
const STAGING_INSTALL: &str = concat!(
    staging_head!(),
    r#"if [ "$3" = antigravity ]; then to="$a"; else to="$h"; export PILL_INSTALL_VERIFY_ISOLATED_HOME=1; fi
u=""
if command -v timeout >/dev/null 2>&1; then u="timeout $4"; fi
said="$($u "$node" install-harness "$3" --dir "$to" 2>&1)" || { c=$?; echo "$said" >&2; exit "$c"; }
"#
);

/// Lets go of what the step of the harness `$3`, that failed or was cut
/// off, left half-made, and nothing the steps beside it are at.
const STAGING_CLEAN: &str = concat!(staging_head!(), staging_sweep!(), "sweep \"$3\"\n");

/// How often a staging sandbox is asked whether it runs yet.
const STATUS_EVERY: Duration = Duration::from_millis(500);

/// How many harnesses staging installs at once: each is a download, an npm
/// install and a first run, in a sandbox of the provider's usual size.
const STAGING_CONCURRENCY: usize = 3;

/// At how many providers [`Warm::ensure_in_background`] makes bases at once.
const BACKGROUND_PROVIDERS: usize = 2;

/// The harnesses staging installs, in the order they are begun.
const STAGED_HARNESSES: [&str; 7] = ["antigravity", "claude-code", "codex", "codex-security", "opencode", "pi", "muse"];

/// The harnesses most turns run on: a base with neither is not saved
/// ([`hollow`]).
const CORE_HARNESSES: [&str; 2] = ["claude-code", "codex"];

/// Why a base staged without `missing` (of [`STAGED_HARNESSES`]) is not worth
/// saving: under half of them are in it, or neither of [`CORE_HARNESSES`] is.
/// Each sandbox from such a base would install its harness before its first
/// turn, over the very network that failed here. None: it is saved, and a
/// sandbox installs the few missing as it needs them.
fn hollow(missing: &[&str]) -> Option<String> {
    let all = STAGED_HARNESSES.len();
    let installed = all - missing.len();
    let coreless = CORE_HARNESSES.iter().all(|core| missing.contains(core));
    if installed * 2 >= all && !coreless {
        return None;
    }
    let why = if coreless { format!("neither {} was", CORE_HARNESSES.join(" nor ")) } else { "under half".to_owned() };
    Some(format!("only {installed} of {all} harnesses were installed in its staging sandbox ({why}), so it was not saved; missing: {}", missing.join(", ")))
}

/// How long staging's first step may take.
const READY_WITHIN: Duration = Duration::from_secs(60);

/// How long staging's step for one harness may take: under the 115 s
/// providers' plugins let one command run at most.
const INSTALL_WITHIN: Duration = Duration::from_secs(105);

/// How much sooner than its step an install is ended, so the step says so
/// itself.
const INSTALL_SPARE: Duration = Duration::from_secs(15);

/// How long all of staging's installs may take: one with under
/// [`INSTALL_LEAST`] left is skipped.
const INSTALLS_BUDGET: Duration = Duration::from_secs(780);
const INSTALL_LEAST: Duration = Duration::from_secs(30);

/// How many sandboxes in a row a base gives that do not run, or are not
/// reached, before it is put aside ([`Warm::note_boot_failed`]).
const BOOT_FAILURES_MOST: u32 = 2;

/// A provider whose base failed: not made again before `until`.
#[derive(Clone, Copy)]
struct Cooling {
    until: Instant,
    /// The wait its last failure set, which the next one doubles. Zero:
    /// none did, only a wait for its turn to push ([`Warm::settle_made`]).
    wait: Duration,
}

/// The base a provider's sandboxes boot from now: the release it readies
/// (`$2` of its staging), and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub version: String,
    pub base: String,
}

/// What [`Warm`] knows of each provider, under one lock, so a base made
/// for a release the provider no longer follows is never taken as ready,
/// nor its failure held against the base it follows now.
#[derive(Default)]
struct State {
    /// The base each provider follows, where it is not the hub's own
    /// release's ([`Warm::follow`]).
    targets: HashMap<SandboxProviderId, Target>,
    ready: HashMap<SandboxProviderId, String>,
    /// The base threads boot from while the one followed is not ready: an
    /// older one, still at the provider ([`may_stand_in`]). None once the
    /// one followed is ready.
    fallback: HashMap<SandboxProviderId, String>,
    /// Bases that gave sandboxes that do not run, whether they were followed
    /// or stood in: never a fallback until made anew, or one booted since.
    /// Known only while the hub runs, unlike [`Made`].
    spurned: HashSet<(SandboxProviderId, String)>,
    /// The base being made for each provider.
    making: HashMap<SandboxProviderId, String>,
    cooling: HashMap<SandboxProviderId, Cooling>,
    /// Each provider's ready base, and how many sandboxes in a row it gave
    /// that did not run ([`Warm::note_boot_failed`]).
    boot_failures: HashMap<SandboxProviderId, (String, u32)>,
    /// Providers with no ready base, not asked again before then.
    quiet: HashMap<SandboxProviderId, Instant>,
    /// Providers a base was asked for in the background
    /// ([`Warm::ensure_in_background`]) that is not begun yet, nor known not
    /// to be needed: waiting for their turn, or looked at now.
    pending_background: HashMap<SandboxProviderId, PendingEntry>,
    /// Providers whose older bases were retired while the hub runs.
    retired: HashSet<SandboxProviderId>,
    /// The staging sandboxes bases are being made in now, by provider and
    /// sandbox: noted under this lock as they are noted on disk, so the
    /// hub's first sweep of leftovers ([`Warm::reap_leftovers`]) never
    /// destroys one under its make.
    staging_in_use: HashSet<(String, String)>,
    /// Bases followed that their provider lists as ready and boots nothing
    /// from ([`base_lost`]): deleted there before one is made in their place.
    stale: HashSet<(SandboxProviderId, String)>,
    /// The bases of projects' repositories, as noted on disk.
    repos: Vec<RepoBase>,
    /// Those asked for and not made yet, by provider and [`RepoScope::all`].
    repos_pending: HashSet<(SandboxProviderId, String)>,
    /// Those being made now, by name: never taken for ones to delete.
    repos_making: HashSet<String>,
    /// Those that failed, by provider and [`RepoScope::all`].
    repos_cooling: HashMap<(SandboxProviderId, String), Cooling>,
    /// Each provider's one turn to make them.
    repos_turns: HashMap<SandboxProviderId, Arc<tokio::sync::Semaphore>>,
    /// Providers removed, and when: none is made there, nor booted from.
    left: HashMap<SandboxProviderId, Instant>,
}

/// Whether a base is still to be made at a provider, as that is now.
type Still = Arc<dyn Fn(&SandboxProvider) -> bool + Send + Sync>;

/// A provider asked for in the background, as it was last asked for.
struct PendingEntry {
    provider: SandboxProvider,
    still: Still,
    /// Asked for since it was last looked at: looked at once more.
    asked_again: bool,
}

impl State {
    /// `base`, the one `provider` follows, is ready: booted from now, and
    /// none stands in for it.
    fn now_ready(&mut self, provider: &SandboxProviderId, base: String) {
        self.ready.insert(provider.clone(), base);
        self.fallback.remove(provider);
    }

    /// `base` stands in for `provider`'s no more, if it did: whether it did.
    fn spurn(&mut self, provider: &SandboxProviderId, base: &str) -> bool {
        if self.fallback.get(provider).map(String::as_str) != Some(base) {
            return false;
        }
        self.fallback.remove(provider);
        self.boot_failures.remove(provider);
        self.spurned.insert((provider.clone(), base.to_owned()));
        true
    }
}

/// A staging sandbox a base is being made in, spared by
/// [`Warm::reap_leftovers`] until this is dropped: once its destroy was
/// tried and noted ([`Warm::end_staging`]). Dropped before that, as its make
/// is cancelled or panics, it is noted as doomed: destroyed by the next sweep.
struct StagingInUse<'a> {
    warm: &'a Warm,
    key: (String, String),
    ended: bool,
}

impl StagingInUse<'_> {
    fn sandbox(&self) -> &str {
        &self.key.1
    }
}

impl Drop for StagingInUse<'_> {
    fn drop(&mut self) {
        self.warm.state().staging_in_use.remove(&self.key);
        if let Some(ledger) = self.warm.ledger.as_ref().filter(|_| !self.ended) {
            ledger.doom(&self.key.0, &self.key.1);
        }
    }
}

/// A provider's place among those [`Warm::ensure_in_background`] waits for or
/// looks at, let go as this is dropped: its look over, cancelled or panicked.
struct PendingBackground {
    warm: Arc<Warm>,
    provider: SandboxProviderId,
    over: bool,
}

impl PendingBackground {
    /// It as it was last asked for: what it is asked for from now is another.
    fn take(&self) -> Option<(SandboxProvider, Still)> {
        let mut state = self.warm.state();
        let entry = state.pending_background.get_mut(&self.provider)?;
        entry.asked_again = false;
        Some((entry.provider.clone(), entry.still.clone()))
    }

    /// Lets its place go, unless it was asked for since [`PendingBackground::take`]:
    /// in one hold of the lock, so none asked for meanwhile is lost.
    fn over(&mut self) -> bool {
        let mut state = self.warm.state();
        if state.pending_background.get(&self.provider).is_some_and(|entry| entry.asked_again) {
            return false;
        }
        state.pending_background.remove(&self.provider);
        self.over = true;
        true
    }
}

impl Drop for PendingBackground {
    fn drop(&mut self) {
        if !self.over {
            self.warm.state().pending_background.remove(&self.provider);
        }
    }
}

/// A base of a project's repositories' place among those asked for, let go
/// as this is dropped.
struct PendingRepos {
    warm: Arc<Warm>,
    key: (SandboxProviderId, String),
}

impl Drop for PendingRepos {
    fn drop(&mut self) {
        self.warm.state().repos_pending.remove(&self.key);
    }
}

/// How a base's make ended, as [`Warm::settle_made`] counted it.
#[derive(Debug, PartialEq, Eq)]
enum MakeEnd {
    /// Ready, and booted from now.
    Ready,
    /// Not made: waits this long, and why.
    Failed(Duration, String),
    /// Of a release the provider no longer follows: counted not at all
    /// (whether it was made).
    LeftBehind(bool),
}

/// Each provider's ready base, and those being made.
pub struct Warm {
    config: WarmConfig,
    state: Mutex<State>,
    ledger: Option<Ledger>,
    /// The bases this hub made ([`Made`]).
    made: Option<Made>,
    /// The turns of [`Warm::ensure_in_background`]'s providers
    /// ([`BACKGROUND_PROVIDERS`]), each held until its base is made or not.
    background: Arc<tokio::sync::Semaphore>,
    /// Where [`State::repos`] is noted.
    repo_notes: Option<PathBuf>,
}

impl Warm {
    pub fn new(config: WarmConfig) -> Arc<Warm> {
        let ledger = config.ledger.clone().map(Ledger::new);
        let repo_notes = config.made.as_ref().map(|path| path.with_file_name(REPO_NOTES));
        let repos = repo_notes.as_deref().map(read_repo_notes).unwrap_or_default();
        let made = config.made.clone().map(|path| Made { path, lock: Mutex::default() });
        Arc::new(Warm { config, state: Mutex::new(State { repos, ..State::default() }), ledger, made, background: Arc::new(tokio::sync::Semaphore::new(BACKGROUND_PROVIDERS)), repo_notes })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The base of the hub's own release.
    pub fn base(&self) -> &str {
        &self.config.base_name
    }

    /// The base `provider`'s sandboxes boot from now, and its release.
    pub fn target(&self, provider: &SandboxProviderId) -> Target {
        self.target_in(&self.state(), provider)
    }

    fn target_in(&self, state: &State, provider: &SandboxProviderId) -> Target {
        state.targets.get(provider).cloned().unwrap_or_else(|| Target { version: self.config.version.clone(), base: self.config.base_name.clone() })
    }

    /// `provider`'s sandboxes are given `release` now
    /// ([`crate::sandbox_bin::effective_sandbox_release`]): its base is
    /// that release's (`base_name_for`), and what was known of the
    /// one before (quiet, cooling, retired) is let go. The old base, if it
    /// was ready, stands in until the new one is ([`Warm::ready_base`]),
    /// and is retired then; where the new release is the older, or that base
    /// gave sandboxes that do not run, it does not.
    /// A base still being made for the old release is never taken
    /// as ready, nor its failure held against the new one. The same
    /// release: nothing changes.
    pub fn follow(&self, provider: &SandboxProviderId, release: &str) {
        let release = crate::sandbox_bin::release_of(release);
        let mut state = self.state();
        if crate::sandbox_bin::release_of(&self.target_in(&state, provider).version) == release {
            return;
        }
        if crate::sandbox_bin::release_of(&self.config.version) == release {
            state.targets.remove(provider);
        } else {
            let base = base_name_for(&release, self.config.staging.as_deref().unwrap_or(STAGING));
            state.targets.insert(provider.clone(), Target { version: release, base });
        }
        let now = self.target_in(&state, provider);
        let had = state.ready.remove(provider).or_else(|| state.fallback.remove(provider));
        match had {
            // Back to the one that stood in: as ready as it was.
            Some(had) if had == now.base => state.now_ready(provider, had),
            Some(had) if may_stand_in(&had, &now.version) && !state.spurned.contains(&(provider.clone(), had.clone())) => {
                state.fallback.insert(provider.clone(), had);
            }
            _ => {}
        }
        state.quiet.remove(provider);
        state.cooling.remove(provider);
        state.boot_failures.remove(provider);
        state.retired.remove(provider);
    }

    /// Whether `provider` may boot from a warm base at all: it keeps them,
    /// its plan does not say it lacks them, and its `create` takes `--from`.
    pub async fn eligible(&self, sandboxes: &Sandboxes, provider: &SandboxProvider) -> bool {
        if !self.config.enabled || !provider.fields.warm_bases {
            return false;
        }
        if provider.tier.as_ref().is_some_and(|tier| !tier.allows("warm_bases")) {
            return false;
        }
        sandboxes.takes_from(provider).await
    }

    /// Whether a base for `provider` waits out a failure now.
    pub fn cooling(&self, provider: &SandboxProviderId) -> bool {
        self.state().cooling.get(provider).is_some_and(|c| Instant::now() < c.until)
    }

    /// The warm base a thread's sandbox at `provider` boots from now, if
    /// one is ready. One missing (or failed) is made off the caller's way,
    /// once at a time per provider and not while it waits out a failure;
    /// meanwhile, and while one is saving, threads boot from the one before
    /// it, where there is one still, else cold (None). Of the release
    /// `provider` follows now ([`Warm::follow`]).
    pub async fn ready_base(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider) -> Option<String> {
        if !self.eligible(&places.sandboxes, provider).await {
            return None;
        }
        self.base_now(places, provider, None).await
    }

    /// [`Warm::ready_base`], of a provider known to be eligible; `turn` is
    /// held until a base made for it is made, or not.
    async fn base_now(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider, turn: Option<tokio::sync::OwnedSemaphorePermit>) -> Option<String> {
        match self.followed_base(places, provider, turn).await {
            Some(base) => Some(base),
            None => self.boots_from(&provider.id),
        }
    }

    /// What `provider`'s threads boot from at this moment: the base followed,
    /// where it was made ready since it was looked for, else the one that
    /// stands in.
    fn boots_from(&self, provider: &SandboxProviderId) -> Option<String> {
        self.boots_from_in(&self.state(), provider)
    }

    fn boots_from_in(&self, state: &State, provider: &SandboxProviderId) -> Option<String> {
        state.ready.get(provider).or_else(|| state.fallback.get(provider)).cloned()
    }

    /// Whether bases of projects' repositories made from `release` are booted
    /// from at `provider` now.
    fn repos_boot_in(&self, state: &State, provider: &SandboxProviderId, release: &str) -> bool {
        !state.left.contains_key(provider) && self.boots_from_in(state, provider).as_deref() == Some(release)
    }

    /// Makes `provider`'s base off the caller's way, if it is missing,
    /// before any thread asks for it: as the hub starts, or its sandboxes
    /// are given another release (followed here first). Asked again, or
    /// beside a thread asking, it is made once; not while it waits out a
    /// failure, nor at a provider that keeps no warm bases. At
    /// [`BACKGROUND_PROVIDERS`] at once, the others after: a thread asking
    /// meanwhile never waits for their turn. A provider waits for one turn
    /// alone, however often it is asked for, and as it comes (others' makes
    /// may take a while) is looked at as it is then: only while `still` says
    /// so, and for the release its sandboxes are given then, never one they
    /// were moved on from meanwhile.
    ///
    /// Asked for again before its turn is over, it is as it was asked for
    /// last (edited, or for another `still`), and is looked at once more
    /// after: neither a release moved on to, nor an edit that says no base is
    /// to be made there, is ever missed.
    pub fn ensure_in_background(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: SandboxProvider, still: impl Fn(&SandboxProvider) -> bool + Send + Sync + 'static) {
        if !self.config.enabled {
            return;
        }
        let (id, keeps) = (provider.id.clone(), provider.fields.warm_bases);
        if keeps {
            self.follow(&id, &crate::sandbox_bin::effective_sandbox_release(places, &id));
        }
        {
            let mut state = self.state();
            let asked = PendingEntry { provider, still: Arc::new(still), asked_again: false };
            if let Some(entry) = state.pending_background.get_mut(&id) {
                *entry = PendingEntry { asked_again: true, ..asked };
                return;
            }
            if !keeps {
                return;
            }
            state.pending_background.insert(id.clone(), asked);
        }
        let mut pending = PendingBackground { warm: self.clone(), provider: id, over: false };
        let places = places.clone();
        tokio::spawn(async move {
            loop {
                let Ok(turn) = pending.warm.background.clone().acquire_owned().await else { return };
                let Some((provider, still)) = pending.take() else { return };
                if still(&provider) {
                    let me = &pending.warm;
                    me.follow(&provider.id, &crate::sandbox_bin::effective_sandbox_release(&places, &provider.id));
                    if me.eligible(&places.sandboxes, &provider).await {
                        me.base_now(&places, &provider, Some(turn)).await;
                    }
                }
                if pending.over() {
                    return;
                }
            }
        });
    }

    /// `provider` as it is now, where it waits for its turn in the
    /// background: for one edited so that no base is to be asked for there,
    /// whose turn then makes none.
    pub fn provider_changed(&self, provider: &SandboxProvider) {
        if let Some(entry) = self.state().pending_background.get_mut(&provider.id) {
            entry.provider = provider.clone();
            entry.asked_again = true;
        }
    }

    /// What stands in for `target`'s base, not ready among `bases`: the one
    /// that did, while it is there still, else the last this hub made that
    /// is (a hub started again on a new release knows them from its disk).
    fn find_fallback(&self, provider: &SandboxProviderId, target: &Target, bases: &[crate::sandboxes::WarmBase]) {
        let made = self.made.as_ref().map(|m| m.of(provider.as_str())).unwrap_or_default();
        let mut state = self.state();
        // Followed another release while it listed, or its base made ready.
        if self.target_in(&state, provider) != *target || state.ready.contains_key(provider) {
            return;
        }
        let had = state.fallback.remove(provider);
        let stands_in = |name: &&String| {
            **name != target.base && may_stand_in(name, &target.version) && !state.spurned.contains(&(provider.clone(), (*name).clone())) && bases.iter().any(|b| b.name == **name && b.ready())
        };
        if let Some(name) = had.iter().chain(made.iter().rev()).find(stands_in).cloned() {
            state.fallback.insert(provider.clone(), name);
        }
    }

    /// [`Warm::base_now`], the one followed alone.
    async fn followed_base(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider, turn: Option<tokio::sync::OwnedSemaphorePermit>) -> Option<String> {
        let sandboxes = &places.sandboxes;
        let target = {
            let state = self.state();
            if let Some(name) = state.ready.get(&provider.id).cloned() {
                // Its older bases' retirement, tried again where it could
                // not list them before (a transient `warm_list` failure
                // takes the provider back out of `retired`): not only after
                // the hub restarts, nor only once this base is found ready
                // anew.
                let retired = state.retired.contains(&provider.id);
                drop(state);
                if !retired {
                    self.retire_older(places, provider);
                }
                return Some(name);
            }
            let target = self.target_in(&state, &provider.id);
            if state.making.get(&provider.id) == Some(&target.base) || state.cooling.get(&provider.id).is_some_and(|c| Instant::now() < c.until) {
                return None;
            }
            if state.quiet.get(&provider.id).is_some_and(|until| Instant::now() < *until) {
                return None;
            }
            target
        };
        let bases = match sandboxes.warm_list(provider).await {
            Ok(bases) => bases,
            Err(why) => {
                self.quiet_for(&provider.id, &target);
                eprintln!("pill-hub: {}'s warm bases could not be listed: {why}", provider.name);
                return None;
            }
        };
        let listed = bases.iter().find(|b| b.name == target.base);
        // Deleted since, by whatever way (one whose answer was lost too).
        if listed.is_none() {
            self.state().stale.remove(&(provider.id.clone(), target.base.clone()));
        }
        match listed {
            Some(base) if base.ready() && !self.state().stale.contains(&(provider.id.clone(), base.name.clone())) => {
                {
                    // Followed another release while it listed: not this one.
                    let mut state = self.state();
                    if self.target_in(&state, &provider.id) != target {
                        return None;
                    }
                    state.now_ready(&provider.id, base.name.clone());
                }
                self.retire_older(places, provider);
                Some(base.name.clone())
            }
            // Being saved (by this hub before it restarted, or another):
            // never made twice, and not asked again for a while.
            Some(base) if base.saving() => {
                self.find_fallback(&provider.id, &target, &bases);
                self.quiet_for(&provider.id, &target);
                None
            }
            _ => {
                self.find_fallback(&provider.id, &target, &bases);
                self.make(places, provider, target, turn);
                None
            }
        }
    }

    /// Whether the provider's older bases were retired (or are being) while
    /// the hub runs.
    pub fn retired_at(&self, provider: &SandboxProviderId) -> bool {
        self.state().retired.contains(provider)
    }

    /// Deletes, off the caller's way and once per provider while the hub
    /// runs, the provider's bases older than the one it follows: those this
    /// hub made under another name, and those named as before staging was
    /// in the name ([`legacy_base`]). Each one deleted, or not, is said.
    fn retire_older(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider) {
        if !self.state().retired.insert(provider.id.clone()) {
            return;
        }
        let (me, places, provider) = (self.clone(), places.clone(), provider.clone());
        tokio::spawn(async move {
            me.retire_older_now(&places.sandboxes, &provider).await;
        });
    }

    /// [`Warm::retire_older`], now. The bases deleted.
    pub async fn retire_older_now(&self, sandboxes: &Sandboxes, provider: &SandboxProvider) -> Vec<String> {
        let target = self.target(&provider.id);
        let current = target.base.as_str();
        let ours = self.made.as_ref().map(|m| m.of(provider.id.as_str())).unwrap_or_default();
        let bases = match sandboxes.warm_list(provider).await {
            Ok(bases) => bases,
            Err(why) => {
                // Tried again at the next base found ready, not only after
                // the hub restarts.
                self.state().retired.remove(&provider.id);
                eprintln!("pill-hub: {}'s older warm bases could not be listed to retire: {why}", provider.name);
                return Vec::new();
            }
        };
        let mut retired = Vec::new();
        // Never one being saved; of those named as before, only one of an
        // older release than the one followed.
        let older = |b: &&crate::sandboxes::WarmBase| ours.contains(&b.name) || (legacy_base(&b.name) && legacy_older(&b.name, &target.version));
        for base in bases.iter().filter(|b| b.name != current && !b.saving()).filter(older) {
            // Followed another release meanwhile: its base is never retired,
            // nor the one that stands in for it.
            {
                let state = self.state();
                if self.target_in(&state, &provider.id).base == base.name || state.fallback.get(&provider.id) == Some(&base.name) {
                    continue;
                }
            }
            match sandboxes.warm_delete(provider, &base.name, false).await {
                Ok(()) => {
                    eprintln!("pill-hub: {}'s warm base {} is retired: the one its sandboxes boot from is {current}", provider.name, base.name);
                    retired.push(base.name.clone());
                }
                Err(why) => eprintln!("pill-hub: {}'s older warm base {} could not be retired yet: {why}", provider.name, base.name),
            }
        }
        // Noted ones gone from the provider (deleted now or before): no
        // longer noted.
        if let Some(made) = &self.made {
            for name in &ours {
                let gone = name.as_str() != current && !bases.iter().any(|b| &b.name == name);
                if gone || retired.contains(name) {
                    made.remove(provider.id.as_str(), name);
                }
            }
        }
        self.retire_repos_behind(&provider.id);
        self.delete_retired_repos(sandboxes, provider).await;
        retired
    }

    /// Has no thread boot from projects' own bases at `provider` made from a
    /// base of a release none boots from any more.
    fn retire_repos_behind(&self, provider: &SandboxProviderId) {
        let mut state = self.state();
        let boots = [Some(self.target_in(&state, provider).base), state.fallback.get(provider).cloned()];
        let old = |r: &RepoBase| r.provider == provider.as_str() && !boots.iter().flatten().any(|base| *base == r.release);
        self.retire_repos_in(&mut state, old);
    }

    /// `provider` is not asked again for a while, as a look for `target`'s
    /// base found: only while that is the one followed still. A look answered
    /// after another release was followed never holds that one's make back.
    fn quiet_for(&self, provider: &SandboxProviderId, target: &Target) {
        let mut state = self.state();
        if self.target_in(&state, provider) == *target {
            state.quiet.insert(provider.clone(), Instant::now() + self.config.miss_quiet);
        }
    }

    /// The base `base` turned out to be gone from the provider: forgotten,
    /// whether it was the one followed or stood in, so the next thread looks
    /// again. Any other changes nothing: one made ready since a sandbox was
    /// asked for from `base` is booted from still.
    pub fn forget(&self, provider: &SandboxProviderId, base: &str) {
        let mut state = self.state();
        if state.ready.get(provider).map(String::as_str) == Some(base) {
            state.ready.remove(provider);
        }
        if state.fallback.get(provider).map(String::as_str) == Some(base) {
            state.fallback.remove(provider);
        }
        if state.boot_failures.get(provider).is_some_and(|(of, _)| of == base) {
            state.boot_failures.remove(provider);
        }
    }

    /// `provider` boots nothing from `base` any more ([`base_lost`]):
    /// forgotten. One it lists as ready still (`listed`) is never taken for
    /// ready again before it is made anew: nor stands in, where it did.
    pub fn lost(&self, provider: &SandboxProviderId, base: &str, listed: bool) {
        self.forget(provider, base);
        let mut state = self.state();
        state.quiet.remove(provider);
        if listed {
            let key = (provider.clone(), base.to_owned());
            if self.target_in(&state, provider).base == base {
                state.stale.insert(key);
            } else {
                state.spurned.insert(key);
            }
        }
    }

    /// The base `base` gave a sandbox that would not run: forgotten, and
    /// not made again until it has waited out the failure. One the
    /// provider no longer follows ([`Warm::follow`]) changes nothing but
    /// that it stands in no more.
    pub fn broke(&self, provider: &SandboxProviderId, base: &str) {
        let mut state = self.state();
        if self.target_in(&state, provider).base != base {
            state.spurn(provider, base);
            return;
        }
        self.put_aside(&mut state, provider, base);
    }

    /// `base`, the one `provider` follows, is not booted from until it has
    /// waited out its failure, nor stands in for the next one's.
    fn put_aside(&self, state: &mut State, provider: &SandboxProviderId, base: &str) {
        state.spurned.insert((provider.clone(), base.to_owned()));
        state.ready.remove(provider);
        state.boot_failures.remove(provider);
        self.failed_in(state, provider);
    }

    /// The base `base` gave a sandbox that was reached: its run of ones
    /// that did not run is over. One booted from again after it was put
    /// aside may stand in again too.
    pub fn note_boot_ok(&self, provider: &SandboxProviderId, base: &str) {
        let mut state = self.state();
        if state.ready.get(provider).map(String::as_str) == Some(base) {
            state.spurned.remove(&(provider.clone(), base.to_owned()));
        }
        if state.boot_failures.get(provider).is_some_and(|(of, _)| of == base) {
            state.boot_failures.remove(provider);
        }
    }

    /// The base `base` gave a sandbox that did not run, or was not reached.
    /// One such may be the provider's own glitch: the base is kept. The
    /// second in a row ([`BOOT_FAILURES_MOST`]) puts it aside, as
    /// [`Warm::broke`] does. Whether it was. One the provider neither
    /// follows nor boots from meanwhile changes nothing.
    pub fn note_boot_failed(&self, provider: &SandboxProviderId, base: &str) -> bool {
        let mut state = self.state();
        let followed = self.target_in(&state, provider).base == base;
        if !followed && state.fallback.get(provider).map(String::as_str) != Some(base) {
            return false;
        }
        let failures = match state.boot_failures.get(provider) {
            Some((of, n)) if of == base => n + 1,
            _ => 1,
        };
        if failures < BOOT_FAILURES_MOST {
            state.boot_failures.insert(provider.clone(), (base.to_owned(), failures));
            return false;
        }
        if followed {
            self.put_aside(&mut state, provider, base);
        } else {
            state.spurn(provider, base);
        }
        true
    }

    /// A failure of `provider`'s base: it waits longer than the last time,
    /// up to [`WarmConfig::backoff_most`]. How long.
    fn failed_in(&self, state: &mut State, provider: &SandboxProviderId) -> Duration {
        let wait = match state.cooling.get(provider) {
            Some(c) if !c.wait.is_zero() => (c.wait * 2).min(self.config.backoff_most),
            _ => self.config.backoff_first,
        };
        state.cooling.insert(provider.clone(), Cooling { until: Instant::now() + wait, wait });
        wait
    }

    /// `provider`'s base was not made for want of a turn to push
    /// ([`crate::sandbox_bin::is_push_limiter_wait`]): no failure of its
    /// own, so it waits only as long as those pushes are paused, and its
    /// next failure waits no longer for it. How long.
    fn waits_its_turn_in(&self, state: &mut State, provider: &SandboxProviderId) -> Duration {
        let short = self.config.miss_quiet.max(crate::sandbox_bin::PUSH_BREAKER_COOLDOWN).min(self.config.backoff_first);
        let wait = state.cooling.get(provider).map_or(Duration::ZERO, |c| c.wait);
        state.cooling.insert(provider.clone(), Cooling { until: Instant::now() + short, wait });
        short
    }

    /// Whether to make `provider`'s base of `target` now, noted as being made
    /// if so: only while it is the one followed, and neither being made,
    /// ready, waiting out a failure, nor at a provider not to be asked again
    /// yet (another caller found it being saved, or could not list it). Asked
    /// under the lock as the make begins, whatever was so before its caller
    /// listed the provider's bases: a make may have begun and ended meanwhile,
    /// and a caller that listed for a release left behind since never takes
    /// the place of the make of the one followed now.
    fn begin_make(&self, provider: &SandboxProviderId, target: &Target) -> bool {
        let mut state = self.state();
        let now = Instant::now();
        let waits = state.cooling.get(provider).is_some_and(|c| now < c.until) || state.quiet.get(provider).is_some_and(|until| now < *until);
        if self.target_in(&state, provider) != *target || state.making.get(provider) == Some(&target.base) || state.ready.contains_key(provider) || waits {
            return false;
        }
        state.making.insert(provider.clone(), target.base.clone());
        true
    }

    /// Makes the provider's base of `target` off the caller's way, if it is
    /// to be ([`Warm::begin_make`]), `turn` held until it ended. How it
    /// ended counts only while the provider still follows `target`: checked
    /// under the same lock [`Warm::follow`] takes, so a base of a release
    /// left behind is never taken as ready, and its failure never cools the
    /// one followed now.
    fn make(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider, target: Target, turn: Option<tokio::sync::OwnedSemaphorePermit>) {
        if !self.begin_make(&provider.id, &target) {
            return;
        }
        let (me, places, provider) = (self.clone(), places.clone(), provider.clone());
        tokio::spawn(async move {
            let _turn = turn;
            let made = me.make_in(&places.sandboxes, Some(&places), &provider, &target).await;
            match me.settle_made(&provider.id, &target, made) {
                MakeEnd::Ready => me.retire_older(&places, &provider),
                // Said each time it fails, which is at most once a wait.
                MakeEnd::Failed(wait, why) => eprintln!("pill-hub: {}'s warm base could not be made, so its sandboxes boot from the one before it, or cold; tried again in {} s: {why}", provider.name, wait.as_secs()),
                MakeEnd::LeftBehind(made) => eprintln!("pill-hub: {}'s warm base {} was made for release {}, which its sandboxes no longer follow: not taken as ready ({})", provider.name, target.base, target.version, if made { "made" } else { "not made" }),
            }
        });
    }

    /// How the make of `provider`'s base of `target` ended counts, under
    /// the lock [`Warm::follow`] takes: ready, or cooling a failure, only
    /// while the provider still follows `target`; else nothing changes
    /// (never the old base taken as ready, never its failure held against
    /// the new one).
    fn settle_made(&self, provider: &SandboxProviderId, target: &Target, made: Result<String, String>) -> MakeEnd {
        let mut state = self.state();
        if state.making.get(provider) == Some(&target.base) {
            state.making.remove(provider);
        }
        // Made anew: whatever one of its name did before says nothing of it.
        if let Ok(name) = &made {
            state.spurned.remove(&(provider.clone(), name.clone()));
        }
        if self.target_in(&state, provider) != *target {
            return MakeEnd::LeftBehind(made.is_ok());
        }
        match made {
            Ok(name) => {
                state.cooling.remove(provider);
                state.boot_failures.remove(provider);
                state.stale.remove(&(provider.clone(), target.base.clone()));
                state.now_ready(provider, name);
                MakeEnd::Ready
            }
            Err(why) if crate::sandbox_bin::is_push_limiter_wait(&why) => MakeEnd::Failed(self.waits_its_turn_in(&mut state, provider), why),
            Err(why) => MakeEnd::Failed(self.failed_in(&mut state, provider), why),
        }
    }

    /// Makes the base `provider` follows now: an isolated staging sandbox,
    /// noted until it is destroyed, readied, saved, and destroyed whatever
    /// came of it. The base's name.
    pub async fn make_now(&self, sandboxes: &Sandboxes, provider: &SandboxProvider) -> Result<String, String> {
        let target = self.target(&provider.id);
        self.make_in(sandboxes, None, provider, &target).await
    }

    /// [`Warm::make_now`], putting the `pill-node` of the release the base
    /// is of into a staging sandbox that has none, or one of another
    /// release ([`crate::sandbox_bin`]).
    pub async fn make_now_with_places(&self, places: &Arc<crate::places::Places>, provider: &SandboxProvider) -> Result<String, String> {
        let target = self.target(&provider.id);
        self.make_in(&places.sandboxes, Some(places), provider, &target).await
    }

    /// Makes `target`'s base: its release and name taken once, as the make
    /// starts, and never worked out again on the way.
    async fn make_in(&self, sandboxes: &Sandboxes, places: Option<&Arc<crate::places::Places>>, provider: &SandboxProvider, target: &Target) -> Result<String, String> {
        let asked = ThreadSandbox {
            image: None,
            // No thread's: named for the base it becomes.
            thread: target.base.clone(),
            project: None,
            from: None,
            inbound: provider.closed_inbound(),
            isolated: provider.supports_isolated_threads(),
            ttl: Some(STAGING_TTL_S),
        };
        // One its provider lists and boots nothing from: out of the way of
        // the one made in its place, under its name.
        if self.state().stale.contains(&(provider.id.clone(), target.base.clone())) {
            sandboxes.warm_delete(provider, &target.base, false).await.map_err(|why| format!("the one there, which boots nothing any more, could not be deleted: {why}"))?;
            // Gone, whatever comes of this make: never asked for again.
            self.state().stale.remove(&(provider.id.clone(), target.base.clone()));
        }
        // Room for it, where those no thread boots from take it up.
        self.retire_repos_behind(&provider.id);
        self.delete_retired_repos(sandboxes, provider).await;
        let in_use = self.begin_staging(sandboxes, provider, &asked).await.map_err(|e| e.said())?;
        let made = self.ready_and_save(sandboxes, places, provider, in_use.sandbox(), target).await;
        self.end_staging(sandboxes, provider, in_use).await;
        made
    }

    /// Makes a staging sandbox, for the base `asked` names it for.
    async fn begin_staging(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, asked: &ThreadSandbox) -> Result<StagingInUse<'_>, PluginError> {
        let staging = sandboxes.create_thread_sandbox(provider, asked).await?;
        // In use and noted on disk in one hold of the state's lock (the
        // ledger's own lock taken inside it, never the other way): a sweep
        // of leftovers sees it as both or neither. Let go only once its
        // destroy was tried and noted.
        let key = (provider.id.to_string(), staging.clone());
        let mut state = self.state();
        state.staging_in_use.insert(key.clone());
        if let Some(ledger) = &self.ledger {
            ledger.add(Leased { provider: key.0.clone(), sandbox: staging, job: format!("warm-base:{}", asked.thread), doomed: false, kept: false });
        }
        Ok(StagingInUse { warm: self, key, ended: false })
    }

    /// Destroys a staging sandbox, whatever came of it: never left behind,
    /// its base saved or not.
    async fn end_staging(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, mut in_use: StagingInUse<'_>) {
        let staging = in_use.sandbox().to_owned();
        let destroyed = sandboxes.destroy(provider, &staging).await;
        in_use.ended = true;
        match destroyed {
            Ok(()) => {
                if let Some(ledger) = &self.ledger {
                    ledger.remove(provider.id.as_str(), &staging);
                }
            }
            Err(why) => {
                if let Some(ledger) = &self.ledger {
                    ledger.doom(provider.id.as_str(), &staging);
                }
                eprintln!("pill-hub: {}'s warm base staging sandbox {staging} could not be destroyed yet: {why}", provider.name);
            }
        }
    }

    /// The base of `scope`'s repositories its threads boot from at
    /// `provider`, where `release` is the one they would boot from without
    /// it: one this hub made of exactly that.
    pub fn repo_base(&self, provider: &SandboxProviderId, release: &str, scope: &RepoScope) -> Option<String> {
        self.repo_base_in(&self.state(), provider, release, scope)
    }

    fn repo_base_in(&self, state: &State, provider: &SandboxProviderId, release: &str, scope: &RepoScope) -> Option<String> {
        state.repos.iter().filter(|r| r.serves(provider, release, scope)).max_by_key(|r| r.made_at).map(|r| r.name.clone())
    }

    /// A thread booted from the base `name` of its project's repositories,
    /// which was behind by `lag`. Whether a newer one is to be made: at once
    /// where it holds a skill its project is given no more, which no thread is
    /// left with, but the provider keeps as long as it keeps that base.
    pub fn repo_base_used(&self, provider: &SandboxProviderId, name: &str, lag: RepoLag) -> bool {
        let now = crate::now_ms();
        let mut state = self.state();
        let Some(base) = state.repos.iter_mut().find(|r| r.provider == provider.as_str() && r.name == name) else { return false };
        base.used_at = now;
        let made_at = base.made_at;
        let older = |than: Duration| u128::try_from(now - made_at).is_ok_and(|age| age > than.as_millis());
        self.note_repos(&state);
        lag.revoked || older(REPO_BASE_OLD) || ((lag.sent_whole || lag.delta_bytes > REPO_DELTA_MOST) && older(REPO_AGAIN))
    }

    /// The base `name` of a project's repositories gave no sandbox its
    /// thread could start in: booted from no more, and deleted. Where it is
    /// the base that `failed` (not one only gone), another is made only once
    /// it has waited that out, longer each time.
    pub fn repo_base_failed(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider, name: &str, failed: bool) {
        {
            let mut state = self.state();
            let Some(scope) = state.repos.iter().find(|r| r.provider == provider.id.as_str() && r.name == name).map(|r| r.scope.clone()) else { return };
            self.retire_repos_in(&mut state, |r| r.provider == provider.id.as_str() && r.name == name);
            if failed {
                self.repos_failed_in(&mut state, (provider.id.clone(), scope));
            }
        }
        let (me, places, provider) = (self.clone(), places.clone(), provider.clone());
        tokio::spawn(async move { me.delete_retired_repos(&places.sandboxes, &provider).await });
    }

    fn repos_failed_in(&self, state: &mut State, key: (SandboxProviderId, String)) -> Duration {
        let wait = state.repos_cooling.get(&key).map_or(self.config.backoff_first, |c| (c.wait * 2).min(self.config.backoff_most));
        state.repos_cooling.insert(key, Cooling { until: Instant::now() + wait, wait });
        wait
    }

    /// Makes a base of a project's repositories off the caller's way: once
    /// however often it is asked for, one at a time at each provider (whose
    /// host may save few at once), and not while the last waits out a
    /// failure. As its turn comes it is made only where it is to be still,
    /// of the base threads boot from then.
    pub fn ensure_repos_in_background(self: &Arc<Self>, places: &Arc<crate::places::Places>, work: RepoWork) {
        if !self.config.enabled {
            return;
        }
        let key = (work.provider.clone(), work.scope.all.clone());
        let turns = {
            let mut state = self.state();
            if state.repos_cooling.get(&key).is_some_and(|c| Instant::now() < c.until) || !state.repos_pending.insert(key.clone()) {
                return;
            }
            state.repos_turns.entry(key.0.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(1))).clone()
        };
        let pending = PendingRepos { warm: self.clone(), key };
        let places = places.clone();
        tokio::spawn(async move {
            let me = &pending.warm;
            let Ok(_turn) = turns.acquire_owned().await else { return };
            let Some(provider) = (work.look)().await else { return };
            if !me.eligible(&places.sandboxes, &provider).await || me.boots_from(&provider.id).as_deref() != Some(&work.release) {
                return;
            }
            let base = RepoBase::new(&provider.id, &work.release, &work.scope, crate::now_ms());
            {
                let mut state = me.state();
                if !me.repos_boot_in(&state, &provider.id, &work.release) {
                    return;
                }
                // Made anew since it was asked for.
                let now = me.repo_base_in(&state, &provider.id, &work.release, &work.scope);
                if now.is_some() && now != work.instead_of {
                    return;
                }
                // Noted before there is one, as not to be booted from: one
                // saved as the hub stops is deleted, never left.
                state.repos_making.insert(base.name.clone());
                state.repos.push(base.clone());
                me.note_repos(&state);
            }
            let made = me.make_repos(&places.sandboxes, &provider, &base, &work.seed, REPOS_WITHIN).await;
            if let Err(why) = me.settle_repos(&pending.key, &base, made) {
                eprintln!("pill-hub: {}'s warm base of a project's repositories could not be made, so its threads' sandboxes boot from {}: {why}", provider.name, work.release);
            }
            me.delete_retired_repos(&places.sandboxes, &provider).await;
        });
    }

    /// Makes `base`: a staging sandbox booted from the release's base (never
    /// from a bare image), given the repositories by `seed` within `within`,
    /// saved, and destroyed whatever came of it.
    async fn make_repos(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, base: &RepoBase, seed: &SeedRepos, within: Duration) -> Result<(), String> {
        let asked = ThreadSandbox {
            image: None,
            // No thread's: named for the base it becomes.
            thread: base.name.clone(),
            project: None,
            from: Some(base.release.clone()),
            inbound: provider.closed_inbound(),
            isolated: provider.supports_isolated_threads(),
            ttl: Some(STAGING_TTL_S),
        };
        let in_use = self.begin_staging(sandboxes, provider, &asked).await.map_err(|error| {
            if let Some(listed) = base_lost(&error) {
                self.lost(&provider.id, &base.release, listed);
            }
            error.said()
        })?;
        let made = async {
            self.staging_runs(sandboxes, provider, in_use.sandbox()).await?;
            let seeded = tokio::time::timeout(within, seed(provider.clone(), in_use.sandbox().to_owned())).await;
            seeded.map_err(|_| format!("its staging sandbox was not given them within {} s", within.as_secs()))??;
            // Noted first: one whose answer never comes may be saved all the same.
            {
                let mut state = self.state();
                state.repos.iter_mut().filter(|r| r.provider == base.provider && r.name == base.name).for_each(|r| r.saving = true);
                self.note_repos(&state);
            }
            let saved = sandboxes.warm_save(provider, &base.name, in_use.sandbox()).await?;
            if saved.name == base.name { Ok(()) } else { Err(format!("it was saved as {}, not as asked", saved.name)) }
        }
        .await;
        self.end_staging(sandboxes, provider, in_use).await;
        made
    }

    /// How the make of `base` ended, for `key` ([`State::repos_cooling`]):
    /// booted from now, in place of any other of its project's there, and
    /// of the one longest unused past [`REPO_BASES_MOST`]; or not, and
    /// waited out (for long, where none is of any use: [`REPO_NO_USE`]). Why
    /// not. One of a release's base no longer booted from by
    /// now takes no one's place, and is left to be deleted.
    fn settle_repos(&self, key: &(SandboxProviderId, String), base: &RepoBase, made: Result<(), String>) -> Result<(), String> {
        let mut state = self.state();
        state.repos_making.remove(&base.name);
        if let Err(why) = made {
            let wait = if why == crate::sandbox_git::NOTHING_SPARED {
                // Nor is the one there of any use.
                self.retire_repos_in(&mut state, |r| r.provider == base.provider && r.scope == base.scope);
                state.repos_cooling.insert(key.clone(), Cooling { until: Instant::now() + REPO_NO_USE, wait: self.config.backoff_first });
                REPO_NO_USE
            } else {
                self.repos_failed_in(&mut state, key.clone())
            };
            return Err(format!("{why} (tried again in {} s at the soonest)", wait.as_secs()));
        }
        state.repos_cooling.remove(key);
        let boots = self.repos_boot_in(&state, &key.0, &base.release);
        if let Some(noted) = state.repos.iter_mut().find(|r| r.provider == base.provider && r.name == base.name) {
            noted.saving = false;
            noted.retired = !boots;
        }
        if !boots {
            eprintln!("pill-hub: the warm base {} of a project's repositories was made from {}, which no thread boots from any more: not booted from, and deleted", base.name, base.release);
            self.note_repos(&state);
            return Ok(());
        }
        let mut here: Vec<(Millis, String)> = state.repos.iter().filter(|r| r.provider == base.provider && !r.retired && r.project != base.project).map(|r| (r.used_at, r.name.clone())).collect();
        here.sort();
        let past = (here.len() + 1).saturating_sub(REPO_BASES_MOST);
        let unused: Vec<String> = here.into_iter().take(past).map(|(_, name)| name).collect();
        self.retire_repos_in(&mut state, |r| r.provider == base.provider && r.name != base.name && (r.project == base.project || unused.contains(&r.name)));
        self.note_repos(&state);
        Ok(())
    }

    /// Has no thread boot from those `which` says any more.
    fn retire_repos_in(&self, state: &mut State, which: impl Fn(&RepoBase) -> bool) {
        let mut any = false;
        for base in state.repos.iter_mut().filter(|r| !r.retired && which(r)) {
            base.retired = true;
            any = true;
        }
        if any {
            self.note_repos(state);
        }
    }

    /// Deletes at `provider` the bases of projects' repositories no thread
    /// boots from any more. One not deleted is kept noted, for the next time;
    /// so is one not there whose save may show yet ([`REPO_SAVE_SHOWS`]).
    pub(crate) async fn delete_retired_repos(&self, sandboxes: &Sandboxes, provider: &SandboxProvider) {
        let retired: Vec<(String, bool)> = {
            let (state, now) = (self.state(), crate::now_ms());
            let may_show = |r: &RepoBase| r.saving && u128::try_from(now - r.made_at).is_ok_and(|age| age <= REPO_SAVE_SHOWS.as_millis());
            state.repos.iter().filter(|r| r.provider == provider.id.as_str() && r.retired && !state.repos_making.contains(&r.name)).map(|r| (r.name.clone(), may_show(r))).collect()
        };
        if retired.is_empty() {
            return;
        }
        let bases = match sandboxes.warm_list(provider).await {
            Ok(bases) => bases,
            Err(why) => return eprintln!("pill-hub: {}'s warm bases could not be listed to delete those of projects' repositories no longer used: {why}", provider.name),
        };
        let mut gone = Vec::new();
        for (name, may_show) in retired {
            match bases.iter().find(|b| b.name == name) {
                Some(base) if base.saving() => continue,
                Some(_) => {
                    if let Err(why) = sandboxes.warm_delete(provider, &name, false).await {
                        eprintln!("pill-hub: {}'s warm base {name} could not be deleted yet: {why}", provider.name);
                        continue;
                    }
                }
                None if may_show => continue,
                None => {}
            }
            gone.push(name);
        }
        let mut state = self.state();
        state.repos.retain(|r| !(r.provider == provider.id.as_str() && gone.contains(&r.name)));
        self.note_repos(&state);
    }

    /// `provider` is being removed: no base of a project's repositories is
    /// made there or booted from any more. Whether any is left there.
    pub fn provider_leaves(&self, provider: &SandboxProviderId) -> bool {
        let mut state = self.state();
        state.left.entry(provider.clone()).or_insert_with(Instant::now);
        self.retire_repos_in(&mut state, |r| r.provider == provider.as_str());
        state.repos.iter().any(|r| r.provider == provider.as_str())
    }

    /// Whether one is to be deleted at `provider`.
    pub(crate) fn repos_to_delete_at(&self, provider: &SandboxProviderId) -> bool {
        let state = self.state();
        state.repos.iter().any(|r| r.provider == provider.as_str() && r.retired && !state.repos_making.contains(&r.name))
    }

    /// Whether a base of a project's repositories is noted at `provider`.
    pub fn repos_noted_at(&self, provider: &SandboxProviderId) -> bool {
        self.state().repos.iter().any(|r| r.provider == provider.as_str())
    }

    /// Deletes those of a provider being removed ([`Warm::provider_leaves`])
    /// while it can be reached still, tried a few times and for so long: its
    /// key may go with it. Any left are deleted as a sweep has them
    /// ([`Warm::delete_retired_repos`]).
    pub async fn delete_repos_leaving(&self, sandboxes: &Sandboxes, provider: &SandboxProvider) {
        let tries = async {
            for tried in 0..REPO_LEAVE_TRIES {
                if tried > 0 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                self.delete_retired_repos(sandboxes, provider).await;
                if !self.repos_noted_at(&provider.id) {
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(REPO_LEAVE_WITHIN, tries).await;
    }

    /// Forgets the bases of projects' repositories at providers that can be
    /// asked nothing any more: those not `known` (in the workspace, or removed
    /// with something left there), and one removed a day ago. Each is said, as
    /// it may be there still. One being made now is not: how that ends says
    /// what becomes of it.
    pub fn forget_repos_out_of_reach(&self, known: &[SandboxProvider]) {
        let mut state = self.state();
        let gave_up: Vec<String> = state.left.iter().filter(|(_, at)| at.elapsed() > REPO_LEFT_TRIED).map(|(id, _)| id.to_string()).collect();
        let (kept, out): (Vec<RepoBase>, Vec<RepoBase>) = std::mem::take(&mut state.repos).into_iter().partition(|r| state.repos_making.contains(&r.name) || known.iter().any(|p| p.id.as_str() == r.provider) && !gave_up.contains(&r.provider));
        state.repos = kept;
        if out.is_empty() {
            return;
        }
        for base in &out {
            eprintln!("pill-hub: the warm base {} is no longer kept track of: its provider {} was removed before it could be deleted there, where it may be still", base.name, base.provider);
        }
        self.note_repos(&state);
    }

    /// Notes [`State::repos`] on disk, under the state's lock.
    fn note_repos(&self, state: &State) {
        let Some(path) = &self.repo_notes else { return };
        let tmp = path.with_extension("json.tmp");
        let written = serde_json::to_vec_pretty(&state.repos).map_err(std::io::Error::other).and_then(|bytes| std::fs::write(&tmp, bytes)).and_then(|()| std::fs::rename(&tmp, path));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("pill-hub: the warm bases of projects' repositories could not be noted at {}: {err}", path.display());
        }
    }

    /// Has no thread boot any more from the bases of projects' repositories
    /// none did for [`REPO_BASE_UNUSED`].
    pub fn retire_unused_repos(&self) {
        let unused = Millis::try_from(REPO_BASE_UNUSED.as_millis()).unwrap_or(Millis::MAX);
        let since = crate::now_ms().saturating_sub(unused);
        self.retire_repos_in(&mut self.state(), |r| r.used_at < since);
    }

    /// Forgets the staging sandboxes noted at providers not `known`: they can
    /// be asked nothing any more. Each is said, as it may be there still.
    pub fn forget_staging_out_of_reach(&self, known: &[SandboxProvider]) {
        let Some(ledger) = &self.ledger else { return };
        for leased in ledger.all().into_iter().filter(|l| !known.iter().any(|p| p.id.as_str() == l.provider)) {
            ledger.forget_out_of_reach(&leased);
        }
    }

    /// Destroys the staging sandboxes left at `providers`: at the hub's start every one noted
    /// but those a base is being made in now (a make may start before the
    /// first sweep), else those whose destroy failed. Any at another provider
    /// is left as it is.
    pub async fn reap_leftovers(&self, sandboxes: &Sandboxes, providers: &[SandboxProvider], only_doomed: bool) {
        let Some(ledger) = &self.ledger else { return };
        // Read in the hold [`Warm::make_in`] notes its staging sandbox in,
        // so none noted on disk is taken for a leftover while in use.
        let leftovers: Vec<Leased> = {
            let state = self.state();
            ledger.all().into_iter().filter(|l| !only_doomed || l.doomed).filter(|l| l.doomed || !state.staging_in_use.contains(&(l.provider.clone(), l.sandbox.clone()))).collect()
        };
        for leased in leftovers {
            let Some(provider) = providers.iter().find(|p| p.id.as_str() == leased.provider) else { continue };
            match sandboxes.destroy_gone_ok_fast(provider, &leased.sandbox).await {
                Ok(_) => ledger.remove(&leased.provider, &leased.sandbox),
                Err(why) => {
                    ledger.doom(&leased.provider, &leased.sandbox);
                    eprintln!("pill-hub: {}'s sandbox {} a job left could not be destroyed yet: {why}", provider.name, leased.sandbox);
                }
            }
        }
    }

    /// The staging sandboxes noted now: tests alone.
    #[doc(hidden)]
    pub fn staging_noted(&self) -> Vec<String> {
        self.ledger.as_ref().map(|l| l.all().into_iter().map(|l| l.sandbox).collect()).unwrap_or_default()
    }

    /// Whether a base for `provider` is being made now: tests alone.
    #[doc(hidden)]
    pub fn making_now(&self, provider: &SandboxProviderId) -> bool {
        self.state().making.contains_key(provider)
    }

    /// Whether `provider` waits for its turn in the background, or is looked
    /// at there now ([`Warm::ensure_in_background`]): tests alone.
    #[doc(hidden)]
    pub fn pending_in_background(&self, provider: &SandboxProviderId) -> bool {
        self.state().pending_background.contains_key(provider)
    }

    /// How long `provider`'s last failure set it to wait, kept (over or
    /// not) until a base is made there: tests alone.
    #[doc(hidden)]
    pub fn cooling_wait(&self, provider: &SandboxProviderId) -> Option<Duration> {
        self.state().cooling.get(provider).map(|c| c.wait)
    }

    /// Whether a base of a project's repositories is asked for at `provider`
    /// and not made yet: tests alone.
    #[doc(hidden)]
    pub fn repos_pending_at(&self, provider: &SandboxProviderId) -> bool {
        self.state().repos_pending.iter().any(|(at, _)| at == provider)
    }

    /// Waits until a staging sandbox runs.
    async fn staging_runs(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, staging: &str) -> Result<(), String> {
        let until = tokio::time::Instant::now() + Duration::from_secs(300);
        let mut every = STATUS_EVERY;
        let mut glitch = None;
        loop {
            match sandboxes.status(provider, staging).await {
                Ok(state) if state == "running" => return Ok(()),
                Ok(state) if state == "not_found" => return Err("its staging sandbox was lost before it ran".into()),
                Ok(_) => every = STATUS_EVERY,
                Err(why) if crate::sandbox_links::is_transient_provider_error(&why) => {
                    glitch = Some(why);
                    every = (every * 2).min(Duration::from_secs(3));
                }
                Err(why) => return Err(why),
            }
            if tokio::time::Instant::now() + every > until {
                return Err(format!("its staging sandbox did not run within 300 s{}", crate::sandbox_links::last_status_said(glitch.as_deref())));
            }
            tokio::time::sleep(every).await;
        }
    }

    async fn ready_and_save(&self, sandboxes: &Sandboxes, places: Option<&Arc<crate::places::Places>>, provider: &SandboxProvider, staging: &str, target: &Target) -> Result<String, String> {
        self.staging_runs(sandboxes, provider, staging).await?;
        // The hub's own in steps, each within what a provider lets one
        // command take; a script a test names, as one.
        let (script, within) = match self.config.staging.as_deref() {
            Some(script) => (script, Duration::from_secs(900)),
            None => (STAGING_READY, READY_WITHIN),
        };
        let port = self.config.port.to_string();
        let command = ["sh", "-c", script, "pill", port.as_str(), target.version.as_str()];
        let mut provisioned = false;
        loop {
            let (code, out, err) = sandboxes.exec_in(provider, staging, &command, None, within).await?;
            if code == Some(0) {
                break;
            }
            // No pill-node (127), or one of another release (2), under the
            // hub's own staging: the base's release's put in, once, and
            // staged again. Only staging's own word for it: a shell's 127
            // or 2 for something else is not a missing or stale pill-node.
            let needs = match code {
                Some(127) => err.contains(crate::sandbox_links::NO_PILL_NODE),
                Some(2) => err.contains(crate::sandbox_links::NOT_RELEASE),
                _ => false,
            };
            if let Some(places) = places.filter(|_| needs && !provisioned && self.config.staging.is_none()) {
                provisioned = true;
                // Never the hub's own in its place: a base is of one
                // release, and is named for it. Never behind the pushes
                // into threads' sandboxes, which boot cold until it is made.
                crate::sandbox_bin::ensure_in_sandbox_by(places, provider, staging, &target.version, false, crate::sandbox_bin::PushTurn::WarmBase.into()).await.map_err(|why| format!("could not put pill-node of release {} into its staging sandbox: {why}", target.version))?;
                continue;
            }
            return Err(format!("its staging command failed: {}", crate::sandbox_bin::exec_failed(code, &out, &err)));
        }
        if self.config.staging.is_none() {
            self.stage_harnesses(sandboxes, provider, staging, target, INSTALL_WITHIN, INSTALLS_BUDGET).await?;
        }
        let saved = sandboxes.warm_save(provider, &target.base, staging).await?;
        if let Some(made) = &self.made {
            made.add(provider.id.as_str(), &saved.name);
        }
        Ok(saved.name)
    }

    /// Installs the shipped harnesses in a staging sandbox, one command
    /// each, [`STAGING_CONCURRENCY`] at once, `each` at most and within
    /// `budget` for them all. One that fails, or whose command never ends,
    /// is said, what it left half-made let go, and the rest go on. Those that
    /// failed are then tried once more, one at a time, in what is left of
    /// `budget`: beside the others, one may only have been too slow. Not where
    /// none at all was installed: that is the provider's network, not their
    /// number. A sandbox from the base installs one still missing before its
    /// first turn that needs it. An error where so few were installed that
    /// the base is not to be saved ([`hollow`]).
    async fn stage_harnesses(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, staging: &str, target: &Target, each: Duration, budget: Duration) -> Result<(), String> {
        use futures_util::stream::{self, StreamExt};
        let until = tokio::time::Instant::now() + budget;
        // Each begun only as one before it ends, its time left taken then.
        let installs = STAGED_HARNESSES.map(|harness| self.stage_harness(sandboxes, provider, staging, target, harness, each, until));
        let mut installed: HashSet<&str> = stream::iter(installs).buffer_unordered(STAGING_CONCURRENCY).filter_map(std::future::ready).collect().await;
        if !installed.is_empty() {
            for harness in STAGED_HARNESSES {
                if !installed.contains(harness) && until.saturating_duration_since(tokio::time::Instant::now()) >= INSTALL_LEAST {
                    eprintln!("pill-hub: {}'s warm base {}: {harness} is tried once more, on its own", provider.name, target.base);
                    installed.extend(self.stage_harness(sandboxes, provider, staging, target, harness, each, until).await);
                }
            }
        }
        let missing: Vec<&str> = STAGED_HARNESSES.into_iter().filter(|harness| !installed.contains(harness)).collect();
        hollow(&missing).map_or(Ok(()), Err)
    }

    /// [`Warm::stage_harnesses`], of `harness`: it, once installed; None
    /// where it was not, which is said.
    #[allow(clippy::too_many_arguments)]
    async fn stage_harness(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, staging: &str, target: &Target, harness: &'static str, each: Duration, until: tokio::time::Instant) -> Option<&'static str> {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        let skipped = |why: &str| eprintln!("pill-hub: {}'s warm base {} has no {harness} yet (left out, a sandbox installs it before its first turn that needs it): {why}", provider.name, target.base);
        if left < INSTALL_LEAST {
            skipped("staging ran out of time");
            return None;
        }
        let within = each.min(left);
        let (port, most) = (self.config.port.to_string(), within.saturating_sub(INSTALL_SPARE).as_secs().max(1).to_string());
        let run = |script: &'static str| ["sh", "-c", script, "pill", port.as_str(), target.version.as_str(), harness, most.as_str()];
        let why = match sandboxes.exec_in(provider, staging, &run(STAGING_INSTALL), None, within).await {
            Ok((Some(0), _, _)) => return Some(harness),
            Ok((code, out, err)) => crate::sandbox_bin::exec_failed(code, &out, &err),
            Err(why) => why,
        };
        skipped(&why);
        let _ = sandboxes.exec_in(provider, staging, &run(STAGING_CLEAN), None, INSTALL_LEAST).await;
        None
    }
}

/// Puts skills into a node's cache of them, as the node itself keeps them
/// (`skill_cache` in its folder, the node's alone; each a folder named for
/// its hash, its files and then its mark, renamed in whole), from a tar on
/// stdin (base64) of each one's archive, `<name>.tgz`; `$@`: each one's folder name
/// and hash. One there already is left. Nothing half-made is left behind, by
/// one ended part way neither; what one killed leaves, [`BAKE_CLEAN`] removes.
const BAKE_SKILLS: &str = r#"set -e
umask 077
r="${PILL_NODE_DATA:-$HOME/.pill/node}/skill_cache"
mkdir -p "$r"
chmod 700 "$r"
s="$r/.stage-warm-$$"
trap 'rm -rf "$s"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
mkdir "$s"
base64 -d | tar -C "$s" -xof -
umask 022
while [ "$#" -ge 2 ]; do
  if [ ! -e "$r/$1" ]; then
    mkdir "$s/$1"
    tar -C "$s/$1" -xozpf "$s/$1.tgz"
    printf '%s\n' "$2" > "$s/$1/.pill-bundle"
    mv "$s/$1" "$r/$1"
  fi
  rm -f "$s/$1.tgz"
  shift 2
done
sync 2>/dev/null || true
"#;

/// Removes what a [`BAKE_SKILLS`] that did not end well left half-made, the
/// folders in it that a skill's own archive lets no one write in too.
const BAKE_CLEAN: &str = r#"c="${PILL_NODE_DATA:-$HOME/.pill/node}/skill_cache"
chmod -R u+rwX "$c"/.stage-warm-* 2>/dev/null || true
rm -rf "$c"/.stage-warm-*
"#;

/// Some skills as [`BAKE_SKILLS`] takes them: its arguments, and the tar.
struct SkillsBaked {
    named: Vec<String>,
    tar: Vec<u8>,
}

/// `skills` packed for [`BAKE_SKILLS`], the small ones first, each call's no
/// more than [`crate::sandbox_git::PIECE`], all of them no more than `most`.
/// One that the hub does not keep whole, that no node would lay out, or that
/// is more than one call carries by itself is left out: a node fetches it
/// before the turn that is given it, as without a base. Blocking.
fn skills_baked(blobs: &crate::skill_blobs::SkillBlobs, skills: &[pill_proto::ResolvedSkill], most: usize) -> Vec<SkillsBaked> {
    use crate::sandbox_git::PIECE;
    // A tar's header and its end, each padded to 512 bytes.
    const END: usize = 1024;
    let held = |packed: usize| 512 + packed.div_ceil(512) * 512;
    let mut sized: Vec<(u64, String, &pill_proto::ResolvedSkill)> =
        skills.iter().filter_map(|skill| Some((pill_proto::resolved_skill_check(skill).ok()?, pill_proto::skill_cache_name(&skill.bundle_hash)?, skill))).collect();
    sized.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    sized.dedup_by(|a, b| a.1 == b.1);
    type Open = (Vec<String>, tar::Builder<Vec<u8>>);
    let (mut calls, mut open) = (Vec::new(), None::<Open>);
    let end = |(named, tar): Open| tar.into_inner().ok().map(|tar| SkillsBaked { named, tar });
    let mut all = 0;
    for (_, name, skill) in sized {
        let Some(packed) = crate::hub_skills::pack(blobs, &skill.files) else { continue };
        let more = held(packed.len());
        if more + END > PIECE || all + more > most {
            continue;
        }
        if open.as_ref().is_some_and(|(_, tar)| tar.get_ref().len() + more + END > PIECE) {
            calls.extend(open.take().and_then(end));
        }
        let (named, tar) = open.get_or_insert_with(|| (Vec::new(), tar::Builder::new(Vec::new())));
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(packed.len() as u64);
        header.set_mode(0o600);
        if tar.append_data(&mut header, format!("{name}.tgz"), packed.as_slice()).is_err() {
            break;
        }
        named.extend([name, skill.bundle_hash.clone()]);
        all += more;
    }
    calls.extend(open.and_then(end));
    calls
}

/// Puts `skills`, those the threads of a project are given at `provider`,
/// into the staging sandbox of the project's own base, so that a sandbox
/// from it has them where its node looks first and fetches none. What the
/// node finds there it checks against the hashes the hub names, file by
/// file, before it uses any. How many were put in. Never the release's base:
/// it is every project's, and a skill may be for some alone. Where a call
/// fails, or they take longer than [`SKILLS_WITHIN`] together, what was left
/// half-made is removed before the base is saved without the rest.
pub(crate) async fn bake_skills(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, blobs: crate::skill_blobs::SkillBlobs, skills: Vec<pill_proto::ResolvedSkill>) -> Result<usize, String> {
    bake_skills_within(sandboxes, provider, sandbox, blobs, skills, SKILLS_WITHIN).await
}

/// [`bake_skills`], all its calls within `within` together.
async fn bake_skills_within(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, blobs: crate::skill_blobs::SkillBlobs, skills: Vec<pill_proto::ResolvedSkill>, within: Duration) -> Result<usize, String> {
    if skills.is_empty() {
        return Ok(0);
    }
    let calls = tokio::task::spawn_blocking(move || skills_baked(&blobs, &skills, SKILLS_BAKED_MOST)).await.map_err(|err| err.to_string())?;
    let until = tokio::time::Instant::now() + within;
    let (all, mut put) = (calls.iter().map(|call| call.named.len() / 2).sum::<usize>(), 0);
    for call in calls {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        // Nothing half-made is there: each before it ended well.
        if left.is_zero() {
            return Err(format!("{put} of {all} were put in within {} s", within.as_secs()));
        }
        let mut command = vec!["sh", "-c", BAKE_SKILLS, "pill"];
        command.extend(call.named.iter().map(String::as_str));
        let why = match sandboxes.exec_in(provider, sandbox, &command, Some(crate::pictures::base64_encode(&call.tar).into_bytes()), BAKE_WITHIN.min(left)).await {
            Ok((Some(0), ..)) => {
                put += call.named.len() / 2;
                continue;
            }
            Ok((code, out, err)) => crate::sandbox_bin::exec_failed(code, &out, &err),
            Err(why) => why,
        };
        let _ = sandboxes.exec_in(provider, sandbox, &["sh", "-c", BAKE_CLEAN], None, BAKE_WITHIN).await;
        return Err(why);
    }
    Ok(put)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hub's staging, run here with only this machine's basic programs
    /// on its `PATH` (no `systemctl`): its exit code and what it said.
    #[cfg(unix)]
    fn staging_here(dir: &std::path::Path, home: &std::path::Path, extra: &std::path::Path, version: &str) -> (Option<i32>, String) {
        let tools = dir.join("tools");
        let out = std::process::Command::new(tools.join("sh"))
            .args(["-c", STAGING, "pill", "41932", version])
            .env_clear()
            .env("PATH", format!("{}:{}", extra.display(), tools.display()))
            .env("HOME", dir)
            .env("PILL_SANDBOX_HOME", home)
            .env("PILL_SYSTEM_ADAPTERS_DIR", dir.join("adapters"))
            .env("PILL_SYSTEM_HARNESSES_DIR", dir.join("managed"))
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// Staging finds a `pill-node` the hub put in first: with none it says
    /// 127, with one of another release 2, so the hub puts its own in.
    #[cfg(unix)]
    #[test]
    fn staging_looks_for_the_pill_node_put_in_first_and_says_why_it_needs_one() {
        use crate::sandbox_git::tests::exec_ready_script;
        let dir = std::env::temp_dir().join(format!("pill-staging-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat"]);
        let (home, image) = (dir.join("home"), dir.join("image"));
        std::fs::create_dir_all(&image).unwrap();
        let node = |path: std::path::PathBuf, version: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            exec_ready_script(&path, &format!("#!{}\necho \"pill-node {version}\"\n", dir.join("tools/sh").display()));
        };
        let (code, said) = staging_here(&dir, &home, &image, "0.1.1-redpill.8");
        assert_eq!(code, Some(127), "{said}");
        assert!(!dir.join("managed").exists(), "nothing installed before pill-node is there");
        // The image's own, of another release.
        node(image.join("pill-node"), "0.1.1-redpill.4");
        let (code, said) = staging_here(&dir, &home, &image, "0.1.1-redpill.8");
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains("0.1.1-redpill.4"), "{said}");
        // The hub's, put in: found before the image's.
        node(home.join("bin/pill-node"), "0.1.1-redpill.8");
        let (code, said) = staging_here(&dir, &home, &image, "0.1.1-redpill.8");
        assert_eq!(code, Some(0), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Staging stamps the `pill-node` it ran: its release, size, time and
    /// path, for the bootstrap of the sandboxes made from the base. One put in
    /// since is stamped anew; with no `stat`, none is left, and none of it is
    /// an error.
    #[cfg(target_os = "linux")]
    #[test]
    fn staging_stamps_the_pill_node_it_ran() {
        use crate::sandbox_git::tests::{exec_ready_script, scratch};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = scratch("staging-stamp");
        crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat", "rm", "mv", "stat"]);
        let (home, image, stamp) = (dir.join("home"), dir.join("image"), dir.join(".pill-node-release"));
        std::fs::create_dir_all(&image).unwrap();
        std::fs::create_dir_all(home.join("bin")).unwrap();
        for version in ["0.1.1-redpill.8", "0.1.1-redpill.10"] {
            let node = home.join("bin/pill-node");
            exec_ready_script(&node, &format!("#!{}\necho \"pill-node {version}\"\n", dir.join("tools/sh").display()));
            let (code, said) = staging_here(&dir, &home, &image, version);
            assert_eq!(code, Some(0), "{said}");
            assert!(!said.contains("stat") && !said.contains(".pill-node-release"), "{said}");
            let (text, meta) = (std::fs::read_to_string(&stamp).unwrap(), std::fs::metadata(&node).unwrap());
            let said: Vec<&str> = text.trim_end().splitn(5, ' ').collect();
            assert_eq!([said[0], said[1], said[2], said[4]], [version, &meta.size().to_string(), &meta.mtime().to_string(), node.to_str().unwrap()]);
            // A test machine that runs systemd may have a unit written.
            assert!(["-", "41932"].contains(&said[3]), "{text}");
            assert_eq!(std::fs::metadata(&stamp).unwrap().permissions().mode() & 0o777, 0o644);
        }
        std::fs::remove_file(dir.join("tools/stat")).unwrap();
        let (code, said) = staging_here(&dir, &home, &image, "0.1.1-redpill.10");
        assert_eq!(code, Some(0), "{said}");
        assert!(!stamp.exists() && !said.contains("stat"), "one that says nothing of this one is let go: {said}");
        let left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|name| name.starts_with(".pill-node-release")).collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project's skills are put where a node keeps them, as it keeps them,
    /// in few calls: none over what one carries, what is over it or not kept
    /// whole left out, and nothing else of the cache touched.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_projects_skills_are_in_its_base_as_a_node_keeps_them() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        use pill_proto::{ResolvedSkill, SkillFileEntry, skill_bundle_hash, skill_cache_name};
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("bake-skills");
        let blobs = crate::skill_blobs::SkillBlobs::new(dir.join("skill_blobs"));
        // Nothing of it packs smaller.
        let noise = |seed: u64, len: usize| {
            let mut n = seed;
            (0..len)
                .map(|_| {
                    n ^= n << 13;
                    n ^= n >> 7;
                    n ^= n << 17;
                    n as u8
                })
                .collect::<Vec<u8>>()
        };
        let skill = |n: u64, more: usize| {
            let entry = |path: &str, bytes: &[u8], executable| SkillFileEntry { path: path.into(), sha256: blobs.put(bytes).unwrap(), size: bytes.len() as u64, executable };
            let files = vec![entry("SKILL.md", format!("# Skill {n}\n").as_bytes(), false), entry("references/data.bin", &noise(n + 1, more), false), entry("scripts/run.sh", b"#!/bin/sh\necho hi\n", true)];
            ResolvedSkill { id: format!("skl_01ARZ3NDEKTSV4RRFFQ69G5F0{n}").parse().unwrap(), slug: format!("skill-{n}"), bundle_hash: skill_bundle_hash(&files), files }
        };
        let mib = 1024 * 1024;
        let (small, twin, wide, wider, too_wide, gone, misnamed) = (skill(1, 100), skill(1, 100), skill(2, mib), skill(3, mib + 1), skill(4, 2 * mib), skill(5, 64), skill(6, 64));
        std::fs::remove_file(dir.join("skill_blobs").join(&gone.files[0].sha256)).unwrap();
        let misnamed = ResolvedSkill { bundle_hash: small.bundle_hash.replace(|c: char| c.is_ascii_digit(), "0"), ..misnamed };
        let skills = vec![too_wide.clone(), wider.clone(), gone.clone(), small.clone(), twin, misnamed.clone(), wide.clone()];

        let calls = skills_baked(&blobs, &skills, SKILLS_BAKED_MOST);
        let named: Vec<Vec<&str>> = calls.iter().map(|call| call.named.iter().skip(1).step_by(2).map(String::as_str).collect()).collect();
        assert_eq!(named, [vec![small.bundle_hash.as_str(), &wide.bundle_hash], vec![wider.bundle_hash.as_str()]], "small ones first, each once");
        assert!(calls.iter().all(|call| call.tar.len() <= crate::sandbox_git::PIECE), "{:?}", calls.iter().map(|call| call.tar.len()).collect::<Vec<_>>());
        assert_eq!(skills_baked(&blobs, &skills, mib).iter().map(|call| call.named.len() / 2).collect::<Vec<_>>(), [1], "no more than it may hold");

        // Run as a provider runs it, in a home of its own, with one there
        // already, and a stranger's file beside it.
        let (home, program) = (dir.join("home"), dir.join("pill-sandbox-skills"));
        let cache = home.join(".pill/node/skill_cache");
        let at = |skill: &ResolvedSkill| cache.join(skill_cache_name(&skill.bundle_hash).unwrap());
        std::fs::create_dir_all(at(&wide)).unwrap();
        std::fs::write(at(&wide).join("kept"), "as it was").unwrap();
        exec_ready_script(&program, &format!("#!/bin/sh\necho call >> '{dir}/calls'\nshift 3\nunset PILL_NODE_DATA\nHOME='{home}' exec \"$@\"\n", dir = dir.display(), home = home.display()));
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let provider = mock_provider(&program);
        assert_eq!(bake_skills(&sandboxes, &provider, "sb-1", blobs.clone(), Vec::new()).await, Ok(0));
        assert!(!dir.join("calls").exists(), "nothing to put in: nothing run");
        assert_eq!(bake_skills(&sandboxes, &provider, "sb-1", blobs.clone(), skills).await, Ok(3));
        assert_eq!(std::fs::read_to_string(dir.join("calls")).unwrap().lines().count(), 2);
        for skill in [&small, &wider] {
            let (at, mode) = (at(skill), |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777);
            assert_eq!(std::fs::read_to_string(at.join(".pill-bundle")).unwrap(), format!("{}\n", skill.bundle_hash));
            for file in &skill.files {
                assert_eq!(std::fs::read(at.join(&file.path)).unwrap(), blobs.get(&file.sha256).unwrap(), "{}", file.path);
                assert_eq!(mode(&at.join(&file.path)), if file.executable { 0o555 } else { 0o444 }, "{}", file.path);
            }
        }
        assert_eq!(std::fs::read_dir(at(&wide)).unwrap().count(), 1, "one there is left as it is");
        assert_eq!(std::fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o700);
        let mut held: Vec<String> = std::fs::read_dir(&cache).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        let mut want = [&small, &wide, &wider].map(|skill| skill_cache_name(&skill.bundle_hash).unwrap());
        held.sort();
        want.sort();
        assert_eq!(held, want, "nothing half-made, and none left out is there");

        // One whose archive is cut short puts nothing in, and is said.
        std::fs::remove_dir_all(&cache).unwrap();
        let cut = crate::pictures::base64_encode(&calls[0].tar[..calls[0].tar.len() / 2]).into_bytes();
        let mut command = vec!["sh", "-c", BAKE_SKILLS, "pill"];
        command.extend(calls[0].named.iter().map(String::as_str));
        let (code, _, _) = sandboxes.exec_in(&provider, "sb-1", &command, Some(cut), BAKE_WITHIN).await.unwrap();
        assert!(code.is_some_and(|code| code != 0), "{code:?}");
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);

        // Nor does one ended part way, whether its own trap is run or not; and
        // nothing of it is taken for put in.
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        for signal in ["HUP", "INT", "TERM", "KILL"] {
            exec_ready_script(&dir.join("tools/mv"), &format!("#!/bin/sh\nkill -s {signal} \"$PPID\"\nexit 1\n"));
            exec_ready_script(&program, &format!("#!/bin/sh\nshift 3\nunset PILL_NODE_DATA\nHOME='{home}' PATH=\"{tools}:$PATH\" exec \"$@\"\n", home = home.display(), tools = dir.join("tools").display()));
            let (code, out, err) = sandboxes.exec_in(&provider, "sb-1", &command, Some(crate::pictures::base64_encode(&calls[0].tar).into_bytes()), BAKE_WITHIN).await.unwrap();
            assert_ne!(code, Some(0), "{signal}: {out}{err}");
            assert_eq!(std::fs::read_dir(&cache).unwrap().count(), usize::from(signal == "KILL"), "{signal}");
            assert!(bake_skills(&sandboxes, &provider, "sb-1", blobs.clone(), vec![small.clone()]).await.is_err(), "{signal}");
            assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0, "{signal}");
        }

        // One killed as it unpacked leaves folders no one may write in: gone
        // all the same. Removed by an `rm` that is refused there as any
        // user's but root's is, whoever runs this.
        let left = cache.join(".stage-warm-1/deep");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("x"), "x").unwrap();
        std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o555)).unwrap();
        exec_ready_script(&dir.join("tools/rm"), "#!/bin/sh\nfor at in \"$@\"; do :; done\n[ -z \"$(find \"$at\" -type d ! -perm -200 2>/dev/null)\" ] || exit 1\nPATH=\"${PATH#*:}\" exec rm \"$@\"\n");
        assert!(bake_skills(&sandboxes, &provider, "sb-1", blobs.clone(), vec![small.clone()]).await.is_err());
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0, "nothing half-made left");

        // All the calls have their time together: one that never ends is given
        // up on with what is left of it, and cleaned up after; what was put in
        // before it stays. With none left, none is made.
        let seconds = Duration::from_secs(5);
        exec_ready_script(&program, &format!("#!/bin/sh\necho call >> '{dir}/late'\nif [ \"$(wc -l < '{dir}/late')\" -eq 2 ]; then mkdir '{cache}/.stage-warm-2'; exec sleep 60; fi\nshift 3\nunset PILL_NODE_DATA\nHOME='{home}' exec \"$@\"\n", dir = dir.display(), cache = cache.display(), home = home.display()));
        let late = || std::fs::read_to_string(dir.join("late")).unwrap_or_default().lines().count();
        let given = || vec![small.clone(), wide.clone(), wider.clone()];
        let why = bake_skills_within(&sandboxes, &provider, "sb-1", blobs.clone(), given(), Duration::ZERO).await.unwrap_err();
        assert!(why.starts_with("0 of 3 ") && late() == 0, "{why}");
        let began = std::time::Instant::now();
        assert!(bake_skills_within(&sandboxes, &provider, "sb-1", blobs.clone(), given(), seconds).await.is_err());
        assert!(began.elapsed() < BAKE_WITHIN / 2, "{:?}", began.elapsed());
        assert_eq!(late(), 3, "two to put them in, and one to clean up");
        assert!(at(&small).join(".pill-bundle").exists() && at(&wide).join(".pill-bundle").exists() && !at(&wider).exists());
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 2, "nothing half-made left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_base_is_keyed_by_release_and_staging_and_older_names_are_known() {
        let n13 = base_name_for("0.1.1-redpill.13", STAGING);
        let n12 = base_name_for("0.1.1-redpill.12", STAGING);
        assert!(n13.starts_with("pill-sandbox-base-v0-1-1-redpill-13-s"), "{n13}");
        assert_ne!(n13, n12, "a new release makes its own base");
        assert_ne!(n13, base_name_for("0.1.1-redpill.13", "echo other"), "new staging makes its own base");
        assert_eq!(n13, base_name_for("0.1.1-redpill.13", STAGING), "the same release and staging: the same base");
        let long = base_name_for(&"9".repeat(200), STAGING);
        assert!(long.len() <= 63 && long.rsplit_once("-s").unwrap().1.len() == 8, "{long}");
        for name in [&n13, &long] {
            assert!(crate::sandboxes::check_base_name(name).is_ok(), "{name}");
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{name}");
        }
        assert!(legacy_base(&base_name("0.1.1-redpill.10")), "a base named before staging was in the name");
        assert!(legacy_base("pill-sandbox-base-v0-2-0"));
        assert!(!legacy_base(&n13) && !legacy_base(&long));
        assert!(!legacy_base("someone-elses-base") && !legacy_base("pill-sandbox-base-v"));
        assert!(legacy_older(&base_name("0.1.1-redpill.10"), "0.1.1-redpill.13"), "an older release's is retired");
        assert!(legacy_older(&base_name("0.1.0"), "0.1.1-redpill.13"));
        assert!(!legacy_older(&base_name("0.1.1-redpill.13"), "0.1.1-redpill.13"), "never this release's own");
        assert!(!legacy_older(&base_name("0.1.1-redpill.14"), "0.1.1-redpill.13"), "never a newer hub's");
        assert!(!legacy_older("pill-sandbox-base-vnot-a-version", "0.1.1-redpill.13"), "never one whose release cannot be read");
        // A harness pin changed: a base of its own.
        assert_eq!(n13, base_name_for_pins("0.1.1-redpill.13", STAGING, HARNESS_PINS_JSON));
        // Claude Code's pin, whatever it is now, moved to another build.
        let pins: serde_json::Value = serde_json::from_str(HARNESS_PINS_JSON).unwrap();
        let claude = pins["harnesses"]["claude-code"]["version"].as_str().expect("the pins name Claude Code's version");
        let repinned = HARNESS_PINS_JSON.replacen(&format!("\"version\": \"{claude}\""), "\"version\": \"0.0.0-repinned\"", 1);
        assert_ne!(repinned, HARNESS_PINS_JSON, "the pins name Claude Code's build");
        assert_ne!(n13, base_name_for_pins("0.1.1-redpill.13", STAGING, &repinned), "new pins make their own base");
        // Two versions cut alike to fit 63 letters never share a base.
        let (a, b) = (format!("1.0.0-{}a", "x".repeat(60)), format!("1.0.0-{}b", "x".repeat(60)));
        assert_ne!(base_name_for(&a, STAGING), base_name_for(&b, STAGING));
    }

    fn follow_config() -> WarmConfig {
        WarmConfig {
            enabled: true,
            base_name: base_name_for("0.1.0", STAGING),
            staging: None,
            port: 41932,
            version: "0.1.0".into(),
            backoff_first: Duration::from_secs(60),
            backoff_most: Duration::from_secs(3600),
            miss_quiet: Duration::from_secs(30),
            ledger: None,
            made: None,
        }
    }

    /// A provider whose sandboxes follow a newer release boots that
    /// release's base, what was known of the old one let go; a make of the
    /// old base that ends after (made or failed) is never taken as ready
    /// nor cools the new one, and a broken old base never puts the new one
    /// aside. Following the same release again changes nothing; following
    /// the hub's own again takes its base back.
    #[test]
    fn warm_bases_follow_the_sandboxes_release_and_a_make_left_behind_counts_for_nothing() {
        let warm = Warm::new(follow_config());
        let (a, b) = (
            SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap(),
            SandboxProviderId::parse("sbx_01JD0000000000000000000002").unwrap(),
        );
        let old = warm.target(&a);
        assert_eq!(old, Target { version: "0.1.0".into(), base: warm.base().to_owned() });
        // The old base was ready, its older ones retired, and a make of it
        // under way.
        warm.state().ready.insert(a.clone(), old.base.clone());
        warm.state().making.insert(a.clone(), old.base.clone());
        warm.state().retired.insert(a.clone());

        warm.follow(&a, "0.2.0");
        let new = warm.target(&a);
        assert_eq!(new, Target { version: "0.2.0".into(), base: base_name_for("0.2.0", STAGING) });
        assert_eq!(warm.target(&b), old, "another provider's own");
        assert!(!warm.state().ready.contains_key(&a), "the old base is not the new one's");
        assert_eq!(warm.state().fallback.get(&a), Some(&old.base), "it stands in until the new one is ready");
        assert!(!warm.retired_at(&a), "retired again once the new one is ready");

        // The old make fails after: nothing cools.
        assert_eq!(warm.settle_made(&a, &old, Err("staging failed".into())), MakeEnd::LeftBehind(false));
        assert!(!warm.cooling(&a), "a failure of the old base never holds the new one back");
        assert!(!warm.state().making.contains_key(&a), "its make let go");
        // Or it is made after: never ready.
        assert_eq!(warm.settle_made(&a, &old, Ok(old.base.clone())), MakeEnd::LeftBehind(true));
        assert!(!warm.state().ready.contains_key(&a));
        // An old base that broke cools nothing either: it stands in no more.
        warm.broke(&a, &old.base);
        assert!(!warm.cooling(&a) && !warm.state().fallback.contains_key(&a));

        // The new one's make counts.
        assert!(matches!(warm.settle_made(&a, &new, Err("no room".into())), MakeEnd::Failed(wait, _) if wait == Duration::from_secs(60)));
        assert!(warm.cooling(&a));
        warm.follow(&a, "0.2.0+abc");
        assert!(warm.cooling(&a), "the same release: nothing changes");
        assert_eq!(warm.settle_made(&a, &new, Ok(new.base.clone())), MakeEnd::Ready);
        assert_eq!(warm.state().ready.get(&a), Some(&new.base));
        assert!(!warm.cooling(&a));
        warm.broke(&a, &new.base);
        assert!(warm.cooling(&a) && !warm.state().ready.contains_key(&a), "the new one broke: put aside");

        // Back to the hub's own: its base again, nothing of the other kept.
        warm.follow(&a, "0.1.0");
        assert_eq!(warm.target(&a), old);
        assert!(!warm.cooling(&a));
    }

    /// A base not made only for want of a turn to push waits as long as
    /// those pushes are paused, however often, never its failures' own
    /// wait, which it neither begins nor lengthens; nor longer than that.
    #[test]
    fn a_base_that_had_no_turn_to_push_is_tried_again_soon() {
        let warm = Warm::new(WarmConfig { backoff_first: Duration::from_secs(900), ..follow_config() });
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let target = warm.target(&a);
        let settle = |why: &str| match warm.settle_made(&a, &target, Err(why.into())) {
            MakeEnd::Failed(wait, _) => wait,
            other => panic!("{other:?}"),
        };
        for said in [crate::sandbox_bin::PUSH_NO_TURN, crate::sandbox_bin::PUSH_BREAKER_SAID, crate::sandbox_bin::PUSH_NO_TURN] {
            assert_eq!(settle(&format!("could not put pill-node of release 0.1.0 into its staging sandbox: {said} …")), Duration::from_secs(30));
            assert!(warm.cooling(&a));
        }
        assert_eq!(settle("no room"), Duration::from_secs(900), "its first failure of its own");
        assert_eq!(settle(crate::sandbox_bin::PUSH_NO_TURN), Duration::from_secs(30));
        assert_eq!(settle("no room"), Duration::from_secs(1800), "its second");

        let quick = Warm::new(WarmConfig { backoff_first: Duration::from_secs(2), ..follow_config() });
        assert!(matches!(quick.settle_made(&a, &target, Err(crate::sandbox_bin::PUSH_NO_TURN.into())), MakeEnd::Failed(wait, _) if wait == Duration::from_secs(2)));
    }

    /// One sandbox a base gave that did not run keeps it; a second in a row
    /// puts it aside. One reached in between, or a base made, forgotten or
    /// left behind, begins the count again.
    #[test]
    fn a_base_is_put_aside_at_its_second_failed_boot_in_a_row() {
        let warm = Warm::new(follow_config());
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let target = warm.target(&a);
        let base = target.base.clone();
        let ready = || warm.state().ready.get(&a) == Some(&base);
        let make = || assert_eq!(warm.settle_made(&a, &target, Ok(base.clone())), MakeEnd::Ready);
        make();
        assert!(!warm.note_boot_failed(&a, "another-base"), "one it no longer follows");
        let clears: [&dyn Fn(); 4] = [&|| warm.note_boot_ok(&a, &base), &make, &|| warm.forget(&a, &base), &|| {
            warm.follow(&a, "0.2.0");
            warm.follow(&a, "0.1.0");
        }];
        for (n, clear) in clears.iter().enumerate() {
            assert!(!warm.note_boot_failed(&a, &base), "{n}");
            assert!(ready() && !warm.cooling(&a), "{n}: kept");
            clear();
            make();
        }
        assert!(!warm.note_boot_failed(&a, &base));
        warm.note_boot_ok(&a, "another-base");
        assert!(warm.note_boot_failed(&a, &base), "the second in a row");
        assert!(!ready() && warm.cooling(&a));
        make();
        assert!(!warm.note_boot_failed(&a, &base), "counted anew");
    }

    /// The base before stands in until the new one is ready, through its
    /// failures: put aside on its own at its second failed boot in a row, or
    /// forgotten where it is gone, never cooling the new one. The first of
    /// two releases moved past stands in for the last; one of a newer
    /// release than the one followed never does; followed again, it is
    /// ready as it was.
    #[test]
    fn the_base_before_stands_in_until_the_new_one_is_ready() {
        let warm = Warm::new(follow_config());
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let old = warm.target(&a).base;
        let fallback = || warm.state().fallback.get(&a).cloned();
        let ready = || warm.state().ready.get(&a).cloned();
        let begin = || {
            *warm.state() = State::default();
            warm.state().ready.insert(a.clone(), old.clone());
            warm.follow(&a, "0.2.0");
            assert_eq!((ready(), fallback()), (None, Some(old.clone())));
            warm.target(&a)
        };

        let new = begin();
        assert!(matches!(warm.settle_made(&a, &new, Err("no room".into())), MakeEnd::Failed(..)));
        assert_eq!(fallback(), Some(old.clone()), "kept while the new one waits out its failure");
        assert_eq!(warm.settle_made(&a, &new, Ok(new.base.clone())), MakeEnd::Ready);
        assert_eq!((ready(), fallback()), (Some(new.base.clone()), None), "retired with the others now");

        // Its boots counted as any base's.
        begin();
        assert!(!warm.note_boot_failed(&a, &old));
        warm.note_boot_ok(&a, &old);
        assert!(!warm.note_boot_failed(&a, &old), "counted anew");
        assert_eq!(fallback(), Some(old.clone()));
        assert!(warm.note_boot_failed(&a, &old), "the second in a row");
        assert!(fallback().is_none() && !warm.cooling(&a), "the new one's make goes on");
        assert!(!warm.note_boot_failed(&a, &old), "one no longer booted from");

        // Gone from the provider.
        begin();
        warm.forget(&a, &old);
        assert_eq!(fallback(), None);

        // Moved past twice before a base was made.
        begin();
        warm.follow(&a, "0.3.0");
        assert_eq!(fallback(), Some(old.clone()));
        // Back to its release: ready as it was.
        warm.follow(&a, "0.1.0");
        assert_eq!((ready(), fallback()), (Some(old.clone()), None));

        // Back from a newer release: its base's `pill-node` would never be
        // downgraded.
        let new = begin();
        assert_eq!(warm.settle_made(&a, &new, Ok(new.base.clone())), MakeEnd::Ready);
        warm.follow(&a, "0.1.0");
        assert_eq!((ready(), fallback()), (None, None));

        for (theirs, ours, may) in [("1.0.4-redpill.6", "1.0.4-redpill.7", true), ("1.0.4-redpill.9", "1.0.4-redpill.10", true), ("1.0.4-redpill.7", "1.0.4-redpill.7", true), ("1.0.4-redpill.8", "1.0.4-redpill.7", false), ("1.0.4", "1.0.4-redpill.7", false)] {
            assert_eq!(may_stand_in(&base_name_for(theirs, "echo"), ours), may, "{theirs} for {ours}");
        }
        assert!(!may_stand_in("someone-elses-base", "1.0.0"));
        // A pre-release that reads as a staging's digest would, and is none.
        for name in [base_name("1.0.0-stage.1"), base_name("1.0.0"), format!("{}-s1234567g", base_name("1.0.0"))] {
            assert!(!may_stand_in(&name, "1.0.0"), "{name}");
        }
    }

    /// A base found gone is forgotten alone: one that stood in, gone after the
    /// one followed was made ready, never takes that one with it, nor what
    /// its boots counted; nor the one followed the one that stands in.
    #[test]
    fn a_base_found_gone_never_takes_another_with_it() {
        let warm = Warm::new(follow_config());
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let old = warm.target(&a).base;
        warm.state().ready.insert(a.clone(), old.clone());
        warm.follow(&a, "0.2.0");
        let new = warm.target(&a);
        assert_eq!(warm.boots_from(&a).as_ref(), Some(&old), "a sandbox asked for from the one that stands in");
        assert_eq!(warm.settle_made(&a, &new, Ok(new.base.clone())), MakeEnd::Ready);
        assert!(!warm.note_boot_failed(&a, &new.base));
        warm.forget(&a, &old);
        assert_eq!(warm.boots_from(&a).as_ref(), Some(&new.base), "the one just made ready is kept");
        assert!(warm.note_boot_failed(&a, &new.base), "its first failed boot counted still");

        // The one followed gone, another standing in: that one is kept.
        *warm.state() = State::default();
        warm.state().ready.insert(a.clone(), new.base.clone());
        warm.state().fallback.insert(a.clone(), old.clone());
        warm.state().boot_failures.insert(a.clone(), (new.base.clone(), 1));
        warm.forget(&a, &new.base);
        assert_eq!(warm.boots_from(&a).as_ref(), Some(&old));
        assert!(warm.state().ready.is_empty() && warm.state().boot_failures.is_empty(), "counted anew once it is back");
        warm.forget(&a, &old);
        assert_eq!(warm.boots_from(&a), None);
    }

    /// The base followed that gave sandboxes that do not run never stands in
    /// for the next release's, however it was found out, though the provider
    /// lists it still and it is the last this hub made; nor where it was
    /// booted from again after its wait. Made anew, or booted since, it does.
    #[test]
    fn a_base_that_broke_while_followed_never_stands_in_for_the_next() {
        let dir = std::env::temp_dir().join(format!("pill-warm-broke-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let warm = Warm::new(WarmConfig { made: Some(dir.join("made.json")), ..follow_config() });
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let old = warm.target(&a);
        let older = base_name_for("0.0.1", STAGING);
        for made in [&older, &old.base] {
            warm.made.as_ref().unwrap().add(a.as_str(), made);
        }
        let bases: Vec<_> = [&older, &old.base].map(|name| crate::sandboxes::WarmBase { name: name.clone(), id: None, gb: None, saved_at: None, state: Some("ready".into()) }).into();
        let broke = || warm.broke(&a, &old.base);
        let twice = || assert!(!warm.note_boot_failed(&a, &old.base) && warm.note_boot_failed(&a, &old.base));
        let listed_again = || {
            twice();
            warm.state().now_ready(&a, old.base.clone());
        };
        let made_anew = || {
            twice();
            assert_eq!(warm.settle_made(&a, &old, Ok(old.base.clone())), MakeEnd::Ready);
        };
        let booted_since = || {
            listed_again();
            warm.note_boot_ok(&a, &old.base);
        };
        let cases: [(&str, &dyn Fn(), &String); 5] = [("broke", &broke, &older), ("two boots", &twice, &older), ("listed again", &listed_again, &older), ("made anew", &made_anew, &old.base), ("booted since", &booted_since, &old.base)];
        for (how, then, stands_in) in cases {
            *warm.state() = State::default();
            warm.state().now_ready(&a, old.base.clone());
            then();
            warm.follow(&a, "0.2.0");
            warm.find_fallback(&a, &warm.target(&a), &bases);
            assert_eq!(warm.state().fallback.get(&a), Some(stands_in), "{how}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A provider's plugin in `dir` that keeps warm bases: each a file under
    /// `bases` (being saved where it holds `saving`), each sandbox made noted
    /// in `made`. With `list-gate` there, its first listing is held (`listing`
    /// there meanwhile) and answers what it saw before, once that is gone; or
    /// fails, with `held-list-fails` there by then.
    #[cfg(unix)]
    fn keeps_bases(dir: &std::path::Path) -> PathBuf {
        std::fs::create_dir_all(dir.join("bases")).unwrap();
        let program = dir.join("pill-sandbox-keeps-bases");
        crate::sandbox_git::tests::exec_ready_script(
            &program,
            r#"#!/bin/sh
here="$(dirname "$0")"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock","create":["project","ttl","from","inbound","isolated"],"fields":{"warm_bases":true}}' ;;
create) echo x >> "$here/made"; echo "$*" >> "$here/made-args"; echo '{"id":"sb-1","state":"running"}' ;;
status) echo '{"id":"sb-1","state":"running"}' ;;
exec) shift 2; exec "$@" ;;
destroy) echo '{"id":"sb-1","state":"destroyed"}' ;;
warm) sub="$1"; shift
  name=""; prev=""; for a in "$@"; do [ "$prev" = "--name" ] && name="$a"; prev="$a"; done
  case "$sub" in
  list) items=""; for b in "$here"/bases/*; do [ -e "$b" ] || continue; s=ready; [ "$(cat "$b")" = saving ] && s=saving; items="$items${items:+,}{\"name\":\"${b##*/}\",\"state\":\"$s\"}"; done
    if [ -e "$here/list-gate" ] && mkdir "$here/listing" 2>/dev/null; then
      while [ -e "$here/list-gate" ]; do sleep 0.05; done
      if [ -e "$here/held-list-fails" ]; then echo '{"error":{"code":"unavailable","message":"not now"}}'; exit 1; fi
    fi
    echo "{\"bases\":[$items],\"next\":null}" ;;
  save) if [ -e "$here/save-lost" ]; then echo "$name" > "$here/late"; echo '{"error":{"code":"timeout","message":"no answer in time"}}'; exit 1; fi
    : > "$here/bases/$name"; echo "{\"name\":\"$name\",\"state\":\"ready\"}" ;;
  delete) if [ -e "$here/delete-fails" ]; then echo '{"error":{"code":"unavailable","message":"not now"}}'; exit 1; fi
    echo "$name" >> "$here/deleted"
    if [ ! -e "$here/bases/$name" ]; then echo '{"error":{"code":"not_found","message":"no such base"}}'; exit 1; fi
    rm -f "$here/bases/$name"; echo "{\"name\":\"$name\",\"deleted\":true}" ;;
  esac ;;
esac
"#,
        );
        program
    }

    /// A hub's places, its record in `dir`, and what is to be held as long.
    #[cfg(unix)]
    fn places_at(dir: &std::path::Path) -> (Arc<crate::places::Places>, impl Sized) {
        let data = dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = data.join("record.db");
        crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&data.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        (crate::places::Places::new(Arc::new(crate::config::Config::at(&data)), record, keys), (transcripts, rx))
    }

    /// Waits for `so`, 20 s at most.
    #[cfg(unix)]
    async fn until(what: &str, so: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !so() {
            assert!(Instant::now() < end, "never: {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// What stands in is only what the provider lists as ready. A hub
    /// started again on a new release, nothing of the last in its memory,
    /// takes the last base it noted as made; never one that broke, one being
    /// saved, one of a newer release, nor one another made.
    #[test]
    fn a_hub_started_again_finds_the_base_before_among_those_it_made() {
        let dir = std::env::temp_dir().join(format!("pill-warm-made-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = WarmConfig { version: "0.3.0".into(), base_name: base_name_for("0.3.0", STAGING), made: Some(dir.join("made.json")), ..follow_config() };
        let warm = Warm::new(config);
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let target = warm.target(&a);
        let [first, second, newer, foreign] = ["0.1.0", "0.2.0", "0.4.0", "0.2.5"].map(|v| base_name_for(v, STAGING));
        for made in [&first, &second, &newer] {
            warm.made.as_ref().unwrap().add(a.as_str(), made);
        }
        let listed = |bases: &[(&String, &str)]| bases.iter().map(|(name, state)| crate::sandboxes::WarmBase { name: (*name).clone(), id: None, gb: None, saved_at: None, state: Some((*state).to_owned()) }).collect::<Vec<_>>();
        let found = |bases: &[(&String, &str)]| {
            warm.find_fallback(&a, &target, &listed(bases));
            warm.state().fallback.get(&a).cloned()
        };
        assert_eq!(found(&[(&first, "ready"), (&second, "ready"), (&newer, "ready"), (&foreign, "ready")]), Some(second.clone()), "the last made of an older release");
        assert_eq!(found(&[(&first, "ready"), (&second, "saving")]), Some(first.clone()), "gone, or not ready: the one before");
        assert_eq!(found(&[(&newer, "ready"), (&foreign, "ready")]), None);
        assert_eq!(found(&[(&first, "ready"), (&second, "ready")]), Some(second.clone()));
        warm.broke(&a, &second);
        assert_eq!(found(&[(&first, "ready"), (&second, "ready")]), Some(first), "never the one that broke again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub started again on a new release, through a provider's plugin: its
    /// base is made before any thread asks, once however often it is asked
    /// for; threads boot from the last release's base meanwhile, which is
    /// retired once the new one is ready. Off, or at a provider that keeps
    /// no warm bases, nothing is made.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_releases_base_is_made_in_the_background_while_the_last_ones_serves() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-background");
        let program = keeps_bases(&dir);
        let (places, _held) = places_at(&dir);
        let mut provider = mock_provider(&program);
        provider.fields.warm_bases = true;

        let gate = dir.join("gate");
        std::fs::write(&gate, "").unwrap();
        let staging = format!("while [ -e '{}' ]; do sleep 0.05; done", gate.display());
        let version = crate::sandbox_bin::hub_release();
        let config = WarmConfig { base_name: base_name_for(&version, &staging), staging: Some(staging.clone()), version, miss_quiet: Duration::ZERO, made: Some(dir.join("made.json")), ..follow_config() };
        let made = || std::fs::read_to_string(dir.join("made")).unwrap_or_default().lines().count();

        let off = Warm::new(WarmConfig { enabled: false, ..config.clone() });
        off.ensure_in_background(&places, provider.clone(), |_| true);
        let warm = Warm::new(config);
        warm.ensure_in_background(&places, mock_provider(&program), |_| true);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(made() == 0 && !warm.making_now(&provider.id) && !off.making_now(&provider.id));

        let last = base_name_for("0.0.1", &staging);
        std::fs::write(dir.join("bases").join(&last), "").unwrap();
        warm.made.as_ref().unwrap().add(provider.id.as_str(), &last);
        for _ in 0..5 {
            warm.ensure_in_background(&places, provider.clone(), |_| true);
        }
        let until = Instant::now() + Duration::from_secs(20);
        while made() == 0 {
            assert!(Instant::now() < until, "never made");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        for _ in 0..5 {
            assert_eq!(warm.ready_base(&places, &provider).await.as_ref(), Some(&last), "the last release's meanwhile");
        }
        std::fs::remove_file(&gate).unwrap();
        while warm.ready_base(&places, &provider).await.as_deref() != Some(warm.base()) || dir.join("bases").join(&last).exists() {
            assert!(Instant::now() < until, "never ready, or the last one never retired");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(made(), 1, "made once");
        assert!(warm.state().fallback.is_empty() && dir.join("bases").join(warm.base()).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's look at the bases of a provider of its own (`at`, its folder
    /// in `dir`), held once it saw them until `list-gate` there is removed.
    /// Looks after it are not held.
    #[cfg(unix)]
    async fn held_look(dir: &std::path::Path, places: &Arc<crate::places::Places>, at: &str, config: WarmConfig) -> (PathBuf, SandboxProvider, Arc<Warm>, tokio::task::JoinHandle<Option<String>>) {
        let here = dir.join(at);
        let mut provider = crate::sandbox_git::tests::mock_provider(&keeps_bases(&here));
        provider.fields.warm_bases = true;
        provider.id = SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{at}")).unwrap();
        std::fs::write(here.join("list-gate"), "").unwrap();
        let warm = Warm::new(config);
        let asked = tokio::spawn({
            let (warm, places, provider) = (warm.clone(), places.clone(), provider.clone());
            async move { warm.ready_base(&places, &provider).await }
        });
        until("the held look", || here.join("listing").exists()).await;
        (here, provider, warm, asked)
    }

    /// How many sandboxes the provider in `here` ([`keeps_bases`]) made.
    #[cfg(unix)]
    fn made_at(here: &std::path::Path) -> usize {
        std::fs::read_to_string(here.join("made")).unwrap_or_default().lines().count()
    }

    /// The release followed moves on while a thread's look at the bases of the
    /// one before is still out: that look, once answered, begins no make, so
    /// the new release's is made once and stays the one noted as being made.
    /// Nor does a look begin another make of a base made ready meanwhile: the
    /// thread boots from it, not from the one that stood in.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_answered_after_the_release_moved_on_begins_no_make() {
        use crate::sandbox_git::tests::scratch;
        let dir = scratch("warm-raced");
        let (places, _held) = places_at(&dir);
        let gate = dir.join("gate");
        std::fs::write(&gate, "").unwrap();
        let staging = format!("while [ -e '{}' ]; do sleep 0.05; done", gate.display());
        let config = WarmConfig { base_name: base_name_for("0.1.0", &staging), staging: Some(staging.clone()), miss_quiet: Duration::ZERO, ..follow_config() };

        let (here, provider, warm, asked) = held_look(&dir, &places, "11", config.clone()).await;
        warm.follow(&provider.id, "0.2.0");
        let new = warm.target(&provider.id).base;
        let making = || warm.state().making.get(&provider.id).cloned();
        assert_eq!(warm.ready_base(&places, &provider).await, None);
        assert_eq!(making().as_ref(), Some(&new));
        std::fs::remove_file(here.join("list-gate")).unwrap();
        assert_eq!(asked.await.unwrap(), None);
        assert_eq!(making().as_ref(), Some(&new), "never the one left behind in its place");
        assert_eq!(warm.ready_base(&places, &provider).await, None);
        std::fs::remove_file(&gate).unwrap();
        until("the new one ready", || warm.state().ready.get(&provider.id) == Some(&new)).await;
        assert_eq!(made_at(&here), 1, "made once, and nothing else");

        let config = WarmConfig { made: Some(dir.join("made.json")), ..config };
        let (here, provider, warm, asked) = held_look(&dir, &places, "12", config).await;
        let last = base_name_for("0.0.1", &staging);
        warm.made.as_ref().unwrap().add(provider.id.as_str(), &last);
        warm.state().fallback.insert(provider.id.clone(), last);
        let target = warm.target(&provider.id);
        assert_eq!(warm.settle_made(&provider.id, &target, Ok(target.base.clone())), MakeEnd::Ready);
        std::fs::remove_file(here.join("list-gate")).unwrap();
        assert_eq!(asked.await.unwrap(), Some(target.base), "the one just made ready");
        assert!(!warm.making_now(&provider.id) && warm.state().fallback.is_empty());
        assert_eq!(made_at(&here), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another thread's make begins and fails, or another look finds the
    /// provider is not to be asked again yet, while a thread's look is still
    /// out: that look, once answered, begins no make before the wait is over,
    /// nor changes how long it is.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_answered_while_a_wait_set_meanwhile_lasts_begins_no_make() {
        let dir = crate::sandbox_git::tests::scratch("warm-raced-waits");
        let (places, _held) = places_at(&dir);
        let staged = |staging: &str| WarmConfig { base_name: base_name_for("0.1.0", staging), staging: Some(staging.to_owned()), ..follow_config() };

        let (here, provider, warm, asked) = held_look(&dir, &places, "13", staged("exit 1")).await;
        assert_eq!(warm.ready_base(&places, &provider).await, None);
        until("the other's make failed", || warm.cooling(&provider.id) && !warm.making_now(&provider.id)).await;
        std::fs::remove_file(here.join("list-gate")).unwrap();
        assert_eq!(asked.await.unwrap(), None);
        assert!(!warm.making_now(&provider.id) && warm.cooling(&provider.id));
        assert_eq!(warm.cooling_wait(&provider.id), Some(follow_config().backoff_first), "one failure's wait");
        assert_eq!(made_at(&here), 1, "the one that failed alone");

        let (here, provider, warm, asked) = held_look(&dir, &places, "14", staged("exit 0")).await;
        warm.quiet_for(&provider.id, &warm.target(&provider.id));
        std::fs::remove_file(here.join("list-gate")).unwrap();
        assert_eq!(asked.await.unwrap(), None);
        assert!(!warm.making_now(&provider.id) && made_at(&here) == 0, "one may be being saved there");
        // That wait over, the next look makes it.
        warm.state().quiet.clear();
        assert_eq!(warm.ready_base(&places, &provider).await, None);
        until("made after", || warm.state().ready.contains_key(&provider.id)).await;
        assert_eq!(made_at(&here), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's look finds the base being saved, or cannot list the
    /// provider's: it is not asked again for a while. Where the release
    /// followed moved on while that look was out, the new one's base is made
    /// at the next ask all the same.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_answered_after_the_release_moved_on_never_quiets_the_new_one() {
        let dir = crate::sandbox_git::tests::scratch("warm-raced-quiet");
        let (places, _held) = places_at(&dir);
        let config = WarmConfig { base_name: base_name_for("0.1.0", "exit 0"), staging: Some("exit 0".into()), ..follow_config() };
        for (at, saving, moved) in [("15", true, true), ("16", false, true), ("17", true, false), ("18", false, false)] {
            let here = dir.join(at);
            if saving {
                std::fs::create_dir_all(here.join("bases")).unwrap();
                std::fs::write(here.join("bases").join(&config.base_name), "saving").unwrap();
            } else {
                std::fs::create_dir_all(&here).unwrap();
                std::fs::write(here.join("held-list-fails"), "").unwrap();
            }
            let (here, provider, warm, asked) = held_look(&dir, &places, at, config.clone()).await;
            if moved {
                warm.follow(&provider.id, "0.2.0");
            }
            std::fs::remove_file(here.join("list-gate")).unwrap();
            assert_eq!(asked.await.unwrap(), None, "{at}");
            assert_eq!(warm.state().quiet.contains_key(&provider.id), !moved, "{at}: only for the release it looked for");
            assert_eq!(warm.ready_base(&places, &provider).await, None, "{at}");
            if moved {
                let new = warm.target(&provider.id).base;
                until("the new one ready", || warm.state().ready.get(&provider.id) == Some(&new)).await;
            }
            assert!(!warm.making_now(&provider.id), "{at}");
            assert_eq!(made_at(&here), usize::from(moved), "{at}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bases asked for in the background are made at no more than
    /// [`BACKGROUND_PROVIDERS`] providers at once, the others' after; a
    /// thread asking at one still waiting is not held up by it, and each is
    /// made once.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bases_are_made_in_the_background_at_a_few_providers_at_once() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-few");
        let (places, _held) = places_at(&dir);
        let gate = dir.join("gate");
        std::fs::write(&gate, "").unwrap();
        let staging = format!("while [ -e '{}' ]; do sleep 0.05; done", gate.display());
        let version = crate::sandbox_bin::hub_release();
        let warm = Warm::new(WarmConfig { base_name: base_name_for(&version, &staging), staging: Some(staging), version, miss_quiet: Duration::ZERO, ..follow_config() });
        let providers: Vec<SandboxProvider> = (21..25)
            .map(|n| {
                let mut provider = mock_provider(&keeps_bases(&dir.join(n.to_string())));
                provider.fields.warm_bases = true;
                provider.id = SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{n}")).unwrap();
                provider
            })
            .collect();
        for provider in &providers {
            warm.ensure_in_background(&places, provider.clone(), |_| true);
        }
        let making = || warm.state().making.len();
        until("as many as may be", || making() == BACKGROUND_PROVIDERS).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(making(), BACKGROUND_PROVIDERS, "no more at once");
        let waiting = providers.iter().find(|p| !warm.making_now(&p.id)).unwrap();
        assert_eq!(warm.ready_base(&places, waiting).await, None);
        assert!(warm.making_now(&waiting.id), "a thread's never waits its turn");
        std::fs::remove_file(&gate).unwrap();
        until("every one ready", || warm.state().ready.len() == providers.len()).await;
        until("every turn back", || warm.background.available_permits() == BACKGROUND_PROVIDERS).await;
        for n in 21..25 {
            assert_eq!(std::fs::read_to_string(dir.join(n.to_string()).join("made")).unwrap().lines().count(), 1, "{n}: made once");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Asked for again and again while it waits for its turn, a provider's
    /// base waits once; as its turn comes it is made of the release followed
    /// then, never the one left behind meanwhile, and not at all where it is
    /// not to be any more. Its look over, it may be asked for again.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_base_waits_for_one_turn_and_is_made_of_the_release_followed_then() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-turn");
        let (places, _held) = places_at(&dir);
        let version = crate::sandbox_bin::hub_release();
        let config = WarmConfig { base_name: base_name_for(&version, "exit 0"), staging: Some("exit 0".into()), version, miss_quiet: Duration::ZERO, ..follow_config() };
        let warm = Warm::new(config);
        let [provider, unused] = ["31", "32"].map(|n| {
            let mut provider = mock_provider(&keeps_bases(&dir.join(n)));
            provider.fields.warm_bases = true;
            provider.id = SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{n}")).unwrap();
            provider
        });
        let turns = warm.background.clone().acquire_many_owned(BACKGROUND_PROVIDERS as u32).await.unwrap();
        for _ in 0..50 {
            warm.ensure_in_background(&places, provider.clone(), |_| true);
            warm.ensure_in_background(&places, unused.clone(), |_| false);
        }
        assert_eq!(warm.state().pending_background.len(), 2);
        assert_eq!(Arc::strong_count(&warm), 3, "one waiting for each provider, never one for each ask");

        // What it followed as it was asked for is not what is followed now.
        warm.follow(&provider.id, "0.0.1");
        let behind = warm.target(&provider.id).base;
        assert_ne!(behind, warm.base());
        drop(turns);
        until("made ready", || warm.state().ready.contains_key(&provider.id)).await;
        assert_eq!(warm.boots_from(&provider.id).as_deref(), Some(warm.base()), "of the release followed as its turn came");
        assert!(dir.join("31/bases").join(warm.base()).exists() && !dir.join("31/bases").join(&behind).exists());
        assert_eq!(std::fs::read_to_string(dir.join("31/made")).unwrap().lines().count(), 1, "made once");
        until("none pending", || warm.state().pending_background.is_empty()).await;
        assert!(!dir.join("32/made").exists() && !warm.making_now(&unused.id), "not to be made any more");

        warm.ensure_in_background(&places, unused.clone(), |_| true);
        until("asked for again", || warm.state().ready.contains_key(&unused.id)).await;
        until("every turn back", || warm.background.available_permits() == BACKGROUND_PROVIDERS).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Asked for again while it is looked at, a provider is looked at once
    /// more as it is then: of the release moved on to meanwhile, or not at
    /// all where it was edited so that no base is to be made there. Edited
    /// while it waits for its turn, it is as edited once that comes.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_provider_asked_for_again_meanwhile_is_looked_at_once_more_as_it_is_then() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-again");
        let (places, _held) = places_at(&dir);
        let version = crate::sandbox_bin::hub_release();
        let config = WarmConfig { base_name: base_name_for(&version, "exit 0"), staging: Some("exit 0".into()), version, miss_quiet: Duration::ZERO, ..follow_config() };
        let warm = Warm::new(config);
        let at = |n: &str| {
            let here = dir.join(n);
            let mut provider = mock_provider(&keeps_bases(&here));
            provider.fields.warm_bases = true;
            provider.id = SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{n}")).unwrap();
            (here, provider)
        };
        let bases = |here: &std::path::Path| {
            let mut names: Vec<String> = std::fs::read_dir(here.join("bases")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let templated = |p: &SandboxProvider| SandboxProvider { default_image: Some("mine".into()), ..p.clone() };
        let still = |p: &SandboxProvider| p.default_image.is_none();

        // Its first look held: the release it looked for is one moved past.
        let (here, provider) = at("51");
        std::fs::write(here.join("list-gate"), "").unwrap();
        warm.ensure_in_background(&places, provider.clone(), still);
        until("its look", || here.join("listing").exists()).await;
        warm.ensure_in_background(&places, provider.clone(), still);
        warm.follow(&provider.id, "0.0.1");
        std::fs::remove_file(here.join("list-gate")).unwrap();
        until("the one followed made", || warm.state().ready.get(&provider.id).is_some_and(|b| b == warm.base())).await;
        until("its look over", || !warm.pending_in_background(&provider.id)).await;
        assert_eq!(bases(&here), [warm.base().to_owned()]);

        // Given a template of its own while it waits for its turn, by an ask
        // or as told: none is made.
        for (n, told) in [("52", false), ("53", true)] {
            let turns = warm.background.clone().acquire_many_owned(BACKGROUND_PROVIDERS as u32).await.unwrap();
            let (here, provider) = at(n);
            warm.ensure_in_background(&places, provider.clone(), still);
            if told {
                warm.provider_changed(&templated(&provider));
            } else {
                warm.ensure_in_background(&places, templated(&provider), still);
            }
            drop(turns);
            until("its look over", || !warm.pending_in_background(&provider.id)).await;
            assert!(!here.join("made").exists() && !warm.making_now(&provider.id), "{n}: billed for nothing");
        }
        // So is one that keeps no warm bases any more; and nothing is noted
        // of one not waiting.
        let turns = warm.background.clone().acquire_many_owned(BACKGROUND_PROVIDERS as u32).await.unwrap();
        let (here, mut provider) = at("54");
        warm.provider_changed(&provider);
        assert!(!warm.pending_in_background(&provider.id));
        warm.ensure_in_background(&places, provider.clone(), still);
        provider.fields.warm_bases = false;
        warm.ensure_in_background(&places, provider.clone(), still);
        drop(turns);
        until("its look over", || !warm.pending_in_background(&provider.id)).await;
        assert!(!here.join("made").exists());
        until("every turn back", || warm.background.available_permits() == BACKGROUND_PROVIDERS).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A base its provider lists as ready and boots nothing from is not
    /// taken for ready again: it is deleted there, and made anew under its
    /// name. One that only stood in stands in no more.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_base_listed_that_boots_nothing_is_deleted_and_made_anew() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-stale");
        let (places, _held) = places_at(&dir);
        let version = crate::sandbox_bin::hub_release();
        let warm = Warm::new(WarmConfig { base_name: base_name_for(&version, "exit 0"), staging: Some("exit 0".into()), version, miss_quiet: Duration::ZERO, ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let kept = dir.join("bases").join(warm.base());
        std::fs::write(&kept, "the old image's").unwrap();
        assert_eq!(warm.ready_base(&places, &provider).await.as_deref(), Some(warm.base()));

        warm.lost(&provider.id, warm.base(), false);
        assert_eq!(warm.ready_base(&places, &provider).await.as_deref(), Some(warm.base()), "only looked for again");
        warm.lost(&provider.id, warm.base(), true);
        assert_eq!(warm.ready_base(&places, &provider).await, None, "listed still, and never taken for ready");
        until("made anew", || warm.state().ready.contains_key(&provider.id)).await;
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "", "deleted, and saved again");
        assert!(warm.state().stale.is_empty() && !warm.cooling(&provider.id));
        assert_eq!(std::fs::read_to_string(dir.join("made")).unwrap().lines().count(), 1);

        warm.state().fallback.insert(provider.id.clone(), "an-older-one".into());
        warm.lost(&provider.id, "an-older-one", true);
        assert!(warm.state().fallback.is_empty() && warm.state().spurned.contains(&(provider.id.clone(), "an-older-one".to_owned())));
        assert!(warm.state().ready.contains_key(&provider.id), "the one followed is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scope_of(project: char, repos: char) -> RepoScope {
        RepoScope { project: project.to_string().repeat(64), all: format!("{project}{repos}").repeat(32) }
    }

    /// `n` milliseconds ago.
    fn ago(n: u64) -> Millis {
        crate::now_ms() - Millis::try_from(n).unwrap()
    }

    /// A base of a project's repositories noted as made and booted from.
    fn noted(provider: &SandboxProviderId, release: &str, scope: &RepoScope, at: Millis) -> RepoBase {
        RepoBase { retired: false, ..RepoBase::new(provider, release, scope, at) }
    }

    /// A base of a project's repositories is given to that project's threads
    /// alone, with the same repositories and accounts, at the provider and
    /// from the release's base it was made from; its name holds only
    /// lowercase letters, digits and `-`, 63 at most, and is none a release's
    /// base could have. What a hub noted serves it once it is started again,
    /// and only what it noted.
    #[test]
    fn a_projects_base_is_given_to_none_but_its_own_threads() {
        let dir = std::env::temp_dir().join(format!("pill-warm-repos-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = WarmConfig { made: Some(dir.join("made.json")), ..follow_config() };
        let warm = Warm::new(config.clone());
        let [a, b] = ["1", "2"].map(|n| SandboxProviderId::parse(&format!("sbx_01JD000000000000000000000{n}")).unwrap());
        let release = warm.base().to_owned();
        let ours = scope_of('a', '1');
        let base = noted(&a, &release, &ours, ago(1000));
        {
            let mut state = warm.state();
            state.repos.push(base.clone());
            warm.note_repos(&state);
        }
        for warm in [&warm, &Warm::new(config.clone())] {
            assert_eq!(warm.repo_base(&a, &release, &ours).as_ref(), Some(&base.name));
            for (provider, release, scope) in [
                (&a, release.as_str(), scope_of('b', '1')),
                (&a, &release, scope_of('a', '2')),
                // As if two digests began alike, or were given apart.
                (&a, &release, RepoScope { all: ours.all.clone(), project: scope_of('b', '1').project }),
                (&a, &release, RepoScope { all: scope_of('b', '1').all, project: ours.project.clone() }),
                (&a, "pill-sandbox-base-v9-9-9-s00000000", ours.clone()),
                (&b, &release, ours.clone()),
            ] {
                assert_eq!(warm.repo_base(provider, release, &scope), None, "{provider} {release} {scope:?}");
            }
        }
        std::fs::remove_file(dir.join(REPO_NOTES)).unwrap();
        assert_eq!(Warm::new(config).repo_base(&a, &release, &ours), None, "one not noted is never found by its name");

        for at in [0, 1, 1_800_000_000_000, 17_592_186_044_415] {
            let name = RepoBase::new(&a, &base_name_for(&"9".repeat(200), STAGING), &ours, at).name;
            assert!(name.len() <= 63 && crate::sandboxes::check_base_name(&name).is_ok(), "{name}");
            assert!(name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') && !name.ends_with('-'), "{name}");
            assert!(name.starts_with(REPO_PREFIX) && !name.starts_with(BASE_PREFIX) && !legacy_base(&name) && !may_stand_in(&name, "9.9.9"), "{name}");
        }
        assert_ne!(RepoBase::new(&a, &release, &ours, 5).name, RepoBase::new(&a, &release, &ours, 6).name, "each made is its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only a base that was behind has a newer one made: hours old, sent much
    /// of what changed, or one of its repositories whole; or one that holds a
    /// skill its project is given no more.
    #[test]
    fn a_projects_base_is_renewed_only_once_it_is_behind() {
        let warm = Warm::new(follow_config());
        let a = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let hour = 3_600_000;
        let (new, old) = (noted(&a, "r", &scope_of('a', '1'), ago(5 * hour)), noted(&a, "r", &scope_of('b', '1'), ago(7 * hour)));
        warm.state().repos.extend([new.clone(), old.clone()]);
        let used = |name: &str, delta_bytes, sent_whole| warm.repo_base_used(&a, name, RepoLag { delta_bytes, sent_whole, revoked: false });
        let fresh = noted(&a, "r", &scope_of('c', '1'), ago(10 * 60_000));
        warm.state().repos.push(fresh.clone());
        assert!(!used(&fresh.name, 0, true), "sent whole each time, it is not made anew after each thread");
        assert!(!used(&fresh.name, u64::MAX, false), "nor for much that changed each time");
        assert!(!used(&new.name, 0, false) && !used(&new.name, 2 * 1024 * 1024, false));
        assert!(used(&new.name, 2 * 1024 * 1024 + 1, false));
        assert!(used(&new.name, 0, true));
        assert!(used(&old.name, 0, false));
        assert!(!used("another", u64::MAX, true));
        let revoked = |name: &str| warm.repo_base_used(&a, name, RepoLag { revoked: true, ..RepoLag::default() });
        assert!(revoked(&fresh.name) && revoked(&new.name) && !revoked("another"), "a skill its project is given no more: at once, however new");
        assert!(warm.state().repos.iter().all(|r| r.used_at > r.made_at), "noted as used");
    }

    /// A newer base takes the place of its project's last, whatever that was
    /// of; the one longest unused goes past the most kept at a provider, and
    /// no other provider's. One that failed waits, twice as long the next
    /// time, and leaves the one there.
    #[test]
    fn a_projects_newer_base_takes_the_place_of_its_last_and_few_are_kept() {
        let warm = Warm::new(follow_config());
        let [a, b] = ["1", "2"].map(|n| SandboxProviderId::parse(&format!("sbx_01JD000000000000000000000{n}")).unwrap());
        let served = || {
            let mut names: Vec<String> = warm.state().repos.iter().filter(|r| !r.retired).map(|r| r.name.clone()).collect();
            names.sort();
            names
        };
        let make = |provider: &SandboxProviderId, scope: &RepoScope, at: Millis, made: Result<(), String>| {
            let base = RepoBase::new(provider, "r", scope, at);
            warm.state().repos.push(base.clone());
            (base.name.clone(), warm.settle_repos(&(provider.clone(), scope.all.clone()), &base, made))
        };
        for provider in [&a, &b] {
            warm.state().now_ready(provider, "r".into());
        }
        let projects: Vec<char> = ('a'..='z').take(REPO_BASES_MOST).collect();
        for (n, project) in projects.iter().enumerate() {
            make(&a, &scope_of(*project, '1'), ago(100_000 - 1000 * n as u64), Ok(())).1.unwrap();
        }
        make(&b, &scope_of('a', '1'), ago(500_000), Ok(())).1.unwrap();
        assert_eq!(served().len(), REPO_BASES_MOST + 1);

        // Its repositories changed: in place of its last.
        let last = warm.repo_base(&a, "r", &scope_of('c', '1')).unwrap();
        let (failed, why) = make(&a, &scope_of('c', '2'), ago(900), Err("no room".into()));
        assert!(why.unwrap_err().starts_with("no room (tried again in 60 s"));
        assert!(served().contains(&last) && !served().contains(&failed));
        assert!(make(&a, &scope_of('c', '2'), ago(800), Err("no room".into())).1.unwrap_err().contains("in 120 s"));
        let (newer, _) = make(&a, &scope_of('c', '2'), ago(700), Ok(()));
        assert!(!served().contains(&last) && served().contains(&newer) && served().len() == REPO_BASES_MOST + 1);
        assert!(warm.state().repos_cooling.is_empty());

        // One more project: the first is used since, so the second goes.
        let first = warm.repo_base(&a, "r", &scope_of('a', '1')).unwrap();
        warm.repo_base_used(&a, &first, RepoLag::default());
        let (one_more, _) = make(&a, &scope_of('z', '1'), ago(600), Ok(()));
        assert!(served().contains(&one_more) && served().contains(&first));
        assert_eq!(warm.repo_base(&a, "r", &scope_of('b', '1')), None);
        assert!(warm.repo_base(&b, "r", &scope_of('a', '1')).is_some(), "another provider's is left");
        assert_eq!(served().len(), REPO_BASES_MOST + 1);
    }

    /// Work that seeds a staging sandbox by noting it, at `provider`.
    #[cfg(unix)]
    fn work(provider: &SandboxProvider, release: &str, scope: RepoScope, instead_of: Option<String>, seed: impl Fn(String) -> BoxFuture<'static, Result<(), String>> + Send + Sync + 'static) -> RepoWork {
        let now = provider.clone();
        RepoWork {
            provider: provider.id.clone(),
            release: release.to_owned(),
            scope,
            instead_of,
            look: Box::new(move || {
                let now = now.clone();
                Box::pin(async move { Some(now) })
            }),
            seed: Box::new(move |_, sandbox| seed(sandbox)),
        }
    }

    /// Bases of projects' repositories are made one at a time at a provider,
    /// each once however often it is asked for, from the release's base and
    /// never without one, in an isolated sandbox that is gone after, made or
    /// not. One not made any more, or of a base no longer booted from, is
    /// not. What they replace is deleted at the provider, and what a hub that
    /// stopped as it saved one left.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn projects_bases_are_made_one_at_a_time_from_the_releases() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = scratch("warm-repos-make");
        let (places, _held) = places_at(&dir);
        let config = WarmConfig { made: Some(dir.join("made.json")), ledger: Some(dir.join("staging.json")), ..follow_config() };
        let warm = Warm::new(config);
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let release = warm.base().to_owned();
        let saved = || {
            let mut names: Vec<String> = std::fs::read_dir(dir.join("bases")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let over = || !warm.repos_pending_at(&provider.id);
        let made = || std::fs::read_to_string(dir.join("made")).unwrap_or_default().lines().count();
        let (seeded, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let seeds = {
            let (seeded, most) = (seeded.clone(), most.clone());
            let running = Arc::new(AtomicUsize::new(0));
            move |_: String| -> BoxFuture<'static, Result<(), String>> {
                let (seeded, most, running) = (seeded.clone(), most.clone(), running.clone());
                Box::pin(async move {
                    most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    running.fetch_sub(1, Ordering::SeqCst);
                    seeded.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            }
        };

        // The release's not ready: none is made.
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('a', '1'), None, seeds.clone()));
        until("looked at", over).await;
        assert_eq!((made(), saved().len()), (0, 0), "never from a bare image");

        std::fs::write(dir.join("bases").join(&release), "").unwrap();
        warm.state().now_ready(&provider.id, release.clone());
        for _ in 0..5 {
            for project in ['a', 'b', 'c'] {
                warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of(project, '1'), None, seeds.clone()));
            }
        }
        until("all made", over).await;
        assert_eq!((seeded.load(Ordering::SeqCst), most.load(Ordering::SeqCst), made()), (3, 1, 3), "each once, one at a time");
        let args = std::fs::read_to_string(dir.join("made-args")).unwrap();
        assert!(args.lines().all(|l| l.contains(&format!("--from {release}")) && !l.contains("--project")), "{args}");
        let of = |project: char| warm.repo_base(&provider.id, &release, &scope_of(project, '1')).unwrap();
        let mut want = vec![release.clone(), of('a'), of('b'), of('c')];
        want.sort();
        assert_eq!(saved(), want);
        assert!(warm.staging_noted().is_empty() && warm.state().staging_in_use.is_empty());

        // Made already: not again, but in place of the one named.
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('a', '1'), None, seeds.clone()));
        until("looked at", over).await;
        assert_eq!(made(), 3);
        let first = of('a');
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('a', '1'), Some(first.clone()), seeds.clone()));
        until("made anew", over).await;
        assert!(of('a') != first && !saved().contains(&first) && saved().contains(&of('a')), "the last deleted once the new one is ready");

        // One that is not seeded is not saved, waits, and leaves nothing.
        let fails = |_: String| -> BoxFuture<'static, Result<(), String>> { Box::pin(async { Err("not reached".to_owned()) }) };
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('d', '1'), None, fails));
        until("given up", over).await;
        assert_eq!((saved().len(), made()), (4, 5));
        assert!(warm.staging_noted().is_empty() && warm.state().repos.len() == 3, "nothing left noted");
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('d', '1'), None, seeds.clone()));
        assert!(over(), "waits out its failure");

        // A hub stopped as it saved one: deleted by the next, never booted from.
        let left = RepoBase::new(&provider.id, &release, &scope_of('e', '1'), ago(10));
        std::fs::write(dir.join("bases").join(&left.name), "").unwrap();
        places.sandboxes.forget_lists(&provider);
        warm.state().repos.push(left.clone());
        assert_eq!(warm.repo_base(&provider.id, &release, &scope_of('e', '1')), None);
        warm.retire_older_now(&places.sandboxes, &provider).await;
        assert!(!saved().contains(&left.name) && saved().len() == 4);

        // One no thread booted from for a week goes at the next sweep, once
        // it can be deleted.
        let unused = of('c');
        warm.state().repos.iter_mut().filter(|r| r.name == unused).for_each(|r| r.used_at = ago(8 * 24 * 3_600_000));
        std::fs::write(dir.join("delete-fails"), "").unwrap();
        warm.retire_unused_repos();
        warm.delete_retired_repos(&places.sandboxes, &provider).await;
        assert!(warm.repo_base(&provider.id, &release, &scope_of('c', '1')).is_none() && saved().contains(&unused));
        std::fs::remove_file(dir.join("delete-fails")).unwrap();
        assert!(warm.repos_to_delete_at(&provider.id));
        warm.delete_retired_repos(&places.sandboxes, &provider).await;
        assert!(!saved().contains(&unused) && saved().len() == 3);

        // The release moves on, and its base is ready: those of the last go.
        warm.follow(&provider.id, "0.2.0");
        warm.retire_older_now(&places.sandboxes, &provider).await;
        assert_eq!(saved().len(), 3, "the last release's stands in still, and so do they");
        let new = warm.target(&provider.id);
        assert_eq!(warm.settle_made(&provider.id, &new, Ok(new.base.clone())), MakeEnd::Ready);
        warm.retire_older_now(&places.sandboxes, &provider).await;
        assert!(saved().iter().all(|name| !name.starts_with(REPO_PREFIX)), "{:?}", saved());
        assert!(warm.state().repos.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A base that boots nothing deleted, and the one to take its place failing
    /// once, that is made at the next try: never held up by a delete of what is
    /// gone. Nor by one deleted whose delete was never answered.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_make_after_a_stale_bases_delete_never_keeps_the_next_from_being_made() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        for answered in [true, false] {
            let dir = scratch("warm-stale-failed");
            let (places, _held) = places_at(&dir);
            let version = crate::sandbox_bin::hub_release();
            let staging = format!("[ ! -e '{}' ]", dir.join("staging-fails").display());
            let config = WarmConfig { base_name: base_name_for(&version, &staging), staging: Some(staging), version, miss_quiet: Duration::ZERO, backoff_first: Duration::from_millis(200), ..follow_config() };
            let warm = Warm::new(config);
            let mut provider = mock_provider(&keeps_bases(&dir));
            provider.fields.warm_bases = true;
            let kept = dir.join("bases").join(warm.base());
            std::fs::write(&kept, "the old image's").unwrap();
            assert!(warm.ready_base(&places, &provider).await.is_some());
            warm.lost(&provider.id, warm.base(), true);
            if answered {
                std::fs::write(dir.join("staging-fails"), "").unwrap();
                assert_eq!(warm.ready_base(&places, &provider).await, None);
                until("its make failed", || warm.cooling_wait(&provider.id).is_some() && !warm.making_now(&provider.id)).await;
                assert!(!kept.exists() && warm.state().stale.is_empty());
                std::fs::remove_file(dir.join("staging-fails")).unwrap();
                until("its wait over", || !warm.cooling(&provider.id)).await;
            } else {
                std::fs::remove_file(&kept).unwrap();
                places.sandboxes.forget_lists(&provider);
            }
            assert_eq!(warm.ready_base(&places, &provider).await, None);
            until("made", || warm.state().ready.contains_key(&provider.id)).await;
            let deletes = std::fs::read_to_string(dir.join("deleted")).unwrap_or_default().lines().count();
            assert_eq!(deletes, usize::from(answered), "never asked for of what is gone");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A project's base whose save was said to fail is looked for as long as it
    /// may show yet, and deleted once it does; after that it is let go. One
    /// whose save was never asked for, or was done, is let go at once.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_projects_base_saved_late_is_found_and_deleted() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-late");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(WarmConfig { made: Some(dir.join("made.json")), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let release = warm.base().to_owned();
        warm.state().now_ready(&provider.id, release.clone());
        let done = |_: String| -> BoxFuture<'static, Result<(), String>> { Box::pin(async { Ok(()) }) };
        std::fs::write(dir.join("save-lost"), "").unwrap();
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('a', '1'), None, done));
        until("given up", || !warm.repos_pending_at(&provider.id)).await;
        let name = std::fs::read_to_string(dir.join("late")).unwrap().trim().to_owned();
        // As the hub's next start finds it, too.
        let warm = Warm::new(warm.config.clone());
        let names = || warm.state().repos.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        let sweep = || async {
            places.sandboxes.forget_lists(&provider);
            warm.delete_retired_repos(&places.sandboxes, &provider).await;
        };
        sweep().await;
        assert_eq!(names(), std::slice::from_ref(&name), "it may show yet");
        assert_eq!(warm.repo_base(&provider.id, &release, &scope_of('a', '1')), None);
        std::fs::write(dir.join("bases").join(&name), "").unwrap();
        sweep().await;
        assert!(names().is_empty() && !dir.join("bases").join(&name).exists());

        let old = RepoBase { saving: true, ..RepoBase::new(&provider.id, &release, &scope_of('b', '1'), ago(61 * 60_000)) };
        let unsaved = RepoBase::new(&provider.id, &release, &scope_of('c', '1'), ago(0));
        let young = RepoBase { saving: true, ..RepoBase::new(&provider.id, &release, &scope_of('d', '1'), ago(59 * 60_000)) };
        warm.state().repos.extend([old, unsaved, young.clone()]);
        sweep().await;
        assert_eq!(names(), [young.name]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The release's base moving on while a project's is made from the last
    /// leaves that one unused: it takes no other project's place, however many
    /// there are, and is deleted.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_projects_base_made_of_a_release_moved_past_is_deleted_and_puts_out_no_other() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-moved-past");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(follow_config());
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let release = warm.base().to_owned();
        warm.state().now_ready(&provider.id, release.clone());
        let moves = {
            let (warm, id) = (warm.clone(), provider.id.clone());
            move |_: String| -> BoxFuture<'static, Result<(), String>> {
                let (warm, id) = (warm.clone(), id.clone());
                Box::pin(async move {
                    let mut state = warm.state();
                    state.now_ready(&id, "the-next".into());
                    let live = ('a'..='z').take(REPO_BASES_MOST).map(|project| noted(&id, "the-next", &scope_of(project, '1'), ago(1000)));
                    state.repos.extend(live);
                    Ok(())
                })
            }
        };
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('z', '1'), None, moves));
        until("made, and let go", || !warm.repos_pending_at(&provider.id)).await;
        assert_eq!(std::fs::read_to_string(dir.join("deleted")).unwrap().lines().count(), 1, "the premise: it was saved");
        assert_eq!(std::fs::read_dir(dir.join("bases")).unwrap().count(), 0);
        let state = warm.state();
        assert!(state.repos.len() == REPO_BASES_MOST && state.repos.iter().all(|r| !r.retired && r.release == "the-next"));
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A provider removed has no project's base made or booted from, one being
    /// made then too; those there are deleted, the ones that could not be by a
    /// later sweep. Those at a provider out of reach, or tried for a day, are
    /// forgotten; one of the same name elsewhere is another's.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_providers_project_bases_are_deleted_or_forgotten() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-removed");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(WarmConfig { made: Some(dir.join("made.json")), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let elsewhere = SandboxProviderId::parse("sbx_01JD0000000000000000000009").unwrap();
        let release = warm.base().to_owned();
        warm.state().now_ready(&provider.id, release.clone());
        warm.state().now_ready(&elsewhere, release.clone());
        let base = noted(&provider.id, &release, &scope_of('a', '1'), ago(1000));
        let twin = RepoBase { provider: elsewhere.to_string(), ..base.clone() };
        std::fs::write(dir.join("bases").join(&base.name), "").unwrap();
        warm.state().repos.extend([base.clone(), twin.clone()]);
        warm.repo_base_failed(&places, &provider, &base.name, false);
        assert_eq!(warm.repo_base(&elsewhere, &release, &scope_of('a', '1')).as_ref(), Some(&twin.name), "another provider's of that name is kept");
        until("deleted", || !warm.repos_noted_at(&provider.id)).await;

        std::fs::write(dir.join("bases").join(&base.name), "").unwrap();
        places.sandboxes.forget_lists(&provider);
        warm.state().repos.push(base.clone());
        assert!(!warm.provider_leaves(&SandboxProviderId::parse("sbx_01JD0000000000000000000008").unwrap()), "nothing there");
        std::fs::write(dir.join("delete-fails"), "").unwrap();
        assert!(warm.provider_leaves(&provider.id));
        assert_eq!(warm.repo_base(&provider.id, &release, &scope_of('a', '1')), None);
        warm.delete_repos_leaving(&places.sandboxes, &provider).await;
        assert!(warm.repos_noted_at(&provider.id) && dir.join("bases").join(&base.name).exists());
        let done = |_: String| -> BoxFuture<'static, Result<(), String>> { Box::pin(async { Ok(()) }) };
        warm.ensure_repos_in_background(&places, work(&provider, &release, scope_of('b', '1'), None, done));
        until("looked at", || !warm.repos_pending_at(&provider.id)).await;
        assert!(!dir.join("made").exists(), "none made there any more");
        warm.forget_repos_out_of_reach(&[provider.clone(), SandboxProvider { id: elsewhere.clone(), ..provider.clone() }]);
        assert_eq!(warm.state().repos.len(), 2, "both may be asked still");
        std::fs::remove_file(dir.join("delete-fails")).unwrap();
        warm.delete_retired_repos(&places.sandboxes, &provider).await;
        assert!(!warm.repos_noted_at(&provider.id) && !dir.join("bases").join(&base.name).exists());

        // Tried for a day; and one no one knows the provider of.
        warm.state().repos.push(base.clone());
        if let Some(long_ago) = Instant::now().checked_sub(REPO_LEFT_TRIED + Duration::from_secs(1)) {
            warm.state().left.insert(provider.id.clone(), long_ago);
            warm.forget_repos_out_of_reach(&[provider.clone(), SandboxProvider { id: elsewhere.clone(), ..provider.clone() }]);
            assert!(!warm.repos_noted_at(&provider.id) && warm.repos_noted_at(&elsewhere));
        }
        warm.forget_repos_out_of_reach(&[]);
        assert_eq!(std::fs::read_to_string(dir.join(REPO_NOTES)).unwrap().trim(), "[]");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A note of projects' bases that cannot be read is kept aside, and never
    /// written over; with none there, nothing is.
    #[test]
    fn an_unreadable_note_of_projects_bases_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("pill-warm-unread-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = WarmConfig { made: Some(dir.join("made.json")), ..follow_config() };
        assert!(Warm::new(config.clone()).state().repos.is_empty());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::write(dir.join(REPO_NOTES), "[{ cut").unwrap();
        assert!(Warm::new(config).state().repos.is_empty());
        let left: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        assert!(left.len() == 1 && left[0].file_name().unwrap().to_string_lossy().starts_with("sandbox-repo-bases.json.unreadable-"), "{left:?}");
        assert_eq!(std::fs::read_to_string(&left[0]).unwrap(), "[{ cut");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Repositories a base would spare a sandbox nothing of have none saved,
    /// nor made anew for long, and the one there goes: a make that failed is
    /// tried again far sooner.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_projects_base_of_no_use_is_not_saved_nor_made_again_for_long() {
        use crate::sandbox_git::{
            tests::{mock_provider, scratch},
            NOTHING_SPARED,
        };
        let dir = scratch("warm-no-use");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(WarmConfig { ledger: Some(dir.join("staging.json")), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let release = warm.base().to_owned();
        warm.state().now_ready(&provider.id, release.clone());
        let scope = scope_of('a', '1');
        let (had, others) = (noted(&provider.id, &release, &scope, ago(7 * 3_600_000)), noted(&provider.id, &release, &scope_of('b', '1'), ago(1000)));
        for base in [&had, &others] {
            std::fs::write(dir.join("bases").join(&base.name), "").unwrap();
            warm.state().repos.push(base.clone());
        }
        let useless = |_: String| -> BoxFuture<'static, Result<(), String>> { Box::pin(async { Err(NOTHING_SPARED.to_owned()) }) };
        let made = || std::fs::read_to_string(dir.join("made")).unwrap_or_default().lines().count();
        let ask = || warm.ensure_repos_in_background(&places, work(&provider, &release, scope.clone(), Some(had.name.clone()), useless));
        ask();
        until("given up", || !warm.repos_pending_at(&provider.id)).await;
        assert_eq!((made(), warm.staging_noted().len()), (1, 0));
        let left: Vec<String> = std::fs::read_dir(dir.join("bases")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, std::slice::from_ref(&others.name), "none saved, and the one there of no more use than it");
        assert_eq!((warm.repo_base(&provider.id, &release, &scope), warm.state().repos.len()), (None, 1));
        ask();
        assert!(!warm.repos_pending_at(&provider.id), "not made again");
        let until = warm.state().repos_cooling[&(provider.id.clone(), scope.all.clone())].until;
        assert!(until > Instant::now() + 2 * REPO_BASE_OLD);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A base being made now is not forgotten with its provider: how its make
    /// ends has it deleted, or forgotten after.
    #[test]
    fn a_projects_base_being_made_is_not_forgotten() {
        let warm = Warm::new(follow_config());
        let provider = SandboxProviderId::parse("sbx_01JD0000000000000000000009").unwrap();
        let base = RepoBase::new(&provider, "r", &scope_of('a', '1'), ago(0));
        warm.state().repos.push(base.clone());
        warm.state().repos_making.insert(base.name.clone());
        assert!(!warm.repos_to_delete_at(&provider));
        warm.forget_repos_out_of_reach(&[]);
        assert!(warm.repos_noted_at(&provider));
        warm.state().repos_making.clear();
        assert!(warm.repos_to_delete_at(&provider));
        warm.forget_repos_out_of_reach(&[]);
        assert!(!warm.repos_noted_at(&provider));
    }

    /// Before a release's new base is made, those of projects no thread boots
    /// from any more are deleted, so they take up no room it needs; one made
    /// from the base that stands in is kept, as threads boot from it.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn projects_bases_left_behind_are_deleted_before_a_releases_is_made() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-room");
        let (places, _held) = places_at(&dir);
        let staging = format!("ls '{}' > '{}'", dir.join("bases").display(), dir.join("as-it-is-made").display());
        let warm = Warm::new(WarmConfig { base_name: base_name_for("0.1.0", &staging), staging: Some(staging), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        warm.state().fallback.insert(provider.id.clone(), "stands-in".into());
        let (behind, serves) = (noted(&provider.id, "long-gone", &scope_of('a', '1'), ago(1000)), noted(&provider.id, "stands-in", &scope_of('b', '1'), ago(1000)));
        for base in [&behind, &serves] {
            std::fs::write(dir.join("bases").join(&base.name), "").unwrap();
            warm.state().repos.push(base.clone());
        }
        warm.make_now(&places.sandboxes, &provider).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("as-it-is-made")).unwrap().trim(), serves.name);
        assert_eq!(warm.state().repos.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A make let go part way leaves its staging sandbox noted as doomed, so
    /// the next sweep destroys it, not only the hub's next start.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_make_let_go_part_way_dooms_its_staging_sandbox() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-let-go");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(WarmConfig { ledger: Some(dir.join("staging.json")), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let base = RepoBase::new(&provider.id, warm.base(), &scope_of('a', '1'), ago(0));
        let never: SeedRepos = Box::new(|_, _| Box::pin(std::future::pending()));
        assert!(tokio::time::timeout(Duration::from_secs(3), warm.make_repos(&places.sandboxes, &provider, &base, &never, REPOS_WITHIN)).await.is_err());
        assert_eq!(warm.staging_noted().len(), 1, "the premise: it was at it");
        assert!(warm.state().staging_in_use.is_empty());
        warm.reap_leftovers(&places.sandboxes, std::slice::from_ref(&provider), true).await;
        assert!(warm.staging_noted().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A base whose repositories never come is given up on in time, never
    /// saved, and its staging sandbox destroyed. The time it has holds all
    /// that its seeding may take, and ends before its staging sandbox does.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_base_whose_repositories_never_come_is_given_up_on_in_time() {
        use crate::sandbox_git::tests::{mock_provider, scratch};
        let dir = scratch("warm-never-seeded");
        let (places, _held) = places_at(&dir);
        let warm = Warm::new(WarmConfig { ledger: Some(dir.join("staging.json")), ..follow_config() });
        let mut provider = mock_provider(&keeps_bases(&dir));
        provider.fields.warm_bases = true;
        let base = RepoBase::new(&provider.id, warm.base(), &scope_of('a', '1'), ago(0));
        let never: SeedRepos = Box::new(|_, _| Box::pin(std::future::pending()));
        let made = tokio::time::timeout(Duration::from_secs(30), warm.make_repos(&places.sandboxes, &provider, &base, &never, Duration::from_secs(1))).await;
        assert_eq!(made.expect("given up on"), Err("its staging sandbox was not given them within 1 s".into()));
        assert!(warm.staging_noted().is_empty(), "destroyed, with nothing left to");
        assert_eq!(std::fs::read_dir(dir.join("bases")).unwrap().count(), 0, "never saved");

        let seeding = crate::sandbox_git::SeedLimits::default().for_warm_base().total + crate::sandbox_git::SEAL_WITHIN + SKILLS_WITHIN + BAKE_WITHIN;
        assert!(seeding <= REPOS_WITHIN && REPOS_WITHIN < Duration::from_secs(STAGING_TTL_S));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Harnesses whose install failed beside the others are tried once more,
    /// each on its own, and the base is worth saving with them; one that fails
    /// again is not tried a third time. Where none was installed at all, none
    /// is tried again.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_install_that_failed_beside_the_others_is_tried_once_more_on_its_own() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        let dir = scratch("staging-again");
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let program = dir.join("pill-sandbox-again");
        // Both core harnesses are cut off the first time, `pi` every time,
        // and all of them where `offline` is there.
        exec_ready_script(
            &program,
            r#"#!/bin/sh
here="$(dirname "$0")"
case "$6" in *install-harness*) ;; *) exit 0 ;; esac
mkdir -p "$here/running"
: > "$here/running/${10}"
sleep 0.2
echo "${10} $(ls "$here/running" | wc -l | tr -d ' ')" >> "$here/tried"
rm -f "$here/running/${10}"
[ ! -e "$here/offline" ] || exit 124
case "${10}" in
claude-code|codex) if mkdir "$here/once-${10}" 2>/dev/null; then exit 124; fi ;;
pi) exit 7 ;;
esac
"#,
        );
        let provider = mock_provider(&program);
        let warm = Warm::new(follow_config());
        let target = warm.target(&provider.id);
        let tried = || std::fs::read_to_string(dir.join("tried")).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, INSTALL_WITHIN, INSTALLS_BUDGET).await.expect("both core harnesses there after all");
        assert_eq!(tried()[STAGED_HARNESSES.len()..], ["claude-code 1", "codex 1", "pi 1"], "{:?}", tried());

        std::fs::remove_file(dir.join("tried")).unwrap();
        std::fs::write(dir.join("offline"), "").unwrap();
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, INSTALL_WITHIN, INSTALLS_BUDGET).await.unwrap_err();
        assert_eq!(tried().len(), STAGED_HARNESSES.len(), "{:?}", tried());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Staging's installs run beside one another, never more than
    /// [`STAGING_CONCURRENCY`] at once, and every one of them.
    #[cfg(unix)]
    #[tokio::test]
    async fn staging_installs_no_more_at_once_than_it_may() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        let dir = scratch("staging-at-once");
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let program = dir.join("pill-sandbox-at-once");
        // Each install notes how many run beside it, itself among them.
        exec_ready_script(
            &program,
            r#"#!/bin/sh
here="$(dirname "$0")"
mkdir -p "$here/running"
: > "$here/running/${10}"
sleep 0.3
ls "$here/running" | wc -l >> "$here/beside"
sleep 0.3
rm -f "$here/running/${10}"
"#,
        );
        let provider = mock_provider(&program);
        let warm = Warm::new(follow_config());
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &warm.target(&provider.id), INSTALL_WITHIN, INSTALLS_BUDGET).await.unwrap();
        let beside: Vec<usize> = std::fs::read_to_string(dir.join("beside")).unwrap().lines().map(|n| n.trim().parse().unwrap()).collect();
        assert_eq!(beside.len(), STAGED_HARNESSES.len());
        assert!(beside.iter().all(|n| *n <= STAGING_CONCURRENCY) && beside.iter().any(|n| *n > 1), "{beside:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own staging runs in steps, none given longer than a
    /// provider lets one command run: its `pill-node` and its server's unit
    /// first, then each harness by a command of its own, and only then the
    /// save. One that fails, is ended for taking too long, or whose command
    /// never answers is cleaned up after, and the rest installed; the base
    /// is saved all the same.
    #[cfg(unix)]
    #[tokio::test]
    async fn staging_runs_in_steps_and_one_slow_harness_never_costs_the_base() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        let dir = scratch("staging-steps");
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let warm = Warm::new(follow_config());
        let program = dir.join("pill-sandbox-steps");
        // `exec -- sb-1 sh -c <script> pill <port> <version> [<harness> <most>]`.
        // Its first two statuses are glitches.
        exec_ready_script(
            &program,
            r#"#!/bin/sh
here="$(dirname "$0")"
case "$1" in
status)
  echo x >> "$here/statuses"
  if [ "$(wc -l < "$here/statuses")" -le 2 ]; then echo '{"error":{"code":"network","message":"no answer within 3 s"}}'; exit 1; fi
  echo '{"state":"running"}' ;;
exec)
  case "$6" in *install-harness*) what=install ;; *"rm -rf"*) what=clean ;; *) what=ready ;; esac
  echo "$what ${10:--} $PILL_SANDBOX_TIMEOUT_S ${11:--}" >> "$here/steps"
  if [ "$what" = install ]; then case "${10}" in codex) exit 124 ;; opencode) [ ! -f "$here/hangs" ] || sleep 30 ;; esac; fi ;;
warm) echo saved >> "$here/steps"; echo '{"name":"a-base","state":"ready"}' ;;
esac
"#,
        );
        let provider = mock_provider(&program);
        let target = warm.target(&provider.id);
        assert_eq!(warm.ready_and_save(&sandboxes, None, &provider, "sb-1", &target).await.as_deref(), Ok("a-base"));
        let steps = || std::fs::read_to_string(dir.join("steps")).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
        let install = |x: &str| format!("install {x} 105 90");
        let ran = steps();
        assert_eq!((ran.first().map(String::as_str), ran.last().map(String::as_str)), (Some("ready - 60 -"), Some("saved")), "{ran:?}");
        // The one that failed once more, and cleaned up after each time.
        let mut want: Vec<String> = STAGED_HARNESSES.map(install).into();
        want.extend([install("codex"), "clean codex 30 90".into(), "clean codex 30 90".into()]);
        want.sort();
        let mut between = ran[1..ran.len() - 1].to_vec();
        between.sort();
        assert_eq!(between, want);
        let at = |step: &str| ran.iter().position(|s| s == step).unwrap();
        assert!(at(&install("codex")) < at("clean codex 30 90"), "{ran:?}");

        // A command that never answers: the rest go on after it.
        std::fs::remove_file(dir.join("steps")).unwrap();
        std::fs::write(dir.join("hangs"), "").unwrap();
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, Duration::from_secs(2), INSTALLS_BUDGET).await.expect("two of seven missing, Claude Code there: still worth saving");
        assert_eq!(steps().iter().filter(|s| s.starts_with("install")).count(), STAGED_HARNESSES.len() + 2, "the two that failed once more");
        assert!(steps().contains(&"clean opencode 30 1".to_owned()), "{:?}", steps());
        // Out of time: none begun, and nothing worth saving.
        std::fs::remove_file(dir.join("steps")).unwrap();
        let why = warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, INSTALL_WITHIN, INSTALL_LEAST / 2).await.unwrap_err();
        assert!(why.contains("only 0 of 7 harnesses"), "{why}");
        assert!(steps().is_empty(), "{:?}", steps());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A base is worth saving with at least half of the harnesses staged and
    /// one of the core two; anything less is refused, saying how many were
    /// installed and which were not.
    #[test]
    fn a_base_is_hollow_under_half_its_harnesses_or_with_neither_core_one() {
        assert!(CORE_HARNESSES.iter().all(|core| STAGED_HARNESSES.contains(core)));
        for missing in [&[][..], &["codex"], &["claude-code"], &["codex", "opencode"], &["codex", "opencode", "pi"], &["claude-code", "pi", "muse"]] {
            assert_eq!(hollow(missing), None, "{missing:?}");
        }
        let why = hollow(&["claude-code", "codex"]).expect("neither core harness");
        assert!(why.contains("only 5 of 7") && why.contains("neither claude-code nor codex") && why.ends_with("missing: claude-code, codex"), "{why}");
        let why = hollow(&["antigravity", "opencode", "pi", "muse"]).expect("three of seven");
        assert!(why.contains("only 3 of 7") && why.contains("under half") && why.ends_with("missing: antigravity, opencode, pi, muse"), "{why}");
        assert!(hollow(&STAGED_HARNESSES).expect("none").contains("only 0 of 7"));
    }

    /// A staging that installed too little (every install ended for taking
    /// too long, or both core harnesses') never reaches the save, and its
    /// failure cools the provider; a few others missing are no failure.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_hollow_staging_is_never_saved_and_waits_out_its_failure() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        let dir = scratch("staging-hollow");
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let program = dir.join("pill-sandbox-hollow");
        // An install of a harness named in `fails` is ended as `timeout` ends one.
        exec_ready_script(
            &program,
            r#"#!/bin/sh
here="$(dirname "$0")"
case "$1" in
status) echo '{"state":"running"}' ;;
exec) case "$6" in *install-harness*) if grep -qx "${10}" "$here/fails"; then exit 124; fi ;; esac ;;
warm) echo saved >> "$here/saves"; echo '{"name":"a-base","state":"ready"}' ;;
esac
"#,
        );
        let provider = mock_provider(&program);
        for (fails, saved) in [(&STAGED_HARNESSES[..], false), (&["claude-code", "codex"][..], false), (&["codex"][..], true), (&["codex", "opencode"][..], true)] {
            let warm = Warm::new(follow_config());
            let target = warm.target(&provider.id);
            let _ = std::fs::remove_file(dir.join("saves"));
            std::fs::write(dir.join("fails"), fails.join("\n") + "\n").unwrap();
            let made = warm.ready_and_save(&sandboxes, None, &provider, "sb-1", &target).await;
            assert_eq!(dir.join("saves").exists(), saved, "{fails:?}: {made:?}");
            if saved {
                assert_eq!(made.as_deref(), Ok("a-base"), "{fails:?}");
                continue;
            }
            let why = made.clone().unwrap_err();
            assert!(why.contains(&format!("only {} of 7", 7 - fails.len())) && why.ends_with(&fails.join(", ")), "{why}");
            assert!(matches!(warm.settle_made(&provider.id, &target, made), MakeEnd::Failed(wait, _) if wait == Duration::from_secs(60)));
            assert!(warm.cooling(&provider.id) && !warm.state().ready.contains_key(&provider.id), "{fails:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each step of staging, run by a real shell: the first readies the
    /// sandbox and installs nothing; a harness's goes where the whole
    /// script puts it, and exits as its install did; what one left
    /// half-made is let go of, and nothing else.
    #[cfg(unix)]
    #[test]
    fn stagings_steps_install_where_the_whole_script_does() {
        use crate::sandbox_git::tests::exec_ready_script;
        let dir = std::env::temp_dir().join(format!("pill-staging-steps-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat", "rm"]);
        let node = dir.join("home/bin/pill-node");
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        // Installs `--dir`'s `<harness>`, leaving a mess and failing for `pi`.
        exec_ready_script(
            &node,
            &format!(
                r##"#!{}
case "$1" in --version) echo 'pill-node 0.1.0'; exit 0 ;; esac
mkdir -p "$4/$2/1.0.0"
echo "$2 ${{PILL_INSTALL_VERIFY_ISOLATED_HOME:-unset}}" >> "$HOME/asked"
if [ "$2" = pi ]; then mkdir -p "$4/.tmp-pi" "$4/pi/.link-1.0.0-99999999" "$4/bin/.verify-99999999-0123456789abcdef0123456789abcdef-pi"; echo 'no network' >&2; exit 7; fi
"##,
                dir.join("tools/sh").display()
            ),
        );
        let run = |script: &str, harness: &str| {
            let out = std::process::Command::new(dir.join("tools/sh"))
                .args(["-c", script, "pill", "41932", "0.1.0", harness, "90"])
                .env_clear()
                .env("PATH", dir.join("tools"))
                .env("HOME", &dir)
                .env("PILL_SANDBOX_HOME", dir.join("home"))
                .env("PILL_SYSTEM_ADAPTERS_DIR", dir.join("adapters"))
                .env("PILL_SYSTEM_HARNESSES_DIR", dir.join("managed"))
                .output()
                .unwrap();
            (out.status.code(), String::from_utf8_lossy(&out.stderr).trim().to_owned())
        };
        assert_eq!(run(STAGING_READY, ""), (Some(0), String::new()));
        assert!(!dir.join("asked").exists(), "nothing installed yet");
        for harness in STAGED_HARNESSES {
            let want = if harness == "pi" { (Some(7), "no network".to_owned()) } else { (Some(0), String::new()) };
            assert_eq!(run(STAGING_INSTALL, harness), want, "{harness}");
            let to = if harness == "antigravity" { "adapters" } else { "managed" };
            assert!(dir.join(to).join(harness).join("1.0.0").is_dir(), "{harness}");
        }
        let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
        assert!(asked.starts_with("antigravity unset
claude-code 1
") && asked.lines().skip(1).all(|l| l.ends_with(" 1")), "{asked}");
        // The same ones, begun in the same order, as many at once, as in the
        // script the base is named for.
        assert!(STAGING.contains(&format!("for x in {}; do", STAGED_HARNESSES.join(" "))) && STAGING.contains(&format!("[ \"$n\" -ge {STAGING_CONCURRENCY} ]")));
        // What an install still running beside it is at (here, this test's
        // own process), as `pill-node` names each: kept.
        let (me, uuid) = (std::process::id(), "0123456789abcdef0123456789abcdef");
        let others = [format!("managed/.tmp-codex-security-1.0.0-beta-2-{me}-{uuid}"), format!("managed/.tmp-verify-home-{me}-{uuid}"), format!("managed/node/.tmp-node-22.0.0-{me}-{uuid}"), format!("managed/codex/.link-1.0.0-{me}"), format!("managed/bin/.tmp-claude-{me}-{uuid}"), format!("managed/bin/.verify-{me}-{uuid}-codex-security"), "adapters/.tmp-1".to_owned()];
        for other in &others {
            std::fs::create_dir_all(dir.join(other)).unwrap();
        }
        // What `install-harness` keeps there for the server's start: not a
        // leftover.
        let kept = [("managed/.versions.json", "{}"), ("managed/compile-cache/v22/a", "code"), ("managed/bin/pi", "link")];
        for (path, text) in kept {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        }
        let written = |path: &str| std::fs::metadata(dir.join(path)).unwrap().modified().unwrap();
        let before = kept.map(|(path, _)| written(path));
        assert_eq!(run(STAGING_CLEAN, "pi"), (Some(0), String::new()));
        assert_eq!(run(STAGING_READY, ""), (Some(0), String::new()));
        assert_eq!(kept.map(|(path, _)| std::fs::read_to_string(dir.join(path)).unwrap()), kept.map(|(_, text)| text.to_owned()));
        assert_eq!(kept.map(|(path, _)| written(path)), before, "as it was written");
        for gone in [".tmp-pi", "pi/.link-1.0.0-99999999", "bin/.verify-99999999-0123456789abcdef0123456789abcdef-pi"] {
            assert!(!dir.join("managed").join(gone).exists(), "{gone}");
        }
        for other in &others {
            assert!(dir.join(other).exists(), "{other}: another's");
        }
        assert_eq!(run(STAGING_CLEAN, "antigravity"), (Some(0), String::new()));
        assert!(!dir.join("adapters/.tmp-1").exists());
        assert!(dir.join("managed/codex/1.0.0").is_dir() && dir.join("adapters/antigravity/1.0.0").is_dir());

        // One that cannot be removed never keeps the rest.
        let rm = dir.join("tools/rm");
        let real = std::fs::read_link(&rm).unwrap();
        std::fs::remove_file(&rm).unwrap();
        exec_ready_script(&rm, &format!("#!{}\nfor f in \"$@\"; do case \"$f\" in *stuck*) echo 'not permitted' >&2; exit 1 ;; esac; done\nexec {} \"$@\"\n", dir.join("tools/sh").display(), real.display()));
        for (harness, stuck) in [("pi", "managed/.tmp-a-stuck"), ("antigravity", "adapters/.tmp-a-stuck")] {
            for left in [stuck, "managed/.tmp-b"] {
                std::fs::create_dir_all(dir.join(left)).unwrap();
            }
            assert_eq!(run(STAGING_CLEAN, harness).0, Some(0), "{harness}");
            assert!(dir.join(stuck).exists() && !dir.join("managed/.tmp-b").exists(), "{harness}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole script, in every POSIX `sh` here: its installs run beside
    /// one another, no more than it may; each that fails is said once, with
    /// its own exit and words, and named at the end; the rest are in place,
    /// and the script still ends well.
    #[cfg(unix)]
    #[test]
    fn the_whole_script_installs_at_once_and_says_each_that_failed() {
        use crate::sandbox_git::tests::exec_ready_script;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let shells: [(&str, &[&str]); 3] = [("sh", &[]), ("dash", &[]), ("bash", &["--posix"])];
        for (shell, args) in shells {
            let Some(program) = std::env::split_paths(&path).map(|d| d.join(shell)).find(|p| p.is_file()) else { continue };
            assert!(std::process::Command::new(&program).args(args).args(["-n", "-c", STAGING]).status().unwrap().success(), "{shell}");
            let dir = std::env::temp_dir().join(format!("pill-staging-whole-{shell}-{}-{}", std::process::id(), crate::now_ms()));
            let _ = std::fs::remove_dir_all(&dir);
            crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat", "rm", "date", "sleep", "ls", "wc"]);
            let node = dir.join("home/bin/pill-node");
            std::fs::create_dir_all(node.parent().unwrap()).unwrap();
            std::fs::create_dir_all(dir.join("running")).unwrap();
            exec_ready_script(
                &node,
                &format!(
                    r#"#!{}
case "$1" in --version) echo 'pill-node 0.1.0'; exit 0 ;; esac
: > "$HOME/running/$2"
sleep 0.2
ls "$HOME/running" | wc -l >> "$HOME/beside"
sleep 0.2
rm -f "$HOME/running/$2"
case "$2" in codex) mkdir -p "$4/.tmp-codex"; echo 'no network'; exit 7 ;; muse) echo 'no build' >&2; exit 9 ;; esac
mkdir -p "$4/$2/1.0.0"
"#,
                    dir.join("tools/sh").display()
                ),
            );
            let out = std::process::Command::new(&program)
                .args(args)
                .args(["-c", STAGING, "pill", "41932", "0.1.0"])
                .env_clear()
                .env("PATH", dir.join("tools"))
                .env("HOME", &dir)
                .env("PILL_SANDBOX_HOME", dir.join("home"))
                .env("PILL_SYSTEM_ADAPTERS_DIR", dir.join("adapters"))
                .env("PILL_SYSTEM_HARNESSES_DIR", dir.join("managed"))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert_eq!(out.status.code(), Some(0), "{shell}: {said}");
            assert!(said.contains("codex is not in this warm base (its install exited 7;") && said.contains("codex turn): no network"), "{shell}: {said}");
            assert!(said.contains("muse is not in this warm base (its install exited 9;") && said.contains("muse turn): no build"), "{shell}: {said}");
            assert!(said.ends_with("warning: this warm base is made without codex muse\n") && said.lines().count() == 3, "{shell}: {said}");
            for harness in STAGED_HARNESSES {
                let to = if harness == "antigravity" { "adapters" } else { "managed" };
                assert_eq!(dir.join(to).join(harness).join("1.0.0").is_dir(), !["codex", "muse"].contains(&harness), "{shell}: {harness}");
            }
            assert!(!dir.join("managed/.tmp-codex").exists(), "{shell}: nothing half-made left");
            let beside: Vec<usize> = std::fs::read_to_string(dir.join("beside")).unwrap().lines().map(|n| n.trim().parse().unwrap()).collect();
            assert_eq!(beside.len(), STAGED_HARNESSES.len(), "{shell}");
            assert!(beside.iter().all(|n| *n <= STAGING_CONCURRENCY) && beside.iter().any(|n| *n > 1), "{shell}: {beside:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Staging that fails says the plugin's own error (JSON on stdout,
    /// nothing on stderr), or its exit where nothing was said.
    #[tokio::test]
    async fn a_staging_that_fails_says_the_plugins_error_or_its_exit() {
        use crate::sandbox_git::tests::{exec_ready_script, mock_provider, scratch};
        let dir = scratch("staging-said");
        let sandboxes = Sandboxes::new(Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()));
        let warm = Warm::new(follow_config());
        for (name, says, why) in [
            ("plugin", r#"{"error":{"code":"rate_limited","message":"429 Too Many Requests"}}"#, "its staging command failed: rate_limited: 429 Too Many Requests"),
            ("silent", "", "its staging command failed: it exited 1"),
        ] {
            let program = dir.join(format!("pill-sandbox-{name}"));
            exec_ready_script(&program, &format!("#!/bin/sh\ncase \"$1\" in\nstatus) echo '{{\"state\":\"running\"}}' ;;\n*) printf '%s' '{says}'; exit 1 ;;\nesac\n"));
            let provider = mock_provider(&program);
            assert_eq!(warm.ready_and_save(&sandboxes, None, &provider, "sb-1", &warm.target(&provider.id)).await.unwrap_err(), why);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_releases_base_is_named_in_letters_every_provider_takes() {
        assert_eq!(base_name("0.1.1-redpill.3"), "pill-sandbox-base-v0-1-1-redpill-3");
        assert_eq!(base_name("0.2.0"), "pill-sandbox-base-v0-2-0");
        assert_eq!(base_name("0.1.0+1A2B3C"), "pill-sandbox-base-v0-1-0-1a2b3c");
        let long = base_name(&"9".repeat(200));
        assert!(long.len() <= 63 && !long.ends_with('-'));
        for name in [base_name("0.1.1-redpill.3"), long] {
            assert!(crate::sandboxes::check_base_name(&name).is_ok(), "{name}");
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{name}");
        }
    }
}
