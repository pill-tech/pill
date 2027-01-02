//! What setup offers: the harnesses on this machine, where they are and
//! their versions, each one's own folder of sessions counted; and installing
//! one with its own published install command.
//!
//! How a harness is found and installed is data in its settings
//! ([`HarnessSetup`]): this module names no harness.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pill_proto::wire::{FoundFrame, InstallCommand, InstallState, InstallingFrame, LookAround, NodeFrame, HarnessFound, HarnessOrder, HarnessSetup, SignedInCheck};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::connections::drain;
use crate::host_probes::{Probes, SKIP_VAR, pipe_file};
use crate::process::{AsyncProcessTree, LaunchSpec, ProcessTree, StdioSpec};
use crate::node::{Node, now_ms};
use crate::sessions::expand;

/// How long a harness's version command may take.
const VERSION_WAIT: Duration = Duration::from_secs(15);
/// How long a command that did not say its version in time is not asked
/// again ([`said_version`]): as the engine's own probes have it.
pub(crate) const LATE_KEPT: Duration = Duration::from_secs(30);
/// How much of what a probe's command writes, on each of its outputs, is
/// kept ([`asked`]): the rest is read to nowhere.
const PROBE_OUTPUT_MOST: usize = 64 << 10;
/// How long an installer may take when its settings do not say.
const INSTALL_WAIT: Duration = Duration::from_secs(15 * 60);
/// How often the installer's lines go to the hub, at most.
const LINES_EVERY: Duration = Duration::from_millis(250);
/// How many of the installer's lines go to the hub in all.
const LINES_MOST: usize = 500;
/// How many of its last lines say why an installer failed.
const LAST_WORDS: usize = 30;

/// The harnesses on this machine, as setup shows them: each harness in the
/// node's settings (the workspace's harnesses), installed or not, and no
/// other. A harness the engine knows that the settings do not list (one pill
/// does not ship, or the engine's `mock` test harness) is never offered. The
/// engine is asked (its harnesses and what the node carries) only when a
/// listed harness's settings say no way to find it, and then once for all of
/// them. With them, each forge tool and the account it is signed in to, and
/// the git repositories under the folders the order allows.
///
/// Where the node takes no such look ([`SKIP_VAR`]), no harness is looked
/// for, nor its sessions, and each says so.
pub async fn look_around(node: &Arc<Node>, order: &LookAround) -> FoundFrame {
    // An install looks again with the folders and forges last asked about.
    *last_look().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(order.clone());
    let id = order.id.as_str();
    let settings = node.shared.settings().harnesses.clone();
    // What the engine says, asked only for a listed harness with no
    // `setup` of its own, and then once.
    let mut engine: Option<(Vec<Value>, pill_proto::wire::Carries)> = None;
    let names = harness_names(settings.iter().map(|table| table.harness.as_str()));
    let skipped = node.sessions.probes().skipped();
    let mut harnesses = Vec::new();
    // Whose sessions are looked for in more folders, when asked.
    let mut more = Vec::new();
    for name in names {
        let table = settings.iter().find(|table| table.harness == name);
        let mut found = HarnessFound { harness: name.clone(), ..HarnessFound::default() };
        if skipped {
            found.error = Some(format!("not looked for: {SKIP_VAR} is set on this node"));
            harnesses.push(found);
            continue;
        }
        match table.and_then(|table| table.setup.as_ref()) {
            Some(setup) => {
                found.can_install = setup.install.is_some();
                if let Some(path) = find_async(setup).await {
                    found.installed = true;
                    match version_of(&path, setup).await {
                        // A version its runs no longer take: said, to be installed again.
                        Ok(version) if setup.unsupported.as_ref().is_some_and(|rule| rule.rules_out(&version)) => {
                            found.error = setup.unsupported.as_ref().map(|rule| rule.told(&version, &path.to_string_lossy()));
                            found.version = Some(version);
                        }
                        Ok(version) => found.version = Some(version),
                        Err(why) => found.error = Some(why),
                    }
                    if let Some(check) = &setup.signed_in {
                        // A harness with a home is asked about the sign-in it
                        // keeps there, not about one in the person's home.
                        // Its install and version run with the node's own
                        // variables, which are the person's. One whose
                        // home cannot be told it is not asked: it would
                        // answer of the person's.
                        match table.map_or_else(|| Ok(Default::default()), |table| crate::settings::home_env(table, &node.shared.config.paths())) {
                            Ok(home) => found.signed_in = signed_in(&path, check, &home).await,
                            Err(why) => _ = found.error.get_or_insert(why),
                        }
                    }
                    found.path = Some(path.to_string_lossy().into_owned());
                }
            }
            // No setup in its settings: what the engine says of it.
            None => {
                if engine.is_none() {
                    engine = Some((node.harnesses().await, node.carries().await));
                }
                let (engine_rows, carries) = engine.as_ref().expect("the engine was asked");
                (found.installed, found.version) = as_the_engine_says(&name, engine_rows, carries);
            }
        }
        if let Some(shape) = table.and_then(|table| table.sessions.clone()) {
            let (sessions, harness) = (node.clone(), name.clone());
            if order.more_sessions {
                more.push((name.clone(), shape.clone()));
            }
            found.sessions = tokio::task::spawn_blocking(move || sessions.sessions.count(&harness, &shape)).await.ok();
        }
        harnesses.push(found);
    }
    let mut apps = Vec::new();
    if order.more_sessions && !skipped {
        let node = node.clone();
        let look = move || crate::session_roots::look(&node.sessions, &crate::session_roots::Machine::here(&node.shared.config.paths().data), &more);
        let mut found = tokio::task::spawn_blocking(look).await.unwrap_or_default();
        for harness in &mut harnesses {
            harness.sessions_extra = found.sessions.remove(&harness.harness).unwrap_or_default();
        }
        apps = found.apps;
    }
    let git = crate::git::clis(&order.forges).await;
    let folders = order.folders.clone();
    let repos = tokio::task::spawn_blocking(move || crate::git::repos(&folders)).await.unwrap_or_default();
    let usage_only = tokio::task::spawn_blocking(usage_only_found).await.unwrap_or_default();
    FoundFrame { id: id.to_owned(), harnesses, git, repos, usage_only, apps, at: now_ms() }
}

/// A harness whose settings say no way to find it, as the engine says:
/// whether its row says installed, and the version the node carries for it.
fn as_the_engine_says(name: &str, engine_rows: &[Value], carries: &pill_proto::wire::Carries) -> (bool, Option<String>) {
    let engine_row = engine_rows.iter().find(|row| row.get("id").and_then(Value::as_str) == Some(name));
    let installed = engine_row.and_then(|row| row.get("installed")).and_then(Value::as_bool).unwrap_or(false);
    let version = carries.harnesses.iter().find(|harness| harness.name == name).and_then(|harness| harness.version.clone());
    (installed, version)
}

/// The folders of tools read for their usage alone that are on this
/// machine, each with its stores counted as its sessions.
fn usage_only_found() -> Vec<HarnessFound> {
    usage_only_in(pill_proto::wire::USAGE_ONLY_SOURCES)
}

/// [`usage_only_found`] of these tools and their folders.
fn usage_only_in(sources: &[(&str, &str)]) -> Vec<HarnessFound> {
    let mut out = Vec::new();
    for (name, folder) in sources {
        let root = crate::sessions::expand(folder);
        if !root.is_dir() {
            continue;
        }
        let mut found = pill_proto::wire::FolderFound { folder: (*folder).to_owned(), exists: true, ..Default::default() };
        match crate::usage::Extract::of(name).and_then(|extract| crate::usage::stores_of(extract, &root)) {
            Some(Ok(stores)) => {
                for store in stores {
                    let Ok(meta) = std::fs::metadata(&store) else { continue };
                    found.count += 1;
                    found.bytes += meta.len();
                    let at = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64);
                    found.newest = found.newest.max(at);
                }
            }
            Some(Err(err)) => found.unreadable = Some(err.to_string()),
            None => continue,
        }
        out.push(HarnessFound { harness: (*name).to_owned(), sessions: Some(found), ..HarnessFound::default() });
    }
    out
}

/// The harnesses setup shows: those in the node's settings, each once, in
/// alphabetical order (a [`BTreeSet`], not the order the settings list
/// them). What the engine knows besides (harnesses pill does not ship, its
/// `mock` test harness) is never added: setup offers only the workspace's.
fn harness_names<'a>(in_settings: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    in_settings.into_iter().filter(|name| !name.trim().is_empty()).map(str::to_owned).collect()
}

fn last_look() -> &'static std::sync::Mutex<Option<LookAround>> {
    static LAST: std::sync::OnceLock<std::sync::Mutex<Option<LookAround>>> = std::sync::OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// Whether a harness says it is signed in: its check exits with success
/// and, when the check names words, says them. Unknown when it cannot be
/// run. Run as a version probe is ([`PROBE_NO_AUTO_UPDATE_ENV`]): asking
/// never has it update itself, in a group that is killed after.
async fn signed_in(path: &Path, check: &SignedInCheck, home: &std::collections::BTreeMap<String, String>) -> Option<bool> {
    let command = LaunchSpec::new(path).args(&check.args).envs(home).envs(PROBE_NO_AUTO_UPDATE_ENV.iter().copied());
    let output = asked(command, VERSION_WAIT).await.ok()?;
    let said = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Some(output.status.success() && (check.when.is_empty() || said.contains(&check.when)))
}

/// Where a harness's command is: in the node's managed commands, on its
/// `PATH` and the login shell's (a macOS app started by Finder has the
/// system's folders alone), in its places, in the folders its engine driver
/// looks in besides ([`engine_places`]), then where the Node version
/// managers put theirs: everywhere the engine looks, in its order. Of
/// several, the newest by the version it says (the first found of equals),
/// passing over versions its settings say its runs no longer take; the first
/// found when none says one it takes (its version then says why it is not
/// run). One that does not say its version
/// (it failed or timed out) is never preferred. The engine's launch picks
/// its newest candidate too, so Settings shows the build a run uses: a
/// member's newer CLI on `PATH` over an older managed build too. But it
/// does not read `setup.unsupported`: for OpenCode it passes over 1.x alone,
/// so beside a `0.0.0-…` build it runs a 2.x this passes over
/// ([`FoundVersion::passed_over`]).
/// Runs each candidate's version command: from async code, [`find_async`].
pub fn find(setup: &HarnessSetup) -> Option<PathBuf> {
    pick(setup).map(|pick| pick.path)
}

/// [`find`], with what it heard on the way.
fn pick(setup: &HarnessSetup) -> Option<Pick> {
    pick_in(setup, std::env::var_os(crate::harness_install::MANAGED_HARNESS_BIN_VAR).filter(|dir| !dir.is_empty()).map(PathBuf::from))
}

/// The command [`find`] finds, and what it heard finding it.
struct Pick {
    path: PathBuf,
    /// What it said its version is (none: it did not say). None: found
    /// without asking it.
    said: Option<Option<String>>,
    /// What each one passed over for its version said.
    passed_over: Vec<String>,
}

impl Pick {
    fn unasked(path: PathBuf) -> Pick {
        Pick { path, said: None, passed_over: Vec::new() }
    }
}

/// The folders the engine's driver of a harness with versions its runs no
/// longer take (`setup.unsupported`) looks for `command` in after every
/// `PATH`, in its order (`opencode_install_paths` and Pi's
/// `resolve_executable` in `crates/harness`). One of them left out here is a
/// build the engine runs and the node does not see: with an earlier one in a
/// place it does see, that one is said to be here, and a first turn
/// installs the harness again over the build that would have run.
fn engine_places(command: &str) -> &'static [&'static str] {
    match command {
        "opencode" => &["~/.opencode/bin", "~/.local/bin", "~/.bun/bin", "~/.npm-global/bin", "/opt/homebrew/bin", "/usr/local/bin"],
        "pi" => &["~/.local/bin", "~/.npm-global/bin", "/opt/homebrew/bin", "/usr/local/bin"],
        _ => &[],
    }
}

