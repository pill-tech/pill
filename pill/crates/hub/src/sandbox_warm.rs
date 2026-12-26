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
//! - **Made lazily, once.** The first thread that would boot from it finds
//!   it missing and asks for it; the base is made off the thread's way, one
//!   at a time per provider, and that thread, and any that come meanwhile,
//!   boot cold. Never a thread held for it, never two made at once.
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
//! - **Never left behind.** Each staging sandbox is noted on the hub's
//!   disk as soon as it is made, and made to expire by itself where the
//!   provider can; one a hub that stopped left is destroyed when it starts
//!   again ([`Warm::reap_leftovers`]).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::{SandboxProvider, SandboxProviderId};

use crate::sandboxes::{Leased, Ledger, Sandboxes, ThreadSandbox};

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
    /// are retired.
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

/// Whether `name` is a base as hubs named them before staging was in the
/// name ([`base_name`] alone): a hub of this kind never boots one again.
fn legacy_base(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(BASE_PREFIX) else { return false };
    let staged = rest.rsplit_once("-s").is_some_and(|(_, d)| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    !rest.is_empty() && !staged && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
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

/// Staging's end: its server enabled where the sandbox runs systemd.
macro_rules! staging_unit {
    () => {
        r#"if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ] && [ -d /etc/systemd/system ] && [ -w /etc/systemd/system ]; then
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
/// install-harness <h>`, at most 90 s each, within a budget of 780 s for
/// all of staging's installs, so that the base is saved within the 900 s
/// its staging command may take: one with under 30 s left is skipped, and
/// said) into the image's managed
/// harnesses folder (`/opt/pill-harnesses/managed`, made where it may be;
/// else the node's own), which the server links in at its start; one that
/// fails is said, what it left half-made removed, and the rest go on.
/// Antigravity's adapter
/// is installed where that server's harnesses find it (`pill-node
/// install-harness`): into the image's own adapters folder
/// (`/opt/pill-harnesses/adapters`, made where it may be), which a
/// provider's isolated boot leaves as it is and
/// the server links in at its start, else into the node's folder, so a sandbox
/// from the base runs its first Antigravity turn with nothing to fetch; at
/// best: offline, slow or refused, it is said and the base is saved without
/// it (the sandbox server installs it before its first such turn), with
/// nothing half-installed left in it. No secret is written here, nor any
/// node's id or store: the base holds none.
///
/// The whole of it in one script, as the base is named for
/// ([`base_name_for`]). The hub runs it in steps, none of them longer than
/// a provider lets one command run: [`STAGING_READY`], then
/// [`STAGING_INSTALL`] for each of [`STAGED_HARNESSES`]. A change to what a
/// step alone does changes no name: change this with it.
pub const STAGING: &str = concat!(
    staging_head!(),
    r#"start="$(date +%s 2>/dev/null || echo 0)"
budget="${PILL_WARM_STAGING_BUDGET_S:-780}"
t=""
if command -v timeout >/dev/null 2>&1; then t="timeout 360"; fi
if ! said="$($t "$node" install-harness antigravity --dir "$a" 2>&1)"; then
  rm -rf "$a"/.tmp-* "$a"/*/.link-* 2>/dev/null || true
  echo "warning: Antigravity is not in this warm base (a sandbox installs it before its first Antigravity turn): $said" >&2
fi
for x in claude-code codex codex-security opencode pi muse; do
  now="$(date +%s 2>/dev/null || echo 0)"
  r=$((budget - (now - start)))
  if [ "$r" -lt 30 ]; then
    echo "warning: $x is not in this warm base (staging ran out of time; a sandbox installs it before its first $x turn)" >&2
    continue
  fi
  c=90
  if [ "$r" -lt 90 ]; then c="$r"; fi
  u=""
  if command -v timeout >/dev/null 2>&1; then u="timeout $c"; fi
  if ! said="$(PILL_INSTALL_VERIFY_ISOLATED_HOME=1 $u "$node" install-harness "$x" --dir "$h" 2>&1)"; then
    rm -rf "$h"/.tmp-* "$h"/*/.tmp-* "$h"/*/.link-* "$h"/bin/.tmp-* "$h"/bin/.verify-* 2>/dev/null || true
    echo "warning: $x is not in this warm base (a sandbox installs it before its first $x turn): $said" >&2
  fi
done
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

/// Lets go of what a harness's step that failed, or was cut off, left
/// half-made.
const STAGING_CLEAN: &str = concat!(
    staging_head!(),
    r#"rm -rf "$a"/.tmp-* "$a"/*/.link-* "$h"/.tmp-* "$h"/*/.tmp-* "$h"/*/.link-* "$h"/bin/.tmp-* "$h"/bin/.verify-*
"#
);

/// How often a staging sandbox is asked whether it runs yet.
const STATUS_EVERY: Duration = Duration::from_millis(500);

/// The harnesses staging installs, in order.
const STAGED_HARNESSES: [&str; 7] = ["antigravity", "claude-code", "codex", "codex-security", "opencode", "pi", "muse"];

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
    /// The base being made for each provider.
    making: HashMap<SandboxProviderId, String>,
    cooling: HashMap<SandboxProviderId, Cooling>,
    /// Each provider's ready base, and how many sandboxes in a row it gave
    /// that did not run ([`Warm::note_boot_failed`]).
    boot_failures: HashMap<SandboxProviderId, (String, u32)>,
    /// Providers with no ready base, not asked again before then.
    quiet: HashMap<SandboxProviderId, Instant>,
    /// Providers whose older bases were retired while the hub runs.
    retired: HashSet<SandboxProviderId>,
    /// The staging sandboxes bases are being made in now, by provider and
    /// sandbox: noted under this lock as they are noted on disk, so the
    /// hub's first sweep of leftovers ([`Warm::reap_leftovers`]) never
    /// destroys one under its make.
    staging_in_use: HashSet<(String, String)>,
}

/// A staging sandbox a base is being made in, spared by
/// [`Warm::reap_leftovers`] until this is dropped: once its destroy was
/// tried and noted, or as its make is cancelled or panics.
struct StagingInUse<'a> {
    warm: &'a Warm,
    key: (String, String),
}

impl Drop for StagingInUse<'_> {
    fn drop(&mut self) {
        self.warm.state().staging_in_use.remove(&self.key);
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
}

impl Warm {
    pub fn new(config: WarmConfig) -> Arc<Warm> {
        let ledger = config.ledger.clone().map(Ledger::new);
        let made = config.made.clone().map(|path| Made { path, lock: Mutex::default() });
        Arc::new(Warm { config, state: Mutex::default(), ledger, made })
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
    /// one before (ready, quiet, cooling, retired) is let go, so the old
    /// base is never booted again and is retired once the new one is
    /// ready. A base still being made for the old release is never taken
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
        state.ready.remove(provider);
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
    /// meanwhile, and while one is saving, threads boot cold (None). Of
    /// the release `provider` follows now ([`Warm::follow`]).
    pub async fn ready_base(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider) -> Option<String> {
        let sandboxes = &places.sandboxes;
        if !self.eligible(sandboxes, provider).await {
            return None;
        }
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
                self.quiet_for(&provider.id);
                eprintln!("pill-hub: {}'s warm bases could not be listed: {why}", provider.name);
                return None;
            }
        };
        match bases.iter().find(|b| b.name == target.base) {
            Some(base) if base.ready() => {
                {
                    // Followed another release while it listed: not this one.
                    let mut state = self.state();
                    if self.target_in(&state, &provider.id) != target {
                        return None;
                    }
                    state.ready.insert(provider.id.clone(), base.name.clone());
                }
                self.retire_older(places, provider);
                Some(base.name.clone())
            }
            // Being saved (by this hub before it restarted, or another):
            // never made twice, and not asked again for a while.
            Some(base) if base.saving() => {
                self.quiet_for(&provider.id);
                None
            }
            _ => {
                self.make(places, provider, target);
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
            // Followed another release meanwhile: its base is never retired.
            if self.target(&provider.id).base == base.name {
                continue;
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
        retired
    }

    fn quiet_for(&self, provider: &SandboxProviderId) {
        self.state().quiet.insert(provider.clone(), Instant::now() + self.config.miss_quiet);
    }

    /// The base turned out not to boot (gone, or refused): forgotten, so
    /// the next thread looks again.
    pub fn forget(&self, provider: &SandboxProviderId) {
        let mut state = self.state();
        state.ready.remove(provider);
        state.boot_failures.remove(provider);
    }

    /// The base `base` gave a sandbox that would not run: forgotten, and
    /// not made again until it has waited out the failure. One the
    /// provider no longer follows ([`Warm::follow`]) changes nothing.
    pub fn broke(&self, provider: &SandboxProviderId, base: &str) {
        let mut state = self.state();
        if self.target_in(&state, provider).base != base {
            return;
        }
        self.put_aside(&mut state, provider);
    }

    fn put_aside(&self, state: &mut State, provider: &SandboxProviderId) {
        state.ready.remove(provider);
        state.boot_failures.remove(provider);
        self.failed_in(state, provider);
    }

    /// The base `base` gave a sandbox that was reached: its run of ones
    /// that did not run is over.
    pub fn note_boot_ok(&self, provider: &SandboxProviderId, base: &str) {
        let mut state = self.state();
        if state.boot_failures.get(provider).is_some_and(|(of, _)| of == base) {
            state.boot_failures.remove(provider);
        }
    }

    /// The base `base` gave a sandbox that did not run, or was not reached.
    /// One such may be the provider's own glitch: the base is kept. The
    /// second in a row ([`BOOT_FAILURES_MOST`]) puts it aside, as
    /// [`Warm::broke`] does. Whether it was. One the provider no longer
    /// follows changes nothing.
    pub fn note_boot_failed(&self, provider: &SandboxProviderId, base: &str) -> bool {
        let mut state = self.state();
        if self.target_in(&state, provider).base != base {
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
        self.put_aside(&mut state, provider);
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

    /// Makes the provider's base of `target` off the caller's way, unless
    /// that one is being made already. How it ended counts only while the
    /// provider still follows `target`: checked under the same lock
    /// [`Warm::follow`] takes, so a base of a release left behind is never
    /// taken as ready, and its failure never cools the one followed now.
    fn make(self: &Arc<Self>, places: &Arc<crate::places::Places>, provider: &SandboxProvider, target: Target) {
        {
            let mut state = self.state();
            if state.making.get(&provider.id) == Some(&target.base) {
                return;
            }
            state.making.insert(provider.id.clone(), target.base.clone());
        }
        let (me, places, provider) = (self.clone(), places.clone(), provider.clone());
        tokio::spawn(async move {
            let made = me.make_in(&places.sandboxes, Some(&places), &provider, &target).await;
            match me.settle_made(&provider.id, &target, made) {
                MakeEnd::Ready => me.retire_older(&places, &provider),
                // Said each time it fails, which is at most once a wait.
                MakeEnd::Failed(wait, why) => eprintln!("pill-hub: {}'s warm base could not be made, so its sandboxes boot cold; tried again in {} s: {why}", provider.name, wait.as_secs()),
                MakeEnd::LeftBehind(made) => eprintln!("pill-hub: {}'s warm base {} was made for release {}, which its sandboxes no longer follow: never booted ({})", provider.name, target.base, target.version, if made { "made" } else { "not made" }),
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
        if self.target_in(&state, provider) != *target {
            return MakeEnd::LeftBehind(made.is_ok());
        }
        match made {
            Ok(name) => {
                state.cooling.remove(provider);
                state.boot_failures.remove(provider);
                state.ready.insert(provider.clone(), name);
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
        let staging = sandboxes.create_thread_sandbox(provider, &asked).await.map_err(|e| e.said())?;
        // In use and noted on disk in one hold of the state's lock (the
        // ledger's own lock taken inside it, never the other way): a sweep
        // of leftovers sees it as both or neither. Let go only once its
        // destroy below was tried and noted.
        let in_use = {
            let key = (provider.id.to_string(), staging.clone());
            let mut state = self.state();
            state.staging_in_use.insert(key.clone());
            if let Some(ledger) = &self.ledger {
                ledger.add(Leased { provider: key.0.clone(), sandbox: staging.clone(), job: format!("warm-base:{}", target.base), doomed: false, kept: false });
            }
            StagingInUse { warm: self, key }
        };
        let made = self.ready_and_save(sandboxes, places, provider, &staging, target).await;
        // Never left behind, saved or not.
        match sandboxes.destroy(provider, &staging).await {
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
        drop(in_use);
        made
    }

    /// Destroys staging sandboxes left: at the hub's start every one noted
    /// but those a base is being made in now (a make may start before the
    /// first sweep), else those whose destroy failed. One whose provider is
    /// gone is let go.
    pub async fn reap_leftovers(&self, sandboxes: &Sandboxes, providers: &[SandboxProvider], only_doomed: bool) {
        let Some(ledger) = &self.ledger else { return };
        // Read in the hold [`Warm::make_in`] notes its staging sandbox in,
        // so none noted on disk is taken for a leftover while in use.
        let leftovers: Vec<Leased> = {
            let state = self.state();
            ledger.all().into_iter().filter(|l| !only_doomed || l.doomed).filter(|l| l.doomed || !state.staging_in_use.contains(&(l.provider.clone(), l.sandbox.clone()))).collect()
        };
        for leased in leftovers {
            let Some(provider) = providers.iter().find(|p| p.id.as_str() == leased.provider) else {
                ledger.remove(&leased.provider, &leased.sandbox);
                continue;
            };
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

    /// How long `provider`'s last failure set it to wait, kept (over or
    /// not) until a base is made there: tests alone.
    #[doc(hidden)]
    pub fn cooling_wait(&self, provider: &SandboxProviderId) -> Option<Duration> {
        self.state().cooling.get(provider).map(|c| c.wait)
    }

    async fn ready_and_save(&self, sandboxes: &Sandboxes, places: Option<&Arc<crate::places::Places>>, provider: &SandboxProvider, staging: &str, target: &Target) -> Result<String, String> {
        let until = tokio::time::Instant::now() + Duration::from_secs(300);
        let mut every = STATUS_EVERY;
        let mut glitch = None;
        loop {
            match sandboxes.status(provider, staging).await {
                Ok(state) if state == "running" => break,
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
            self.stage_harnesses(sandboxes, provider, staging, target, INSTALL_WITHIN, INSTALLS_BUDGET).await;
        }
        let saved = sandboxes.warm_save(provider, &target.base, staging).await?;
        if let Some(made) = &self.made {
            made.add(provider.id.as_str(), &saved.name);
        }
        Ok(saved.name)
    }

    /// Installs the shipped harnesses in a staging sandbox, one command
    /// each, `each` at most and within `budget` for them all. At best: one
    /// that fails, or whose command never ends, is said, what it left
    /// half-made let go, and the rest go on; a sandbox from the base
    /// installs it before its first turn that needs it.
    async fn stage_harnesses(&self, sandboxes: &Sandboxes, provider: &SandboxProvider, staging: &str, target: &Target, each: Duration, budget: Duration) {
        let port = self.config.port.to_string();
        let until = tokio::time::Instant::now() + budget;
        for harness in STAGED_HARNESSES {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            let skipped = |why: &str| eprintln!("pill-hub: {}'s warm base {} is made without {harness} (a sandbox installs it before its first turn that needs it): {why}", provider.name, target.base);
            if left < INSTALL_LEAST {
                skipped("staging ran out of time");
                continue;
            }
            let within = each.min(left);
            let most = within.saturating_sub(INSTALL_SPARE).as_secs().max(1).to_string();
            let run = |script: &'static str| ["sh", "-c", script, "pill", port.as_str(), target.version.as_str(), harness, most.as_str()];
            let why = match sandboxes.exec_in(provider, staging, &run(STAGING_INSTALL), None, within).await {
                Ok((Some(0), _, _)) => continue,
                Ok((code, out, err)) => crate::sandbox_bin::exec_failed(code, &out, &err),
                Err(why) => why,
            };
            skipped(&why);
            let _ = sandboxes.exec_in(provider, staging, &run(STAGING_CLEAN), None, INSTALL_LEAST).await;
        }
    }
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
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-staging-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat"]);
        let (home, image) = (dir.join("home"), dir.join("image"));
        std::fs::create_dir_all(&image).unwrap();
        let node = |path: std::path::PathBuf, version: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("#!{}\necho \"pill-node {version}\"\n", dir.join("tools/sh").display())).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        assert!(!warm.state().ready.contains_key(&a), "the old base never booted again");
        assert!(!warm.retired_at(&a), "retired again once the new one is ready");

        // The old make fails after: nothing cools.
        assert_eq!(warm.settle_made(&a, &old, Err("staging failed".into())), MakeEnd::LeftBehind(false));
        assert!(!warm.cooling(&a), "a failure of the old base never holds the new one back");
        assert!(!warm.state().making.contains_key(&a), "its make let go");
        // Or it is made after: never ready.
        assert_eq!(warm.settle_made(&a, &old, Ok(old.base.clone())), MakeEnd::LeftBehind(true));
        assert!(!warm.state().ready.contains_key(&a));
        // An old base that broke changes nothing either.
        warm.broke(&a, &old.base);
        assert!(!warm.cooling(&a));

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
        let clears: [&dyn Fn(); 4] = [&|| warm.note_boot_ok(&a, &base), &make, &|| warm.forget(&a), &|| {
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

    /// The hub's own staging runs in steps, none given longer than a
    /// provider lets one command run: its `pill-node` and its server's unit
    /// first, then each harness alone. One that fails, is ended for taking
    /// too long, or whose command never answers is cleaned up after, and
    /// the rest installed; the base is saved all the same.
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
        let want = ["ready - 60 -".to_owned(), install("antigravity"), install("claude-code"), install("codex"), "clean codex 30 90".into(), install("codex-security"), install("opencode"), install("pi"), install("muse"), "saved".into()];
        assert_eq!(steps(), want);

        // A command that never answers: the rest go on after it.
        std::fs::remove_file(dir.join("steps")).unwrap();
        std::fs::write(dir.join("hangs"), "").unwrap();
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, Duration::from_secs(2), INSTALLS_BUDGET).await;
        assert_eq!(steps().iter().filter(|s| s.starts_with("install")).count(), STAGED_HARNESSES.len());
        assert!(steps().contains(&"clean opencode 30 1".to_owned()), "{:?}", steps());
        // Out of time: none begun.
        std::fs::remove_file(dir.join("steps")).unwrap();
        warm.stage_harnesses(&sandboxes, &provider, "sb-1", &target, INSTALL_WITHIN, INSTALL_LEAST / 2).await;
        assert!(steps().is_empty(), "{:?}", steps());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each step of staging, run by a real shell: the first readies the
    /// sandbox and installs nothing; a harness's goes where the whole
    /// script puts it, and exits as its install did; what one left
    /// half-made is let go of, and nothing else.
    #[cfg(unix)]
    #[test]
    fn stagings_steps_install_where_the_whole_script_does() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-staging-steps-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::sandbox_links::tests::tools_only(&dir, &["sh", "mkdir", "id", "cat", "rm"]);
        let node = dir.join("home/bin/pill-node");
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        // Installs `--dir`'s `<harness>`, leaving a mess and failing for `pi`.
        std::fs::write(
            &node,
            format!(
                r##"#!{}
case "$1" in --version) echo 'pill-node 0.1.0'; exit 0 ;; esac
mkdir -p "$4/$2/1.0.0"
echo "$2 ${{PILL_INSTALL_VERIFY_ISOLATED_HOME:-unset}}" >> "$HOME/asked"
if [ "$2" = pi ]; then mkdir -p "$4/.tmp-pi" "$4/pi/.link-1" "$4/bin/.verify-pi"; echo 'no network' >&2; exit 7; fi
"##,
                dir.join("tools/sh").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        // The same ones, in the same order, as the script the base is named for.
        assert!(STAGING.contains("install-harness antigravity ") && STAGING.contains(&format!("for x in {}; do", STAGED_HARNESSES[1..].join(" "))));
        assert_eq!(run(STAGING_CLEAN, "pi"), (Some(0), String::new()));
        for gone in [".tmp-pi", "pi/.link-1", "bin/.verify-pi"] {
            assert!(!dir.join("managed").join(gone).exists(), "{gone}");
        }
        assert!(dir.join("managed/codex/1.0.0").is_dir() && dir.join("adapters/antigravity/1.0.0").is_dir());
        let _ = std::fs::remove_dir_all(&dir);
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