/// [`pick`], with the node's managed commands' folder (`managed`, where
/// `pill-node install-harness` puts them) looked in before `PATH`.
fn pick_in(setup: &HarnessSetup, managed: Option<PathBuf>) -> Option<Pick> {
    let command = setup.command.trim();
    if command.is_empty() {
        return None;
    }
    if command.contains('/') || (cfg!(windows) && command.contains('\\')) {
        return runnable_harness_as(expand(command)).map(Pick::unasked);
    }
    let mut seen = std::collections::HashSet::new();
    let found: Vec<PathBuf> = managed
        .into_iter()
        .chain(zeron_harness::search_path_dirs())
        .chain(setup.places.iter().map(|place| expand(place)))
        .chain(engine_places(command).iter().map(|place| expand(place)))
        .chain(zeron_harness::node_manager_bins(&|name: &str| std::env::var_os(name)))
        .filter_map(|dir| runnable_harness_as(dir.join(command)))
        .filter(|candidate| seen.insert(candidate.canonicalize().unwrap_or_else(|_| candidate.clone())))
        .collect();
    let first = found.first()?.clone();
    // One alone and no rule, or no version command to ask with (a default
    // setup's: asking would run the bare command): the first found.
    if (found.len() == 1 && setup.unsupported.is_none()) || setup.version.is_empty() {
        return Some(Pick::unasked(first));
    }
    let mut first_said = None;
    let mut passed_over = Vec::new();
    let mut best: Option<(PathBuf, Option<semver::Version>, String)> = None;
    for candidate in found {
        let said = said_version(&candidate, setup);
        if candidate == first {
            first_said.clone_from(&said);
        }
        let Some(said) = said else { continue };
        if setup.unsupported.as_ref().is_some_and(|rule| rule.rules_out(&said)) {
            passed_over.push(said);
            continue;
        }
        let version = pill_proto::wire::UnsupportedVersions::version_in(&said).and_then(|version| semver::Version::parse(version).ok());
        let newer = match &best {
            None => true,
            Some((_, newest, _)) => match (&version, newest) {
                (Some(version), Some(newest)) => version.cmp_precedence(newest).is_gt(),
                (Some(_), None) => true,
                _ => false,
            },
        };
        if newer {
            best = Some((candidate, version, said));
        }
    }
    let (path, said) = best.map_or((first, first_said), |(path, _, said)| (path, Some(said)));
    Some(Pick { path, said: Some(said), passed_over })
}

/// [`find`], off the async workers: it may wait for version commands.
pub async fn find_async(setup: &HarnessSetup) -> Option<PathBuf> {
    let setup = setup.clone();
    tokio::task::spawn_blocking(move || find(&setup)).await.ok().flatten()
}

/// Variables every version command runs with: asking a harness its version
/// never has it update itself (Muse's launcher checks for an update when
/// it runs; others look on start). Its XDG folders are throwaway ones
/// ([`ProbeFolders`]); its home and the rest are the node's own.
pub(crate) const PROBE_NO_AUTO_UPDATE_ENV: &[(&str, &str)] = &[
    ("MUSE_NO_AUTO_UPDATE", "1"),
    ("OPENCODE_DISABLE_AUTOUPDATE", "1"),
    ("AGY_CLI_DISABLE_AUTO_UPDATE", "true"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("DO_NOT_TRACK", "1"),
];

/// The person's folders a version command is given stand-ins for
/// ([`ProbeFolders`]), each with its name there.
const PROBE_XDG: [(&str, &str); 4] = [("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state")];

/// Throwaway XDG folders a version command runs with, removed once this is
/// dropped: some harnesses make their folders whatever they are asked
/// (OpenCode 2 makes its config, cache, data and state folders, and a log, on
/// `--version`), and asking a version leaves nothing in the person's own.
///
/// `HOME` stays the person's: on macOS their Keychain is found through it,
/// and version managers (Volta, asdf) find what a shim of theirs runs there.
/// Others (mise, aqua, proto, DotSlash) find it in their XDG folders, so they
/// are told where those are ([`manager_folders`]). Not for a sign-in check ([`signed_in`]), which reads
/// what the harness keeps.
pub(crate) struct ProbeFolders {
    env: Vec<(&'static str, PathBuf)>,
    _made: Option<crate::harness_install::TmpGuard>,
}

impl ProbeFolders {
    /// Made in the system's temporary folder. Where they cannot be, the
    /// command runs with the folders it has: a harness that is installed is
    /// never said not to be for want of them.
    pub(crate) fn new() -> ProbeFolders {
        let root = std::env::temp_dir().join(format!("pill-version-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
        ProbeFolders::at(root)
    }

    /// [`ProbeFolders::new`], in the new folder `root`.
    fn at(root: PathBuf) -> ProbeFolders {
        if let Err(err) = own_folder(&root) {
            tracing::warn!(folder = %root.display(), error = %err, "no throwaway folders for a version command: it runs with the person's");
            return ProbeFolders { env: Vec::new(), _made: None };
        }
        let made = crate::harness_install::TmpGuard::new(root.clone());
        let mut env = manager_folders(&|name| std::env::var_os(name), std::env::home_dir());
        // aqua's variable goes before a root its own settings name: told one
        // that is not there, it would install the harness again in it.
        env.retain(|(name, folder)| *name != "AQUA_ROOT_DIR" || folder.is_dir());
        for (name, under) in PROBE_XDG {
            let folder = root.join(under);
            if let Err(err) = std::fs::create_dir(&folder) {
                tracing::warn!(folder = %folder.display(), error = %err, "no throwaway folders for a version command: it runs with the person's");
                return ProbeFolders { env: Vec::new(), _made: Some(made) };
            }
            env.push((name, folder));
        }
        ProbeFolders { env, _made: Some(made) }
    }

    /// The variables the command is given.
    pub(crate) fn env(&self) -> impl Iterator<Item = (&'static str, &Path)> {
        self.env.iter().map(|(name, folder)| (*name, folder.as_path()))
    }
}

/// A new folder no other user of the machine reads or writes.
fn own_folder(at: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut folder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(at)
}

/// Where the version managers that look in XDG folders keep what a shim of
/// theirs runs, for one run with other XDG folders: it says the harness is not
/// installed otherwise (mise), or downloads it again each time (aqua,
/// DotSlash). One its own variable names already is left to it. mise's cache
/// is not named: it makes another. A root only aqua's `config.yaml` names has
/// no variable, so a harness in one is still downloaded again.
fn manager_folders(var: &dyn Fn(&str) -> Option<std::ffi::OsString>, home: Option<PathBuf>) -> Vec<(&'static str, PathBuf)> {
    let set = |name: &str| var(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let under_home = |at: &str| home.as_ref().map(|home| home.join(at));
    let usual_data = || if cfg!(windows) { set("LOCALAPPDATA").or_else(|| under_home("AppData/Local")) } else { under_home(".local/share") };
    let data = set("XDG_DATA_HOME").or_else(usual_data);
    // DotSlash's cache follows XDG on Linux and the BSDs alone.
    let cache = if cfg!(any(windows, target_os = "macos")) { None } else { set("XDG_CACHE_HOME").or_else(|| under_home(".cache")) };
    let within = |folder: Option<PathBuf>, name: &str| folder.map(|folder| folder.join(name));
    [
        ("MISE_DATA_DIR", within(data.clone(), "mise")),
        ("MISE_CONFIG_DIR", within(set("XDG_CONFIG_HOME").or_else(|| under_home(".config")), "mise")),
        ("MISE_STATE_DIR", within(set("XDG_STATE_HOME").or_else(|| under_home(".local/state")), "mise")),
        ("AQUA_ROOT_DIR", within(data, "aquaproj-aqua")),
        ("PROTO_HOME", within(set("XDG_DATA_HOME"), "proto").or_else(|| under_home(".proto"))),
        ("DOTSLASH_CACHE", within(cache, "dotslash")),
    ]
    .into_iter()
    .filter(|(name, _)| set(name).is_none())
    .filter_map(|(name, folder)| Some((name, folder?)))
    .collect()
}

/// How long what a harness said its version is ([`probe_version`]) is kept
/// while its file is the same. A launcher (Muse's, a Volta shim) stays the
/// same file while what it runs is updated: asked again at most this late,
/// and at once after an update the node knows of
/// ([`forget_probed_version`]).
const PROBE_KEPT: Duration = Duration::from_secs(600);

/// A command's file: its path, when it was written and its size, and the
/// arguments it was asked with.
type FileKey = (PathBuf, Option<std::time::SystemTime>, u64, Vec<String>);

/// What [`said_version`] heard of one file.
struct SaidVersion {
    /// The harness's command ([`HarnessSetup::command`]).
    command: String,
    version: Option<String>,
    /// When it is asked again though the file is the same: it did not say
    /// in time ([`LATE_KEPT`]). None: it ended, whatever it said.
    until: Option<std::time::Instant>,
}

/// What [`said_version`] heard, by file.
type SaidVersions = std::sync::Mutex<HashMap<FileKey, SaidVersion>>;

fn said_versions() -> &'static SaidVersions {
    static SAID: std::sync::OnceLock<SaidVersions> = std::sync::OnceLock::new();
    SAID.get_or_init(Default::default)
}

/// What [`probe_version`] heard, by file.
struct Probed {
    /// The harness's command ([`HarnessSetup::command`]).
    command: String,
    version: String,
    at: std::time::Instant,
}

/// What [`probe_version`] heard, by file.
type ProbedVersions = std::sync::Mutex<HashMap<FileKey, Probed>>;

fn probed_versions() -> &'static ProbedVersions {
    static PROBED: std::sync::OnceLock<ProbedVersions> = std::sync::OnceLock::new();
    PROBED.get_or_init(Default::default)
}

/// Forgets what a harness's command said its version is, so it is asked
/// again: after an update or an install of it.
pub fn forget_probed_version(setup: &HarnessSetup) {
    probed_versions().lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|_, probed| probed.command != setup.command);
    said_versions().lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|_, said| said.command != setup.command);
}

/// What a command says its version is, waited for here. One Pill's own
/// installer recorded ([`crate::harness_install::recorded_command`]) is read,
/// with nothing run; what any other says is kept for as long as
/// the file is the same, or until [`forget_probed_version`]. Nothing when
/// it fails, or does not say it in time: then not asked again for
/// [`LATE_KEPT`], so one that hangs is not waited for by every write of its
/// settings and every run.
fn said_version(path: &Path, setup: &HarnessSetup) -> Option<String> {
    said_version_within(path, setup, VERSION_WAIT, LATE_KEPT)
}

/// [`said_version`], waited for at most `wait`, and not asked again for
/// `late_kept` when it says nothing by then.
pub(crate) fn said_version_within(path: &Path, setup: &HarnessSetup, wait: Duration, late_kept: Duration) -> Option<String> {
    said_version_under(crate::host_probes::global(), path, setup, wait, late_kept)
}

/// [`said_version_within`] under `probes`: nothing, and nothing kept, once
/// the node stops.
fn said_version_under(probes: &Probes, path: &Path, setup: &HarnessSetup, wait: Duration, late_kept: Duration) -> Option<String> {
    if let Some(version) = crate::harness_install::recorded_as(path) {
        return Some(version);
    }
    let meta = std::fs::metadata(path).ok()?;
    let key = (path.to_path_buf(), meta.modified().ok(), meta.len(), setup.version.clone());
    let said = said_versions();
    if let Some(known) = said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key).filter(|known| known.until.is_none_or(|until| std::time::Instant::now() < until)) {
        return known.version.clone();
    }
    let keep = |version: Option<String>, until: Option<std::time::Instant>| {
        said.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, SaidVersion { command: setup.command.clone(), version, until });
    };
    let _running = probes.begin().ok()?;
    // Before the tree, so dropped after it: nothing runs in them by then.
    let folders = ProbeFolders::new();
    let spec = LaunchSpec::new(path).args(&setup.version).envs(PROBE_NO_AUTO_UPDATE_ENV.iter().copied()).envs(folders.env()).stdin(StdioSpec::Null).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped);
    // A tree of its own, as [`asked`] runs one: what a launcher starts (an
    // install on its first `--version`) ends with it.
    let mut tree = crate::process::spawn_tree(spec).ok()?;
    let until = std::time::Instant::now() + wait;
    loop {
        match tree.try_exit_status() {
            Ok(Some(_)) => break,
            Ok(None) if probes.stopping() => {
                let _ = tree.terminate_after(Duration::ZERO);
                return None;
            }
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(20)),
            waited => {
                let _ = tree.terminate_after(Duration::ZERO);
                if waited.is_ok() {
                    keep(None, Some(std::time::Instant::now() + late_kept));
                }
                return None;
            }
        }
    }
    // Ended: what it left behind in its tree goes too, so its pipes close
    // and are read to their end.
    let status = tree.wait().ok()?;
    let read = |pipe: Option<std::fs::File>| {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = std::io::Read::read_to_end(&mut pipe, &mut bytes);
        }
        bytes
    };
    let (stdout, stderr) = (read(tree.take_stdout().map(pipe_file)), read(tree.take_stderr().map(pipe_file)));
    let first = |bytes: &[u8]| String::from_utf8_lossy(bytes).lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
    let version = status.success().then(|| first(&stdout).or_else(|| first(&stderr))).flatten();
    keep(version.clone(), None);
    version
}

/// What [`found_version`] heard.
pub struct FoundVersion {
    /// What the command its settings find ([`find`]) says its version is.
    pub said: String,
    /// What each one passed over for its version (`setup.unsupported`) said:
    /// the engine reads no such rule, so it may run one of these.
    pub passed_over: Vec<String>,
}

/// What the command its settings find ([`find`]) says its version is, as
/// [`find`] hears it and kept as long: none when its settings name no
/// version command, it is not found, or it does not say in time. Asks each
/// command at most once. Waits for its version command the first time: from
/// async code, off its workers.
pub fn found_version(setup: &HarnessSetup) -> Option<FoundVersion> {
    if setup.version.is_empty() {
        return None;
    }
    let Pick { path, said, passed_over } = pick(setup)?;
    let said = said.unwrap_or_else(|| said_version(&path, setup))?;
    Some(FoundVersion { said, passed_over })
}

#[cfg(unix)]
pub(crate) fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn runnable(path: &Path) -> bool {
    path.is_file()
}

/// The program a search of `PATH` (or a harness's places) finds at `path`,
/// as the system runs it. Elsewhere: the file itself when runnable. On
/// Windows, where a file runs by its extension: a name that ends in
/// `.exe` or `.com` as it is; one that ends in `.cmd` or `.bat` as it is
/// too, since its caller named the batch file itself; any other name (a
/// bare `git`, `python3.12`) as `<name>.exe`, then `<name>.com`, and never
/// as itself: an extensionless file beside the `.exe` (an npm shell shim
/// such as `%APPDATA%\npm\claude`) or a `.js`/`.ps1` cannot be started, and
/// `.cmd`/`.bat` is never added to a bare name (`cmd.exe` reads a batch
/// file's arguments in its own way).
pub(crate) fn runnable_as(path: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let ext = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("exe" | "com" | "cmd" | "bat")) {
            return runnable(&path).then_some(path);
        }
        [".exe", ".com"].into_iter().find_map(|suffix| {
            let mut with = path.clone().into_os_string();
            with.push(suffix);
            let with = PathBuf::from(with);
            runnable(&with).then_some(with)
        })
    }
    #[cfg(not(windows))]
    {
        runnable(&path).then_some(path)
    }
}

/// [`runnable_as`] for a harness's own command, which on Windows npm and
/// `pill-node install-harness` put on the machine as `<name>.cmd`: that too,
/// after `.exe` and `.com`. Only for what is started through the harness's
/// own launcher (`crate::process::spawn_tree`, the engine), which starts
/// what such a file names itself, or escapes each argument for `cmd.exe`.
pub(crate) fn runnable_harness_as(path: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut batch = path.clone().into_os_string();
        batch.push(".cmd");
        runnable_as(path).or_else(|| runnable_as(PathBuf::from(batch)))
    }
    #[cfg(not(windows))]
    {
        runnable_as(path)
    }
}

/// The harness's version, as it says it: the first line it writes.
async fn version_of(path: &Path, setup: &HarnessSetup) -> Result<String, String> {
    version_within(path, setup, VERSION_WAIT).await
}

/// [`version_of`], waited for at most `wait`.
async fn version_within(path: &Path, setup: &HarnessSetup, wait: Duration) -> Result<String, String> {
    let folders = ProbeFolders::new();
    let command = LaunchSpec::new(path).args(&setup.version).envs(PROBE_NO_AUTO_UPDATE_ENV.iter().copied()).envs(folders.env());
    let output = match asked(command, wait).await {
        Ok(output) => output,
        Err(Unsaid::Failed(err)) => return Err(format!("{}: {err}", path.display())),
        Err(Unsaid::Late) => return Err(format!("{} did not say its version in {} s", path.display(), wait.as_secs().max(1))),
    };
    let first = |bytes: &[u8]| String::from_utf8_lossy(bytes).lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
    match (output.status.success(), first(&output.stdout), first(&output.stderr)) {
        (true, Some(line), _) | (true, None, Some(line)) => Ok(line),
        (true, None, None) => Err(format!("{} said no version", path.display())),
        (false, out, err) => Err(err.or(out).unwrap_or_else(|| format!("{} exited with {}", path.display(), output.status))),
    }
}

/// What a probe's command ([`asked`]) said: how it ended, and its output.
struct Said {
    status: crate::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Why a probe's command ([`asked`]) said nothing.
#[derive(Debug)]
enum Unsaid {
    /// It could not be started or waited for.
    Failed(std::io::Error),
    /// It did not end within its wait.
    Late,
}

/// What a probe's command (a harness asked its version, or whether it is
/// signed in) said: how it ended and what it wrote, each output kept to
/// [`PROBE_OUTPUT_MOST`], no input. It runs in a process group of its own,
/// ended whichever way the probe ends: once it has ended (so what it left
/// running cannot hold its pipes open), when it does not end within `wait`,
/// when the node stops, or when the probe is dropped. A launcher that starts others (one that
/// installs its harness on its first `--version`) leaves none running.
async fn asked(command: LaunchSpec, wait: Duration) -> Result<Said, Unsaid> {
    asked_under(crate::host_probes::global(), command, wait).await
}

/// [`asked`] under `probes`.
async fn asked_under(probes: &Probes, command: LaunchSpec, wait: Duration) -> Result<Said, Unsaid> {
    let stopped = |why| Unsaid::Failed(std::io::Error::other(why));
    // Before the tree, so let go after it.
    let _running = probes.begin().map_err(stopped)?;
    let command = command.stdin(StdioSpec::Null).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped);
    // A tree of its own. Whatever way this ends, nothing the command
    // started is left running: killed once it has ended, or else when the
    // tree is dropped (late, or the probe itself dropped).
    let mut child = crate::process::spawn_tree(command).map_err(Unsaid::Failed)?;
    let (Some(stdout), Some(stderr)) = (child.take_async_stdout().map_err(Unsaid::Failed)?, child.take_async_stderr().map_err(Unsaid::Failed)?) else {
        return Err(Unsaid::Failed(std::io::Error::other("the command's output could not be read")));
    };
    let stdout = drain(stdout, PROBE_OUTPUT_MOST);
    let stderr = drain(stderr, PROBE_OUTPUT_MOST);
    let ended = child.finish(Duration::ZERO);
    let said = tokio::select! {
        said = tokio::time::timeout(wait, async { tokio::join!(ended, stdout, stderr) }) => said,
        () = probes.stopped() => return Err(stopped(crate::host_probes::Stopped)),
    };
    match said {
        Ok((Ok(status), stdout, stderr)) => Ok(Said { status, stdout, stderr }),
        Ok((Err(err), ..)) => Err(Unsaid::Failed(err)),
        Err(_) => Err(Unsaid::Late),
    }
}

/// What an installed harness's command says its version is (its first
/// line, as [`version_of`] reads it), found and asked as its settings say,
/// all within `wait`: none when its settings name no command, it is not
/// found, or it does not say in time. For what the node carries. What a
/// binary said is kept while the file is the same (its path, when it was
/// written and its size) for at most [`PROBE_KEPT`], and forgotten after an
/// update or an install the node knows of ([`forget_probed_version`]): a
/// changed binary is asked again at once, a launcher whose target changed
/// within [`PROBE_KEPT`].
pub async fn probe_version(setup: &HarnessSetup, wait: Duration) -> Option<String> {
    probe_version_kept(setup, wait, PROBE_KEPT).await
}

/// [`probe_version`], what was said kept for at most `kept`.
async fn probe_version_kept(setup: &HarnessSetup, wait: Duration, kept: Duration) -> Option<String> {
    if setup.version.is_empty() {
        return None;
    }
    tokio::time::timeout(wait, async {
        let path = find_async(setup).await?;
        let meta = tokio::fs::metadata(&path).await.ok()?;
        let key = (path.clone(), meta.modified().ok(), meta.len(), setup.version.clone());
        let probed = probed_versions();
        if let Some(known) = probed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key).filter(|known| known.at.elapsed() < kept) {
            return Some(known.version.clone());
        }
        let version = version_within(&path, setup, wait).await.ok()?;
        let mut held = probed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // One entry per binary: an older one's is gone.
        held.retain(|(at, ..), _| at != &path);
        held.insert(key, Probed { command: setup.command.clone(), version: version.clone(), at: std::time::Instant::now() });
        Some(version)
    })
    .await
    .ok()
    .flatten()
}

/// What an install command runs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Installs {
    /// `pill-node install-harness …`: this very program with these
    /// arguments, no shell between (Windows has no `sh`, and a macOS app's
    /// path has spaces).
    Pill(Vec<String>),
    /// Any other command, a shell's to read.
    Shell,
}

/// What the command `text` runs: a Pill node's own installer where that is
/// all it says, however it names the program.
fn installs(text: &str) -> Installs {
    let Ok(words) = shell_words::split(text) else { return Installs::Shell };
    let pill = |word: &str| matches!(word, "${PILL_NODE:-pill-node}" | "${PILL_NODE}" | "$PILL_NODE" | "pill-node");
    let plain = |word: &String| !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    match words.split_first() {
        Some((program, rest)) if pill(program) && rest.first().is_some_and(|verb| verb == "install-harness") && rest.iter().all(plain) => Installs::Pill(rest.to_vec()),
        _ => Installs::Shell,
    }
}

/// Whether the install command `text` is Pill's own installer.
pub(crate) fn is_pills_own(text: &str) -> bool {
    matches!(installs(text), Installs::Pill(_))
}

/// A batch file holding an install command, gone when dropped.
struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The words that start the install command `text`, given `env`
/// ([`install_env`]): `sh -c` for a shell's, on Windows `cmd.exe` on a batch
/// file of it (kept until the [`Script`] is dropped), for the text's own
/// quotes to reach it as they are.
fn install_words(text: &str, env: &[(String, std::ffi::OsString)]) -> std::io::Result<(Vec<std::ffi::OsString>, Option<Script>)> {
    if let Installs::Pill(args) = installs(text) {
        let program = env.iter().find(|(name, _)| name == "PILL_NODE").map(|(_, value)| value.clone()).filter(|program| !program.is_empty());
        let program = program.map_or_else(|| std::env::current_exe().map(PathBuf::into_os_string), Ok)?;
        return Ok((std::iter::once(program).chain(args.into_iter().map(Into::into)).collect(), None));
    }
    if cfg!(windows) {
        let script = Script(std::env::temp_dir().join(format!("pill-install-{}.cmd", uuid::Uuid::new_v4().simple())));
        std::fs::write(&script.0, format!("@echo off\r\n{text}\r\n"))?;
        return Ok((vec!["cmd.exe".into(), "/d".into(), "/c".into(), script.0.clone().into_os_string()], Some(script)));
    }
    Ok((vec!["sh".into(), "-c".into(), text.into()], None))
}

/// Install a harness with its own published command, saying how it goes.
/// Done when the harness's command is found and says its version.
pub async fn install(node: &Arc<Node>, order: &HarnessOrder, setup: &HarnessSetup, plan: &InstallCommand) -> anyhow::Result<()> {
    install_with_timeout(node, order, setup, plan, None).await
}

/// How long the installer of `plan` may take: as its settings say, else
/// [`INSTALL_WAIT`], and never longer than `most`.
fn install_wait(plan: &InstallCommand, most: Option<Duration>) -> Duration {
    let wait = plan.timeout_s.map_or(INSTALL_WAIT, Duration::from_secs);
    most.map_or(wait, |most| wait.min(most))
}

/// After Pill's own installer was killed or failed: what it left half-made
/// where `env` had it install is removed
/// ([`crate::harness_install::sweep_stale_tmps`]). Another command's is its
/// own to clean up.
async fn sweep_after(text: &str, env: &[(String, std::ffi::OsString)]) {
    if !is_pills_own(text) {
        return;
    }
    let Some(dir) = env.iter().find(|(name, _)| name == crate::harness_install::HARNESSES_DIR_VAR).map(|(_, dir)| PathBuf::from(dir)) else { return };
    let _ = tokio::task::spawn_blocking(move || crate::harness_install::sweep_stale_tmps(&dir)).await;
}

/// [`install`], its installer ended after `most` where its settings give it
/// longer: an update a turn waits for while a build that runs is there.
pub async fn install_with_timeout(node: &Arc<Node>, order: &HarnessOrder, setup: &HarnessSetup, plan: &InstallCommand, most: Option<Duration>) -> anyhow::Result<()> {
    let say = |state: InstallState, lines: Vec<String>, version: Option<String>, path: Option<String>, error: Option<String>| {
        node.link.send(NodeFrame::Installing(InstallingFrame {
            id: order.id.clone(),
            harness: order.harness.clone(),
            state,
            lines,
            version,
            path,
            error,
        }));
    };
    let failed = |why: String| {
        say(InstallState::Failed, Vec::new(), None, None, Some(why.clone()));
        Err(anyhow::anyhow!(why))
    };
    let text = match order.version.as_deref().map(str::trim).filter(|version| !version.is_empty()) {
        None => plan.run.clone(),
        Some(version) => {
            if !version.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)) {
                return failed(format!("{version:?} is not a version"));
            }
            match &plan.run_version {
                Some(run) => run.replace("{version}", version),
                None => return failed(format!("the settings of {} have no command for a named version", order.harness)),
            }
        }
    };
    tracing::info!(harness = %order.harness, command = %text, "installing a harness");
    let env = install_env(&node.shared.config.data, plan);
    say(InstallState::Running, vec![format!("$ {text}")], None, None, None);
    let (words, _script) = match install_words(&text, &env) {
        Ok(words) => words,
        Err(err) => return failed(format!("could not start the installer: {err}")),
    };

    let (lines_in, mut lines) = tokio::sync::mpsc::unbounded_channel::<String>();
    // Under a shim when the node has one: the installer then goes on through
    // a restart of the node, and the same order run again re-attaches to it.
    let shim_id = format!("install-{}", order.id);
    let under_shim = match crate::shims::shim_bin() {
        Some(bin) => {
            let spec = crate::shims::Spec {
                id: shim_id,
                cmd: words.clone(),
                env: env.iter().map(|(name, value)| (name.into(), value.clone())).collect(),
                cwd: None,
                tag: format!("install {}", order.harness),
                pty: None,
            };
            let data = node.shared.config.data.clone();
            match tokio::task::spawn_blocking(move || crate::shims::run(&bin, &data, &spec)).await {
                Ok(Ok(running)) => Some(running),
                // A shim holds this order's installer and cannot be read:
                // it may well still be installing. Another installer beside
                // it would race it over the same files.
                Ok(Err(crate::shims::RunError::LiveUnattachable(err))) => {
                    tracing::warn!(harness = %order.harness, error = %err, "an installer of this order runs under a shim this node cannot attach to: not starting another");
                    return failed(format!("an installer of this order is already running under its shim, and it could not be read ({err}); it was left running, and no second one was started"));
                }
                Ok(Err(crate::shims::RunError::Unavailable(err))) => {
                    tracing::warn!(error = %err, "the installer could not run under pill-shim: it runs as the node's own child");
                    None
                }
                Err(_) => None,
            }
        }
        None => None,
    };
    let mut installer = match under_shim {
        Some(running) => {
            if running.reattached {
                tracing::info!(harness = %order.harness, pid = running.pid, "the installer was still running under its shim: re-attached");
            }
            Installer::shim(running, lines_in)
        }
        None => {
            // A tree of its own: what it started goes with it, if it is
            // stopped or when the install is done.
            let command = LaunchSpec::new(&words[0]).args(&words[1..]).stdin(StdioSpec::Null).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped).envs(env.iter().map(|(name, value)| (name, value)));
            let mut child = match crate::process::spawn_tree(command) {
                Ok(child) => child,
                Err(err) => return failed(format!("could not start the installer: {err}")),
            };
            if let Ok(Some(out)) = child.take_async_stdout() {
                tokio::spawn(read_lines(out, lines_in.clone()));
            }
            if let Ok(Some(err)) = child.take_async_stderr() {
                tokio::spawn(read_lines(err, lines_in.clone()));
            }
            drop(lines_in);
            Installer::Child(Box::new(child))
        }
    };

    let wait = install_wait(plan, most);
    let deadline = tokio::time::Instant::now() + wait;
    let mut last: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut batch = Vec::new();
    let mut sent = 0usize;
    let mut held_back = 0usize;
    let mut tick = tokio::time::interval(LINES_EVERY);
    let mut lines_done = false;
    let status = loop {
        tokio::select! {
            line = lines.recv(), if !lines_done => match line {
                Some(line) => {
                    if last.len() == LAST_WORDS {
                        last.pop_front();
                    }
                    last.push_back(line.clone());
                    if sent + batch.len() < LINES_MOST {
                        batch.push(line);
                    } else {
                        held_back += 1;
                    }
                }
                None => lines_done = true,
            },
            _ = tick.tick() => {
                if !batch.is_empty() {
                    sent += batch.len();
                    say(InstallState::Running, std::mem::take(&mut batch), None, None, None);
                }
            }
            status = installer.wait(), if lines_done => break status,
            () = tokio::time::sleep_until(deadline) => {
                installer.kill().await;
                // Its end, heard within a bound: a shim that never says it
                // holds up no order past its deadline and `REAP`.
                let _ = tokio::time::timeout(crate::tasks::REAP, installer.wait()).await;
                installer.release();
                sweep_after(&text, &env).await;
                return failed(format!("the installer did not finish in {} s; its last words:\n{}", wait.as_secs(), joined(&last)));
            }
        }
    };
    if held_back > 0 {
        batch.push(format!("({held_back} more lines not sent)"));
    }
    if !batch.is_empty() {
        say(InstallState::Running, batch, None, None, None);
    }
    installer.release();
    // What a probe heard while it was missing or being written is never held
    // against the build there now, by this node or its engine.
    forget_probed_version(setup);
    zeron_harness::invalidate_executable_versions(&[command_name(setup)]);
    let status = match status {
        Ok(status) => status,
        Err(err) => return failed(format!("could not wait for the installer: {err}")),
    };
    if !status.ok {
        installer.end_rest().await;
        sweep_after(&text, &env).await;
        let code = status.code.map_or_else(|| "a signal".to_owned(), |code| code.to_string());
        return failed(format!("the installer exited with {code}:\n{}", joined(&last)));
    }
    let Some(path) = find_async(setup).await else {
        return failed(format!(
            "the installer finished, but {} is not on the node's PATH or in {}; its last words:\n{}",
            setup.command,
            if setup.places.is_empty() { "any place its settings name".to_owned() } else { setup.places.join(", ") },
            joined(&last)
        ));
    };
    let version = match version_of(&path, setup).await {
        Ok(version) => version,
        Err(why) => return failed(format!("installed at {}, but it does not say its version: {why}", path.display())),
    };
    // Installed, but what is found first is still a version its runs no
    // longer take (another install of it, earlier on the PATH).
    if let Some(rule) = setup.unsupported.as_ref().filter(|rule| rule.rules_out(&version)) {
        return failed(format!("the installer finished, but {}", rule.told(&version, &path.to_string_lossy())));
    }
    if let Some(wanted) = order.version.as_deref().filter(|wanted| !version.contains(*wanted)) {
        return failed(format!("installed {version}, not the version asked for ({wanted})"));
    }
    say(InstallState::Installed, Vec::new(), Some(version.clone()), Some(path.to_string_lossy().into_owned()), None);
    tracing::info!(harness = %order.harness, version = %version, path = %path.display(), "a harness is installed");
    // What the engine and setup see now.
    node.tell_carries().await;
    tell_found(node, &order.id).await;
    Ok(())
}

/// What setup finds now that the install `order` is done, told the hub: with
/// the folders and forges last asked about.
pub(crate) async fn tell_found(node: &Arc<Node>, order: &str) {
    let mut again = last_look().lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or_default();
    again.id = order.to_owned();
    if let Some(found) = look_around_whole(node, &again).await {
        node.link.send(NodeFrame::Found(found));
    }
}

/// [`look_around`]: none when the node's stop cut it, and what it did not
/// get to would read as not there.
pub(crate) async fn look_around_whole(node: &Arc<Node>, order: &LookAround) -> Option<FoundFrame> {
    let found = look_around(node, order).await;
    (!node.sessions.probes().stopping()).then_some(found)
}

/// The name the engine knows a harness's command by: its file's, without its
/// folder or ending.
fn command_name(setup: &HarnessSetup) -> &str {
    Path::new(setup.command.trim()).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or(&setup.command)
}

/// What an installer runs with besides the node's own variables: this
/// `pill-node` (`PILL_NODE`) and its harnesses folder
/// (`PILL_HARNESSES_DIR`), so `"${PILL_NODE:-pill-node}" install-harness`
/// runs this very binary (a macOS app's is on no `PATH`) into the folder
/// whose `bin` the node looks in first; then the plan's own, which
/// win.
pub(crate) fn install_env(data: &Path, plan: &InstallCommand) -> Vec<(String, std::ffi::OsString)> {
    let mut env = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        env.push(("PILL_NODE".to_owned(), exe.into_os_string()));
    }
    env.push((crate::harness_install::HARNESSES_DIR_VAR.to_owned(), crate::harness_install::harnesses_dir(data).into_os_string()));
    for (name, value) in &plan.env {
        env.retain(|(have, _)| have != name);
        env.push((name.clone(), expand(value).into_os_string()));
    }
    env
}

/// The installer's events a shim's stream did not show (gaps: dropped by
/// its ring, or events of a later shim's this build cannot read), counted
/// while they come in a row.
#[derive(Default)]
struct Unseen(u64);

impl Unseen {
    fn add(&mut self, lost_from: u64, lost_to: u64) {
        self.0 = self.0.saturating_add(lost_to.saturating_sub(lost_from).saturating_add(1));
    }

    /// The line that says the gaps since the last one said, if any.
    fn take(&mut self) -> Option<String> {
        match std::mem::take(&mut self.0) {
            0 => None,
            1 => Some("(1 installer event was not shown)".to_owned()),
            n => Some(format!("({n} installer events were not shown)")),
        }
    }
}

/// How an installer ended.
struct Ended {
    ok: bool,
    code: Option<i32>,
}

/// The installer: the node's own child, or a process under a shim.
enum Installer {
    Child(Box<crate::process::Tree>),
    Shim(crate::shims::Running, Option<tokio::sync::oneshot::Receiver<Ended>>),
}

impl Installer {
    /// Reads the shim's events into lines, as [`read_lines`] does a pipe's.
    fn shim(mut running: crate::shims::Running, lines: tokio::sync::mpsc::UnboundedSender<String>) -> Installer {
        let (ended_tx, ended) = tokio::sync::oneshot::channel();
        let mut events = std::mem::replace(&mut running.events, tokio::sync::mpsc::unbounded_channel().1);
        tokio::spawn(async move {
            let (mut out, mut err) = (crate::shims::Lines::default(), crate::shims::Lines::default());
            let say = |line: String| {
                let drawn = line.trim_end_matches(['\n', '\r']).rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or("").to_owned();
                let plain = plain(&drawn);
                if !plain.trim().is_empty() {
                    let _ = lines.send(plain.trim_end().to_owned());
                }
            };
            // Gaps in a row are said once, as one count, where the next
            // event (or the end) comes.
            let mut unseen = Unseen::default();
            while let Some(message) = events.recv().await {
                match message {
                    pill_shim::Message::Event(event) => {
                        unseen.take().into_iter().for_each(&say);
                        match event.kind {
                            pill_shim::EventKind::Out => out.push(&event.data()).into_iter().for_each(&say),
                            pill_shim::EventKind::Err => err.push(&event.data()).into_iter().for_each(&say),
                            pill_shim::EventKind::Exit => {
                                out.rest().into_iter().chain(err.rest()).for_each(&say);
                                let _ = ended_tx.send(Ended { ok: event.code == Some(0), code: event.code });
                                return;
                            }
                        }
                    }
                    pill_shim::Message::Gap { lost_from, lost_to } => unseen.add(lost_from, lost_to),
                    _ => {}
                }
            }
            unseen.take().into_iter().for_each(&say);
        });
        Installer::Shim(running, Some(ended))
    }

    async fn wait(&mut self) -> std::io::Result<Ended> {
        match self {
            // Only peeks: a wait cut short loses nothing.
            Installer::Child(child) => child.exited().await.map(|status| Ended { ok: status.success(), code: status.code() }),
            // Polled through a reference, so a wait cut short by the other
            // branches of the loop loses nothing.
            Installer::Shim(_, ended) => match ended {
                Some(rx) => {
                    let said = rx.await;
                    *ended = None;
                    said.map_err(|_| std::io::Error::other("the installer's shim went away before it said how the installer ended"))
                }
                None => Err(std::io::Error::other("already waited")),
            },
        }
    }

    /// The installer's whole tree: what it started goes with it.
    async fn kill(&mut self) {
        match self {
            Installer::Child(child) => {
                let _ = child.terminate_within(Duration::ZERO, Duration::from_secs(2)).await;
            }
            Installer::Shim(running, _) => {
                // SIGKILL (9): on Unix to the installer's process group; on
                // Windows the shim ends its Job, the installer and every
                // process it started.
                let _ = running.signal(9);
            }
        }
    }

    /// The installer ended by itself: what it started and left running (an
    /// npm still writing) is ended too, and the installer reaped. A shim's
    /// is the shim's to reap.
    async fn end_rest(self) {
        if let Installer::Child(mut child) = self {
            // Where this fails, dropping the tree still kills and reaps it.
            let _ = child.finish(Duration::from_secs(2)).await;
        }
    }

    /// The shim's end was read: it goes.
    fn release(&self) {
        if let Installer::Shim(running, _) = self {
            let _ = running.release();
        }
    }
}

/// The lines a stream writes, as a person would see them: a line redrawn
/// with carriage returns is its last drawing, and colours are taken out.
async fn read_lines(stream: impl AsyncRead + Unpin, out: tokio::sync::mpsc::UnboundedSender<String>) {
    let mut reader = BufReader::new(stream);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw).await {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&raw);
        let drawn = text.trim_end_matches(['\n', '\r']).rsplit('\r').find(|part| !part.trim().is_empty()).unwrap_or("");
        let plain = plain(drawn);
        if !plain.trim().is_empty() && out.send(plain.trim_end().to_owned()).is_err() {
            return;
        }
    }
}

/// Text without terminal escape sequences.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // A control sequence ends at its first letter-like byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // An operating system command ends at BEL or ESC \.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && chars.peek() == Some(&'\\')) {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn joined(lines: &std::collections::VecDeque<String>) -> String {
    lines.iter().cloned().collect::<Vec<_>>().join("\n")
}


#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::test_files::ends;

    /// [`find`], with this folder of managed commands.
    fn find_in(setup: &HarnessSetup, managed: Option<PathBuf>) -> Option<PathBuf> {
        pick_in(setup, managed).map(|pick| pick.path)
    }

    /// A program searched for by its bare name is found as the system runs
    /// it: on Windows `git` is `git.exe`, never `git.cmd`; elsewhere only a
    /// file of that very name with a mode that runs.
    #[test]
    fn a_bare_name_is_found_as_the_system_runs_it() {
        let dir = std::env::temp_dir().join(format!("pill-runnable-as-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tool.exe"), b"MZ").unwrap();
        std::fs::write(dir.join("batch.cmd"), b"@echo off").unwrap();
        #[cfg(windows)]
        {
            assert_eq!(runnable_as(dir.join("tool")), Some(dir.join("tool.exe")));
            assert_eq!(runnable_as(dir.join("tool.exe")), Some(dir.join("tool.exe")));
            assert_eq!(runnable_as(dir.join("batch")), None, "a batch file is never taken for a bare name");
            assert_eq!(runnable_as(dir.join("batch.cmd")), Some(dir.join("batch.cmd")), "a batch file named as one is taken");
            assert_eq!(runnable_as(dir.join("missing")), None);
            std::fs::write(dir.join("com"), b"").unwrap();
            std::fs::write(dir.join("com.com"), b"").unwrap();
            assert_eq!(runnable_as(dir.join("com")), Some(dir.join("com.com")), "`.com` after `.exe`, never the extensionless file");
            for script in ["shim", "cli.js", "run.ps1"] {
                std::fs::write(dir.join(script), b"x").unwrap();
                assert_eq!(runnable_as(dir.join(script)), None, "{script} cannot be started by itself");
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(runnable_as(dir.join("tool")), None, "no `.exe` added off Windows");
            std::fs::write(dir.join("tool"), b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join("tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(runnable_as(dir.join("tool")), Some(dir.join("tool")));
            assert_eq!(runnable_as(dir.join("batch.cmd")), None, "not runnable");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings finds no harness, and runs no version command, by a relative
    /// `PATH` entry, as the engine runs none: a later absolute one is found.
    /// Asked in a process of its own, for a `PATH` of its own.
    #[test]
    fn a_harness_is_never_taken_from_a_relative_path_entry() {
        const COMMAND: &str = "PILL_TEST_FIND_COMMAND";
        const EXPECTED: &str = "PILL_TEST_FIND_EXPECTED";
        if let Some(command) = std::env::var_os(COMMAND) {
            let setup = HarnessSetup { command: command.into_string().unwrap(), ..Default::default() };
            assert_eq!(find_in(&setup, None), std::env::var_os(EXPECTED).map(PathBuf::from));
            return;
        }
        let planted = crate::test_files::Planted::new();
        let good = planted.good();
        for (last, expected) in [(None, None), (Some(good), Some(good.join(&planted.file)))] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", "setup::tests::a_harness_is_never_taken_from_a_relative_path_entry"]);
            child.env(COMMAND, &planted.command).env("PATH", planted.path(last)).env_remove(EXPECTED);
            if let Some(expected) = &expected {
                child.env(EXPECTED, expected);
            }
            let out = child.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{expected:?}: {said}{}", String::from_utf8_lossy(&out.stderr));
        }
    }

    /// A harness's command found by its bare name or by a path to it: on
    /// Windows an extensionless shim (npm's shell script `claude` beside
    /// `claude.cmd`) found first never shadows the real `claude.exe` further
    /// on, and a path with `\` or `/` finds `<path>.exe`.
    #[test]
    fn a_harness_command_is_found_as_the_system_runs_it() {
        let root = std::env::temp_dir().join(format!("pill-find-as-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (first, later) = (root.join("first"), root.join("later"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&later).unwrap();
        let name = format!("a-shimmed-harness-{}", std::process::id());
        std::fs::write(first.join(&name), b"#!/bin/sh\nexec node cli.js\n").unwrap();
        let real = later.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&real, b"MZ").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(first.join(&name), std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let setup = HarnessSetup { command: name.clone(), places: vec![later.to_string_lossy().into_owned()], ..Default::default() };
        let found = find_in(&setup, Some(first.clone()));
        if cfg!(windows) {
            assert_eq!(found, Some(real.clone()), "the extensionless shim is passed over for the .exe");
        } else {
            assert_eq!(found, Some(first.join(&name)), "off Windows the first runnable file, as before");
        }
        // By path: the folder and the bare name, with either separator on Windows.
        let by_path = later.join(&name).to_string_lossy().into_owned();
        assert_eq!(find_in(&HarnessSetup { command: by_path.clone(), ..Default::default() }, None), Some(real.clone()));
        #[cfg(windows)]
        assert_eq!(find_in(&HarnessSetup { command: by_path.replace('\\', "/"), ..Default::default() }, None).map(|p| p.to_string_lossy().replace('\\', "/")), Some(real.to_string_lossy().replace('\\', "/")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A launcher in a folder of its own, saying what its sibling file
    /// holds: the launcher stays the same file while the version changes.
    fn launcher(name: &str, says: &str) -> (PathBuf, HarnessSetup) {
        let dir = std::env::temp_dir().join(format!("pill-probe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("launcher");
        std::fs::write(&tool, format!("#!/bin/sh\n{says}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        runs(&tool);
        let setup = HarnessSetup { command: tool.to_string_lossy().into_owned(), version: vec!["--version".into()], ..Default::default() };
        (dir, setup)
    }

    /// Waits until a file this process has just written can be run. While
    /// tests run in parallel, another test's child forked in the moment the
    /// file was open for writing holds it open until that child execs, and
    /// running it meanwhile fails with `ETXTBSY`: a probe would hear no
    /// version, though the launcher says one.
    fn runs(tool: &Path) {
        #[cfg(unix)]
        for _ in 0..500 {
            match std::process::Command::new(tool).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(Duration::from_millis(10)),
                _ => return,
            }
        }
        #[cfg(not(unix))]
        let _ = tool;
    }

    /// How long a test's launcher may take to say its version: as long as
    /// a harness may, so a busy machine running every test at once is no
    /// reason for it to say none.
    const SAYS_WITHIN: Duration = VERSION_WAIT;

    /// A launcher whose own file never changes says a new version once the
    /// node forgets what it said (after an update), or once it was kept
    /// long enough.
    #[tokio::test]
    async fn a_launcher_that_stays_the_same_says_its_new_version_once_forgotten_or_old() {
        let (dir, setup) = launcher("launcher", "cat \"$(dirname \"$0\")/version\"");
        std::fs::write(dir.join("version"), "muse 1.0.0\n").unwrap();
        let wait = SAYS_WITHIN;
        assert_eq!(probe_version(&setup, wait).await.as_deref(), Some("muse 1.0.0"));
        std::fs::write(dir.join("version"), "muse 1.1.0\n").unwrap();
        assert_eq!(probe_version(&setup, wait).await.as_deref(), Some("muse 1.0.0"), "kept: the launcher is the same file");
        // Kept only so long.
        assert_eq!(probe_version_kept(&setup, wait, Duration::ZERO).await.as_deref(), Some("muse 1.1.0"));
        std::fs::write(dir.join("version"), "muse 1.2.0\n").unwrap();
        assert_eq!(probe_version(&setup, wait).await.as_deref(), Some("muse 1.1.0"));
        // Forgotten after an update: asked again at once.
        forget_probed_version(&setup);
        assert_eq!(probe_version(&setup, wait).await.as_deref(), Some("muse 1.2.0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Asking a harness its version never has it update itself: the
    /// switches that stop each harness's own updater are set.
    #[tokio::test]
    async fn a_version_is_asked_with_the_harnesses_own_updates_switched_off() {
        let (dir, setup) = launcher("no-update", "echo \"v1 $MUSE_NO_AUTO_UPDATE $OPENCODE_DISABLE_AUTOUPDATE $AGY_CLI_DISABLE_AUTO_UPDATE $DISABLE_AUTOUPDATER $DO_NOT_TRACK\"");
        assert_eq!(probe_version(&setup, SAYS_WITHIN).await.as_deref(), Some("v1 1 1 true 1 1"));
        assert_eq!(said_version(Path::new(&setup.command), &setup).as_deref(), Some("v1 1 1 true 1 1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A version is asked with throwaway XDG folders, gone after, and the
    /// person's own `HOME`; a sign-in check with the folders it has.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_version_is_asked_with_throwaway_xdg_folders_and_the_persons_home() {
        let xdg = "$XDG_CONFIG_HOME|$XDG_CACHE_HOME|$XDG_DATA_HOME|$XDG_STATE_HOME";
        let (dir, setup) = launcher("folders", &format!("for at in \"$XDG_CONFIG_HOME\" \"$XDG_CACHE_HOME\" \"$XDG_DATA_HOME\" \"$XDG_STATE_HOME\"; do mkdir \"$at/made\" || exit 1; done\necho \"$HOME|{xdg}\""));
        let path = Path::new(&setup.command);
        let home = std::env::var("HOME").unwrap_or_default();
        for said in [version_within(path, &setup, SAYS_WITHIN).await.unwrap(), said_version(path, &setup).unwrap()] {
            let said: Vec<&str> = said.split('|').collect();
            assert_eq!(said[0], home, "never another home");
            assert_eq!(said.len(), 5, "{said:?}");
            for folder in &said[1..] {
                assert!(Path::new(folder).starts_with(std::env::temp_dir()), "{folder}");
                assert!(!Path::new(folder).parent().unwrap().exists(), "{folder} is left");
            }
        }
        let own = PROBE_XDG.map(|(name, _)| std::env::var(name).unwrap_or_default()).join("|");
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, setup) = launcher("signed-in-folders", &format!("echo \"in {xdg}\""));
        let check = SignedInCheck { args: vec!["status".into()], when: format!("in {own}") };
        assert_eq!(signed_in(Path::new(&setup.command), &check, &Default::default()).await, Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where the throwaway folders cannot be made, the version is asked
    /// with the folders the node has.
    #[test]
    fn no_throwaway_folders_name_none() {
        let missing = std::env::temp_dir().join(format!("pill-no-such-{}", uuid::Uuid::new_v4())).join("deeper");
        assert_eq!(ProbeFolders::at(missing.clone()).env().count(), 0);
        assert!(!missing.exists());
    }

    /// A version manager's shim is told where it keeps its things: by default,
    /// where the person's XDG folders say, and never over its own variables.
    #[test]
    fn a_version_managers_shim_still_finds_its_tools() {
        let told = |vars: &[(&str, &str)]| {
            let var = |name: &str| vars.iter().find(|(at, _)| *at == name).map(|(_, value)| std::ffi::OsString::from(value));
            manager_folders(&var, Some(PathBuf::from("/home/someone")))
        };
        let at = |folder: &str, name: &str| PathBuf::from(folder).join(name);
        let xdg_cache = cfg!(not(any(windows, target_os = "macos")));
        let data = if cfg!(windows) { "/home/someone/AppData/Local" } else { "/home/someone/.local/share" };
        let mut usual = vec![
            ("MISE_DATA_DIR", at(data, "mise")),
            ("MISE_CONFIG_DIR", at("/home/someone/.config", "mise")),
            ("MISE_STATE_DIR", at("/home/someone/.local/state", "mise")),
            ("AQUA_ROOT_DIR", at(data, "aquaproj-aqua")),
            ("PROTO_HOME", at("/home/someone", ".proto")),
        ];
        let mut moved = vec![("MISE_DATA_DIR", at("/moved", "mise")), ("MISE_STATE_DIR", at("/home/someone/.local/state", "mise")), ("AQUA_ROOT_DIR", at("/moved", "aquaproj-aqua")), ("PROTO_HOME", at("/moved", "proto"))];
        if xdg_cache {
            usual.push(("DOTSLASH_CACHE", at("/home/someone/.cache", "dotslash")));
            moved.push(("DOTSLASH_CACHE", at("/cached", "dotslash")));
        }
        assert_eq!(told(&[]), usual);
        assert_eq!(told(&[("XDG_DATA_HOME", ""), ("PROTO_HOME", "")]), usual, "an empty one is none");
        assert_eq!(told(&[("XDG_DATA_HOME", "/moved"), ("XDG_CACHE_HOME", "/cached"), ("MISE_CONFIG_DIR", "/theirs")]), moved);
        let theirs = ["MISE_DATA_DIR", "MISE_CONFIG_DIR", "MISE_STATE_DIR", "AQUA_ROOT_DIR", "PROTO_HOME", "DOTSLASH_CACHE"].map(|name| (name, "/theirs"));
        assert_eq!(told(&theirs), [], "each its own");
    }

    /// A launcher that, asked its version, starts a child of its own (as
    /// one that installs its harness on its first `--version` does), writes
    /// its pid beside itself, then does `then`.
    #[cfg(unix)]
    fn a_launcher_that_starts_another(name: &str, then: &str) -> (PathBuf, HarnessSetup) {
        launcher(name, &format!("[ \"$1\" = --version ] || exit 0\nsleep 60 &\necho $! > \"$(dirname \"$0\")/started\"\n{then}"))
    }

    /// The pid a launcher's child wrote.
    #[cfg(unix)]
    fn started(dir: &Path) -> i32 {
        let at = dir.join("started");
        let pid = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("the launcher wrote no pid to {}: {err}", at.display()));
        pid.trim().parse().unwrap_or_else(|err| panic!("{} holds no pid ({pid:?}): {err}", at.display()))
    }

    /// A version probe that times out ends what the launcher started, not
    /// the launcher alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_version_probe_that_times_out_leaves_nothing_the_launcher_started() {
        let (dir, setup) = a_launcher_that_starts_another("late-group", "sleep 60");
        // Long enough for the launcher to start its child on a loaded runner.
        let said = version_within(Path::new(&setup.command), &setup, LAUNCHER_STARTS_WITHIN).await;
        assert!(said.as_ref().is_err_and(|why| why.contains("did not say its version")), "{said:?}");
        assert!(ends(started(&dir)), "the launcher's child is still running");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How long a late launcher is waited for in a test: long enough that it
    /// has started its child, even on a loaded runner.
    #[cfg(unix)]
    const LAUNCHER_STARTS_WITHIN: Duration = Duration::from_secs(3);

    /// The sync probe (as the node finds a harness's command) that times
    /// out says nothing, ends what the launcher started, and is not asked
    /// again for a while, then is, or at once after an update.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sync_version_probe_that_times_out_leaves_nothing_the_launcher_started() {
        let (dir, setup) = a_launcher_that_starts_another("late-sync", "sleep 60");
        let said = tokio::task::spawn_blocking({
            let setup = setup.clone();
            move || said_version_within(Path::new(&setup.command), &setup, LAUNCHER_STARTS_WITHIN, LATE_KEPT)
        })
        .await
        .unwrap();
        assert_eq!(said, None);
        assert!(ends(started(&dir)), "the launcher's child is still running");
        // Kept: the launcher, which would write its child's pid again, is
        // not run, and nothing is waited for.
        std::fs::remove_file(dir.join("started")).unwrap();
        let path = Path::new(&setup.command);
        let asked_at = std::time::Instant::now();
        assert_eq!(said_version_within(path, &setup, LAUNCHER_STARTS_WITHIN, LATE_KEPT), None);
        assert!(asked_at.elapsed() < LAUNCHER_STARTS_WITHIN, "waited again: {:?}", asked_at.elapsed());
        assert!(!dir.join("started").exists(), "asked again");
        // An update forgets it. Kept for no time: asked again next time.
        for forgets in [true, false] {
            if forgets {
                forget_probed_version(&setup);
            }
            assert_eq!(said_version_within(path, &setup, LAUNCHER_STARTS_WITHIN, Duration::ZERO), None);
            assert!(ends(started(&dir)), "the launcher's child is still running");
            std::fs::remove_file(dir.join("started")).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stop of the node ends a version probe under way, sync or not, with
    /// all its launcher started, long before its wait is over. The sync one
    /// is not kept as late.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_ends_the_version_probes_under_way_with_all_they_started() {
        use crate::host_probes::test_hang;
        for sync in [true, false] {
            let dir = test_hang::dir("version-stop");
            let tool = test_hang::hangs(&dir, "");
            let probes = Arc::new(Probes::new(false));
            let wait = Duration::from_secs(120);
            let setup = HarnessSetup { command: tool.to_string_lossy().into_owned(), version: vec!["--version".into()], ..Default::default() };
            let said = tokio::spawn({
                let (probes, tool, setup) = (probes.clone(), tool.clone(), setup.clone());
                async move {
                    if sync {
                        tokio::task::spawn_blocking(move || said_version_under(&probes, &tool, &setup, wait, LATE_KEPT).is_some()).await.unwrap()
                    } else {
                        asked_under(&probes, LaunchSpec::new(&tool), wait).await.is_ok()
                    }
                }
            });
            test_hang::started(&dir);
            tokio::time::timeout(test_hang::STOPS_WITHIN, probes.stop_all()).await.expect("the stop ends");
            test_hang::all_ended(&dir);
            assert!(!said.await.unwrap(), "it said a version");
            assert!(!said_versions().lock().unwrap().values().any(|said| said.command == setup.command), "kept as late");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Setup's look runs a harness's command for its version and for its
    /// sessions, unless looks are skipped: then it runs neither and says why.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_around_runs_no_harness_where_looks_are_skipped() {
        let place = crate::node::test_node::Place::new("look-skipped");
        let (tool, ran) = (place.work().join("opencode"), place.work().join("ran"));
        crate::test_files::write_executable(&tool, format!("#!/bin/sh\necho \"$1\" >> '{}'\n[ \"$1\" = --version ] && echo 'opencode 2.0.0' && exit 0\necho '{{\"data\":[{{\"id\":\"ses_1\",\"time\":{{\"updated\":5}}}}]}}'\n", ran.display()));
        let mut table: pill_proto::wire::HarnessSettings = serde_json::from_str(include_str!("../../../harnesses/opencode.json")).unwrap();
        table.setup = Some(HarnessSetup { command: tool.to_string_lossy().into_owned(), version: vec!["--version".into()], ..Default::default() });
        let shape = table.sessions.as_mut().unwrap();
        shape.folder = place.work().to_string_lossy().into_owned();
        let commands = shape.commands.as_mut().unwrap();
        commands.list = vec![tool.to_string_lossy().into_owned(), "list".into()];
        commands.stored = None;
        let settings = pill_proto::wire::Settings { harnesses: vec![table], ..Default::default() };
        for skipped in [true, false] {
            let own = crate::node::test_node::Place::new("look-skipped-node");
            let mut node = own.node().await;
            Arc::get_mut(&mut node).expect("held here alone").sessions.set_probes(Arc::new(Probes::new(skipped)));
            node.shared.set_settings(settings.clone());
            let found = look_around(&node, &LookAround { id: "1".into(), folders: Vec::new(), forges: Vec::new(), more_sessions: false }).await;
            let harness = found.harnesses.iter().find(|found| found.harness == "opencode").unwrap();
            let asked = std::fs::read_to_string(&ran).unwrap_or_default();
            if skipped {
                assert_eq!((harness.installed, harness.sessions.as_ref()), (false, None));
                assert!(harness.error.as_ref().is_some_and(|why| why.contains(SKIP_VAR)), "{:?}", harness.error);
                assert_eq!(asked, "", "a harness was run");
            } else {
                assert_eq!((harness.version.as_deref(), harness.error.as_deref()), (Some("opencode 2.0.0"), None));
                assert_eq!(harness.sessions.as_ref().map(|sessions| sessions.count), Some(1));
                assert!(asked.contains("--version") && asked.contains("list"), "{asked:?}");
            }
            node.engine.shutdown().await;
        }
    }

    /// Asking whether a harness is signed in never has it update itself
    /// either: its check runs with the same switches a version probe does.
    #[tokio::test]
    async fn a_signed_in_check_is_asked_with_the_harnesses_own_updates_switched_off() {
        let (dir, setup) = launcher("signed-in-no-update", "echo \"in $MUSE_NO_AUTO_UPDATE $OPENCODE_DISABLE_AUTOUPDATE $AGY_CLI_DISABLE_AUTO_UPDATE $DISABLE_AUTOUPDATER $DO_NOT_TRACK\"");
        let check = |when: &str| SignedInCheck { args: vec!["auth".into(), "status".into()], when: when.into() };
        // A home that says otherwise is overruled: the switches are set last.
        let home = std::collections::BTreeMap::from([("DO_NOT_TRACK".to_owned(), "0".to_owned()), ("MUSE_NO_AUTO_UPDATE".to_owned(), "0".to_owned())]);
        assert_eq!(signed_in(Path::new(&setup.command), &check("in 1 1 true 1 1"), &home).await, Some(true));
        assert_eq!(signed_in(Path::new(&setup.command), &check("signed in as"), &home).await, Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A launcher that says its version and leaves a child running is
    /// heard at once (its child does not hold its output open until the
    /// wait runs out), and the child ends with it: asked by the node's
    /// look around, and while it finds a harness's command.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_launcher_that_says_its_version_and_leaves_a_child_is_heard_and_its_child_ends() {
        let (dir, setup) = a_launcher_that_starts_another("left-async", "echo muse 9.9.9");
        let asked_at = std::time::Instant::now();
        assert_eq!(version_within(Path::new(&setup.command), &setup, SAYS_WITHIN).await.as_deref(), Ok("muse 9.9.9"));
        assert!(asked_at.elapsed() < Duration::from_secs(10), "waited on the child: {:?}", asked_at.elapsed());
        assert!(ends(started(&dir)), "the launcher's child is still running");
        let _ = std::fs::remove_dir_all(&dir);

        let (dir, setup) = a_launcher_that_starts_another("left-sync", "echo muse 9.9.8");
        let asked_at = std::time::Instant::now();
        let said = tokio::task::spawn_blocking({
            let setup = setup.clone();
            move || said_version(Path::new(&setup.command), &setup)
        })
        .await
        .unwrap();
        assert_eq!(said.as_deref(), Some("muse 9.9.8"));
        assert!(asked_at.elapsed() < Duration::from_secs(10), "waited on the child: {:?}", asked_at.elapsed());
        assert!(ends(started(&dir)), "the launcher's child is still running");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tool read for its usage alone is found where its folder is, its
    /// stores counted as its sessions (a profile's too, nothing else under
    /// it); a folder not there, or a tool with no stores at known places,
    /// is none.
    /// `"${PILL_NODE:-pill-node}" install-harness` runs this very binary
    /// into the folder whose `bin` the node puts first on its `PATH`; a
    /// plan's own variable wins.
    #[test]
    fn an_installer_is_told_this_pill_node_and_its_harnesses_folder() {
        let plan: InstallCommand = serde_json::from_value(serde_json::json!({ "run": "x", "env": { "A": "1" } })).unwrap();
        let env = install_env(Path::new("/data"), &plan);
        let get = |name: &str| env.iter().find(|(have, _)| have == name).map(|(_, value)| value.clone());
        assert_eq!(get("PILL_NODE"), std::env::current_exe().ok().map(PathBuf::into_os_string));
        if std::env::var_os(crate::harness_install::HARNESSES_DIR_VAR).is_none() {
            assert_eq!(get("PILL_HARNESSES_DIR"), Some("/data/engine/harnesses".into()));
        }
        assert_eq!(get("A"), Some("1".into()));
        let plan: InstallCommand = serde_json::from_value(serde_json::json!({ "run": "x", "env": { "PILL_NODE": "/mine" } })).unwrap();
        let env = install_env(Path::new("/data"), &plan);
        assert_eq!(env.iter().filter(|(name, _)| name == "PILL_NODE").map(|(_, value)| value.clone()).collect::<Vec<_>>(), vec![std::ffi::OsString::from("/mine")]);
    }

    /// An installer has the time its settings give it, 15 minutes where they
    /// say none, and never more than it is held to: a shorter one stays.
    #[test]
    fn an_installer_held_to_less_time_never_gets_more() {
        let secs = Duration::from_secs;
        let plan = |timeout_s| InstallCommand { timeout_s, ..InstallCommand::default() };
        assert_eq!(install_wait(&plan(None), None), INSTALL_WAIT);
        assert_eq!(install_wait(&plan(Some(1200)), None), secs(1200));
        assert_eq!(install_wait(&plan(None), Some(secs(90))), secs(90));
        assert_eq!(install_wait(&plan(Some(900)), Some(secs(90))), secs(90));
        assert_eq!(install_wait(&plan(Some(30)), Some(secs(90))), secs(30));
    }

    /// Pill's own installer killed for taking too long (held to less than
    /// its settings give it), or failing, leaves nothing half-made in the
    /// harnesses folder, not even where what it started was still writing
    /// there; what another install still running makes there stays.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pills_own_installer_killed_or_failed_leaves_nothing_half_made() {
        let place = crate::node::test_node::Place::new("install-swept");
        let node = place.node().await;
        let (dir, slow, ran) = (place.work().join("harnesses"), place.work().join("slow"), place.work().join("ran"));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let uuid = "0123456789abcdef0123456789abcdef";
        let program = place.work().join("pill-node");
        crate::test_files::write_executable(
            &program,
            format!(
                "#!/bin/sh\nmkdir -p \"$PILL_HARNESSES_DIR/.tmp-codex-1.0.0-$$-{uuid}/pkg\"\n: > \"$PILL_HARNESSES_DIR/bin/.verify-$$-{uuid}-codex\"\necho \"$*\" >> '{}'\n[ ! -f '{}' ] || exec sleep 600\n(while :; do mkdir -p \"$PILL_HARNESSES_DIR/.tmp-codex-1.0.0-$$-{uuid}/pkg\"; done) >/dev/null 2>&1 &\nexit 3\n",
                ran.display(),
                slow.display()
            ),
        );
        let others = dir.join(format!(".tmp-pi-1.0.0-{}-{uuid}", std::process::id()));
        std::fs::create_dir_all(&others).unwrap();
        let env = [("PILL_NODE".to_owned(), program.display().to_string()), ("PILL_HARNESSES_DIR".to_owned(), dir.display().to_string())].into();
        let plan = InstallCommand { run: "\"${PILL_NODE:-pill-node}\" install-harness codex".into(), timeout_s: Some(600), env, ..InstallCommand::default() };
        let setup: HarnessSetup = serde_json::from_value(serde_json::json!({ "command": "codex", "version": ["--version"] })).unwrap();
        let left = || {
            let names = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path()).collect::<Vec<_>>();
            [names(&dir), names(&dir.join("bin"))].concat().into_iter().filter(|path| *path != dir.join("bin")).collect::<Vec<_>>()
        };

        std::fs::write(&slow, "").unwrap();
        let order = HarnessOrder { id: "slow".into(), harness: "codex".into(), version: None, source: None };
        let began = std::time::Instant::now();
        let why = install_with_timeout(&node, &order, &setup, &plan, Some(Duration::from_secs(2))).await.unwrap_err().to_string();
        assert!(why.contains("did not finish in 2 s"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(60), "held to 2 s, not its settings' 600: {:?}", began.elapsed());
        assert_eq!(left(), std::slice::from_ref(&others), "killed");

        std::fs::remove_file(&slow).unwrap();
        let order = HarnessOrder { id: "failing".into(), ..order };
        let why = install(&node, &order, &setup, &plan).await.unwrap_err().to_string();
        assert!(why.contains("exited with 3"), "{why}");
        assert_eq!(left(), [others], "failed");
        assert_eq!(std::fs::read_to_string(&ran).unwrap(), "install-harness codex\n".repeat(2));
    }

    /// Every shipped harness's own install command starts this very program
    /// with no shell between, however long or spaced its path is; anything
    /// more than that is a shell's.
    #[test]
    fn pills_own_installer_is_started_with_no_shell() {
        let mut shipped = 0;
        for entry in std::fs::read_dir(crate::test_files::source("../../harnesses")).unwrap().flatten() {
            if entry.path().extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let table: Value = serde_json::from_slice(&std::fs::read(entry.path()).unwrap()).unwrap();
            let harness = entry.path().file_stem().unwrap().to_string_lossy().into_owned();
            let Ok(plan) = serde_json::from_value::<InstallCommand>(table["setup"]["install"].clone()) else { continue };
            shipped += 1;
            let env = install_env(Path::new("/data"), &InstallCommand { env: [("PILL_NODE".to_owned(), "/Applications/My Pill.app/pill-node".to_owned())].into(), ..plan.clone() });
            let (words, script) = install_words(&plan.run, &env).unwrap();
            assert_eq!(words, ["/Applications/My Pill.app/pill-node", "install-harness", harness.as_str()].map(std::ffi::OsString::from));
            assert!(script.is_none());
            if let Some(run) = &plan.run_version {
                let (words, _) = install_words(&run.replace("{version}", "1.2.3-beta.1"), &env).unwrap();
                assert_eq!(words[1..], ["install-harness", harness.as_str(), "--version", "1.2.3-beta.1"].map(std::ffi::OsString::from));
            }
        }
        assert!(shipped >= 6, "{shipped} harnesses with an install command");
        assert_eq!(installs("pill-node install-harness codex"), Installs::Pill(vec!["install-harness".into(), "codex".into()]));
        for shells in [
            "curl -fsSL https://example.com/install.sh | bash",
            "pill-node install-harness codex && echo done",
            "pill-node install-harness codex; rm -rf /tmp/x",
            "pill-node install-harness $(id)",
            "pill-node uninstall",
            "\"unclosed",
            "",
        ] {
            assert_eq!(installs(shells), Installs::Shell, "{shells}");
        }
        #[cfg(unix)]
        assert_eq!(install_words("echo hi | cat", &[]).unwrap().0, ["sh", "-c", "echo hi | cat"].map(std::ffi::OsString::from));
        #[cfg(windows)]
        {
            let (words, script) = install_words("echo \"a b\"", &[]).unwrap();
            let at = script.as_ref().unwrap().0.clone();
            assert_eq!(words[..3], ["cmd.exe", "/d", "/c"].map(std::ffi::OsString::from));
            assert_eq!(std::fs::read_to_string(&at).unwrap(), "@echo off\r\necho \"a b\"\r\n");
            drop(script);
            assert!(!at.exists());
        }
    }

    /// On Windows a harness's command is also the `.cmd` npm and Pill put
    /// there, found by its bare name; no other program's is.
    #[test]
    fn a_harnesss_batch_file_is_found_on_windows_alone() {
        let dir = std::env::temp_dir().join(format!("pill-harness-cmd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("a-cmd-harness-{}", uuid::Uuid::new_v4().simple());
        let batch = dir.join(format!("{name}.cmd"));
        std::fs::write(&batch, "@echo off\r\necho 1.2.3\r\n").unwrap();
        let setup = HarnessSetup { command: name.clone(), version: vec!["--version".into()], ..Default::default() };
        assert_eq!(find_in(&setup, Some(dir.clone())), cfg!(windows).then(|| batch.clone()));
        assert_eq!(runnable_as(dir.join(&name)), None, "never for a program that is no harness");
        #[cfg(windows)]
        {
            std::fs::write(dir.join(format!("{name}.exe")), "MZ").unwrap();
            assert_eq!(runnable_harness_as(dir.join(&name)), Some(dir.join(format!("{name}.exe"))), "`.exe` first, as cmd.exe picks");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_tool_read_for_its_usage_alone_is_found_by_its_stores() {
        let root = std::env::temp_dir().join(format!("pill-setup-usage-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("profiles/work")).unwrap();
        std::fs::create_dir_all(root.join("hermes-agent/tests")).unwrap();
        std::fs::write(root.join("state.db"), b"12345").unwrap();
        std::fs::write(root.join("profiles/work/state.db"), b"123").unwrap();
        std::fs::write(root.join("hermes-agent/tests/state.db"), b"1234567").unwrap();
        std::fs::write(root.join("kanban.db"), b"1").unwrap();
        let folder = root.to_string_lossy().into_owned();
        let gone = root.join("gone").to_string_lossy().into_owned();
        let found = usage_only_in(&[("hermes", &folder), ("hermes", &gone), ("muse", &folder)]);
        assert_eq!(found.len(), 1, "a folder not there, and a tool whose stores are not at known places, are none: {found:?}");
        let hermes = &found[0];
        assert_eq!(hermes.harness, "hermes");
        let sessions = hermes.sessions.as_ref().unwrap();
        assert_eq!((sessions.folder.as_str(), sessions.exists, sessions.count, sessions.bytes), (folder.as_str(), true, 2, 8));
        assert!(sessions.newest.is_some() && sessions.unreadable.is_none());
        assert!(!hermes.installed, "never offered as a harness to run");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_redrawn_line_is_its_last_drawing_without_colours() {
        assert_eq!(plain("\u{1b}[32mok\u{1b}[0m done"), "ok done");
        assert_eq!(plain("\u{1b}]0;title\u{7}text"), "text");
        let drawn = "10%\r50%\r100% \u{1b}[1mdone\u{1b}[0m".rsplit('\r').next().unwrap();
        assert_eq!(plain(drawn), "100% done");
    }

    /// Setup shows the harnesses the settings list, each once, and none the
    /// engine knows besides: not its test harness, not one pill does not
    /// ship (`cursor`, `devin`, `grok`, `hermes`, `fx`).
    #[test]
    fn only_the_harnesses_the_settings_list_are_shown() {
        let names = harness_names(["codex", "claude-code", "antigravity", "codex", " "]);
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["antigravity", "claude-code", "codex"]);
        assert!(harness_names([]).is_empty(), "no settings: nothing the engine knows is offered");
        // The test harness only when the settings name it.
        assert_eq!(harness_names(["mock"]).into_iter().collect::<Vec<_>>(), ["mock"]);
    }

    #[test]
    fn a_command_is_found_in_a_place_its_settings_name() {
        let dir = std::env::temp_dir().join(format!("pill-setup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("a-harness-{}", std::process::id());
        // As the system runs a bare name: `<name>.exe` on Windows.
        let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, "#!/bin/sh\necho 1.2.3\n").unwrap();
        let setup = HarnessSetup { command: name.clone(), places: vec![], version: vec!["--version".into()], install: None, signed_in: None, unsupported: None };
        // Not runnable yet, and not on PATH.
        assert_eq!(find(&setup), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find(&setup), None);
        let setup = HarnessSetup { places: vec![dir.to_string_lossy().into_owned()], ..setup };
        assert_eq!(find(&setup), Some(path.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The node's managed commands (`PILL_MANAGED_HARNESS_BIN`) are found
    /// before `PATH` and the settings' places, without being on `PATH`.
    #[cfg(unix)]
    #[test]
    fn a_managed_command_is_found_first() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-setup-managed-{}", uuid::Uuid::new_v4()));
        let name = "a-managed-harness";
        let put = |at: &str| {
            let path = dir.join(at).join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "#!/bin/sh\necho 1\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            runs(&path);
            path
        };
        let (managed, place) = (put("managed/bin"), put("place"));
        let setup = HarnessSetup { command: name.into(), places: vec![dir.join("place").to_string_lossy().into_owned()], version: vec!["--version".into()], install: None, signed_in: None, unsupported: None };
        assert_eq!(find_in(&setup, Some(dir.join("managed/bin"))), Some(managed.clone()));
        assert_eq!(find_in(&setup, None), Some(place.clone()));
        assert_eq!(find_in(&setup, Some(dir.join("nothing-here"))), Some(place.clone()));
        // A newer build of the member's beside an older managed one: the
        // newer, as the engine runs it.
        // (Each write a new size: what a file said is kept by its size and time.)
        std::fs::write(&place, "#!/bin/sh\necho 'a-managed-harness 2.1.0'\n").unwrap();
        std::fs::write(&managed, "#!/bin/sh\necho 'a-managed-harness 2.0.10'\n").unwrap();
        runs(&place);
        runs(&managed);
        assert_eq!(find_in(&setup, Some(dir.join("managed/bin"))), Some(place.clone()));
        std::fs::write(&managed, "#!/bin/sh\necho 'a-managed-harness 2.1.0'\n").unwrap();
        runs(&managed);
        assert_eq!(find_in(&setup, Some(dir.join("managed/bin"))), Some(managed), "of equals, the first found");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Which build is the newest is read where Pill's own installer recorded
    /// it: that command, which would say nothing, is not run.
    #[cfg(unix)]
    #[test]
    fn a_recorded_managed_command_is_ranked_without_being_run() {
        let dir = std::env::temp_dir().join(format!("pill-setup-recorded-{}", uuid::Uuid::new_v4()));
        let managed = crate::harness_install::tests::put_recorded(&dir, "opencode", "9.1.0");
        let place = dir.join("place/opencode");
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        crate::test_files::write_executable(&place, "#!/bin/sh\necho 'opencode 9.0.9'\n");
        let setup = HarnessSetup { command: "opencode".into(), places: vec![dir.join("place").to_string_lossy().into_owned()], version: vec!["--version".into()], install: None, signed_in: None, unsupported: None };
        assert_eq!(said_version(&managed, &setup).as_deref(), Some("9.1.0"));
        assert_eq!(said_version(&place, &setup).as_deref(), Some("opencode 9.0.9"), "any other is asked");
        assert_eq!(find_in(&setup, Some(dir.join("bin"))), Some(managed));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Two installs of a harness, the first found a version its runs no
    /// longer take: the other is used. Only that one: it is found, and its
    /// version says why it is not run.
    #[cfg(unix)]
    #[test]
    fn a_version_the_runs_no_longer_take_is_passed_over_for_one_further_on() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-setup-versions-{}", uuid::Uuid::new_v4()));
        let name = "a-harness";
        let install = |at: &str, version: &str| {
            let path = dir.join(at).join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("#!/bin/sh\necho 'a-harness v{version}'\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            runs(&path);
            path
        };
        let old = install("homebrew/bin", "1.18.31");
        let beta = install("beta", "0.0.0-beta-17236");
        let new = install("new", "2.0.22");
        let rule = pill_proto::wire::UnsupportedVersions {
            versions: vec!["0.*".into(), "1.*".into()],
            except: vec!["0.0.0-*".into()],
            why: "{path} is {version}.".into(),
            homebrew: Some("brew upgrade it.".into()),
        };
        let place = |at: &str| dir.join(at).to_string_lossy().into_owned();
        let setup = |places: Vec<String>, unsupported: Option<pill_proto::wire::UnsupportedVersions>| HarnessSetup {
            command: name.into(),
            places,
            version: vec!["--version".into()],
            install: None,
            signed_in: None,
            unsupported,
        };
        assert_eq!(find(&setup(vec![place("homebrew/bin"), place("new")], Some(rule.clone()))), Some(new.clone()));
        assert_eq!(find(&setup(vec![place("homebrew/bin"), place("beta")], Some(rule.clone()))), Some(beta.clone()), "a 2.x pre-release is taken");
        assert_eq!(find(&setup(vec![place("homebrew/bin"), place("new")], None)), Some(new.clone()), "no rule: still the newest, as the engine runs");
        assert_eq!(find(&setup(vec![place("new"), place("homebrew/bin")], None)), Some(new.clone()));
        assert_eq!(find(&setup(vec![place("homebrew/bin")], None)), Some(old.clone()), "one alone: never asked");
        // No version command (a default setup): never run bare, the first found.
        let bare = HarnessSetup { version: vec![], ..setup(vec![place("homebrew/bin"), place("new")], None) };
        assert_eq!(find(&bare), Some(old.clone()), "no version command: the first, never asked");
        assert_eq!(find(&setup(vec![place("homebrew/bin")], Some(rule.clone()))), Some(old.clone()), "only that one: found");
        // Every kind at once: the newest, as the harness's launch picks it.
        assert_eq!(find(&setup(vec![place("homebrew/bin"), place("beta"), place("new")], Some(rule.clone()))), Some(new.clone()));
        assert_eq!(find(&setup(vec![place("homebrew/bin"), place("new"), place("beta")], Some(rule.clone()))), Some(new.clone()));
        // One that does not say its version is never taken over another.
        let silent = dir.join("silent").join(name);
        std::fs::create_dir_all(silent.parent().unwrap()).unwrap();
        std::fs::write(&silent, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o755)).unwrap();
        runs(&silent);
        assert_eq!(find(&setup(vec![place("silent"), place("new")], Some(rule.clone()))), Some(new.clone()));
        assert_eq!(find(&setup(vec![place("silent"), place("homebrew/bin")], Some(rule.clone()))), Some(silent.clone()), "none taken: the first found");
        let said = said_version(&old, &setup(vec![], None)).unwrap();
        assert!(rule.rules_out(&said));
        assert_eq!(rule.told(&said, &old.to_string_lossy()), format!("{} is 1.18.31. brew upgrade it.", old.display()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What the command found says, beside what those passed over for their
    /// version said; none where none says a version.
    #[cfg(unix)]
    #[test]
    fn a_found_version_says_what_was_passed_over_for_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-setup-passed-over-{}", uuid::Uuid::new_v4()));
        let name = "a-passed-over-harness";
        for (at, script) in [("old", "echo v2.2.9"), ("dev", "echo 0.0.0-dev"), ("new", "echo 2.5.1"), ("silent", "exit 1")] {
            let path = dir.join(at).join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            runs(&path);
        }
        let rule = pill_proto::wire::UnsupportedVersions { versions: vec!["0.*".into(), "2.2.*".into()], except: vec!["0.0.0-*".into()], ..Default::default() };
        let found = |places: &[&str], rule: Option<&pill_proto::wire::UnsupportedVersions>| {
            let places = places.iter().map(|at| dir.join(at).to_string_lossy().into_owned()).collect();
            found_version(&HarnessSetup { command: name.into(), places, version: vec!["--version".into()], install: None, signed_in: None, unsupported: rule.cloned() }).map(|found| (found.said, found.passed_over))
        };
        let (said, none) = (|said: &str| said.to_owned(), Vec::<String>::new());
        assert_eq!(found(&["old", "dev"], Some(&rule)), Some((said("0.0.0-dev"), vec![said("v2.2.9")])));
        assert_eq!(found(&["dev", "old"], Some(&rule)), Some((said("0.0.0-dev"), vec![said("v2.2.9")])));
        assert_eq!(found(&["dev", "old", "new"], Some(&rule)), Some((said("2.5.1"), vec![said("v2.2.9")])));
        assert_eq!(found(&["dev", "old"], None), Some((said("v2.2.9"), none.clone())), "no rule: the newest");
        assert_eq!(found(&["dev"], None), Some((said("0.0.0-dev"), none)), "one alone is asked here");
        assert_eq!(found(&["old"], Some(&rule)), Some((said("v2.2.9"), vec![said("v2.2.9")])), "none taken: the first found");
        assert_eq!(found(&["silent", "old"], Some(&rule)), None, "none taken, and the first found says none");
        assert_eq!(found(&["silent"], None), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A harness with no setup in its settings: installed as the engine's
    /// row says, at the version the node carries for it, and no other's.
    #[test]
    fn a_harness_without_setup_is_as_the_engine_says_with_the_version_carried() {
        use pill_proto::wire::{Carries, HarnessState};
        let rows = vec![
            serde_json::json!({ "id": "a-harness", "installed": true }),
            serde_json::json!({ "id": "b-harness", "installed": false }),
            serde_json::json!({ "id": "c-harness" }),
        ];
        let carries = Carries {
            harnesses: vec![
                HarnessState { name: "a-harness".into(), installed: true, version: Some("a-harness 3.1.4".into()) },
                HarnessState { name: "b-harness".into(), installed: false, version: Some("b-harness 0.9.0".into()) },
            ],
            ..Carries::default()
        };
        assert_eq!(as_the_engine_says("a-harness", &rows, &carries), (true, Some("a-harness 3.1.4".into())));
        assert_eq!(as_the_engine_says("b-harness", &rows, &carries), (false, Some("b-harness 0.9.0".into())));
        assert_eq!(as_the_engine_says("c-harness", &rows, &carries), (false, None), "no installed: not; carried by none: no version");
        assert_eq!(as_the_engine_says("d-harness", &rows, &carries), (false, None), "unknown to both");
    }

    #[test]
    fn unseen_events_are_counted_in_a_row_and_said_in_plain_words() {
        let mut unseen = Unseen::default();
        assert_eq!(unseen.take(), None, "nothing unseen: nothing said");
        unseen.add(4, 4);
        assert_eq!(unseen.take().as_deref(), Some("(1 installer event was not shown)"));
        assert_eq!(unseen.take(), None, "said once");
        unseen.add(1, 1);
        unseen.add(2, 6);
        assert_eq!(unseen.take().as_deref(), Some("(6 installer events were not shown)"));
        // Bounds out of order never wrap round to a huge count.
        unseen.add(9, 3);
        assert_eq!(unseen.take().as_deref(), Some("(1 installer event was not shown)"));
    }

    /// What a shim's stream with gaps comes to as the installer's lines
    /// (Review #33658 m7): gaps in a row said once with their count, where
    /// the next event comes, never as "installer's output" and never "1
    /// events"; the exit read after them still ends the wait.
    #[tokio::test]
    async fn an_installer_under_a_shim_says_gaps_in_a_row_once() {
        use pill_shim::{Event, EventKind, Message};
        let (tx, events) = tokio::sync::mpsc::unbounded_channel();
        let running = crate::shims::Running { socket: PathBuf::from("/nonexistent/install-x.sock"), pid: 0, reattached: true, events };
        let (lines_tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
        let mut installer = Installer::shim(running, lines_tx);
        let event = |seq: u64, kind: EventKind, data: &[u8], code: Option<i32>| Message::Event(Event { seq, kind, data_b64: pill_shim::proto::b64(data), at_ms: 0, code, signal: None });
        for message in [
            Message::Gap { lost_from: 1, lost_to: 1 },
            Message::Gap { lost_from: 2, lost_to: 4 },
            event(5, EventKind::Out, b"Fetching\n", None),
            Message::Gap { lost_from: 6, lost_to: 6 },
            event(7, EventKind::Err, b"Installed\n", None),
            Message::Gap { lost_from: 8, lost_to: 8 },
            Message::Gap { lost_from: 9, lost_to: 9 },
            event(10, EventKind::Exit, b"", Some(0)),
        ] {
            tx.send(message).unwrap();
        }
        let ended = tokio::time::timeout(Duration::from_secs(10), installer.wait()).await.expect("the exit ends the wait").expect("said how it ended");
        assert!(ended.ok && ended.code == Some(0));
        let mut said = Vec::new();
        while let Ok(line) = lines.try_recv() {
            said.push(line);
        }
        assert_eq!(said, ["(4 installer events were not shown)", "Fetching", "(1 installer event was not shown)", "Installed", "(2 installer events were not shown)"]);
    }
}
