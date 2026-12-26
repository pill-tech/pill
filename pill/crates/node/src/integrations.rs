//! Integrations this machine keeps, run for threads elsewhere as the hub
//! orders ([`HubFrame::Integration`]), and the live steps of an extension's
//! setup; answered with [`NodeFrame::IntegrationAnswer`] under the order's
//! id (`architecture/integrations` §2.1.4, §5.4; Wave A3).
//!
//! - **No shell, ever.** The program is a bare name found among the node's
//!   own installs (`<data>/integrations/bin`), then on its `PATH`; never a
//!   path the hub chose. What it really is once links are followed is
//!   checked: a shell, a launcher or an interpreter is refused. Its
//!   arguments go to it as a vector, never joined into a command line.
//! - **Blocked subcommands and flags** are checked here again, on the
//!   exact vector about to run (`pill_proto::integrations_exec::blocked_prefix`,
//!   `blocked_flag`), whatever the hub checked. The host's own setup steps
//!   (an extension's pairing, revoking and live test, a profile's check)
//!   are held to neither: a manifest rightly blocks them for agents.
//! - **One profile's files are its own**, on macOS and Linux alike:
//!   `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`,
//!   `TMPDIR`, `BAKU_RUNTIME_DIR`, Git's global config (`GIT_CONFIG_GLOBAL`)
//!   and the manifest's `extra_dir_envs` point into
//!   `<data>/integrations/profiles/<integration>/<profile>/`, each folder
//!   `0700`, and `HOME` too on Linux (on macOS only for a manifest that
//!   opts in, `profiles.isolate_home`; else never, `rules` §3: the
//!   person's `~/Library` and login Keychain are found from it). Its
//!   non-secret seed files are written there before it runs, never through
//!   a link.
//! - **Every run starts in an empty folder of its own** (`runs/<id>`,
//!   `0700`, removed when it ends), never the profile's `home`: a call from
//!   elsewhere may write in its profile's folder, so nothing it leaves there
//!   (`bunfig.toml`, an rc file) is ever the working folder of a later run
//!   on this machine. Git's search for a repository stops there
//!   (`GIT_CEILING_DIRECTORIES`): a `.git` in the person's
//!   home or another folder above pill's data is never the run's.
//! - **A call from elsewhere** (`proxied`) runs, besides, in the OS's own
//!   sandbox: Seatbelt (`sandbox-exec`) on macOS,
//!   Landlock on Linux. It writes only its run's and its profile's folders,
//!   and reads none of pill's other files (another profile's secrets, the
//!   host proof) or, on macOS, the person's private folders. A machine that
//!   cannot apply it refuses the call.
//! - **The environment is built, not inherited**: a few ambient variables,
//!   the manifest's opt-outs, the telemetry baseline (`DO_NOT_TRACK=1` and
//!   the rest, over them), the isolation, the profile's own variables, then
//!   its secrets. Nothing the hub sends may move the isolation or the
//!   baseline (`env_reserved`).
//! - **Secrets never travel.** The hub names the variables a profile's
//!   secrets go in; their values are read here from the profile's
//!   `secrets.json` (`0600`, this user's, never a link), put in the
//!   program's environment alone (a call whose arguments hold one is
//!   refused), and scrubbed from what it printed, in every form, before a
//!   byte goes back. A secret kept as a file (`kind: file`) is a `0600` file
//!   in a `0700` folder made for the run alone, zeroed and removed when the
//!   run ends, its path in the variable.
//! - **Bounds.** Its own process group, killed whole on timeout and once it
//!   ends; stdout and stderr each read to a cap.
//! - **A pairing link** (`extension_pair`) goes on this machine's own
//!   clipboard, or back to the hub for the owner's screen and nowhere else:
//!   never logged, never written. Whatever the manifest's link pattern
//!   matches is scrubbed from every other run's output and errors.
//! - **The owner's screen on this machine** proves it is here with the
//!   host proof ([`HOST_PROOF`]): a random token made at every start, kept
//!   `0600` where only this user reads it. Making a pairing link and opening
//!   a store page need it (Ruling 44); it is compared in constant time and
//!   never logged.
//! - **Runs left behind** by a crash (`runs/*`) are swept at start
//!   ([`sweep_orphaned_runs`]), never following a link.
//!
//! [`HubFrame::Integration`]: pill_proto::wire::HubFrame::Integration
//! [`NodeFrame::IntegrationAnswer`]: pill_proto::wire::NodeFrame::IntegrationAnswer

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pill_proto::integrations_exec::{
    baseline_equivalent, bind_args, blocked_arg_prefix, blocked_arg_prefix_reason, blocked_arg_substring, blocked_arg_substring_reason, blocked_flag, blocked_flag_reason, blocked_flag_value_suffix, blocked_flag_value_suffix_reason, blocked_prefix, blocked_subcommand_reason, starts_with_flag, normalized_blocked_flag, check_argv, cleanup_args, dotted_flag, dotted_flag_reason, env_name_ok, env_reserved, empty_env_ref_reason, escape_reason, fill_id, proxied_empty_env_ref, proxied_escaping_word_with, EscapeOptions, http_probe_url_check, ip_is_public, isolates_home, mcp_probe_tool_check, pair_status_of,
    profile_key_check, profile_subdir_check, program_check, scrub, scrub_forms, scrub_with_forms, session_of, with_dirs, ExtensionPairSpec, HostProof, HttpProbe, IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, McpProbe,
    IntegrationRunOutput, IntegrationRunSpec, OwnerStep, PairLink, SeedFile, BROWSER_ID, EXEC_OUTPUT_DEFAULT, EXEC_OUTPUT_FILE_MOST, EXEC_OUTPUT_MOST, EXEC_STDIN_MOST, EXEC_TIMEOUT_MOST_MS, GIT_CONFIG_GLOBAL, ISOLATED_ENV, ISOLATED_HOME, LINK_PATTERN_MOST, MIN_SECRET_LEN,
    PASSTHROUGH_ENV, PAIR_STEP_MS, REDACTED, SHARED, TELEMETRY_BASELINE, URL_MOST, InstallOrder, InstallStep, SecretMap, INSTALL_DIR, INSTALL_ENV, INSTALL_PASSTHROUGH_ENV, RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING,
    cut_outside_patterns, partial_secret_tail_bytes, scrub_bytes_with_forms, expect_json_matches, includes_card, output_file, output_redaction_check, profile_file_check, redact_output, trim_cut_edges, OutputRedactionRule, RedactionPreset, CARD_REDACTED, REDACTION_HEADROOM,
    interpreter_family, interpreter_isolation, is_interpreter, pinned_len, pins_script,
    render_secret_config, secret_config_flag_override, secret_config_flag_override_normalized, secret_config_spec_check, SecretConfigValue,
    SecretString, GIT_TOKEN_SECRETS, owner_step_code_check, owner_step_code_slot,
};
use pill_proto::wire::NodeFrame;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::node::Node;
use crate::systemd_scope::SYSTEMD_RUN;
use crate::tasks::{AbortOnDrop, REAP, kill_within};

mod appdrop;
mod aws_sso;
mod browser_use_live;
mod oauth_device;
mod imagemagick_policy;
mod local_permission;
mod local_import;
mod mcp_probe;
mod owner_step;
pub(crate) use owner_step::callback_for;
mod prereqs;
mod telegram_auth;
mod uber_guard;
pub(crate) mod vault_lease;
pub(crate) mod wacli;
#[cfg(unix)]
mod terminal;

pub(crate) use telegram_auth::{holds_app as holds_telegram_app, keep_app as keep_telegram_app, APP_VARS as TELEGRAM_APP_VARS};

/// The node's folder of integrations, under its data.
pub const DIR: &str = "integrations";
/// Its installs, by bare program name.
pub const BIN: &str = "bin";
/// Its profiles: `<integration>/<profile>/`.
pub const PROFILES: &str = "profiles";
/// The empty folders integration runs are held in, one for every run (local,
/// owner-step or proxied), removed when it ends.
pub const RUNS: &str = "runs";
/// The folder beside [`RUNS`] that holds what a confined run left on Windows
/// and only an administrator may delete ([`remove_written_folder`]). Granted
/// to no run.
#[cfg(windows)]
pub(crate) const LEFT_BEHIND: &str = "left-behind";
/// How long the host's clipboard tool has to take a pairing link.
const CLIPBOARD_WAIT: Duration = Duration::from_secs(5);
/// The name a profile's secrets were kept under inside its folder before
/// Wave A3b-2: never a seed file's, and never read there now. Moved out
/// once, when the node first starts after A3b-2 ([`migrate_legacy_secrets`]).
pub const SECRETS_FILE: &str = "secrets.json";
/// The mark, in the secrets folder, that the secrets kept inside profiles'
/// folders before Wave A3b-2 were moved out: once made, no profile's folder
/// is looked in for secrets again, so one a run wrote there later is never
/// taken for the profile's (A3b-2 Review 2 P2-2).
pub const LEGACY_MIGRATED: &str = ".legacy-migrated-v1";
/// Where profiles keep their secrets, beside their folders and never in
/// them (A3b-2 Review 1 P2-1): `<data>/integrations/secrets/<integration>/<profile>.json`,
/// a JSON object of variable name to value. No run is ever given this
/// folder: a call from elsewhere can neither read nor rewrite its own
/// profile's secrets.
pub const SECRETS: &str = "secrets";
/// How long the pipes are read after the program ends, for what it wrote
/// last.
const DRAIN_GRACE: Duration = Duration::from_millis(500);
/// The host proof: a random token, remade at every start, in a file only
/// this user may read (`0600`, in the `0700` integrations folder).
pub const HOST_PROOF: &str = "host-proof";
/// What a step that needs the owner's screen on this machine says without
/// the host's proof (Ruling 44); the hub puts the machine's name to it.
pub const NOT_ON_HOST: &str = "not_on_host: open Pill on this machine to set up its browser";
/// How long opening a store page may take.
const OPEN_WAIT: Duration = Duration::from_secs(10);
/// How long a browser started for a store page is watched: still running
/// by then, it opened (and is left running).
const BROWSER_GRACE: Duration = Duration::from_secs(1);
/// How long a helper's service is watched as it starts: still running by
/// then, it is the service itself.
const DAEMON_GRACE: Duration = Duration::from_secs(1);
/// How long a stopped service has after `SIGTERM`.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// Where integrations' programs are installed, one folder per version:
/// `<data>/integrations/installs/<plugin_id>/<version>` (Wave B), each
/// linked into [`BIN`] by its program's name once it is in place.
pub const INSTALLS: &str = "installs";
/// How many versions of an integration are kept past the one linked now
/// ([`Runner::gc_old_installs`]): the newest one before it, to go back to
/// at once and for a run that started from it to finish. Any version
/// another program's link names, or one being installed, is kept too.
pub const KEEP_PREVIOUS_INSTALLS: usize = 1;
/// What an older version's folder is moved aside as, in its plugin's
/// folder, before it is removed ([`Runner::gc_old_installs`]).
const GC_PREFIX: &str = ".gc-";
type LockMap = std::sync::Mutex<std::collections::HashMap<(PathBuf, String, String), Arc<tokio::sync::Mutex<()>>>>;
/// One lock for each profile changed (its kept secrets, its folder), for
/// every order the node answers.
static PROFILE_LOCKS: std::sync::OnceLock<LockMap> = std::sync::OnceLock::new();
/// How many orders wait to change each profile ([`Runner::change_turn`]):
/// a check of its MCP server under way gives way to them.
static PROFILE_WANTED: std::sync::OnceLock<WantedMap> = std::sync::OnceLock::new();
type WantedMap = std::sync::Mutex<std::collections::HashMap<(PathBuf, String, String), tokio::sync::watch::Sender<usize>>>;

/// One order waiting to change a profile, counted until it is dropped.
struct Wanting(tokio::sync::watch::Sender<usize>);

impl Drop for Wanting {
    fn drop(&mut self) {
        self.0.send_modify(|waiting| *waiting = waiting.saturating_sub(1));
    }
}

/// One lock for each version of an integration installed.
static INSTALL_LOCKS: std::sync::OnceLock<LockMap> = std::sync::OnceLock::new();

/// The lock under `key`, made the first time; locks no order holds or
/// waits for are let go of as others are taken.
fn keyed_lock(map: &'static std::sync::OnceLock<LockMap>, key: (PathBuf, String, String)) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = map.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    locks.entry(key).or_default().clone()
}

/// Waits, in a test, until one more holds or waits for a profile's lock
/// ([`Runner::profile_lock`]) than the `held` there were
/// ([`Arc::strong_count`]).
#[cfg(all(test, unix))]
async fn in_line(lock: &Arc<tokio::sync::Mutex<()>>, held: usize) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while Arc::strong_count(lock) <= held {
        assert!(std::time::Instant::now() < deadline, "nothing came to wait for the profile's lock");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Names an integration's id may not have: the integrations folder's own.
const RESERVED_DIRS: &[&str] = &[BIN, PROFILES, RUNS, HOST_PROOF, SECRETS, INSTALLS, uber_guard::RUNTIME, wacli::BACKGROUND];
/// The longest one secret's value kept for a profile (a service account's
/// JSON is a few KiB).
pub const SECRET_VALUE_MOST: usize = 64 * 1024;
/// How long one install may take.
const INSTALL_WAIT: Duration = Duration::from_secs(15 * 60);
/// How long a program has to say its version.
const VERSION_WAIT: Duration = Duration::from_secs(30);
/// The largest release artifact downloaded.
const DOWNLOAD_MOST: u64 = 512 * 1024 * 1024;
/// What a release archive may unpack to, at most: in all, per entry, and
/// how many entries.
const UNPACK_MOST: u64 = 1024 * 1024 * 1024;
const UNPACK_ENTRY_MOST: u64 = 512 * 1024 * 1024;
const UNPACK_ENTRIES_MOST: usize = 20_000;

/// What a tar may unpack to ([`untar`]): in all, per entry, and how many
/// entries. A release is held to [`RELEASE_CAPS`].
#[derive(Clone, Copy, Debug)]
struct UnpackCaps {
    total: u64,
    entry: u64,
    entries: usize,
}

/// What a tar stream may hold past [`UnpackCaps::total`]: its headers,
/// padding and metadata entries ([`untar`]).
const UNTAR_HEADROOM: u64 = 64 * 1024 * 1024;

/// A release's caps: [`UNPACK_MOST`], [`UNPACK_ENTRY_MOST`] and
/// [`UNPACK_ENTRIES_MOST`].
const RELEASE_CAPS: UnpackCaps = UnpackCaps { total: UNPACK_MOST, entry: UNPACK_ENTRY_MOST, entries: UNPACK_ENTRIES_MOST };

/// A release's caps on this machine, its download's and its unpacking's:
/// [`DOWNLOAD_MOST`] and [`RELEASE_CAPS`], or the audited built-in's own
/// the hub sent with the step (`InstallStep::Download`'s
/// `max_download_bytes`, `max_unpacked_bytes`; Lean's toolchain is past
/// both), held to [`RELEASE_DOWNLOAD_CEILING`] and
/// [`RELEASE_UNPACK_CEILING`] however large asked. Each file and the count
/// of files keep [`RELEASE_CAPS`]' own.
fn release_caps(max_download: Option<u64>, max_unpacked: Option<u64>) -> (u64, UnpackCaps) {
    let download = max_download.map_or(DOWNLOAD_MOST, |asked| asked.min(RELEASE_DOWNLOAD_CEILING));
    let total = max_unpacked.map_or(UNPACK_MOST, |asked| asked.min(RELEASE_UNPACK_CEILING));
    (download, UnpackCaps { total, ..RELEASE_CAPS })
}
/// The only package managers an install runs, found on the node's `PATH`.
const INSTALLERS: &[&str] = &["npm", "uv", "cargo", "brew"];
/// Read of each of a pairing step's outputs.
const PAIR_OUTPUT_MOST: usize = 64 * 1024;

/// Programs that run other programs or code they are given: never run
/// directly, whatever links lead to them.
const REFUSED: &[&str] = &[
    "sh", "bash", "rbash", "bash-static", "zsh", "dash", "ash", "fish", "ksh", "mksh", "csh", "tcsh", "nu", "elvish", "xonsh", "env", "sudo", "doas", "su", "xargs", "nohup", "nice", "timeout", "stdbuf", "busybox", "toybox", "osascript", "open",
    "npx", "bunx", "pnpx", "cmd", "powershell", "pwsh", "python", "python2", "python3", "pypy", "node", "nodejs", "deno", "bun", "ruby", "perl", "php", "lua", "luajit", "rscript", "r", "java", "tclsh", "wish",
    "awk", "gawk", "mawk", "sed", "expect", "script",
];

/// At the node's start, before any install or run: what integration runs
/// and release installs a crash left behind is swept
/// ([`sweep_orphaned_runs`], [`sweep_orphaned_installs`]), and a new host
/// proof made ([`renew_host_proof`]). Never fatal: each is logged, never its
/// proof.
pub fn start(data: &Path) {
    let swept = sweep_orphaned_runs(data);
    if swept > 0 {
        tracing::info!(swept, "runs of integrations left behind were removed");
    }
    let swept = sweep_orphaned_installs(data);
    if swept > 0 {
        tracing::info!(swept, "downloads and stagings of releases left behind were removed");
    }
    if let Err(why) = renew_host_proof(data) {
        tracing::warn!("no host proof was made, so no browser is set up from this machine's screen until the node starts again: {why}");
    }
    // WhatsApp's background syncs it kept, started again where linked.
    wacli::resume(data);
}

/// What the hub of the node at `data` said at its welcome, for the orders
/// it sends ([`local_permission::note_hub`]).
pub fn welcomed(data: &Path, features: &[String]) {
    local_permission::note_hub(data, features);
}

/// Whether the hub of the node at `data` was last heard to have macOS asked
/// by an order of its own ([`welcomed`]).
#[cfg(test)]
pub(crate) fn hub_asks_permission(data: &Path) -> bool {
    local_permission::hub_asks(data)
}

/// Run an order off the line, and send its answer.
pub fn take(node: &Arc<Node>, order: IntegrationOrder) {
    let node = node.clone();
    tokio::spawn(async move {
        // An install's program: once installed, the hub's MCP servers it
        // backs here are started again from what is linked now.
        let installed_program = match &order.op {
            IntegrationOp::Install { install } => install.program.clone(),
            _ => None,
        };
        // A retention purge reaches the engine's threads, never a runner's.
        let result = match order.op {
            IntegrationOp::PurgeThreadSessions { threads } => crate::retention::purge_thread_sessions(&node, threads).await,
            op => Runner::of(&node).answer(op).await,
        };
        if let (Some(program), IntegrationResult::Installed { installed: true, .. }) = (&installed_program, &result) {
            let refreshed = node.shared.mcp.host.refresh_integration_program(program);
            if refreshed.servers > 0 {
                tracing::info!(program = %program, servers = refreshed.servers, sessions = refreshed.ended_sessions, "the MCP servers an install backs were started again from it");
            }
            // WhatsApp's background syncs it runs, started again from it.
            let restarted = wacli::refresh_program(&node.shared.config.data, program);
            if restarted > 0 {
                tracing::info!(program = %program, syncs = restarted, "the background syncs an install backs were started again from it");
            }
        }
        // What ran and how it ended; never what it printed, nor a link. A
        // live sign-in's polls, every few seconds, only when asked for.
        if matches!(result, IntegrationResult::OwnerStepEvents { .. }) {
            tracing::debug!(order = %order.id, result = kind_of(&result), "an integration order was answered");
        } else {
            tracing::info!(order = %order.id, result = kind_of(&result), "an integration order was answered");
        }
        node.link.send(NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result }));
    });
}

fn kind_of(result: &IntegrationResult) -> &'static str {
    match result {
        IntegrationResult::Ran(_) => "ran",
        IntegrationResult::Probed { .. } => "probed",
        IntegrationResult::PairStarted { copied_on_host: true, .. } => "pair_started_copied",
        IntegrationResult::PairStarted { .. } => "pair_started",
        IntegrationResult::PairStatus(_) => "pair_status",
        IntegrationResult::PairTested { .. } => "pair_tested",
        IntegrationResult::PairRevoked { .. } => "pair_revoked",
        IntegrationResult::PairCancelled { .. } => "pair_cancelled",
        IntegrationResult::StoreOpened { .. } => "store_opened",
        IntegrationResult::HostChecked { .. } => "host_checked",
        IntegrationResult::LocalPermissionAsked { .. } => "local_permission_asked",
        IntegrationResult::PrivacyPaneOpened { .. } => "privacy_pane_opened",
        IntegrationResult::Installed { installed: true, .. } => "installed",
        IntegrationResult::Installed { .. } => "not_installed",
        IntegrationResult::SecretsStatus { .. } => "secrets_status",
        IntegrationResult::SecretsSaved { .. } => "secrets_saved",
        IntegrationResult::SecretImported { .. } => "secret_imported",
        IntegrationResult::SecretsCleared { .. } => "secrets_cleared",
        IntegrationResult::ProfileWiped { .. } => "profile_wiped",
        IntegrationResult::ThreadSessionsPurged { .. } => "thread_sessions_purged",
        IntegrationResult::TriggerStateCleared { .. } => "trigger_state_cleared",
        IntegrationResult::PluginChecked { .. } => "plugin_checked",
        IntegrationResult::GitToken { .. } => "git_token",
        IntegrationResult::OwnerStepStarted { .. } => "owner_step_started",
        IntegrationResult::OwnerStepEvents { .. } => "owner_step_events",
        IntegrationResult::OwnerStepInputAccepted { .. } => "owner_step_input_accepted",
        IntegrationResult::OwnerStepCancelled { .. } => "owner_step_cancelled",
        IntegrationResult::AppDropInspected(_) => "appdrop_inspected",
        IntegrationResult::AppDropUploaded { .. } => "appdrop_uploaded",
        IntegrationResult::VaultUnlocked { .. } => "vault_unlocked",
        IntegrationResult::VaultItem { .. } => "vault_item",
        IntegrationResult::VaultLocked => "vault_locked",
        IntegrationResult::Refused { .. } => "refused",
        IntegrationResult::Unknown => "unknown",
    }
}

/// Where a pairing link is put on the hosting machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clipboard {
    /// The system's own: `pbcopy` on macOS; `wl-copy` under Wayland, else
    /// `xclip -selection clipboard` under X, on Linux.
    System,
    /// This program and its arguments, given the link on its input (tests).
    Program(PathBuf, Vec<String>),
    /// None: the link goes back for the owner's screen on this machine.
    Unavailable,
}

/// Where integrations run on this machine.
#[derive(Clone, Debug)]
pub struct Runner {
    /// The node's data folder.
    pub data: PathBuf,
    /// The `PATH` programs are found on after the node's own installs.
    pub path: OsString,
    pub clipboard: Clipboard,
    /// The node's own MCP servers, whose sessions end as their profile signs
    /// in or out ([`Runner::sign_change`]); none where a runner hosts none.
    pub mcp: Option<std::sync::Weak<crate::mcp_host::McpHost>>,
}

/// A run's own empty folder, its working folder (every run's, a call from
/// here as much as one from elsewhere): removed, whatever is in it, when the
/// run is done with it.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        // A run's; an install's staging is no run's to write in.
        let runs = self.0.parent().filter(|runs| runs.file_name().is_some_and(|name| name == RUNS));
        let removed = match runs.and_then(Path::parent) {
            Some(root) => remove_written_folder(&self.0, root, &mut None),
            None => std::fs::remove_dir_all(&self.0),
        };
        if let Err(err) = removed
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(folder = %self.0.display(), "a scratch folder of integrations could not be removed: tried again at the next start: {err}");
        }
    }
}

/// Deletes the folder `path` and all in it, following no link: one a run was
/// let write in, under `root` (`<data>/integrations`). On Windows a confined
/// run may have shut this user out of what it made there: that is opened up
/// and deleted too, and what only an administrator may delete is moved into
/// `root`'s [`LEFT_BEHIND`], said in the log, never kept in the way: the
/// folder it is in there is put in `aside`, an error after it or not.
fn remove_written_folder(path: &Path, root: &Path, aside: &mut Option<PathBuf>) -> std::io::Result<()> {
    let removed = std::fs::remove_dir_all(path);
    #[cfg(windows)]
    if let Err(err) = &removed
        && err.kind() == std::io::ErrorKind::PermissionDenied
    {
        let removed = pill_platform::appcontainer::remove_shut(path, &root.join(LEFT_BEHIND), aside);
        crate::integration_egress::w0::say_moved(&path.display().to_string(), &*aside);
        return removed;
    }
    #[cfg(not(windows))]
    let _ = (root, aside);
    removed
}

/// The integrations whose `--output-file` holds a card's number, written
/// private (`0600`) to this machine's user.
const PRIVATE_OUTPUT_FILE_INTEGRATIONS: &[&str] = &["stripe-link"];

/// The file a run's `--output-file` names (any spelling, `--outputFile` too,
/// its last before a lone `--`: the one the CLI writes), under its folder
/// when relative, for a run asking for a card's number (`--include card`)
/// of an integration whose output file is a card's
/// ([`PRIVATE_OUTPUT_FILE_INTEGRATIONS`]); none for any other.
fn private_output_file(run: &IntegrationRunSpec, cwd: &Path) -> Option<PathBuf> {
    if !PRIVATE_OUTPUT_FILE_INTEGRATIONS.contains(&run.integration_id.as_str()) || !includes_card(&run.argv) {
        return None;
    }
    let named = output_file(&run.argv).filter(|n| !n.trim().is_empty())?;
    let path = PathBuf::from(named);
    Some(if path.is_absolute() { path } else { cwd.join(path) })
}

/// `path` private to this machine's user (`0600`), never through a link:
/// before a run, one already there is made so (a link refused); after it,
/// the file the program wrote is held so. A program that writes it into a
/// private folder (`mktemp -d`, `0700`) leaves no moment it is readable by
/// another user; the mode then holds it so wherever it goes.
fn make_private(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err("`--output-file` names a link: name a new file in a private folder (mktemp -d)".into()),
            Ok(meta) if !meta.is_file() => return Err("`--output-file` names something that is not a file".into()),
            Ok(_) => std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("`--output-file` could not be made private: {err}"))?,
            Err(_) => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// How long an integration's run is prepared for before it fails
/// ([`Runner::prepare_async`]).
pub(crate) const PREPARE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Why a run was not prepared within `wait` ([`crate::fs_probe`]).
pub(crate) fn prepare_failed(failed: &crate::fs_probe::ProbeTimedOut, wait: std::time::Duration) -> String {
    match failed.why {
        crate::fs_probe::ProbeFailure::Held => format!(
            "preparing it did not finish within {} s (macOS may be holding a read of one of its files behind a privacy prompt on this machine)",
            wait.as_secs()
        ),
        crate::fs_probe::ProbeFailure::Full => "preparing it was not tried: too many reads of this machine's disk are held already".to_owned(),
        crate::fs_probe::ProbeFailure::Lost => "preparing it ended without an answer".to_owned(),
    }
}

/// Python's switch that keeps the working folder off `sys.path`, and its
/// value: set on every call from elsewhere [`safe_python_path`] says.
const PYTHON_SAFE_PATH: (&str, &str) = ("PYTHONSAFEPATH", "1");

/// Git's list of folders it never climbs into looking for a repository.
const GIT_CEILING_DIRECTORIES: &str = "GIT_CEILING_DIRECTORIES";

/// What Git splits `GIT_CEILING_DIRECTORIES` on.
const GIT_CEILING_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

/// The run's `GIT_CEILING_DIRECTORIES`: pill's own folders (`own`) first,
/// in order: `runs` (every run's folder's parent), then pill's data (above
/// every profile's `home` and XDG folders, where a tool may `cd`), so Git
/// (and `gh`, `glab` or any tool that asks it) never finds a repository
/// above pill's data (`$HOME` a checkout of dotfiles). Only a manifest's,
/// profile's or secret's own value (`said`) is kept, after them: the
/// host's never reaches the run's environment ([`PASSTHROUGH_ENV`] leaves
/// it out, and every run starts from `env_clear()`). Another ceiling only
/// stops the search sooner, and an empty entry there (Git's "no symlinks
/// resolved from here on") never reaches pill's own, which come ahead of it.
///
/// Git drops, without a word, an entry that is not absolute or holds its
/// separator ([`GIT_CEILING_SEPARATOR`]); a folder of pill's that is one (a
/// relative `PILL_NODE_DATA`) or is not UTF-8 is left out with a warning,
/// never split into entries of its own.
fn git_ceiling(own: &[&Path], said: Option<&str>) -> String {
    let mut entries: Vec<&str> = Vec::with_capacity(own.len() + 1);
    for folder in own {
        let Some(entry) = folder.to_str().filter(|entry| folder.is_absolute() && !entry.contains(GIT_CEILING_SEPARATOR)) else {
            tracing::warn!(folder = %folder.display(), "a folder of pill's is left out of a run's GIT_CEILING_DIRECTORIES: Git ignores one that is not absolute or holds `{GIT_CEILING_SEPARATOR}`");
            continue;
        };
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    entries.extend(said.filter(|said| !said.is_empty()));
    entries.join(&GIT_CEILING_SEPARATOR.to_string())
}

/// The oldest Python that reads [`PYTHON_SAFE_PATH`] (3.11): a uv tool on
/// an older one is never called from elsewhere ([`check_uv_python_floor`]).
const PYTHON_FLOOR: (u32, u32) = (3, 11);

/// The folder of a uv install's own tools (`UV_TOOL_DIR`), in its
/// version's folder: one virtual environment (and `pyvenv.cfg`) per tool.
const UV_TOOLS: &str = "tools";

/// The most of a `pyvenv.cfg` that is read.
const PYVENV_CFG_MOST: u64 = 64 * 1024;

/// Whether a proxied `run` (a call from another machine or a sandbox) runs
/// with [`PYTHON_SAFE_PATH`]: every one but a custom plugin's Python script
/// pinned in its own package (`python3 ./script.py`), which imports its
/// siblings from the script's folder (a folder `PYTHONSAFEPATH` would
/// drop) and never reads the working one. This machine's own calls and an
/// owner's steps run without it: a local notebook (`jupyter-nbconvert
/// --execute`) imports the helper modules beside it, and no caller
/// elsewhere chose what their working folder holds.
fn safe_python_path(run: &IntegrationRunSpec, pinned: &Pinned) -> bool {
    !(pinned.package.is_some() && interpreter_family(&run.program) == "python")
}

/// The Python a virtual environment runs on, by its `pyvenv.cfg`: its
/// `version_info` (uv's, `3.12.3`) or else its `version` (`venv`'s,
/// `3.11.9`), major and minor. `None` when neither reads as numbers.
fn pyvenv_python(cfg: &str) -> Option<(u32, u32)> {
    let read = |value: &str| -> Option<(u32, u32)> {
        let mut parts = value.trim().split('.');
        let major = parts.next()?.parse().ok()?;
        let minor: String = parts.next()?.chars().take_while(char::is_ascii_digit).collect();
        Some((major, minor.parse().ok()?))
    };
    let field = |name: &str| cfg.lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == name).map(|(_, value)| value);
    match field("version_info") {
        Some(value) => read(value),
        None => field("version").and_then(read),
    }
}

/// Every uv tool installed in `dir` (a version's folder) runs on Python
/// 3.11 or later ([`PYTHON_FLOOR`]), by each `<dir>/tools/<tool>/pyvenv.cfg`:
/// an older Python ignores `PYTHONSAFEPATH`, so a `yaml.py` a call from
/// elsewhere downloads into its working folder would be imported. Refused:
/// no tools folder, no virtual environment in it, a `pyvenv.cfg` that is
/// not a plain file or whose Python cannot be read, and any older Python.
/// Checked before an install is reused or linked, and before a call from
/// elsewhere runs one: a tool installed before the floor is installed
/// again.
fn check_uv_python_floor(dir: &Path) -> Result<(), String> {
    use std::io::Read;
    let again = "install it again to move it onto Python 3.11 or later";
    let entries = std::fs::read_dir(dir.join(UV_TOOLS)).map_err(|_| format!("its uv install keeps no tools folder: {again}"))?;
    let mut seen = 0usize;
    for entry in entries {
        let entry = entry.map_err(|err| format!("its uv tools folder cannot be read: {}", err.kind()))?;
        let cfg = entry.path().join("pyvenv.cfg");
        let Ok(meta) = std::fs::symlink_metadata(&cfg) else { continue };
        if !meta.is_file() {
            return Err(format!("a pyvenv.cfg of its uv install is not a plain file: {again}"));
        }
        let mut text = String::new();
        std::fs::File::open(&cfg).and_then(|file| file.take(PYVENV_CFG_MOST).read_to_string(&mut text)).map_err(|_| format!("a pyvenv.cfg of its uv install cannot be read: {again}"))?;
        seen += 1;
        match pyvenv_python(&text) {
            Some(found) if found >= PYTHON_FLOOR => {}
            Some((major, minor)) => return Err(format!("it was installed on Python {major}.{minor}, older than 3.11, which would let a call import code from its working folder: {again}")),
            None => return Err(format!("its uv install's Python version cannot be read: {again}")),
        }
    }
    if seen == 0 {
        return Err(format!("its uv install holds no Python environment: {again}"));
    }
    Ok(())
}

/// The uv tool Telegram's server is installed as, and the package installed
/// beside it that lets it go through a proxy (`install.with`).
const TELEGRAM_TOOL: &str = "telegram-mcp";
const TELEGRAM_PROXY_PACKAGE: &str = "python_socks";

/// Telegram's uv install in `dir` (a version's folder) holds the package its
/// server goes through a proxy with, in its tool's own environment: one from
/// before it was installed beside it does not, and the server would stop with
/// words of its own that name no way on. The hub installs the new one by
/// itself; this is for a call that comes first, or where that failed. Only
/// folders are looked at, never through a link: `lib/python*/site-packages`,
/// or Windows' `Lib/site-packages`.
fn check_uv_telegram_proxy_dep(dir: &Path) -> Result<(), String> {
    let folder = |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir());
    // Each step a folder of its own, from the version's down.
    let holds = |from: &Path, steps: &[&str]| {
        let mut at = from.to_path_buf();
        steps.iter().all(|step| {
            at.push(step);
            folder(&at)
        })
    };
    let package = ["site-packages", TELEGRAM_PROXY_PACKAGE];
    let there = holds(dir, &[UV_TOOLS, TELEGRAM_TOOL]) && {
        let venv = dir.join(UV_TOOLS).join(TELEGRAM_TOOL);
        let of_unix = || {
            let lib = venv.join("lib");
            folder(&lib) && std::fs::read_dir(&lib).is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("python") && folder(&entry.path()) && holds(&entry.path(), &package)))
        };
        holds(&venv, &["Lib", package[0], package[1]]) || of_unix()
    };
    there.then_some(()).ok_or_else(|| "telegram-mcp was installed without proxy support (python-socks): reinstall Telegram in Settings -> Integrations".to_owned())
}

/// Removes `at`, a part of an install's own folder, whatever it is: a
/// folder with all it holds, a file, or a link (never followed). Gone
/// already is fine.
fn remove_install_part(at: &Path) -> Result<(), String> {
    let gone = |err: std::io::Error| format!("an earlier install's files could not be cleared: {}", err.kind());
    match std::fs::symlink_metadata(at) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(gone(err)),
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(at).map_err(gone),
        Ok(_) => std::fs::remove_file(at).map_err(gone),
    }
}

/// A run as prepared: its program, vector, environment and folder.
struct Prepared {
    /// The file mode mask the program starts under, where one is set: `0o077`
    /// for a run that writes a card's number to a file, so that file is never
    /// readable by another user, even while it is written.
    umask: Option<u32>,
    program: PathBuf,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    cwd: PathBuf,
    /// Every value the profile keeps: scrubbed from what comes back.
    secrets: Vec<String>,
    /// Every form of `secrets` ([`scrub_forms`]: longest first, each of at
    /// least [`MIN_SECRET_LEN`] bytes), built once here and scrubbed by
    /// wherever its output is (`#21275` Minor 6).
    secret_forms: Vec<String>,
    /// The longest of `secret_forms` (up to six times its secret's length,
    /// Go's `\u003c`), in bytes: how far past the cap output is read so a
    /// form across it is scrubbed whole.
    secret_longest_form: usize,
    /// The manifest's pairing-link pattern: whatever it matches is scrubbed
    /// from what comes back, unless the step reads the link itself.
    link: Option<regex::Regex>,
    /// The integration's own output redaction (`runtime.output_redaction`):
    /// card numbers and codes, and its own patterns, scrubbed from what
    /// comes back.
    redact: Option<Redact>,
    /// A proxied run's OS sandbox: what it may read and write.
    confine: Option<Confine>,
    /// A proxied run's network: its proxy (when it names hosts), stopped
    /// with every tunnel through it when this is dropped.
    egress: Option<crate::integration_egress::Egress>,
    /// The files its file secrets are in, zeroed and removed when this is
    /// dropped.
    _secret_files: Option<SecretFiles>,
    /// The run's own folder (its `cwd`), removed when this is dropped: every
    /// integration run has one; an install's steps alone run elsewhere.
    _scratch: Option<Scratch>,
    /// An owner's sign-in run at a terminal ([`IntegrationRunSpec::terminal`]):
    /// its standard input and output on a pseudo-terminal. Never an agent's
    /// run, never a confined one.
    terminal: bool,
    /// What it prints before it waits for a key at that terminal
    /// ([`IntegrationRunSpec::terminal_enter_on`]): a live session's alone
    /// ([`owner_step`]) answers it.
    enter_on: Option<String>,
}

impl Prepared {
    /// `value`, set in its environment by the caller, scrubbed from all it
    /// prints and any error, in every form ([`scrub_forms`]: base64,
    /// URL-encoded, JSON-escaped), as a secret its profile keeps is: a
    /// vault's master password, token or session, a leased value. One
    /// shorter than [`MIN_SECRET_LEN`] is never scrubbed (as a kept one).
    fn hide(&mut self, value: &str) {
        if value.is_empty() || self.secrets.iter().any(|kept| kept == value) {
            return;
        }
        self.secrets.push(value.to_owned());
        for form in &mut self.secret_forms {
            zeroize::Zeroize::zeroize(form);
        }
        self.secret_forms = scrub_forms(&self.secrets);
        self.secret_longest_form = longest_secret_form(&self.secret_forms);
    }

    /// Every value its environment holds, and every secret it scrubs in
    /// every form, zeroed: once it has run ([`vault_lease::Wiping`]).
    fn wipe(&mut self) {
        use zeroize::Zeroize as _;
        for value in self.env.values_mut() {
            value.zeroize();
        }
        for secret in self.secrets.iter_mut().chain(self.secret_forms.iter_mut()) {
            secret.zeroize();
        }
    }
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A pasted sign-in code is in an argument ([`Runner::owner_step_complete`]).
        let args: Vec<String> = self.args.iter().map(|arg| scrub_with_forms(arg, &self.secret_forms)).collect();
        f.debug_struct("Prepared").field("program", &self.program).field("args", &args).field("cwd", &self.cwd).finish_non_exhaustive()
    }
}

/// A trigger's stream running: its child, and what it was prepared with
/// (its secrets, to scrub; its folders, kept while it runs).
pub(crate) struct TriggerStream {
    pub(crate) child: tokio::process::Child,
    prepared: Prepared,
}

impl TriggerStream {
    /// What scrubs what it prints, its own: every secret its profile keeps,
    /// in every form, and the manifest's pairing link.
    pub(crate) fn scrubber(&self) -> TriggerScrub {
        TriggerScrub { secrets: self.prepared.secrets.clone(), forms: self.prepared.secret_forms.clone(), link: self.prepared.link.clone(), redact: self.prepared.redact.clone() }
    }
}

/// An Integration's `stdio_mcp` server prepared for one session of the
/// hub's (Bridge 1, `crate::mcp_host`): its program found on this machine,
/// its profile's folder, variables and secrets (read here, never sent), and,
/// for a call held as one from elsewhere (`proxied`), its OS sandbox and
/// egress proxy. Its folders, secret files and proxy are kept for as long
/// as this is: the session holds it until it ends.
pub(crate) struct McpRun {
    prepared: Prepared,
}

impl std::fmt::Debug for McpRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRun").field("prepared", &self.prepared).field("confined", &self.prepared.confine.is_some()).finish()
    }
}

impl McpRun {
    /// The command its server starts with: in the OS's sandbox when it is
    /// held as a call from elsewhere ([`confined_command`], failing closed),
    /// its environment the prepared one alone, its folder its own, stdin,
    /// stdout and stderr piped, its own process group, killed when dropped.
    /// It is told `owner`, the thread whose session it is
    /// ([`crate::mcp_host::THREAD_ID_ENV`], over any its profile sets; unset
    /// when none is).
    pub(crate) fn command(&self, owner: Option<&pill_proto::ThreadId>) -> Result<tokio::process::Command, String> {
        let mut command = confined_command(&self.prepared, None)?;
        command.env_clear().envs(&self.prepared.env);
        match owner {
            Some(thread) => command.env(crate::mcp_host::THREAD_ID_ENV, thread.as_str()),
            None => command.env_remove(crate::mcp_host::THREAD_ID_ENV),
        };
        command.current_dir(&self.prepared.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        Ok(command)
    }

    /// Its egress proxy, once its server runs: one that cannot start says
    /// why, and the server is stopped by its caller.
    pub(crate) fn egress_started(&self) -> Result<(), String> {
        match &self.prepared.egress {
            Some(egress) => egress.started(),
            None => Ok(()),
        }
    }

    /// Whether it runs in the OS's sandbox behind its own proxy.
    pub(crate) fn confined(&self) -> bool {
        self.prepared.confine.is_some() && self.prepared.egress.is_some()
    }

    /// What scrubs what its server says, before a byte leaves this machine:
    /// every value its profile keeps, the manifest's pairing link, and its
    /// output redaction ([`TriggerScrub`]).
    pub(crate) fn scrubber(&self) -> TriggerScrub {
        TriggerScrub { secrets: self.prepared.secrets.clone(), forms: self.prepared.secret_forms.clone(), link: self.prepared.link.clone(), redact: self.prepared.redact.clone() }
    }
}

/// Scrubs a trigger's output before a byte of it leaves this machine.
pub(crate) struct TriggerScrub {
    secrets: Vec<String>,
    /// Every form of `secrets` ([`scrub_forms`]), built once, not on each
    /// line it scrubs.
    forms: Vec<String>,
    link: Option<regex::Regex>,
    redact: Option<Redact>,
}

impl TriggerScrub {
    /// `text` with every secret its profile keeps, in every form, and the
    /// manifest's pairing link put as [`REDACTED`], and what its output
    /// redaction finds as [`CARD_REDACTED`].
    pub(crate) fn scrub(&self, text: &str) -> String {
        self.scrub_cut(text, false, false)
    }

    /// [`TriggerScrub::scrub`] for text cut out of something longer (a
    /// stream's last lines): at a `front` or `back` cut, what is left of a
    /// card number or code there goes too.
    pub(crate) fn scrub_cut(&self, text: &str, front: bool, back: bool) -> String {
        let scrubbed = scrub_links(&scrub_with_forms(text, &self.forms), self.link.as_ref());
        match &self.redact {
            Some(redact) => redact.apply(&scrubbed, front, back),
            None => scrubbed,
        }
    }

    /// The profile's kept values, for a second pass over a cut line.
    pub(crate) fn secrets(&self) -> &[String] {
        &self.secrets
    }
}

/// An integration's own output redaction, compiled
/// (`runtime.output_redaction`, [`IntegrationRunSpec::output_redaction`]):
/// its presets ([`redact_output`]) and its own patterns, each match put as
/// [`CARD_REDACTED`].
#[derive(Clone, Debug)]
pub(crate) struct Redact {
    presets: Vec<RedactionPreset>,
    patterns: Vec<regex::Regex>,
}

impl Redact {
    /// The run's redaction, checked and compiled: a pattern too long, too
    /// large, not compiling or matching nothing at all refuses the run,
    /// never runs it unscrubbed. None when it names nothing.
    fn of(rule: Option<&OutputRedactionRule>) -> Result<Option<Redact>, String> {
        let Some(rule) = rule.filter(|rule| !rule.is_empty()) else { return Ok(None) };
        output_redaction_check(rule)?;
        let mut patterns = Vec::with_capacity(rule.patterns.len());
        for pattern in &rule.patterns {
            let compiled = regex::RegexBuilder::new(pattern).size_limit(1 << 20).build().map_err(|_| "an output redaction pattern does not compile".to_owned())?;
            if compiled.is_match("") {
                return Err("an output redaction pattern matches nothing at all".into());
            }
            patterns.push(compiled);
        }
        Ok(Some(Redact { presets: rule.presets.clone(), patterns }))
    }

    /// `text` scrubbed: cut out of something longer at its `front` or
    /// `back`, what a cut there left of a match goes first.
    pub(crate) fn apply(&self, text: &str, front: bool, back: bool) -> String {
        let mut out = redact_output(text, &self.presets, front, back);
        for pattern in &self.patterns {
            if pattern.is_match(&out) {
                out = pattern.replace_all(&out, CARD_REDACTED).into_owned();
            }
        }
        out
    }
}

/// How one bounded run ended.
struct Ended {
    exit_code: Option<i32>,
    stdout: String,
    /// A run read as bytes ([`Raw::Bytes`]): its standard output scrubbed
    /// byte for byte ([`finished_raw`]), `stdout` then empty.
    stdout_raw: Option<Vec<u8>>,
    stderr: String,
    truncated: bool,
    duration_ms: u64,
    timed_out: bool,
}

impl Runner {
    /// The node as it is now.
    pub fn of(node: &Node) -> Runner {
        let home = crate::harness_tools::real_home();
        Runner { data: node.shared.config.data.clone(), path: crate::connections::path_with_more(std::env::var_os("PATH").unwrap_or_default(), &home), clipboard: Clipboard::System, mcp: Some(Arc::downgrade(&node.shared.mcp.host)) }
    }

    /// The runner of a node whose data folder is `data`, as [`Runner::of`]
    /// makes it (the `PATH` with the person's own tool folders after it),
    /// for what holds no [`Node`]: the hub's MCP servers hosted here
    /// (`crate::mcp_host`).
    pub fn of_data(data: &Path) -> Runner {
        let home = crate::harness_tools::real_home();
        Runner { data: data.to_path_buf(), path: crate::connections::path_with_more(std::env::var_os("PATH").unwrap_or_default(), &home), clipboard: Clipboard::System, mcp: None }
    }

    /// A step that signs `profile` in or out (`signs_out`) is about to run:
    /// its MCP servers' sessions here are ended first, and again as it
    /// finishes ([`crate::mcp_host::McpHost::sign_change`]).
    async fn sign_change(&self, integration: &str, profile: &str, signs_out: bool) -> Option<crate::mcp_host::SignChange> {
        let host = self.mcp.as_ref()?.upgrade()?;
        Some(host.sign_change(integration, profile, signs_out).await)
    }

    /// An Integration's `stdio_mcp` server prepared for one session of the
    /// hub's ([`McpRun`]): as any agent's run of it is ([`Runner::prepare`]:
    /// its blocked words, its profile, its secrets from this machine alone),
    /// held in the OS's sandbox and its proxy when `run.proxied`. Its program
    /// and fixed arguments alone: no caller's words.
    pub(crate) fn prepare_mcp(&self, run: &IntegrationRunSpec) -> Result<McpRun, String> {
        if !run.argv.is_empty() {
            return Err("an MCP server's run takes no caller's words".into());
        }
        Ok(McpRun { prepared: self.prepare(run, &[], false, true)? })
    }

    /// The folder of the node's own installs.
    pub fn bin(&self) -> PathBuf {
        self.data.join(DIR).join(BIN)
    }

    /// A profile's folder: `<data>/integrations/profiles/<integration>/<profile>`.
    pub fn profile_dir(&self, integration: &str, profile: &str) -> Result<PathBuf, String> {
        let integration = integration_ok(integration)?;
        profile_key_check(profile)?;
        Ok(self.data.join(DIR).join(PROFILES).join(integration).join(profile))
    }

    /// The file a profile's secrets are kept in, beside its folder:
    /// `<data>/integrations/secrets/<integration>/<profile>.json`
    /// ([`SECRETS`]).
    pub fn secrets_file(&self, integration: &str, profile: &str) -> Result<PathBuf, String> {
        let integration = integration_ok(integration)?;
        profile_key_check(profile)?;
        Ok(self.data.join(DIR).join(SECRETS).join(integration).join(format!("{profile}.json")))
    }

    /// The folder every profile of an integration on this machine shares
    /// (`profiles.config_dir_scope: per_machine`, B0.7 P2-2: one `bsk`
    /// service on its fixed port for every browser profile):
    /// `<data>/integrations/<integration>/shared`.
    pub fn shared_dir(&self, integration: &str) -> Result<PathBuf, String> {
        let integration = integration_ok(integration)?;
        Ok(self.data.join(DIR).join(integration).join(SHARED))
    }

    // ------------------------------------------------- kept secrets (Wave B)

    /// The lock one profile's kept secrets and folder are changed under, by
    /// every order of this node's (a runner is made for each).
    fn profile_lock(&self, integration: &str, profile: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&PROFILE_LOCKS, (self.data.clone(), integration.to_owned(), profile.to_owned()))
    }

    /// `of` said of the count of orders waiting to change one profile; ones
    /// nobody counts or watches are let go of.
    fn wanted<T>(&self, integration: &str, profile: &str, of: impl FnOnce(&tokio::sync::watch::Sender<usize>) -> T) -> T {
        let mut wanted = PROFILE_WANTED.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        wanted.retain(|_, waiting| *waiting.borrow() > 0 || waiting.receiver_count() > 0);
        of(wanted.entry((self.data.clone(), integration.to_owned(), profile.to_owned())).or_default())
    }

    /// The turn of an order that changes what a profile's MCP server signs
    /// in with (its sign-out, its removal, its secrets). A check of that
    /// server holds the same lock and may take minutes ([`Runner::probe_mcp`]):
    /// it is stopped for this one, its server ended before the turn is given.
    async fn change_turn(&self, integration: &str, profile: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let _wanting = self.wanted(integration, profile, |waiting| {
            waiting.send_modify(|waiting| *waiting += 1);
            Wanting(waiting.clone())
        });
        self.profile_lock(integration, profile).lock_owned().await
    }

    /// The lock one version of an integration is installed under.
    fn install_lock(&self, plugin_id: &str, version: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&INSTALL_LOCKS, (self.data.clone(), plugin_id.to_owned(), version.to_owned()))
    }

    /// A removed profile's kept secrets file and its own folder, gone from
    /// this machine (`integration.profile_remove`, `.disconnect`): each
    /// removed only as what it should be (a plain file, a plain folder
    /// directly in the integration's profiles), never through a link; the
    /// integration's shared folder is never touched. Says what was there; or,
    /// where a run left something in the folder that this user may not delete,
    /// that it is kept, and where ([`Runner::wiped`]).
    fn profile_wipe(&self, integration: &str, profile: &str) -> Result<IntegrationResult, String> {
        let file = self.secrets_file(integration, profile)?;
        let mut removed_secrets = match std::fs::symlink_metadata(&file) {
            Ok(meta) if meta.is_dir() => return Err("the profile's secrets are not a plain file".into()),
            Ok(_) => {
                std::fs::remove_file(&file).map_err(|err| format!("the profile's secrets could not be removed: {err}"))?;
                true
            }
            Err(_) => false,
        };
        // What the start-up migration set beside them (`<profile>.json.legacy`,
        // `<profile>.json.legacy.<id>`): this profile's old secrets, gone with
        // it. Only in the integration's own secrets folder, never through a
        // link to it; a file or a link unlinked, a folder left as it is.
        if let Some(folder) = file.parent().filter(|folder| std::fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())) {
            let exact = format!("{profile}.json.legacy");
            let numbered = format!("{exact}.");
            let entries = std::fs::read_dir(folder).map_err(|err| format!("the profile's old secrets could not be listed: {err}"))?;
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
                if name != exact && !(name.len() > numbered.len() && name.starts_with(&numbered)) {
                    continue;
                }
                match std::fs::symlink_metadata(entry.path()) {
                    Ok(meta) if meta.is_dir() => continue,
                    Ok(_) => {
                        std::fs::remove_file(entry.path()).map_err(|err| format!("the profile's old secrets could not be removed: {err}"))?;
                        removed_secrets = true;
                    }
                    Err(_) => {}
                }
            }
        }
        let dir = self.profile_dir(integration, profile)?;
        let profiles = self.data.join(DIR).join(PROFILES).join(integration_ok(integration)?);
        let mut aside = None;
        let removed_profile_dir = match std::fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_symlink() => {
                // A link where the folder was: the link goes, never what it names.
                std::fs::remove_file(&dir).map_err(|err| format!("the profile's folder could not be removed: {err}"))?;
                true
            }
            Ok(meta) if meta.is_dir() && dir.parent() == Some(profiles.as_path()) => {
                if let Err(err) = remove_written_folder(&dir, &self.data.join(DIR), &mut aside) {
                    let kept = aside.map(|aside| format!("; part of it was moved to {}", aside.display())).unwrap_or_default();
                    return Err(self.redact(&format!("the profile's folder could not be removed: {err}{kept}")));
                }
                true
            }
            Ok(_) => return Err("the profile's folder is not a folder".into()),
            Err(_) => false,
        };
        self.wiped(removed_secrets, removed_profile_dir, aside.as_deref())
    }

    /// What a wipe came to. Never "wiped" while part of the profile, which may
    /// be its sign-in files, is still on this machine, in the folder `aside`:
    /// that is a refusal that says what is gone, what is not, and where it is.
    fn wiped(&self, removed_secrets: bool, removed_profile_dir: bool, aside: Option<&Path>) -> Result<IntegrationResult, String> {
        let Some(aside) = aside else { return Ok(IntegrationResult::ProfileWiped { removed_secrets, removed_profile_dir }) };
        Err(self.redact(&format!(
            "the profile was removed, but part of its folder could not be deleted, as a program that ran in it shut this user out: it was moved to {}, and may hold the profile's sign-in files. Deleting it is tried again at each start; if it stays, an administrator has to delete it",
            aside.display()
        )))
    }

    /// Which of a profile's secrets this machine keeps (a value, not
    /// empty), by variable: never the values.
    fn secrets_status(&self, integration: &str, profile: &str) -> Result<IntegrationResult, String> {
        let kept = read_secrets(&self.secrets_file(integration, profile)?)?;
        Ok(IntegrationResult::SecretsStatus { present: kept.into_iter().filter(|(_, value)| !value.is_empty()).map(|(name, _)| name).collect() })
    }

    /// A forge profile's own Git token, for the hub's clone or push alone
    /// ([`IntegrationOp::ProfileGitToken`]): only for the forges of
    /// [`GIT_TOKEN_SECRETS`]. The profile's kept token first (`GH_TOKEN`
    /// or `GITHUB_TOKEN`, `GITLAB_TOKEN`, `GITEA_TOKEN`); else, for GitHub
    /// and GitLab, its CLI's own sign-in in the profile's folder
    /// (`gh auth token`, `glab config get token`), run with nothing of this
    /// machine's own sign-in in its environment. Never logged; a reason
    /// names no token.
    async fn profile_git_token(&self, integration: &str, profile: &str, host: Option<&str>) -> IntegrationResult {
        let Some((_, names)) = GIT_TOKEN_SECRETS.iter().find(|(id, _)| *id == integration) else {
            return refused(&format!("{integration} is not a forge this machine hands a Git token for"));
        };
        let host = match host.map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) if git_token_host_ok(h) => Some(h.to_ascii_lowercase()),
            Some(_) => return refused("that is not a forge's host"),
            None => None,
        };
        let kept = match self.secrets_file(integration, profile).and_then(|file| read_secrets(&file)) {
            Ok(kept) => kept,
            Err(why) => return refused(&self.redact(&why)),
        };
        if let Some(token) = names.iter().filter_map(|name| kept.get(*name)).map(|value| value.trim()).find(|value| git_token_ok(value)) {
            return IntegrationResult::GitToken { token: SecretString::new(token) };
        }
        let (program, config_env, args): (&str, &str, Vec<String>) = match integration {
            "github" => ("gh", "GH_CONFIG_DIR", ["auth", "token", "--hostname", host.as_deref().unwrap_or("github.com")].map(str::to_owned).to_vec()),
            "gitlab" => ("glab", "GLAB_CONFIG_DIR", ["config", "get", "token", "--host", host.as_deref().unwrap_or("gitlab.com")].map(str::to_owned).to_vec()),
            _ => return refused(&format!("no token is kept for {integration}'s profile {profile} on this machine")),
        };
        let run = IntegrationRunSpec {
            integration_id: integration.to_owned(),
            profile: profile.to_owned(),
            program: program.to_owned(),
            profile_env: [(config_env.to_owned(), pill_proto::integrations_exec::PROFILE_DIR.to_owned())].into(),
            ..IntegrationRunSpec::default()
        };
        let mut prepared = match self.prepare(&run, &args, true, false) {
            Ok(prepared) => prepared,
            Err(why) => return refused(&self.redact(&why)),
        };
        // Never prompted, never this machine's own token in its place.
        prepared.env.insert("GH_PROMPT_DISABLED".into(), "1".into());
        prepared.env.insert("GLAB_NO_PROMPT".into(), "true".into());
        prepared.env.insert("NO_COLOR".into(), "1".into());
        let mut command = tokio::process::Command::new(&prepared.program);
        command
            .args(&prepared.args)
            .env_clear()
            .envs(&prepared.env)
            .current_dir(&prepared.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Started under the spawn lock, waited on outside it.
        let child = match crate::process::with_spawn_lock(|| command.spawn()) {
            Ok(child) => child,
            Err(err) => return refused(&self.redact(&format!("{program} could not be run: {err}"))),
        };
        let output = match tokio::time::timeout(GIT_TOKEN_WAIT, child.wait_with_output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(err)) => return refused(&self.redact(&format!("{program} could not be run: {err}"))),
            Err(_) => return refused(&format!("{program} did not answer within {} s", GIT_TOKEN_WAIT.as_secs())),
        };
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let token = stdout.lines().next().unwrap_or_default().trim().to_owned();
        if output.status.success() && git_token_ok(&token) {
            return IntegrationResult::GitToken { token: SecretString::new(token) };
        }
        // What it said, with anything it printed on its output hidden.
        let mut said = crate::connections::clean(&String::from_utf8_lossy(&output.stderr));
        for word in stdout.split_whitespace().filter(|word| word.len() >= 4) {
            said = said.replace(word, REDACTED);
        }
        let said: String = said.chars().take(200).collect();
        let on = host.as_deref().unwrap_or(if integration == "github" { "github.com" } else { "gitlab.com" });
        refused(&self.redact(&if said.trim().is_empty() { format!("{program} in this profile gave no token for {on}") } else { format!("{program} in this profile gave no token for {on}: {}", said.trim()) }))
    }

    /// Keeps `secrets` for a profile beside the ones it keeps already, in
    /// its one `0600` file in the `0700` secrets folder, written new and
    /// moved into place in one step ([`seed_one`]). Each a variable a secret
    /// may go in, its value one non-empty text of at most
    /// [`SECRET_VALUE_MOST`] bytes with no NUL. Never logged.
    fn secrets_set(&self, integration: &str, profile: &str, secrets: &SecretMap) -> Result<IntegrationResult, String> {
        if secrets.0.is_empty() {
            return Err("no secret was given to keep".into());
        }
        for (name, value) in &secrets.0 {
            if !env_name_ok(name) || env_reserved(name) {
                return Err(format!("{name} cannot carry a secret"));
            }
            if value.is_empty() || value.contains('\0') || value.len() > SECRET_VALUE_MOST {
                return Err(format!("{name}'s value is empty, holds a NUL byte or is longer than {SECRET_VALUE_MOST} bytes"));
            }
        }
        let file = self.secrets_file(integration, profile)?;
        let mut kept = read_secrets(&file)?;
        kept.extend(secrets.0.iter().map(|(name, value)| (name.clone(), value.clone())));
        self.write_secrets(&file, &kept)?;
        Ok(IntegrationResult::SecretsSaved { saved: secrets.0.keys().cloned().collect() })
    }

    /// Forgets `keys` of a profile's kept secrets, or every one when none is
    /// named; the file goes once nothing is left in it. Says those it kept.
    fn secrets_clear(&self, integration: &str, profile: &str, keys: &[String]) -> Result<IntegrationResult, String> {
        if let Some(bad) = keys.iter().find(|name| !env_name_ok(name)) {
            return Err(format!("{bad} is not a secret's variable"));
        }
        let file = self.secrets_file(integration, profile)?;
        let mut kept = read_secrets(&file)?;
        let cleared: Vec<String> = if keys.is_empty() { std::mem::take(&mut kept).into_keys().collect() } else { keys.iter().filter(|name| kept.remove(name.as_str()).is_some()).cloned().collect() };
        if !cleared.is_empty() {
            self.write_secrets(&file, &kept)?;
        }
        Ok(IntegrationResult::SecretsCleared { cleared })
    }

    /// Writes a profile's whole kept secrets, or removes its file when none
    /// is left: the folders `0700` and never links, the file `0600`.
    fn write_secrets(&self, file: &Path, kept: &BTreeMap<String, String>) -> Result<(), String> {
        let root = self.data.join(DIR);
        let folder = file.parent().ok_or("no secrets folder")?.to_path_buf();
        for dir in [root.clone(), root.join(SECRETS), folder.clone()] {
            private_dir(&dir)?;
        }
        let name = file.file_name().and_then(|name| name.to_str()).ok_or("no secrets file")?;
        if kept.is_empty() {
            return match std::fs::symlink_metadata(file) {
                Ok(meta) if meta.is_dir() => Err("the profile's secrets are not a plain file".into()),
                Ok(_) => std::fs::remove_file(file).map_err(|err| format!("the profile's secrets could not be removed: {err}")),
                Err(_) => Ok(()),
            };
        }
        let mut bytes = serde_json::to_vec(kept).map_err(|_| "the profile's secrets could not be written".to_owned())?;
        let written = seed_one(&folder, name, &bytes, true).map_err(|why| format!("the profile's secrets could not be written: {why}"));
        bytes.iter_mut().for_each(|byte| *byte = 0);
        written
    }

    // ------------------------------------------------------- installs (Wave B)

    /// The folder one version of an integration is installed in:
    /// `<data>/integrations/installs/<plugin_id>/<version>`.
    pub fn install_dir(&self, plugin_id: &str, version: &str) -> Result<PathBuf, String> {
        install_component(plugin_id)?;
        install_component(version)?;
        Ok(self.data.join(DIR).join(INSTALLS).join(plugin_id).join(version))
    }

    /// Installs an integration's program as the hub's order pins it, or
    /// finds it there already at that version: a hosted server needs
    /// nothing, a program already on the machine is only looked for, a
    /// package manager's install runs in an environment of its own into the
    /// version's own folder, and a release artifact is streamed to a private
    /// file, checked by SHA-256 before any of it is unpacked, then unpacked
    /// with every entry kept inside its folder. What was installed is linked
    /// into the node's own installs by its program's name ([`BIN`]), where
    /// runs find it first.
    async fn install(&self, order: &InstallOrder) -> IntegrationResult {
        let said = |installed: bool, version: Option<String>, reason: Option<String>| IntegrationResult::Installed { installed, version, reason: reason.map(|why| self.redact(&why)) };
        // One install of a version at a time: a second (a screen that asked
        // again) finds the first's in place.
        let _turn = self.install_lock(&order.plugin_id, order.version.as_deref().unwrap_or_default()).lock_owned().await;
        match self.install_steps(order).await {
            Ok((installed, version, reason)) => said(installed, version, reason),
            Err(why) => said(false, None, Some(why)),
        }
    }

    async fn install_steps(&self, order: &InstallOrder) -> Result<(bool, Option<String>, Option<String>), String> {
        integration_ok(&order.integration_id)?;
        // A manifest that does not run on this machine's system (a Mac-only
        // one on Linux) is refused first, in plain words, before anything
        // is looked for, written or run: never `installed`.
        if let Some(os) = pill_proto::integrations_exec::current_os()
            && let Some(why) = pill_proto::integrations_exec::os_support_refusal(&order.os_support, os)
        {
            return Ok((false, None, Some(why)));
        }
        if let Some(program) = &order.program {
            program_check(program)?;
            // An interpreter is only ever looked for, its script or module
            // pinned (`node ./server.js`): never installed, never linked.
            let looked_for = matches!(&order.step, InstallStep::PathCheck { fixed_args, .. } if interpreter_pinned(program, fixed_args));
            if never_program(program) && !looked_for {
                return Err(format!("{program} runs other programs or code: it is never installed as an integration"));
            }
        }
        match &order.step {
            InstallStep::Remote => Ok((true, None, None)),
            InstallStep::Unknown => Err("this machine does not know that install: update its pill.dev".into()),
            InstallStep::PathCheck { program, expected_version, fixed_args } => {
                let program = program.as_deref().or(order.program.as_deref()).ok_or("the manifest names no program to look for")?;
                let found = if is_interpreter(program) { self.find_interpreter(program, fixed_args)? } else { self.find(program)? };
                let Some(found) = found else {
                    return Ok((false, None, Some(format!("{program} is not on this machine: install it, then check again"))));
                };
                match expected_version {
                    None => Ok((true, None, None)),
                    Some(version) => match self.says_version(&found, version).await {
                        Ok(()) => Ok((true, Some(version.clone()), None)),
                        Err(why) => Ok((false, None, Some(why))),
                    },
                }
            }
            InstallStep::Command { argv, env, expected_version, uv_package, npm_package: named_npm, bin_dir, files } => {
                let version = order.version.as_deref().ok_or("the install names no version")?;
                let dir = self.install_dir(&order.plugin_id, version)?;
                // An npm install's package, settled once, before anything is
                // looked for, written or run ([`resolve_npm_package`]): one
                // not named at the version pinned, or not the one the hub
                // named, is refused with npm never run.
                let npm_pkg = resolve_npm_package(argv, expected_version, uv_package.as_deref(), named_npm.as_deref())?;
                // Its files' paths, each checked before anything is looked
                // for, made or run: one that would leave the version's
                // folder is refused even when the install is there already.
                for path in files.keys() {
                    install_relative(path)?;
                }
                // There already, at the version pinned, with its files as
                // the order gives them ([`install_files_match`]): nothing is
                // run.
                if let Some(program) = &order.program
                    && install_files_match(&dir, files)
                    && let Ok(Some(found)) = self.find(program)
                    && found.starts_with(std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone()))
                    && let Ok(checked) = self.install_checked(&dir, env, expected_version, uv_package.as_deref(), npm_pkg, &found).await
                {
                    if cfg!(unix) && npm_pkg.is_some() && bin_dir.is_some() {
                        self.relink_checked(program, &checked)?;
                    }
                    self.gc_installs(&order.plugin_id, version).await;
                    return Ok((true, Some(expected_version.clone()), None));
                }
                // Homebrew's fallback on a machine without Homebrew: the
                // program already on the `PATH` (a system package's
                // `ffmpeg`) is taken as it is; else what to do, in words.
                if argv.first().is_some_and(|first| first == "brew") && self.installer("brew").is_none() {
                    return Ok(self.without_brew(order.program.as_deref()));
                }
                self.private_install_dirs(&order.plugin_id, &dir)?;
                // Its files (a uv install's `constraints.txt`), each `0600`
                // inside the version's folder, never through a link.
                for (path, content) in files {
                    seed_one(&dir, path, content.as_bytes(), true).map_err(|why| format!("the install's {path} could not be written: {why}"))?;
                }
                // A uv install not reused (from before the Python floor, or
                // never made) starts from no tools: uv would otherwise say
                // an older Python's tool is installed already, and refuse
                // to replace the programs it linked.
                if uv_package.is_some() {
                    remove_install_part(&dir.join(UV_TOOLS))?;
                    if let Some(sub) = bin_dir {
                        install_relative(sub)?;
                        remove_install_part(&dir.join(sub))?;
                    }
                }
                let mut ended = self.run_installer(argv, env, &dir).await?;
                // rustup's `cargo` with no default toolchain chosen: run
                // once more on `stable`, rustup's own `+stable`; with no
                // `stable` either, what to do in words.
                if !ended.timed_out
                    && ended.exit_code != Some(0)
                    && prereqs::cargo_lacks_default_toolchain(&ended.stderr, &ended.stdout)
                    && let Some(on_stable) = prereqs::cargo_on_stable(argv)
                {
                    ended = self.run_installer(&on_stable, env, &dir).await?;
                    if !ended.timed_out && ended.exit_code != Some(0) && (prereqs::cargo_lacks_stable(&ended.stderr, &ended.stdout) || prereqs::cargo_lacks_default_toolchain(&ended.stderr, &ended.stdout)) {
                        return Ok((false, None, Some(prereqs::NO_RUST_TOOLCHAIN.to_owned())));
                    }
                }
                if ended.timed_out {
                    return Ok((false, None, Some(format!("the install did not finish in {} minutes", INSTALL_WAIT.as_secs() / 60))));
                }
                if ended.exit_code != Some(0) {
                    return Ok((false, None, Some(installer_failure_summary(argv.first().map(String::as_str).unwrap_or_default(), &ended.stderr, &ended.stdout))));
                }
                // Homebrew installs its formula's current release, never an
                // older pin: the keg the program that runs is in is held to
                // the pin, as the oldest release taken for a homebrew-core
                // formula and exactly for a tap's ([`prereqs::check_brew_keg`]).
                // A homebrew-core program is never asked its `--version`
                // (`diff-pdf --version` prints its usage and exits 2); a
                // tap's still is, as audited.
                if let Some(formula) = prereqs::brew_formula(argv) {
                    let program = order.program.as_deref().unwrap_or(formula);
                    let found = self.find(program)?.ok_or_else(|| format!("{program} is not found once installed"))?;
                    let cellar = match self.brew_cellar(env, &dir).await {
                        Ok(cellar) => cellar,
                        Err(why) => return Ok((false, None, Some(why))),
                    };
                    let version = match prereqs::check_brew_keg(program, &found, &cellar, formula, expected_version) {
                        Ok(version) => version,
                        Err(why) => return Ok((false, None, Some(why))),
                    };
                    if prereqs::is_tap(formula)
                        && let Err(why) = self.says_version(&found, expected_version).await
                    {
                        return Ok((false, None, Some(why)));
                    }
                    return Ok((true, Some(version), None));
                }
                // Checked where it landed, then linked: a version that is
                // not the one pinned is never the one runs find.
                match (&order.program, bin_dir) {
                    (Some(program), Some(sub)) => {
                        install_relative(sub)?;
                        let built = dir.join(sub).join(program);
                        if !crate::setup::runnable(&built) {
                            return Ok((false, None, Some(format!("the install left no {program} where it should be"))));
                        }
                        // `#23456` Minor 5b: linked to what was checked (for
                        // npm, the package's own file, canonical), never
                        // through `.bin`'s link again, which npm may change.
                        let checked = match self.install_checked(&dir, env, expected_version, uv_package.as_deref(), npm_pkg, &built).await {
                            Ok(checked) => checked,
                            Err(why) => return Ok((false, None, Some(why))),
                        };
                        self.link_install(program, &checked)?;
                        self.gc_installs(&order.plugin_id, version).await;
                    }
                    (Some(program), None) => {
                        let found = self.find(program)?.ok_or_else(|| format!("{program} is not found once installed"))?;
                        if let Err(why) = self.install_checked(&dir, env, expected_version, uv_package.as_deref(), npm_pkg, &found).await {
                            return Ok((false, None, Some(why)));
                        }
                    }
                    (None, _) => {}
                }
                Ok((true, Some(expected_version.clone()), None))
            }
            InstallStep::Download { assets, max_download_bytes, max_unpacked_bytes } => {
                let (download_most, unpack_caps) = release_caps(*max_download_bytes, *max_unpacked_bytes);
                let version = order.version.as_deref().ok_or("the install names no version")?;
                let program = order.program.as_deref().ok_or("the manifest names no program to install")?;
                let platform = pill_proto::integrations_exec::current_platform().ok_or("this machine's platform has no release of it")?;
                let Some(asset) = assets.get(platform) else {
                    // No release for this system at all (from an older hub,
                    // which sends no `os_support`): where it runs, in plain
                    // words. A release for this system but not this
                    // processor keeps the platform's own name.
                    let systems = pill_proto::integrations_exec::release_systems(assets.keys().map(String::as_str));
                    if let Some(os) = pill_proto::integrations_exec::current_os()
                        && let Some(why) = pill_proto::integrations_exec::os_support_refusal(&systems, os)
                    {
                        return Ok((false, None, Some(why)));
                    }
                    return Err(format!("there is no release of it for {platform}"));
                };
                let dir = self.install_dir(&order.plugin_id, version)?;
                // There already, as checked when it was put there: linked again.
                let kept = match &asset.asset_path {
                    Some(path) => {
                        install_relative(path)?;
                        Some(dir.join(path))
                    }
                    None => [dir.join(program)].into_iter().chain(found_in(&dir, program).ok().map(|inside| dir.join(inside))).find(|at| kept_program(at, program)),
                };
                if let Some(kept) = kept.filter(|at| kept_program(at, program))
                    && std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
                {
                    self.link_install(program, &kept)?;
                    self.gc_installs(&order.plugin_id, version).await;
                    if let Some(why) = self.missing_interpreter(&order.integration_id, &kept).await {
                        return Ok((false, None, Some(why)));
                    }
                    return Ok((true, Some(version.to_owned()), None));
                }
                self.private_install_dirs(&order.plugin_id, &dir)?;
                let parent = dir.parent().ok_or("no installs folder")?;
                // Streamed to a private file beside the version's folder and
                // hashed as it comes (up to 2 GiB for an audited built-in):
                // never held whole in memory. Removed with its folder however
                // the install ends.
                let release = download(&asset.url, download_most, parent).await?;
                // Checking and unpacking a release (up to 4 GiB unpacked for
                // an audited built-in) is blocking file work: done off the
                // async workers, so the node's other runs and its hub
                // connection keep going meanwhile.
                let (sha256, asset_path, staged_program, staged_dir) = (asset.sha256.clone(), asset.asset_path.clone(), program.to_owned(), dir.clone());
                let inside = tokio::task::spawn_blocking(move || -> Result<String, String> {
                    // Its pin checked before a byte of it is unpacked.
                    sha256_pinned(&release.sha256, &sha256)?;
                    let parent = staged_dir.parent().ok_or("no installs folder")?;
                    let staging = Scratch(parent.join(format!(".staging-{}", uuid::Uuid::new_v4().simple())));
                    private_dir(&staging.0)?;
                    let bytes = release.bytes()?;
                    let inside = stage_release_within(&bytes, asset_path.as_deref(), &staged_program, &staging.0, unpack_caps)?;
                    drop(bytes);
                    drop(release);
                    if std::fs::symlink_metadata(&staged_dir).is_ok() {
                        std::fs::remove_dir_all(&staged_dir).map_err(|err| format!("an earlier install could not be replaced: {err}"))?;
                    }
                    std::fs::rename(&staging.0, &staged_dir).map_err(|err| format!("the install could not be put in place: {err}"))?;
                    Ok(inside)
                })
                .await
                .map_err(|err| format!("the release could not be unpacked: {err}"))??;
                self.link_install(program, &dir.join(&inside))?;
                self.gc_installs(&order.plugin_id, version).await;
                // A script whose interpreter is not here (WP-CLI's
                // `#!/usr/bin/env php`): put in place, but not ready, and
                // why in words.
                if let Some(why) = self.missing_interpreter(&order.integration_id, &dir.join(&inside)).await {
                    return Ok((false, None, Some(why)));
                }
                Ok((true, Some(version.to_owned()), None))
            }
        }
    }

    /// The installs folder, the integration's and the version's own, each
    /// `0700` and never a link.
    fn private_install_dirs(&self, plugin_id: &str, dir: &Path) -> Result<(), String> {
        let root = self.data.join(DIR);
        for folder in [root.clone(), root.join(INSTALLS), root.join(INSTALLS).join(plugin_id), dir.to_path_buf()] {
            private_dir(&folder)?;
        }
        Ok(())
    }

    /// The environment an install and its checks run with: none of the
    /// node's own but [`INSTALL_PASSTHROUGH_ENV`], then [`INSTALL_ENV`] and
    /// uv's tool folders, which only ever name the version's own folder.
    fn install_env(&self, env: &BTreeMap<String, String>, dir: &Path) -> Result<BTreeMap<String, String>, String> {
        let dir_text = dir.to_str().ok_or("the install's folder is not UTF-8")?;
        let mut out = BTreeMap::new();
        for name in INSTALL_PASSTHROUGH_ENV {
            if *name == "PATH" {
                out.insert("PATH".to_owned(), self.path.to_string_lossy().into_owned());
            } else if let Ok(value) = std::env::var(name) {
                out.insert((*name).to_owned(), value);
            }
        }
        for (name, value) in env {
            let value = value.replace(INSTALL_DIR, dir_text);
            let forced = INSTALL_ENV.iter().any(|(said, forced)| *said == name.as_str() && *forced == value.as_str());
            let own_folder = ["UV_TOOL_DIR", "UV_TOOL_BIN_DIR"].contains(&name.as_str()) && Path::new(&value).starts_with(dir) && !value.contains("..");
            if !forced && !own_folder {
                return Err(format!("{name} may not be set for an install"));
            }
            out.insert(name.clone(), value);
        }
        for (name, value) in INSTALL_ENV {
            out.insert((*name).to_owned(), (*value).to_owned());
        }
        Ok(out)
    }

    /// Runs a package manager's install, bounded: npm, uv, cargo or
    /// Homebrew alone, found on the node's `PATH`, never through a shell.
    async fn run_installer(&self, argv: &[String], env: &BTreeMap<String, String>, dir: &Path) -> Result<Ended, String> {
        self.run_installer_within(argv, env, dir, INSTALL_WAIT).await
    }

    /// [`Self::run_installer`], waited on at most `wait`: a listing
    /// (`brew --prefix`) is no install.
    async fn run_installer_within(&self, argv: &[String], env: &BTreeMap<String, String>, dir: &Path, wait: Duration) -> Result<Ended, String> {
        check_argv(argv)?;
        let dir_text = dir.to_str().ok_or("the install's folder is not UTF-8")?;
        let (first, rest) = argv.split_first().ok_or("the install names no program")?;
        if !INSTALLERS.contains(&first.as_str()) {
            return Err(format!("{first} is not one of the package managers an install runs"));
        }
        let program = self.installer(first).ok_or_else(|| format!("{first} is not on this machine: install it, then try again"))?;
        let args: Vec<String> = rest.iter().map(|word| word.replace(INSTALL_DIR, dir_text)).collect();
        let prepared = Prepared { umask: None, program, args, env: self.install_env(env, dir)?, cwd: dir.to_path_buf(), secrets: Vec::new(), secret_forms: Vec::new(), secret_longest_form: 0, link: None, redact: None, confine: None, egress: None, _secret_files: None, _scratch: None, terminal: false, enter_on: None };
        bounded(&prepared, wait, 16 * 1024, false).await
    }

    /// A package manager (`brew`) as an install finds it: on the node's
    /// `PATH`, by an absolute folder, runnable.
    fn installer(&self, name: &str) -> Option<PathBuf> {
        std::env::split_paths(&self.path).filter(|folder| folder.is_absolute()).find_map(|folder| crate::setup::runnable_as(folder.join(name)))
    }

    /// A Homebrew-fallback install on a machine without Homebrew: ready
    /// where its program is on the machine already (as a looked-for
    /// program is, at whatever version is there), else what to install it
    /// with, in words: the system's package manager off a Mac.
    fn without_brew(&self, program: Option<&str>) -> (bool, Option<String>, Option<String>) {
        let Some(program) = program else { return (false, None, Some("brew is not on this machine: install it, then try again".into())) };
        if matches!(self.find(program), Ok(Some(_))) {
            return (true, None, None);
        }
        let why = if cfg!(target_os = "macos") {
            format!("{program} is not installed on this Mac: install Homebrew (brew.sh) or {program} itself, then try again")
        } else {
            format!("{program} is not installed on this machine: install {program} with your system package manager (such as apt or dnf) or Homebrew, then try again")
        };
        (false, None, Some(why))
    }

    /// Homebrew's Cellar, canonical: `<prefix>/Cellar`, its prefix as
    /// `brew --prefix` says it (with the install's environment, waited on
    /// [`VERSION_WAIT`]), where every formula's kegs are.
    async fn brew_cellar(&self, env: &BTreeMap<String, String>, dir: &Path) -> Result<PathBuf, String> {
        let said = self.run_installer_within(&["brew".to_owned(), "--prefix".to_owned()], env, dir, VERSION_WAIT).await?;
        if said.timed_out || said.exit_code != Some(0) {
            return Err("Homebrew did not say where it keeps what it installs".into());
        }
        let prefix = PathBuf::from(said.stdout.trim());
        if !prefix.is_absolute() {
            return Err("Homebrew did not say where it keeps what it installs".into());
        }
        let cellar = prefix.join("Cellar");
        std::fs::canonicalize(&cellar).map_err(|_| format!("Homebrew has no Cellar at {}", cellar.display()))
    }

    /// What a program's script needs that is not on this machine (WP-CLI's
    /// PHP), in words ([`prereqs::missing_interpreter`]): run, it would
    /// only say `env: php: No such file or directory`. `who` is the
    /// catalog id: the display name never reaches the node.
    async fn missing_interpreter(&self, who: &str, program: &Path) -> Option<String> {
        prereqs::missing_interpreter(who, program, &self.path).await
    }

    /// Whether what an install put in place is at `expected`: by uv's own
    /// list (`uv tool list`, with the install's environment) for a uv tool,
    /// by the installed package's own `package.json` for an npm install
    /// (`npm_pkg`, as [`resolve_npm_package`] settled it), its linked
    /// program resolving inside that package's own folder
    /// ([`check_npm_install`]), else by the program's own `--version`.
    /// Neither a uv tool's nor an npm package's program is asked: a stdio
    /// MCP server waits on its input whatever its arguments say.
    ///
    /// What to link: for npm the checked program's canonical file inside
    /// `node_modules/<package>`, else `program` as it was given.
    async fn install_checked(&self, dir: &Path, env: &BTreeMap<String, String>, expected: &str, uv_package: Option<&str>, npm_pkg: Option<&str>, program: &Path) -> Result<PathBuf, String> {
        if uv_package.is_none()
            && let Some(package) = npm_pkg
        {
            return check_npm_install(dir, package, expected, program);
        }
        let Some(package) = uv_package else { return self.says_version(program, expected).await.map(|()| program.to_path_buf()) };
        // On Python 3.11 or later, or never reused nor linked.
        check_uv_python_floor(dir)?;
        let ended = self.run_installer(&["uv".to_owned(), "tool".to_owned(), "list".to_owned()], env, dir).await?;
        if ended.timed_out || ended.exit_code != Some(0) {
            return Err("uv could not list what it installed".into());
        }
        pill_proto::integrations_exec::check_uv_tool_list(&ended.stdout, package, expected).map(|()| program.to_path_buf())
    }

    /// Whether `program --version` says `expected` (a leading `v` either
    /// side left off), in an environment of its own.
    async fn says_version(&self, program: &Path, expected: &str) -> Result<(), String> {
        let bare = expected.strip_prefix('v').unwrap_or(expected);
        let env = self.install_env(&BTreeMap::new(), program.parent().unwrap_or(program))?;
        let cwd = std::env::temp_dir();
        let prepared = Prepared { umask: None, program: program.to_path_buf(), args: vec!["--version".into()], env, cwd, secrets: Vec::new(), secret_forms: Vec::new(), secret_longest_form: 0, link: None, redact: None, confine: None, egress: None, _secret_files: None, _scratch: None, terminal: false, enter_on: None };
        let ended = bounded(&prepared, VERSION_WAIT, 8 * 1024, false).await?;
        let said = format!("{}\n{}", ended.stdout, ended.stderr);
        let found = said.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '/' | '@')).any(|word| word.trim_start_matches('v') == bare);
        if found { Ok(()) } else { Err(format!("{} does not say it is {bare}", program.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()))) }
    }

    /// `#23456` Minor 5b, for an npm install from before it: Pill's link to
    /// a program found there already, as npm's `.bin` linked it, is turned
    /// to `checked` (the package's own file, canonical), npm never run
    /// again. A link naming it already, or anything there that is not a
    /// link, is left as it is.
    fn relink_checked(&self, program: &str, checked: &Path) -> Result<(), String> {
        let at = self.bin().join(program);
        let linked = std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink());
        if linked && std::fs::read_link(&at).ok().as_deref() != Some(checked) {
            return self.link_install(program, checked);
        }
        Ok(())
    }

    /// Links `program` in the node's own installs ([`BIN`]) to `target`,
    /// made new beside it and moved into place in one step: a file or link
    /// there before is replaced, a folder never.
    fn link_install(&self, program: &str, target: &Path) -> Result<(), String> {
        program_check(program)?;
        let root = self.data.join(DIR);
        private_dir(&root)?;
        private_dir(&self.bin())?;
        let at = self.bin().join(program);
        let there = std::fs::symlink_metadata(&at);
        if there.as_ref().is_ok_and(|meta| meta.is_dir()) {
            return Err(format!("{program} in Pill's installs is a folder: it was left as it is"));
        }
        // Linked there already (a pinned version reconciled again): nothing
        // is written, so what runs it sees no change.
        #[cfg(unix)]
        if there.is_ok_and(|meta| meta.file_type().is_symlink()) && std::fs::read_link(&at).ok().as_deref() == Some(target) {
            return Ok(());
        }
        let fresh = self.bin().join(format!(".{program}.pill-{}", uuid::Uuid::new_v4().simple()));
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &fresh).map_err(|err| format!("{program} could not be linked: {err}"))?;
        // With no links to make (Windows), a program is copied; a JAR is
        // pointed at where its release put it ([`format_jar_pointer`]), so
        // it runs from its version's folder as a linked one does, beside the
        // JARs its `Class-Path` names: never copied out of Pill's installs.
        #[cfg(not(unix))]
        {
            if is_jar(program) {
                let pointer = format_jar_pointer(&root.join(INSTALLS), target).map_err(|why| format!("{program} could not be linked: {why}"))?;
                std::fs::write(&fresh, pointer).map_err(|err| {
                    let _ = std::fs::remove_file(&fresh);
                    format!("{program} could not be put in place: {err}")
                })?;
            } else {
                std::fs::copy(target, &fresh).map(|_| ()).map_err(|err| format!("{program} could not be put in place: {err}"))?;
            }
        }
        std::fs::rename(&fresh, &at).map_err(|err| {
            let _ = std::fs::remove_file(&fresh);
            format!("{program} could not be linked: {err}")
        })
    }

    /// Older versions of `plugin_id` removed once `active_version` is
    /// installed and linked ([`Runner::gc_old_installs`]), off the async
    /// workers. Never fails the install: what could not be removed is said
    /// in the log and left.
    async fn gc_installs(&self, plugin_id: &str, active_version: &str) {
        let (data, plugin, active) = (self.data.clone(), plugin_id.to_owned(), active_version.to_owned());
        match tokio::task::spawn_blocking(move || Runner::gc_old_installs(&data, &plugin, &active)).await {
            Ok(removed) if !removed.is_empty() => tracing::info!(plugin_id, removed = ?removed, "older versions of an integration were removed"),
            Ok(_) => {}
            Err(why) => tracing::warn!(plugin_id, "older versions of an integration were not looked at: {why}"),
        }
    }

    /// Removes the versions of `plugin_id` in `<data>/integrations/installs`
    /// past the [`KEEP_PREVIOUS_INSTALLS`] newest (by when each folder was
    /// last written, then by name) other than `active_version`. Kept always:
    /// `active_version`, any version a link in [`BIN`] names (as written,
    /// or resolved: another program of a shared folder, an install of a
    /// newer one linked meanwhile), a version being installed (its lock
    /// held), and anything that is not a plain folder or whose name starts
    /// with a dot (a release's `.staging-*`, a `.download-*`). Never follows
    /// a link: the plugin's folder and each version's are checked as plain
    /// folders. Each goes under its install lock, checked again there (a
    /// plain folder no link in [`BIN`] names), moved aside in one step to a
    /// `.gc-*` folder and removed from there, so it is never half there
    /// under its own name; a `.gc-*` folder an earlier removal left behind
    /// is removed first. Gives the versions removed.
    fn gc_old_installs(data: &Path, plugin_id: &str, active_version: &str) -> Vec<String> {
        let plain_dir = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
        if install_component(plugin_id).is_err() {
            return Vec::new();
        }
        let plugin_dir = data.join(DIR).join(INSTALLS).join(plugin_id);
        if !plain_dir(&plugin_dir) {
            return Vec::new();
        }
        let read = |dir: &Path| match std::fs::read_dir(dir) {
            Ok(entries) => Some(entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect::<Vec<String>>()),
            Err(why) => {
                tracing::warn!(plugin_id, "an integration's installs could not be read: {why}");
                None
            }
        };
        let Some(names) = read(&plugin_dir) else { return Vec::new() };
        // What an earlier removal left behind.
        for name in names.iter().filter(|name| name.starts_with(GC_PREFIX)) {
            let left = plugin_dir.join(name);
            if plain_dir(&left)
                && let Err(why) = std::fs::remove_dir_all(&left)
            {
                tracing::warn!(plugin_id, "what an earlier removal of an integration's version left could not be removed: {why}");
            }
        }
        let linked = Runner::bin_linked_versions(data, &plugin_dir);
        let mut candidates: Vec<(std::time::SystemTime, String)> = Vec::new();
        for name in names {
            if name.starts_with('.') || name == active_version || linked.contains(&name) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(plugin_dir.join(&name)) else { continue };
            if !meta.is_dir() || meta.file_type().is_symlink() {
                continue;
            }
            candidates.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), name));
        }
        // Newest first; the same time, the greater name first.
        candidates.sort_by(|a, b| b.cmp(a));
        let mut removed = Vec::new();
        for (_, name) in candidates.into_iter().skip(KEEP_PREVIOUS_INSTALLS) {
            let lock = keyed_lock(&INSTALL_LOCKS, (data.to_path_buf(), plugin_id.to_owned(), name.clone()));
            let Ok(_held) = lock.try_lock() else { continue };
            let dir = plugin_dir.join(&name);
            // Checked again under its lock: linked since (an install of it
            // that finished meanwhile), or no longer a plain folder.
            if !plain_dir(&dir) || Runner::bin_linked_versions(data, &plugin_dir).contains(&name) {
                continue;
            }
            let aside = plugin_dir.join(format!("{GC_PREFIX}{name}-{}", uuid::Uuid::new_v4().simple()));
            if let Err(why) = std::fs::rename(&dir, &aside) {
                tracing::warn!(plugin_id, version = %name, "an older version of an integration could not be moved aside: {why}");
                continue;
            }
            removed.push(name.clone());
            if let Err(why) = std::fs::remove_dir_all(&aside) {
                tracing::warn!(plugin_id, version = %name, "an older version of an integration was moved aside but not removed: {why}");
            }
        }
        removed
    }

    /// The versions of the plugin in `plugin_dir` a link in `<data>`'s
    /// [`BIN`] names: as written, and resolved.
    fn bin_linked_versions(data: &Path, plugin_dir: &Path) -> std::collections::HashSet<String> {
        let mut linked = std::collections::HashSet::new();
        let roots: Vec<PathBuf> = [Some(plugin_dir.to_path_buf()), std::fs::canonicalize(plugin_dir).ok()].into_iter().flatten().collect();
        let bin = data.join(DIR).join(BIN);
        let Ok(links) = std::fs::read_dir(&bin) else { return linked };
        for link in links.flatten() {
            let at = link.path();
            if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink()) {
                continue;
            }
            let raw = std::fs::read_link(&at).ok().map(|target| if target.is_absolute() { target } else { bin.join(target) });
            for target in [raw, std::fs::canonicalize(&at).ok()].into_iter().flatten() {
                for root in &roots {
                    if let Ok(rest) = target.strip_prefix(root)
                        && let Some(std::path::Component::Normal(version)) = rest.components().next()
                    {
                        linked.insert(version.to_string_lossy().into_owned());
                    }
                }
            }
        }
        linked
    }

    /// Answer one op.
    pub async fn answer(&self, op: IntegrationOp) -> IntegrationResult {
        match op {
            IntegrationOp::Exec { run, timeout_ms, max_output_bytes, stdin, raw_stdout, ephemeral_secrets } => {
                // WhatsApp's background sync ([`wacli`]): a sign-in or
                // sign-out stops it, a write that takes its store's lock
                // pauses it while it runs, and any other run keeps it going.
                let need = wacli::is_wacli(&run).then(|| wacli::need_of(&run, &run.argv));
                if need == Some(wacli::Need::Stop) {
                    wacli::disarm(self, &run.integration_id, &run.profile, true).await;
                }
                let paused = match need {
                    Some(wacli::Need::Pause) => Some(wacli::pause(self, &run).await),
                    _ => None,
                };
                // Its leased values (`ephemeral_secrets`): in its
                // environment alone, scrubbed from all it gives back, zeroed
                // once it ends. Never the vault's own session.
                let result = self.exec(&run, timeout_ms, max_output_bytes, stdin.as_deref().map(str::as_bytes), raw_stdout, &ephemeral_secrets).await;
                drop(ephemeral_secrets);
                drop(paused);
                if matches!(need, Some(wacli::Need::Nothing | wacli::Need::Pause)) {
                    wacli::arm(self, &run);
                }
                match result {
                    // A caller elsewhere is never told where this machine
                    // keeps its files.
                    IntegrationResult::Refused { reason } if run.proxied => IntegrationResult::Refused { reason: self.redact(&reason) },
                    other => other,
                }
            }
            IntegrationOp::Probe { run, timeout_ms, cleanup_args, http, mcp, expect_json } => {
                let result = self.probe(&run, timeout_ms, &cleanup_args, http.as_ref(), mcp.as_ref(), &expect_json).await;
                if matches!(result, IntegrationResult::Probed { ok: true, .. }) {
                    wacli::signed_in(self, &run);
                }
                result
            }
            // A profile's pairing steps that change something (a link made,
            // a test, a revoke, a setup called off) run one at a time, from
            // any screen: a cancel never tears the helper down under a start.
            // The checklist (a poll) only reads, and never waits on them.
            IntegrationOp::ExtensionPairStart { pair, replace_browser_id, host_proof } => {
                if !self.on_host(host_proof.as_ref()) {
                    return refused(NOT_ON_HOST);
                }
                let _turn = self.profile_lock(&pair.run.integration_id, &pair.run.profile).lock_owned().await;
                self.pair_start(&pair, replace_browser_id.as_deref()).await
            }
            IntegrationOp::ExtensionPairPoll { pair } => IntegrationResult::PairStatus(self.pair_poll(&pair).await),
            IntegrationOp::ExtensionPairTest { pair, browser_id } => {
                let _turn = self.profile_lock(&pair.run.integration_id, &pair.run.profile).lock_owned().await;
                self.pair_test(&pair, browser_id.as_deref()).await
            }
            IntegrationOp::ExtensionPairRevoke { pair, browser_id } => {
                let _turn = self.profile_lock(&pair.run.integration_id, &pair.run.profile).lock_owned().await;
                self.pair_revoke(&pair, browser_id.as_deref()).await
            }
            IntegrationOp::ExtensionPairCancel { pair, remove_helper, stop_service } => {
                let _turn = self.profile_lock(&pair.run.integration_id, &pair.run.profile).lock_owned().await;
                self.pair_cancel(&pair, remove_helper, stop_service).await
            }
            IntegrationOp::ExtensionPairOpenStore { browser, url, host_proof } => {
                if !self.on_host(host_proof.as_ref()) {
                    return refused(NOT_ON_HOST);
                }
                self.open_store(&browser, &url).await
            }
            // An IAM Identity Center profile's sign-in and sign-out are the
            // node's own (`aws_sso`): no program runs for them, and a
            // one-shot sign-in, which could show no code in time, is refused.
            // Ahead of the generic arms, or the CLI's own `aws sso login` runs.
            IntegrationOp::OwnerStep { run, step: OwnerStep::Login, .. } if run.aws_sso.is_some() => refused("an IAM Identity Center sign-in runs as a live session: retry from Settings, Integrations"),
            IntegrationOp::OwnerStep { run, step: OwnerStep::Logout, .. } if run.aws_sso.is_some() => self.aws_sso_sign_out(&run).await,
            // A Telegram profile's likewise (`telegram_auth`).
            IntegrationOp::OwnerStep { run, step: OwnerStep::Login, .. } if run.telegram_auth.is_some() => refused("a Telegram sign-in runs as a live session: retry from Settings, Integrations"),
            IntegrationOp::OwnerStep { run, step: OwnerStep::Logout, .. } if run.telegram_auth.is_some() => self.telegram_sign_out(&run).await,
            // An OAuth device sign-in and its sign-out likewise.
            IntegrationOp::OwnerStep { run, step: OwnerStep::Logout, .. } if run.oauth_device.is_some() => self.oauth_device_sign_out(&run).await,
            IntegrationOp::OwnerStep { run, .. } if run.oauth_device.is_some() => refused("this sign-in runs as a live session: retry from Settings, Integrations"),
            // A sign-in's second step (`auth.login_complete_args`), given the
            // code its page showed. One at a time with whatever else changes
            // the profile: a removal waits for it, then wipes what it wrote.
            IntegrationOp::OwnerStep { run, step: OwnerStep::LoginComplete, timeout_ms, code } => {
                let Some(code) = code else { return refused("a sign-in's second step needs the code its page showed") };
                let wipes = local_import::wipes_of(self, &run.integration_id, &run.profile);
                let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
                // Removed while this waited: its folder is never made again.
                if local_import::wipes_of(self, &run.integration_id, &run.profile) != wipes {
                    return refused(owner_step::PROFILE_REMOVED);
                }
                self.owner_step_complete(&run, &code, timeout_ms).await
            }
            IntegrationOp::OwnerStep { code: Some(_), .. } => refused("only a sign-in's second step takes a code"),
            IntegrationOp::OwnerStep { run, step, timeout_ms, code: None } => {
                // Read before anything is waited for: a removal that ends
                // while the background sync makes way is seen too.
                let wipes = local_import::wipes_of(self, &run.integration_id, &run.profile);
                // Never beside a check of its MCP server, which could write
                // the sign-in back as it renews it. A sign-in, which can
                // wait minutes on its owner, holds no turn.
                let _turn = match step {
                    OwnerStep::Logout => Some(self.change_turn(&run.integration_id, &run.profile).await),
                    _ => None,
                };
                if _turn.is_some() && local_import::wipes_of(self, &run.integration_id, &run.profile) != wipes {
                    return refused(owner_step::PROFILE_REMOVED);
                }
                let mut change = None;
                if step != pill_proto::integrations_exec::OwnerStep::Probe {
                    wacli::disarm(self, &run.integration_id, &run.profile, true).await;
                    change = self.sign_change(&run.integration_id, &run.profile, step == OwnerStep::Logout).await;
                }
                let result = self.owner_step(&run, step, timeout_ms, wipes, _turn.is_some()).await;
                if let Some(change) = change {
                    change.finish().await;
                }
                if step == pill_proto::integrations_exec::OwnerStep::Probe && matches!(&result, IntegrationResult::Ran(out) if out.exit_code == Some(0) && wacli::says_authenticated(&out.stdout)) {
                    wacli::signed_in(self, &run);
                }
                result
            }
            // A live sign-in session (§15.3): started, read and called off
            // each as an order of its own, from the node's one store.
            IntegrationOp::OwnerStepStart { step: OwnerStep::LoginComplete, .. } => refused("a sign-in's second step runs once, with its code, never as a live session"),
            IntegrationOp::OwnerStepStart { session_id, run, step: OwnerStep::Login, timeout_ms, stdin_pipe: false } if run.aws_sso.is_some() => self.aws_sso_sign_in_start(&session_id, &run, timeout_ms).await,
            IntegrationOp::OwnerStepStart { run, step, .. } if run.aws_sso.is_some() => refused(&format!("an IAM Identity Center profile's live session signs in alone, never its {}", step.key())),
            IntegrationOp::OwnerStepStart { session_id, run, step: OwnerStep::Login, timeout_ms, stdin_pipe: false } if run.telegram_auth.is_some() => self.telegram_sign_in_start(&session_id, &run, timeout_ms).await,
            IntegrationOp::OwnerStepStart { run, step, .. } if run.telegram_auth.is_some() => refused(&format!("a Telegram profile's live session signs in alone, never its {}", step.key())),
            IntegrationOp::OwnerStepStart { session_id, run, step: OwnerStep::Login, timeout_ms, stdin_pipe: false } if run.oauth_device.is_some() => self.oauth_device_sign_in_start(&session_id, &run, timeout_ms).await,
            IntegrationOp::OwnerStepStart { run, step: OwnerStep::Login, stdin_pipe: true, .. } if run.oauth_device.is_some() => refused("an OAuth device sign-in is approved on its page: it takes no pasted code"),
            IntegrationOp::OwnerStepStart { run, step, .. } if run.oauth_device.is_some() => refused(&format!("an OAuth device sign-in's live session signs in alone, never its {}", step.key())),
            IntegrationOp::OwnerStepStart { session_id, run, step, timeout_ms, stdin_pipe } => {
                // Before the wait for the background sync, as above.
                let wipes = local_import::wipes_of(self, &run.integration_id, &run.profile);
                let mut change = None;
                if step != pill_proto::integrations_exec::OwnerStep::Probe {
                    wacli::disarm(self, &run.integration_id, &run.profile, true).await;
                    change = self.sign_change(&run.integration_id, &run.profile, step == OwnerStep::Logout).await;
                }
                self.owner_step_start(&session_id, &run, step, timeout_ms, stdin_pipe, wipes, change).await
            }
            IntegrationOp::OwnerStepPoll { session_id, after_seq, wait_ms } => owner_step::poll(&session_id, after_seq, wait_ms).await,
            IntegrationOp::OwnerStepCode { session_id, code } => owner_step::paste_code(&session_id, &code).await,
            IntegrationOp::OwnerStepCancel { session_id } => owner_step::cancel(&session_id).await,
            IntegrationOp::OwnerStepInput { session_id, kind, value } => owner_step::input(&session_id, kind, value),
            IntegrationOp::HostCheck { host_proof } => IntegrationResult::HostChecked { on_host: self.on_host(host_proof.as_ref()) },
            // macOS's own question, for the owner's press alone, and a pane
            // of its settings by the node's closed list ([`local_permission`]).
            IntegrationOp::LocalPermissionAsk { integration_id } => local_permission::ask(&integration_id).await,
            IntegrationOp::OpenPrivacyPane { pane } => local_permission::open_pane(pane).await,
            IntegrationOp::Install { install } => self.install(&install).await,
            IntegrationOp::ProfileSecretsStatus { integration_id, profile } => self.secrets_status(&integration_id, &profile).unwrap_or_else(|why| refused(&why)),
            // One profile's kept secrets and folder are changed by one order
            // at a time: two saves never lose one another's keys.
            IntegrationOp::ProfileSecretSet { integration_id, profile, secrets } => {
                let _turn = self.change_turn(&integration_id, &profile).await;
                self.secrets_set(&integration_id, &profile, &secrets).unwrap_or_else(|why| refused(&why))
            }
            IntegrationOp::ProfileSecretClear { integration_id, profile, keys } => {
                let _turn = self.change_turn(&integration_id, &profile).await;
                // A vault open for it is open no more ([`vault_lease`]).
                vault_lease::forget(self, &integration_id, &profile);
                self.secrets_clear(&integration_id, &profile, &keys).unwrap_or_else(|why| refused(&why))
            }
            // A built-in way's secret read on this machine from an app
            // signed in here (Flighty for macOS), read-only, and kept beside
            // the profile's other secrets: never in the answer ([`local_import`]).
            // Read off Tokio and bounded (macOS may hold it behind its
            // prompt), under no lock; the profile's lock is taken only to
            // keep what was read in time.
            IntegrationOp::ProfileSecretImport { integration_id, profile, source, env, pattern } => local_import::import(self, &integration_id, &profile, source, &env, pattern.as_deref()).await,
            IntegrationOp::ProfileWipe { integration_id, profile } => {
                let _turn = self.change_turn(&integration_id, &profile).await;
                // Held back first: a trigger's read or a run finishing
                // meanwhile never starts it again on the removed profile.
                wacli::disarm(self, &integration_id, &profile, true).await;
                // Nor does an MCP server of its write its sign-in back.
                let change = self.sign_change(&integration_id, &profile, true).await;
                // A one-click read under way for it keeps nothing ([`local_import`]).
                local_import::note_wipe(self, &integration_id, &profile);
                // A vault open for it is open no more ([`vault_lease`]).
                vault_lease::forget(self, &integration_id, &profile);
                // A sign-in under way for it is ended before its folder goes,
                // so none writes a login back there ([`owner_step`]).
                owner_step::end_removed(self, &integration_id, &profile).await;
                let result = self.profile_wipe(&integration_id, &profile).unwrap_or_else(|why| refused(&why));
                if let Some(change) = change {
                    change.finish().await;
                }
                result
            }
            // Taken by `take` before a runner is asked: never here.
            IntegrationOp::PurgeThreadSessions { .. } => refused("a retention purge is the node's own, not a runner's"),
            // A removed routine's trigger: its cursor and seen items go.
            IntegrationOp::TriggerStateClear { routine } => match crate::routines::integration_triggers::TriggerStore::open(&self.data).and_then(|store| store.clear_routine(&routine)) {
                Ok(removed) => IntegrationResult::TriggerStateCleared { removed },
                Err(why) => refused(&why),
            },
            // One of the owner's own plugin files, read for the hub: held to
            // its name, its folder and its size; never run, never kept.
            IntegrationOp::PluginCheck { file } => match plugin_check(&file, &plugin_home()) {
                Ok((manifest_json, canonical, icon_svg)) => IntegrationResult::PluginChecked { manifest_json, canonical_file: canonical.to_string_lossy().into_owned(), icon_svg },
                Err(why) => refused(&self.redact(&why)),
            },
            // An AppDrop build read or uploaded for the hub
            // (`integration_appdrop_publish`): held to the caller's folders,
            // run by the node's own driver with the pinned package, the
            // upload token on its stdin alone ([`appdrop`]).
            IntegrationOp::AppDropInspect { path, within } => appdrop::inspect(self, &path, &within).await,
            IntegrationOp::AppDropUpload { path, within, drop_id, endpoint, upload_token, expect_size } => appdrop::upload(self, &path, &within, &drop_id, endpoint, &upload_token, expect_size).await,
            IntegrationOp::ProfileGitToken { integration_id, profile, host } => self.profile_git_token(&integration_id, &profile, host.as_deref()).await,
            // A vault opened for one approved lease, one item read from it
            // and the vault locked again ([`vault_lease`]): the host's own
            // steps, its session in this process's memory alone.
            IntegrationOp::VaultUnlock { run, vault_kind, credential, ttl_secs, server } => vault_lease::unlock(self, &run, vault_kind, credential, ttl_secs, server.as_deref()).await,
            IntegrationOp::VaultFetchItem { run, vault_kind, item_name, item_ref } => vault_lease::fetch(self, &run, vault_kind, &item_name, item_ref.as_deref()).await,
            IntegrationOp::VaultLock { run, vault_kind } => vault_lease::lock(self, &run, vault_kind).await,
            IntegrationOp::Unknown => refused("this machine does not know that integration order: update its pill.dev"),
        }
    }

    /// An integration trigger's `stream`: its program started as any call
    /// from elsewhere is (prepared, checked against its blocked
    /// subcommands and flags, held in the OS's sandbox, its secrets in its
    /// environment alone), its own process group, its output read line by
    /// line by the caller and scrubbed with [`TriggerStream::scrub`] before
    /// a byte leaves this machine. Its run's folders go when it is dropped.
    #[cfg(all(test, unix))]
    pub(crate) fn spawn_stream(&self, run: &IntegrationRunSpec) -> Result<TriggerStream, String> {
        let prepared = self.prepare(run, &run.argv, false, true)?;
        Self::spawn_prepared_stream(prepared)
    }

    /// [`Runner::spawn_stream`], prepared off Tokio ([`Runner::prepare_async`]).
    pub(crate) async fn spawn_stream_async(&self, run: &IntegrationRunSpec) -> Result<TriggerStream, String> {
        let prepared = self.prepare_async(run, &run.argv, false, true).await?;
        Self::spawn_prepared_stream(prepared)
    }

    fn spawn_prepared_stream(prepared: Prepared) -> Result<TriggerStream, String> {
        let mut command = confined_command(&prepared, None)?;
        command.env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("{} could not start: {err}", prepared.program.display()))?;
        // Its proxy, once it runs: a proxy that cannot start drops (kills) it.
        if let Some(egress) = &prepared.egress {
            egress.started()?;
        }
        Ok(TriggerStream { child, prepared })
    }

    /// `text` with this machine's folders (the node's data, the person's
    /// home) put as `<pill data>` and `~`.
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        let data = std::fs::canonicalize(&self.data).unwrap_or_else(|_| self.data.clone());
        for (path, said) in [(data.to_string_lossy().into_owned(), "<pill data>"), (self.data.to_string_lossy().into_owned(), "<pill data>"), (crate::harness_tools::real_home().to_string_lossy().into_owned(), "~")] {
            if path.len() > 1 {
                out = out.replace(&path, said);
            }
        }
        out
    }

    /// Where a program is: the node's own install, else on its `PATH`,
    /// with links followed: what is checked is what runs. Only a runnable
    /// file, and never one that is, by its name or once links are
    /// followed, a shell, a launcher or an interpreter ([`never_program`]):
    /// an interpreter whose script its manifest pins is found by
    /// [`Self::find_interpreter`] alone.
    pub fn find(&self, program: &str) -> Result<Option<PathBuf>, String> {
        program_check(program)?;
        if never_program(program) {
            return Err(format!("{program} runs other programs or code: it is never run as an integration"));
        }
        let found = std::iter::once(self.bin())
            .chain(sidecar_dir(program))
            .chain(std::env::split_paths(&self.path).filter(|dir| dir.is_absolute()))
            .find_map(|dir| crate::setup::runnable_as(dir.join(program)));
        let Some(found) = found else { return Ok(None) };
        let real = std::fs::canonicalize(&found).map_err(|err| format!("{program}: {err}"))?;
        if real.file_name().is_some_and(|name| never_program(&name.to_string_lossy())) {
            return Err(format!("{program} is {}, which runs other programs or code: it is never run as an integration", real.display()));
        }
        check_apart(&found, &self.data.join(DIR).join(PROFILES))?;
        Ok(Some(real))
    }

    /// Where an interpreter is whose manifest pins the script or module it
    /// runs ([`interpreter_pinned`]: `node ./server.js`, `python3 -m
    /// tool`): on the `PATH` alone (none is ever installed in the node's
    /// own folder), with links followed. Refused, as [`Self::find`] refuses
    /// it, when nothing is pinned; and when the file it leads to is a
    /// shell, a launcher or another code runner ([`always_refused`]), an
    /// interpreter of another family (`deno` that is `node`: the pinned
    /// words would be another's), or lives in pill's integrations folder.
    pub fn find_interpreter(&self, program: &str, fixed_args: &[String]) -> Result<Option<PathBuf>, String> {
        program_check(program)?;
        if !interpreter_pinned(program, fixed_args) {
            return Err(format!("{program} runs other programs or code: it is never run as an integration"));
        }
        let found = std::env::split_paths(&self.path).filter(|dir| dir.is_absolute()).find_map(|dir| crate::setup::runnable_as(dir.join(program)));
        let Some(found) = found else { return Ok(None) };
        let real = std::fs::canonicalize(&found).map_err(|err| format!("{program}: {err}"))?;
        let real_name = real.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if always_refused(&real_name) {
            return Err(format!("{program} is {}, which runs other programs or code: it is never run as an integration", real.display()));
        }
        if is_interpreter(&real_name) && interpreter_family(&real_name) != interpreter_family(program) {
            return Err(format!("{program} is {}, another interpreter than the manifest names: it is never run as an integration", real.display()));
        }
        let integrations = self.data.join(DIR);
        let real_integrations = std::fs::canonicalize(&integrations).unwrap_or_else(|_| integrations.clone());
        if [&found, &real].iter().any(|path| path.starts_with(&integrations) || path.starts_with(&real_integrations)) {
            return Err(format!("{program} lives in pill's integrations folder: an interpreter is never run from there"));
        }
        check_apart(&found, &integrations.join(PROFILES))?;
        Ok(Some(real))
    }

    /// Where a run's program is: [`Self::find_interpreter`] for an
    /// interpreter (its manifest's `runtime.args` pinning its script or
    /// module, or it is refused), else [`Self::find`].
    ///
    /// A built-in's Java `-jar ./tool.jar` is there only with its JAR in
    /// Pill's installs ([`Self::pinned_jar`]): `java` on the `PATH` without
    /// it is not the integration installed, and a JAR that is no longer what
    /// it should be is said, never run. A plugin of the person's own is
    /// never read here: its package may sit behind a privacy prompt, and
    /// this runs on the order's own task (a probe, a pairing); its JAR is
    /// checked with its other pinned words in [`Self::prepare`], off Tokio,
    /// as a pinned `./script` is.
    ///
    /// What is missing is said for what it is ([`Located::Missing`]): the
    /// interpreter itself (`java`) whenever it is not on the `PATH`, for a
    /// built-in and a plugin of the person's own alike, its JAR installed
    /// or not; a built-in's JAR only once `java` is found.
    fn locate(&self, run: &IntegrationRunSpec) -> Result<Located, String> {
        if !is_interpreter(&run.program) {
            return Ok(match self.find(&run.program)? {
                Some(found) => Located::Found(found),
                None => Located::Missing(run.program.clone()),
            });
        }
        let Some(found) = self.find_interpreter(&run.program, &run.fixed_args)? else { return Ok(Located::Missing(run.program.clone())) };
        if pins_jar(run) && !in_a_package(run) && self.pinned_jar(run)?.is_none() {
            let jar = run.fixed_args.get(1).map_or(run.program.as_str(), |jar| jar.trim_start_matches("./"));
            return Ok(Located::Missing(jar.to_owned()));
        }
        Ok(Located::Found(found))
    }

    /// The version's folder of a uv install `program` (as [`Self::find`]
    /// gives it, links followed) lies in: `<installs>/<plugin>/<version>`
    /// when it sits under it and that folder keeps uv's tools
    /// ([`UV_TOOLS`]). `None` for any other program.
    fn uv_install_of(&self, program: &Path) -> Option<PathBuf> {
        let installs = std::fs::canonicalize(self.data.join(DIR).join(INSTALLS)).ok()?;
        let mut parts = program.strip_prefix(&installs).ok()?.components();
        let (plugin, version) = (parts.next()?, parts.next()?);
        parts.next()?;
        let version_dir = installs.join(plugin).join(version);
        std::fs::symlink_metadata(version_dir.join(UV_TOOLS)).ok()?;
        Some(version_dir)
    }

    /// What an interpreter's run starts with ([`Pinned`]), checked here
    /// whatever the hub said: for a `./script`, the interpreter's isolation
    /// flags ([`interpreter_isolation`]) and the script by its real path in
    /// the plugin's own package ([`Self::package_script`]); for Python's
    /// `-m module`, `-I -m module`. None for a program that is no
    /// interpreter; any other interpreter is refused.
    fn pinned_for(&self, run: &IntegrationRunSpec) -> Result<Pinned, String> {
        if !is_interpreter(&run.program) {
            return Ok(Pinned::default());
        }
        if !interpreter_pinned(&run.program, &run.fixed_args) {
            return Err(format!("{} runs other programs or code: it is never run as an integration", run.program));
        }
        let of_manifest = pinned_len(true, &run.fixed_args);
        let mut words = interpreter_isolation(&interpreter_family(&run.program), of_manifest);
        match of_manifest {
            1 => {
                let (package, script) = self.package_script(run)?;
                words.push(script.to_str().ok_or("the pinned script's path is not UTF-8")?.to_owned());
                Ok(Pinned { words, of_manifest, package: Some(package) })
            }
            2 if pins_jar(run) => {
                let Some((package, jar)) = self.pinned_jar(run)? else {
                    return Err(not_installed(run.fixed_args[1].trim_start_matches("./")));
                };
                words.push("-jar".to_owned());
                words.push(jar.to_str().ok_or("the pinned JAR's path is not UTF-8")?.to_owned());
                Ok(Pinned { words, of_manifest, package: Some(package) })
            }
            2 => {
                words.extend(run.fixed_args[..2].iter().cloned());
                Ok(Pinned { words, of_manifest, package: None })
            }
            _ => Err(format!("{} runs other programs or code: it is never run as an integration", run.program)),
        }
    }

    /// Java's pinned JAR (`-jar ./tool.jar`), checked again here whatever
    /// the hub said, as the folder a run held in the OS's sandbox reads and
    /// the JAR by its real path: or none while it is not installed.
    ///
    /// - A plugin of the person's own (`run.package_dir`): in its package,
    ///   as a pinned `./script` is ([`Self::package_file`]).
    /// - A built-in: the JAR its release put in Pill's installs, by its bare
    ///   file name in the node's own installs ([`Self::bin`], never a link
    ///   itself), whose real path is a regular file under
    ///   `<data>/integrations/installs/<plugin>/<version>/`: that version's
    ///   folder is the one read, never another install, a profile, the
    ///   working folder or anything outside Pill's installs.
    fn pinned_jar(&self, run: &IntegrationRunSpec) -> Result<Option<(PathBuf, PathBuf)>, String> {
        let jar = run.fixed_args.get(1).map(String::as_str).unwrap_or_default();
        if interpreter_family(&run.program) != "java" || !pill_proto::integrations_exec::pinned_jar_ok(jar) {
            return Err(format!("{} runs other programs or code: it is never run as an integration", run.program));
        }
        if in_a_package(run) {
            return self.package_file(run, jar).map(Some);
        }
        let Some(name) = jar.strip_prefix("./").filter(|name| !name.contains('/') && program_check(name).is_ok()) else {
            return Err(format!("the pinned JAR {jar:?} of a built-in is a bare file name in its install"));
        };
        let bin = self.bin();
        match std::fs::symlink_metadata(&bin) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Ok(_) => return Err("Pill's installs folder is not a folder of its own (a link or a file)".into()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(format!("Pill's installs folder cannot be read: {}", err.kind())),
        }
        let at = bin.join(name);
        if std::fs::symlink_metadata(&at).is_err() {
            return Ok(None);
        }
        // With no links (Windows, short of Developer Mode), Pill's install
        // points at its JAR in a small file of its own
        // ([`format_jar_pointer`]), read as a link is: to a regular `.jar`
        // file in one install's version folder, or not installed. A link
        // there is still followed below.
        #[cfg(not(unix))]
        if std::fs::symlink_metadata(&at).is_ok_and(|meta| !meta.file_type().is_symlink()) {
            return self.pinned_jar_from_pointer(&at, name);
        }
        let real = match std::fs::canonicalize(&at) {
            Ok(real) => real,
            // A link left to an install that is gone: not installed.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(format!("the pinned JAR {name} cannot be read: {}", err.kind())),
        };
        let installs = self.installs_real(name)?;
        let parts: Vec<&std::ffi::OsStr> = match real.strip_prefix(&installs) {
            Ok(rest) => rest.components().map(|part| part.as_os_str()).collect(),
            Err(_) => return Err(format!("the pinned JAR {name} is not in Pill's installs")),
        };
        // `<plugin>/<version>/...`, the JAR a file in that version's folder.
        let [plugin, version, _, ..] = parts.as_slice() else {
            return Err(format!("the pinned JAR {name} is not in an install's own folder"));
        };
        if !std::fs::metadata(&real).is_ok_and(|meta| meta.is_file()) || !real.file_name().and_then(|file| file.to_str()).is_some_and(is_jar) {
            return Err(format!("the pinned JAR {name} is not a regular .jar file"));
        }
        Ok(Some((installs.join(plugin).join(version), real)))
    }

    /// [`Self::pinned_jar`]'s JAR from the pointer file at `at` in Pill's
    /// installs ([`format_jar_pointer`]), where no link was made (Windows):
    /// none while nothing is there or no release was ever installed (no
    /// installs folder at all, as a link left dangling is not installed);
    /// refused when `at` is not a regular file, or the installs folder is a
    /// link, a file or cannot be read. Built on every platform so it is
    /// tested on each; run where links are not.
    #[cfg_attr(unix, allow(dead_code))]
    fn pinned_jar_from_pointer(&self, at: &Path, name: &str) -> Result<Option<(PathBuf, PathBuf)>, String> {
        match std::fs::symlink_metadata(at) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(format!("the pinned JAR {name} is not a regular .jar file")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(format!("the pinned JAR {name} cannot be read: {}", err.kind())),
        }
        if std::fs::symlink_metadata(self.data.join(DIR).join(INSTALLS)).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
            return Ok(None);
        }
        let installs = self.installs_real(name)?;
        match read_jar_pointer_file(at, name)? {
            Some(text) => resolve_jar_pointer(&installs, name, &text),
            None => Ok(None),
        }
    }

    /// The folder releases are installed in, by its real path: as `bin`
    /// is, never a link. `name`: the pinned JAR looked for, said when it
    /// cannot be read.
    fn installs_real(&self, name: &str) -> Result<PathBuf, String> {
        let installs_at = self.data.join(DIR).join(INSTALLS);
        match std::fs::symlink_metadata(&installs_at) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Ok(_) => return Err("the folder Pill installs releases in is not a folder of its own (a link or a file)".into()),
            Err(_) => return Err(format!("the pinned JAR {name} is not in Pill's installs")),
        }
        std::fs::canonicalize(&installs_at).map_err(|_| format!("the pinned JAR {name} is not in Pill's installs"))
    }

    /// A pinned `./script`'s package and the script in it, both by their
    /// real paths: `run.package_dir` an absolute folder that is its own
    /// real path (no link on the way), apart from pill's integrations
    /// folder and never the person's home, pill's data or a folder above
    /// either; holding a `pill-plugin.json` of its own (a regular file,
    /// never through a link) whose `id` is this integration's; the script
    /// a regular file whose real path stays inside it. Never the working
    /// or profile folder.
    fn package_script(&self, run: &IntegrationRunSpec) -> Result<(PathBuf, PathBuf), String> {
        self.package_file(run, run.fixed_args.first().map(String::as_str).unwrap_or_default())
    }

    /// [`Self::package_script`] for `script`, a `./path` the manifest pins
    /// (a `./script`, or Java's `-jar ./tool.jar`).
    fn package_file(&self, run: &IntegrationRunSpec, script: &str) -> Result<(PathBuf, PathBuf), String> {
        use pill_proto::integrations_exec::PLUGIN_FILE;
        use std::io::Read;
        let Some(named) = run.package_dir.as_deref().filter(|dir| !dir.trim().is_empty()) else {
            return Err(format!("the pinned script {script:?} needs its plugin's package folder: it is never looked for in the working or profile folder"));
        };
        let dir = Path::new(named);
        if !dir.is_absolute() || dir.components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::CurDir)) {
            return Err("the plugin's package folder is not an absolute path".into());
        }
        match std::fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Ok(_) => return Err("the plugin's package folder is not a folder of its own (a link or a file)".into()),
            Err(err) => return Err(format!("the plugin's package folder cannot be read: {}", err.kind())),
        }
        let package = std::fs::canonicalize(dir).map_err(|err| format!("the plugin's package folder cannot be read: {}", err.kind()))?;
        if package != dir {
            return Err("the plugin's package folder is not its own real path: a folder on the way to it is a link".into());
        }
        // Its folder is read by a run held in the OS's sandbox: never one
        // holding pill's own files or the person's whole home, nor inside
        // what the runs write.
        let integrations = self.data.join(DIR);
        let mut kept: Vec<PathBuf> = both_names(std::slice::from_ref(&integrations));
        if package.parent().is_none() || kept.iter().any(|own| own.starts_with(&package) || package.starts_with(own)) {
            return Err("the plugin's package folder overlaps pill's integrations folder: a package is kept apart from installs, profiles and runs".into());
        }
        kept = both_names(&[self.data.clone(), crate::harness_tools::real_home()]);
        if kept.iter().filter(|own| own.parent().is_some()).any(|own| own.starts_with(&package)) {
            return Err("the plugin's package folder holds pill's data or the whole home folder: give the plugin a folder of its own".into());
        }
        let manifest = package.join(PLUGIN_FILE);
        let opened = open_plugin_file(&manifest).map_err(|_| format!("the plugin's package folder has no {PLUGIN_FILE} of its own"))?;
        if !opened.metadata().is_ok_and(|meta| meta.is_file()) {
            return Err(format!("the plugin's {PLUGIN_FILE} is not a regular file"));
        }
        let mut bytes = Vec::new();
        opened.take(PACKAGE_MANIFEST_MOST + 1).read_to_end(&mut bytes).map_err(|err| format!("the plugin's {PLUGIN_FILE} cannot be read: {}", err.kind()))?;
        if bytes.len() as u64 > PACKAGE_MANIFEST_MOST {
            return Err(format!("the plugin's {PLUGIN_FILE} is too big"));
        }
        let id = serde_json::from_slice::<Value>(&bytes).ok().and_then(|said| said.get("id").and_then(Value::as_str).map(str::to_owned));
        if id.as_deref() != Some(run.integration_id.as_str()) {
            return Err(format!("the plugin's package folder holds another plugin's {PLUGIN_FILE}, not {}'s", run.integration_id));
        }
        let Some(relative) = script.strip_prefix("./").filter(|_| pill_proto::integrations_exec::in_package(script)) else {
            return Err(format!("the pinned script {script:?} is not ./path inside the package"));
        };
        let real = std::fs::canonicalize(package.join(relative)).map_err(|err| format!("the pinned script {script:?} cannot be read: {}", err.kind()))?;
        if !real.starts_with(&package) {
            return Err(format!("the pinned script {script:?} is a link out of the package"));
        }
        if !std::fs::metadata(&real).is_ok_and(|meta| meta.is_file()) {
            return Err(format!("the pinned script {script:?} is not a regular file"));
        }
        Ok((package, real))
    }

    /// Whether `proof` is this machine's own host proof, compared in
    /// constant time. No proof, no file, or one that cannot be read: no.
    pub fn on_host(&self, proof: Option<&HostProof>) -> bool {
        let Some(proof) = proof.map(|p| p.0.trim()).filter(|p| !p.is_empty()) else { return false };
        let Ok(kept) = read_host_proof(&self.data) else { return false };
        constant_time_eq(kept.as_bytes(), proof.as_bytes())
    }

    /// Everything a run needs, checked, its folders made: or why not.
    /// `owner_step`: a step of the host's own setup the owner asked for on
    /// this machine (an extension's pairing, revoking or live test, a
    /// profile's check), held to none of the agents' blocked subcommands or
    /// flags (a manifest rightly blocks `daemon pair` for agents).
    /// `require_secrets`: refused, before anything is spawned, when a secret
    /// the profile's way in requires is not kept ([`check_required_secrets`]).
    /// [`Runner::prepare`] off Tokio, waited on at most [`PREPARE_WAIT`]
    /// ([`crate::fs_probe`]): what it reads of the disk (programs found on
    /// `PATH`, links resolved, scripts' first lines) may be held by macOS
    /// behind a privacy prompt, and never holds a worker of the node's.
    async fn prepare_async(&self, run: &IntegrationRunSpec, argv: &[String], owner_step: bool, require_secrets: bool) -> Result<Prepared, String> {
        let (runner, spec, words) = (self.clone(), run.clone(), argv.to_vec());
        let key = PathBuf::from(format!("integration-prepare/{}", run.integration_id));
        match crate::fs_probe::probe_bounded_async(&key, PREPARE_WAIT, move || runner.prepare(&spec, &words, owner_step, require_secrets)).await {
            Ok(prepared) => prepared,
            Err(failed) => Err(format!("{} was not run: {}", run.integration_id, prepare_failed(&failed, PREPARE_WAIT))),
        }
    }

    fn prepare(&self, run: &IntegrationRunSpec, argv: &[String], owner_step: bool, require_secrets: bool) -> Result<Prepared, String> {
        check_argv(argv)?;
        // Its helper programs, checked again here whoever sent them: one
        // that is not a bare helper's name refuses the run.
        for helper in &run.exec_helpers {
            pill_proto::integrations_exec::exec_helper_check(helper)?;
        }
        // Found with links followed, and kept apart from the profiles (the
        // plugin runner's `check_profiles_apart`): what one run writes never
        // lands beside what runs next.
        let program = match self.locate(run)? {
            Located::Found(program) => program,
            Located::Missing(what) => return Err(not_installed(&what)),
        };
        // An interpreter's pinned words (its isolation flags, then its
        // script by its real path in its package, or `-I -m module`),
        // checked here whatever the hub said: first, ahead of the profile's
        // flag, and never read as a subcommand.
        let pinned = self.pinned_for(run)?;
        let proxied = run.proxied && !owner_step;
        let dir = self.profile_dir(&run.integration_id, &run.profile)?;
        let dir_text = dir.to_str().ok_or("the profile's folder is not UTF-8")?.to_owned();
        let shared = self.shared_dir(&run.integration_id)?;
        let shared_text = shared.to_str().ok_or("the integration's shared folder is not UTF-8")?.to_owned();
        let prefix: Vec<String> = pinned.words.iter().cloned().chain(run.prefix_args.iter().map(|word| with_dirs(word, &dir_text, &shared_text))).collect();
        let manifest_args = &run.fixed_args[pinned.of_manifest..];
        if !owner_step {
            if let Some(prefix) = blocked_prefix(&run.blocked_subcommands, &prefix, manifest_args, argv) {
                return Err(blocked_subcommand_reason(prefix, "this integration", starts_with_flag(argv)));
            }
            if let Some(rule) = blocked_flag(&run.blocked_flags, &prefix, manifest_args, argv) {
                return Err(blocked_flag_reason(rule, "this integration"));
            }
            // A blocked flag by another spelling (`--allowNet` for
            // `--allow-net`, `--L` for `-L`), where the run says so: the
            // plugin runner's and the hub's one rule, held here whoever
            // sent the run, on this machine's own calls and proxied ones.
            if run.normalize_blocked_flags && let Some(rule) = normalized_blocked_flag(&run.blocked_flags, &prefix, manifest_args, argv) {
                return Err(blocked_flag_reason(rule, "this integration"));
            }
            if let Some((prefix, _)) = blocked_arg_prefix(&run.blocked_arg_prefixes, argv) {
                return Err(blocked_arg_prefix_reason(prefix, "This integration"));
            }
            if let Some((sub, _)) = blocked_arg_substring(&run.blocked_arg_substrings, argv) {
                return Err(blocked_arg_substring_reason(sub, "This integration"));
            }
            if let Some(hit) = blocked_flag_value_suffix(&run.blocked_flag_value_suffixes, argv) {
                return Err(blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, "This integration"));
            }
            if run.block_dotted_flags && dotted_flag(argv).is_some() {
                return Err(dotted_flag_reason("This integration"));
            }
        }
        // A run's secret config file (`profiles.secret_config_file`),
        // checked again whoever sent it before a byte of it is written: its
        // own shape, and on an agent's call its flag, which no caller
        // passes however it spells it (the manifest's blocked flags or not).
        if let Some(config) = &run.secret_config_file {
            secret_config_spec_check(config, &run.secret_envs, &run.file_secret_envs)?;
            if !owner_step && let Some(rule) = secret_config_flag_override(config, &prefix, &run.fixed_args, argv) {
                return Err(blocked_flag_reason(&rule, "this integration"));
            }
            if !owner_step && run.normalize_blocked_flags && let Some(rule) = secret_config_flag_override_normalized(config, &prefix, &run.fixed_args, argv) {
                return Err(blocked_flag_reason(&rule, "this integration"));
            }
            // Nor the words the hub sent with it, whoever sent them: the
            // profile's flags, the manifest's own arguments and a bound
            // argument never name the file's flag (the tool would keep the
            // last one it is given), any run, the owner's own included. An
            // owner's step's words are the manifest's too (`test_args`,
            // `login_args`), read apart from the others: after a bound flag
            // with no value beside it, the first would read as its value.
            // Each by another spelling too, where the run folds its flags.
            let passes = |fixed: &[String], manifest: &[String], words: &[String]| {
                secret_config_flag_override(config, fixed, manifest, words).is_some() || (run.normalize_blocked_flags && secret_config_flag_override_normalized(config, fixed, manifest, words).is_some())
            };
            let sent: Vec<String> = prefix.iter().chain(&run.fixed_args).chain(run.arg_bindings.iter().map(|binding| &binding.flag)).cloned().collect();
            if passes(&[], &[], &sent) || (owner_step && passes(&prefix, &run.fixed_args, argv)) {
                return Err(format!("this integration's own arguments pass `{}`, the flag its config file is given with", config.flag.trim_end_matches('=')));
            }
        }
        let link = match run.pair_link_regex.as_deref() {
            Some(pattern) => Some(link_pattern(Some(pattern))?),
            None => None,
        };
        let redact = Redact::of(run.output_redaction.as_ref())?;
        // A caller elsewhere works on what it passes, never on this
        // machine's files (a bare `$HOME` or a coder path neither, where
        // its manifest says so; a drive-relative `C:x` on Windows alone).
        // A `non_path_flags` value (`gh`'s `--jq` filter) and a
        // `non_path_positionals` word (`gh search code /tx/info`) are read
        // with fewer heuristics; with none (an older hub), every word is held to
        // the full check.
        let opts = EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::of_run(run) };
        if proxied && let Some(word) = proxied_escaping_word_with(argv, opts, &run.non_path_flags, &run.non_path_positionals) {
            return Err(escape_reason(word));
        }
        // The folders, private, parents first.
        let root = self.data.join(DIR);
        let integration_dir = dir.parent().map(Path::to_path_buf).ok_or("the profile's folder has no integration folder")?;
        let mut dirs = vec![root.clone(), root.join(PROFILES), integration_dir, dir.clone()];
        dirs.extend(ISOLATED_ENV.iter().map(|(_, sub)| dir.join(sub)));
        dirs.push(dir.join(ISOLATED_HOME.1));
        // The shared folder, only for a run whose profile names it.
        let names_shared = run.prefix_args.iter().chain(run.profile_env.values()).any(|word| word.contains(pill_proto::integrations_exec::SHARED_DIR));
        if names_shared {
            dirs.extend(shared.parent().map(Path::to_path_buf));
            dirs.push(shared.clone());
        }
        for folder in &dirs {
            private_dir(folder)?;
        }

        let mut env = passthrough_env(&self.path, |name| std::env::var(name).ok());
        // Empty host variables are dropped above; a manifest's `""` here is kept on purpose (an
        // opt-out such as `*PAGER=`): a proxied caller's word naming one where the program
        // expands its arguments is refused below ([`proxied_empty_env_ref`]).
        for (name, value) in &run.env_defaults {
            // A baseline switch only as surely on as the baseline's own
            // (`DISABLE_TELEMETRY=true`); nothing else the isolation holds.
            let baseline = TELEMETRY_BASELINE.iter().any(|(forced, _)| *forced == name.as_str());
            if !env_name_ok(name) || (env_reserved(name) && !(baseline && baseline_equivalent(value))) {
                return Err(format!("{name} may not be set by an integration"));
            }
            env.insert(name.clone(), value.clone());
        }
        for (name, value) in TELEMETRY_BASELINE {
            if !env.get(*name).is_some_and(|said| baseline_equivalent(said)) {
                env.insert((*name).to_owned(), (*value).to_owned());
            }
        }
        for (name, sub) in ISOLATED_ENV {
            env.insert((*name).to_owned(), dir.join(sub).to_string_lossy().into_owned());
        }
        // Git's global config is the profile's own (`#11803`), `HOME` or
        // not: a tool's `git` never reads or writes the person's. Its folder
        // (`config`) is made above; the file is git's, held to what a
        // `profiles.file_envs` file is.
        let gitconfig = dir.join(GIT_CONFIG_GLOBAL.1);
        check_profile_leaf_file(&gitconfig, "the profile's Git config")?;
        env.insert(GIT_CONFIG_GLOBAL.0.to_owned(), gitconfig.to_string_lossy().into_owned());
        // `HOME`: the profile's own on Linux; on macOS the person's
        // (`rules` §3: `~/Library`, the login Keychain), unless its manifest
        // asks for the profile's own there too (`profiles.isolate_home`).
        if let Some(home) = home_of(isolates_home(), run, &dir, std::env::var(ISOLATED_HOME.0).ok()) {
            env.insert(ISOLATED_HOME.0.to_owned(), home);
        }
        // More folders of the profile's own (`profiles.extra_dir_envs`),
        // each made `0700` with its parents.
        for (name, sub) in &run.profile_dirs {
            if !env_name_ok(name) || env_reserved(name) || run.profile_env.contains_key(name) || run.secret_envs.contains(name) {
                return Err(format!("{name} may not be pointed at a folder"));
            }
            profile_subdir_check(sub)?;
            let made = private_dirs_under(&dir, sub)?;
            env.insert(name.clone(), made.to_string_lossy().into_owned());
        }
        // Files of the profile's own (`profiles.file_envs`): their folders
        // made `0700` (never through a link), the file left to the program.
        // One that is a link, a folder, a special file or a hard link is
        // refused ([`check_profile_leaf_file`]), never followed or
        // replaced; none is ever made, empty or otherwise.
        let mut leaves: Vec<(&String, PathBuf)> = Vec::with_capacity(run.profile_files.len());
        for (name, rel) in &run.profile_files {
            if !env_name_ok(name) || env_reserved(name) || run.profile_env.contains_key(name) || run.profile_dirs.contains_key(name) || run.secret_envs.contains(name) {
                return Err(format!("{name} may not be pointed at a file"));
            }
            profile_file_check(rel)?;
            let file = match rel.rsplit_once('/') {
                Some((folders, leaf)) => private_dirs_under(&dir, folders)?.join(leaf),
                None => dir.join(rel),
            };
            check_profile_leaf_file(&file, &format!("the profile's file for {name}"))?;
            env.insert(name.clone(), file.to_string_lossy().into_owned());
            leaves.push((name, file));
        }
        for (name, value) in &run.profile_env {
            if !env_name_ok(name) || env_reserved(name) || run.profile_dirs.contains_key(name) {
                return Err(format!("{name} may not be set for a profile"));
            }
            env.insert(name.clone(), with_dirs(value, &dir_text, &shared_text));
        }
        // On a call from elsewhere, Python never puts the run's working
        // folder (or `-c`'s, `-m`'s current one) first on `sys.path`
        // (`PYTHONSAFEPATH`, Python 3.11+): a `yaml.py` a caller downloads
        // there is never imported by `python -m azure.cli` on `-o yaml`.
        // Every such call but a custom plugin's own `python3 ./script.py`,
        // whose script's folder is its immutable package (never the
        // working folder) and whose sibling modules it imports from there.
        // A uv tool installed on an older Python, which ignores it, is
        // never called from elsewhere until installed again. Reserved
        // (`DANGEROUS_ENV`): no manifest, profile or secret sets or clears
        // it.
        if proxied && safe_python_path(run, &pinned) {
            if let Some(version_dir) = self.uv_install_of(&program) {
                check_uv_python_floor(&version_dir).map_err(|why| format!("{} cannot be called from another machine or a sandbox: {why}", run.program))?;
            }
            env.insert(PYTHON_SAFE_PATH.0.to_owned(), PYTHON_SAFE_PATH.1.to_owned());
        }
        // A held Telegram run is told to go through its proxy
        // ([`crate::integration_egress::telegram_proxy_env`]), which its
        // server can only with the package installed beside it.
        if proxied
            && !run.allowed_cidrs.is_empty()
            && crate::integration_egress::is_telegram(&run.integration_id, &run.program)
            && let Some(version_dir) = self.uv_install_of(&program)
        {
            check_uv_telegram_proxy_dep(&version_dir)?;
        }
        vault_lease::trust_the_hosts_roots(run, &mut env);
        // Its seed files, before the program first runs: non-secret, inside
        // the profile's folder alone, never through a link.
        seed_profile(&dir, &run.seed_files, &dir_text)?;
        // Again, last before the program starts: a folder made above (an
        // `extra_dir_envs` folder, another file's folders or a seed's) may
        // now stand where the Git config or a profile's file goes.
        check_profile_leaf_file(&gitconfig, "the profile's Git config")?;
        for (name, file) in &leaves {
            check_profile_leaf_file(file, &format!("the profile's file for {name}"))?;
        }
        // Every value the profile keeps is scrubbed from what comes back;
        // only the variables the manifest names reach the program.
        let kept = read_secrets(&self.secrets_file(&run.integration_id, &run.profile)?)?;
        let mut secrets: Vec<String> = kept.values().cloned().collect();
        // An IAM Identity Center session's own tokens and client secret,
        // scrubbed on their own too, whatever way the profile signs in now.
        if let Some(session) = kept.get(aws_sso::SESSION_KEY) {
            secrets.extend(aws_sso::secret_parts(session));
        }
        // Its minted credentials are what it runs with, never a stale
        // static key's: a run with none was never readied for
        // ([`Runner::aws_sso_ready`]), and is refused.
        if run.aws_sso.is_some() && !pill_proto::integrations_exec::AWS_SSO_CREDENTIAL_ENVS.iter().all(|var| kept.get(*var).is_some_and(|value| !value.is_empty())) {
            return Err(aws_sso::EXPIRED.into());
        }
        let mut as_files: Vec<(String, String)> = Vec::new();
        // The secrets the run's config file holds reach the program there
        // alone, never in its environment too.
        let config_secret_envs: Vec<&str> = run.secret_config_file.as_ref().map(|config| config.secret_envs().collect()).unwrap_or_default();
        for name in run.file_secret_envs.iter().chain(&run.required_secret_envs) {
            if !run.secret_envs.contains(name) {
                return Err(format!("{name} is not one of the profile's secrets"));
            }
        }
        // A program missing a secret its way in requires never runs as
        // nobody, or as whoever the host's own files sign in (`~/.netrc`).
        if require_secrets {
            check_required_secrets(run, &kept)?;
        }
        for name in &run.secret_envs {
            // An IAM Identity Center session reaches every role its person
            // has, not the profile's one: it never leaves this machine's
            // file, for any program.
            if !env_name_ok(name) || env_reserved(name) || name == aws_sso::SESSION_KEY || run.profile_env.contains_key(name) || run.profile_dirs.contains_key(name) {
                return Err(format!("{name} cannot carry a secret"));
            }
            if let Some(value) = kept.get(name) {
                if run.file_secret_envs.contains(name) {
                    as_files.push((name.clone(), value.clone()));
                } else if config_secret_envs.contains(&name.as_str()) {
                    // Its own fields and key lines are scrubbed too, and the
                    // value as the file writes it (`\"`, `\n`): a tool that
                    // prints its config prints nothing kept.
                    secrets.extend(pill_proto::integrations_exec::secret_parts(value));
                    if let Some(config) = &run.secret_config_file {
                        let escaped = pill_proto::integrations_exec::secret_config_escaped(config.format, value);
                        if escaped != *value {
                            secrets.push(escaped);
                        }
                    }
                } else {
                    env.insert(name.clone(), value.clone());
                }
            }
        }
        // Pill's own Telegram app, for a profile signed in with it: in this
        // run's environment alone, over anything there under its names, its
        // hash scrubbed as a kept secret is.
        if let Some(app) = telegram_auth::lent_app(run)? {
            secrets.push(app.lend(&mut env));
        }
        // GitHub CLI's own sign-in, from the profile's `hosts.yml`
        // (`--insecure-storage`), handed to it as `GH_TOKEN`: on macOS gh
        // reads the login Keychain's item for the same login ahead of the
        // file, so a stale or another profile's token there would answer
        // for this one (`#45188`). Only where its config folder is the
        // profile's own folder itself (a folder below it may be a link to
        // another profile's). The file is held to what the Git config is on
        // every run, a sign-in's and a sign-out's too (gh writes it then,
        // through a link or a hard link if one stood there). It is read
        // only on a run that uses the profile's way in (an agent's call, a
        // check, an MCP server), never a sign-in or sign-out (gh refuses
        // `auth login` with `GH_TOKEN` set); never over a token the profile
        // keeps itself (an empty one is none); scrubbed from what comes back
        // and refused in an argument like any kept secret.
        let gh_hosts = if run.program == GH_PROGRAM { env.get(GH_CONFIG_DIR_ENV).filter(|config| Path::new(config) == dir).map(|config| Path::new(config).join(GH_HOSTS_FILE)) } else { None };
        if let Some(hosts) = gh_hosts {
            check_profile_leaf_file(&hosts, GH_HOSTS_WHAT)?;
            if require_secrets
                && !GH_TOKEN_ENVS.iter().any(|name| env.get(*name).is_some_and(|value| !value.is_empty()))
                && let Some(token) = gh_profile_token(&hosts)?
            {
                env.insert(GH_TOKEN_ENVS[0].to_owned(), token.clone());
                secrets.push(token);
            }
        }
        if argv.iter().any(|arg| secrets.iter().filter(|s| s.len() >= MIN_SECRET_LEN).any(|secret| arg.contains(secret.as_str()))) {
            return Err("an argument holds one of the profile's secrets: secrets reach the program in its environment alone".into());
        }
        // A caller elsewhere never names a variable this run sets empty
        // where its program expands its arguments (`#44663`:
        // `.$FOO_PAGER./etc/passwd` is `../etc/passwd` to Himalaya): read
        // on the run's own environment, every layer set, its kept secrets'
        // values included, before anything is written for it. Only the
        // caller's words: never the profile's flag or the manifest's own.
        if proxied && run.block_bare_env_vars && let Some((var, _)) = proxied_empty_env_ref(argv, empty_env_names(&env)) {
            return Err(empty_env_ref_reason(var));
        }
        // A secret kept as a file goes to the program as a path to a file
        // made for this run alone, never the profile's own folder.
        // A file secret's own fields and key lines are scrubbed too: a tool
        // that prints its `private_key` alone prints nothing kept.
        for (_, value) in &as_files {
            secrets.extend(pill_proto::integrations_exec::secret_parts(value));
        }
        // The run's secret config file is always written where the
        // manifest names one, every secret still unset left out (`{}` for
        // none yet): the tool is always pointed at it, never left to find
        // its owner's own config (`~/.cntb.yaml`).
        let config_text = match &run.secret_config_file {
            Some(config) => {
                let mut values = BTreeMap::new();
                for (key, value) in &config.entries {
                    match value {
                        SecretConfigValue::SecretEnv(var) => {
                            if let Some(kept) = kept.get(var).filter(|kept| !kept.is_empty()) {
                                values.insert(key.clone(), kept.clone());
                            }
                        }
                        SecretConfigValue::Literal(text) => {
                            values.insert(key.clone(), text.clone());
                        }
                    }
                }
                Some((config, render_secret_config(config.format, &values)?))
            }
            None => None,
        };
        let mut config_words = Vec::new();
        let secret_files = if as_files.is_empty() && config_text.is_none() {
            None
        } else {
            private_dir(&root.join(RUNS))?;
            let (mut files, paths) = SecretFiles::make(&root.join(RUNS), &as_files)?;
            for (name, path) in paths {
                env.insert(name, path.to_string_lossy().into_owned());
            }
            if let Some((config, text)) = &config_text {
                let path = files.write(&config.file_name(), text.as_bytes())?;
                config_words = config.flag_words(path.to_str().ok_or("the run's config file's path is not UTF-8")?);
            }
            Some(files)
        };
        // The profile's own bound arguments (`profiles.arg_bindings`: the
        // browser this profile is paired with), on an agent's call alone: a
        // host's setup step runs the manifest's own words.
        let caller = if owner_step { argv.to_vec() } else { bind_args(&run.arg_bindings, &prefix, manifest_args, argv)? };
        let mut args = prefix;
        args.extend(config_words);
        args.extend(manifest_args.iter().cloned());
        args.extend(caller);
        // Every run's own empty folder, made for it alone and its working
        // folder: a call from here as much as one from elsewhere. The profile's
        // `home` is its `HOME` and nothing more: a call from elsewhere may
        // write there, so nothing it leaves (`bunfig.toml`, an rc file)
        // is ever the folder a later unconfined run starts in. Made after
        // the secret and config checks, so a run they refuse leaves nothing
        // behind; one refused later drops it, and with it the folder.
        let scratch = {
            private_dir(&root.join(RUNS))?;
            let folder = root.join(RUNS).join(uuid::Uuid::new_v4().simple().to_string());
            std::fs::create_dir(&folder).map_err(|err| format!("a folder for the run could not be made: {err}"))?;
            let scratch = Scratch(folder);
            private_dir(&scratch.0)?;
            scratch
        };
        let cwd = scratch.0.clone();
        // Git looks for a repository in the run's folder alone, never one
        // above it, nor above pill's data from a folder below it (the
        // profile's `home`) ([`git_ceiling`]): local runs and calls from
        // elsewhere. Git resolves each entry's links itself, so each is
        // looked up in the OS's sandbox: both are folders above the run's
        // own, which Seatbelt lets it `lstat` (`file-read-metadata`,
        // [`seatbelt_profile`]) and Landlock never restricts.
        // None at all (pill's data relative, nothing else said) sets none,
        // never an empty variable.
        match git_ceiling(&[&root.join(RUNS), &self.data], env.get(GIT_CEILING_DIRECTORIES).map(String::as_str)) {
            ceiling if ceiling.is_empty() => env.remove(GIT_CEILING_DIRECTORIES),
            ceiling => env.insert(GIT_CEILING_DIRECTORIES.to_owned(), ceiling),
        };
        // A call from elsewhere reaches only the hosts and address ranges it
        // names, through a proxy of its own (none for one that names
        // neither, whose every connection is refused): set after every other
        // variable, never overridden (`env_reserved` holds the hub's to none
        // of them).
        let egress = if proxied { Some(crate::integration_egress::Egress::plan(&run.allowed_hosts, &run.allowed_cidrs, &run.egress_ports, &self.data)?) } else { None };
        if let Some(egress) = &egress {
            crate::integration_egress::set_proxy_env(&mut env, egress, &run.integration_id, &run.program);
        }
        // AppDrop's CLI is never pointed at another server, handed a key or
        // bound to a conversation by anything a run carries
        // ([`appdrop::strip_env`]).
        appdrop::strip_env(&run.integration_id, &mut env);
        // Nothing set after the check above sets a variable empty.
        if proxied && run.block_bare_env_vars {
            debug_assert!(proxied_empty_env_ref(argv, empty_env_names(&env)).is_none(), "a variable was set empty after the empty-variable check");
        }
        // What its program's and its helpers' `#!` lines run, for the
        // ImageMagick check below.
        let (mut program_chain, mut helper_chains) = (Vec::new(), Vec::new());
        // A call from elsewhere runs in the OS's own sandbox too: it writes
        // only its run's folder and its profile's, and reads none of pill's
        // other files or the person's private ones.
        let mut confine = if proxied {
            let mut write = vec![scratch.0.clone(), dir.clone()];
            if names_shared {
                write.push(shared.clone());
            }
            // Never a folder that holds pill's own files or the person's
            // home: a program in `<data>/integrations/bin` reads its
            // folder, never the profiles beside it.
            // The person's home as the OS names it: `HOME`, and on Windows
            // (which sets no `HOME`) `USERPROFILE` too.
            let homes = confine_homes(std::env::var_os(ISOLATED_HOME.0), std::env::var_os("USERPROFILE"), cfg!(windows));
            let home = homes.first().cloned();
            let guarded: Vec<PathBuf> = both_names(&[root.join(PROFILES), root.join(RUNS), root.join(HOST_PROOF), root.join(SECRETS)].into_iter().chain(homes.iter().cloned()).collect::<Vec<_>>());
            // Its manifest's helper programs (`runtime.exec_helpers`),
            // checked again and found here as its program is: or none
            // of it runs.
            // Never from pill's own profiles, runs or secrets; a helper
            // installed in the person's home (`~/.nvm`) is found as a
            // program there is.
            let own = both_names(&[root.join(PROFILES), root.join(RUNS), root.join(HOST_PROOF), root.join(SECRETS)]);
            let helpers = crate::integration_egress::helpers_found(&run.exec_helpers, &self.bin(), &self.path, &write, &own)?;
            let mut read: Vec<PathBuf> = std::iter::once(&program)
                .chain(&helpers)
                .flat_map(|file| program_roots(file, &self.path, &homes))
                .filter(|dir| !guarded.iter().any(|kept| folded(kept).starts_with(folded(dir))))
                .fold(Vec::new(), |mut read, dir| {
                    if !read.contains(&dir) {
                        read.push(dir);
                    }
                    read
                });
            read.extend(secret_files.as_ref().map(|files| files.dir.clone()));
            // An interpreter's pinned script's package: read, never
            // written (kept apart from every folder it writes).
            if let Some(package) = &pinned.package {
                if write.iter().any(|dir| dir.starts_with(package) || package.starts_with(dir)) {
                    return Err("the plugin's package folder overlaps a folder its run writes".into());
                }
                if !read.contains(package) {
                    read.push(package.clone());
                }
            }
            for name in ["SSL_CERT_FILE", "SSL_CERT_DIR"] {
                read.extend(env.get(name).map(PathBuf::from).filter(|path| path.is_absolute()));
            }
            // macOS reads everything not denied: the person's home,
            // other volumes, every temporary folder and pill's own data
            // are denied, and only the run's own folders read again.
            let mut private: Vec<PathBuf> = home.clone().into_iter().chain(["/Volumes", "/private/tmp", "/private/var/folders", "/Library/Keychains"].map(PathBuf::from)).chain([self.data.clone()]).collect();
            if let Some(tmp) = std::env::var_os("TMPDIR").map(PathBuf::from).and_then(|tmp| std::fs::canonicalize(tmp).ok()).and_then(|tmp| tmp.parent().map(Path::to_path_buf))
                && tmp.parent().is_some()
                && !private.iter().any(|denied| tmp.starts_with(denied))
            {
                private.push(tmp);
            }
            // Only its own program, its interpreter and its package run:
            // never a shared `bin`, a folder it writes or a temporary one.
            let exec = crate::integration_egress::exec_allow(&program, &helpers, &self.path, &self.data, home.as_deref(), &write);
            (program_chain, helper_chains) = (exec.program_chain, exec.helper_chains);
            let no_read = crate::integration_egress::shared_bin_dirs(&self.data, &self.path, home.as_deref());
            Some(Confine { write, read, private, exec_files: exec.files, exec_dirs: exec.dirs, no_read, proxy_port: egress.as_ref().and_then(crate::integration_egress::Egress::port), install: self.data.clone() })
        } else {
            None
        };
        // A call from elsewhere to ImageMagick reads the node's own strict
        // `policy.xml` ([`imagemagick_policy`]): `MAGICK_CONFIGURE_PATH` at
        // its folder alone, read in its sandbox and never written. So does
        // one whose `#!` line or helper program is ImageMagick. Fails
        // closed.
        let programs = imagemagick_policy::Programs { program: &program, chain: &program_chain, helpers: &helper_chains };
        imagemagick_policy::hold(&self.data, run, programs, proxied, &mut env, confine.as_mut())?;
        // Uber's CLI on macOS starts as its own Node with the node's
        // Keychain guard imported first ([`uber_guard`]): never through
        // `NODE_OPTIONS`, and never for another program. Fails closed.
        let (program, args) = if uber_guard::applies(run) {
            let guard = uber_guard::materialize(&self.data)?;
            if let Some(confine) = confine.as_mut()
                && let Some(folder) = guard.parent()
                && !confine.read.iter().any(|read| read == folder)
            {
                confine.read.push(folder.to_path_buf());
            }
            uber_guard::wrap(&guard, &program, args, &self.path)?
        } else {
            (program, args)
        };
        let secret_forms = scrub_forms(&secrets);
        let secret_longest_form = longest_secret_form(&secret_forms);
        // A terminal for the owner's own sign-in alone: an agent's run, or
        // one held in the OS's sandbox, always runs on pipes.
        let terminal = owner_step && run.terminal && confine.is_none();
        let enter_on = if owner_step { run.terminal_enter_on.clone() } else { None };
        if let Some(words) = &enter_on {
            if !terminal {
                return Err(format!("{} waits for a key only at a terminal, and this step has none", run.program));
            }
            pill_proto::integrations_exec::terminal_enter_on_check(words).map_err(|why| format!("what {} prints before it waits for a key {why}", run.program))?;
        }
        Ok(Prepared { umask: None, program, args, env, cwd, secrets, secret_forms, secret_longest_form, link, redact, confine, egress, _secret_files: secret_files, _scratch: Some(scratch), terminal, enter_on })
    }

    /// One of the manifest's own setup commands for the owner on this
    /// machine (`auth.login_args` and the rest): held to neither of the
    /// agents' blocked lists, never contained as a call from elsewhere, its
    /// output scrubbed as any run's.
    /// A check (`OwnerStep::Probe`) is refused without the secrets its way
    /// in requires; a sign-in or sign-out, which is how they are kept or
    /// cleared, never is.
    ///
    /// `wipes`: how often its profile was wiped as the order came
    /// ([`local_import::wipes_of`]). Prepared under the profile's lock, and
    /// known to its removal ([`owner_step::OneShot`]) from before its folder
    /// is made until its program has ended: a removal that ran first refuses
    /// it, and one that comes while it runs ends it before the folder goes.
    /// The lock is let go before it runs, which may be for minutes.
    /// `lock_held`: the caller already holds the profile's lock (a sign-out,
    /// which keeps it until its program ends so no MCP check runs beside it).
    async fn owner_step(&self, run: &IntegrationRunSpec, step: pill_proto::integrations_exec::OwnerStep, timeout_ms: u64, wipes: u64, lock_held: bool) -> IntegrationResult {
        // It would wait for its key until its time ran out: only a live
        // session types it.
        if run.terminal_enter_on.is_some() {
            return refused(&format!("{}'s sign-in runs as a live session: retry from Settings, Integrations", run.program));
        }
        if let Err(why) = self.aws_sso_ready(run, timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS)).await {
            return refused(&why);
        }
        let turn = if lock_held { None } else { Some(self.profile_lock(&run.integration_id, &run.profile).lock_owned().await) };
        if local_import::wipes_of(self, &run.integration_id, &run.profile) != wipes {
            return refused(owner_step::PROFILE_REMOVED);
        }
        let under_way = owner_step::OneShot::new(self, run);
        let prepared = match self.prepare_async(run, &run.argv, true, step == pill_proto::integrations_exec::OwnerStep::Probe).await {
            Ok(prepared) => prepared,
            Err(why) => return refused(&why),
        };
        drop(turn);
        let wait = Duration::from_millis(timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS));
        let ended = bounded_in(&prepared, wait, PAIR_OUTPUT_MOST, false, None, None, Raw::Text, Some(under_way.told())).await;
        // However it ended: what it kept goes with the profile.
        if under_way.called_off() {
            return refused(owner_step::PROFILE_REMOVED);
        }
        match ended {
            Ok(ended) if ended.timed_out => refused(&format!("{} timed out after {}s", run.program, wait.as_secs())),
            Ok(ended) => IntegrationResult::Ran(IntegrationRunOutput { exit_code: ended.exit_code, stdout: ended.stdout, stdout_base64: None, stderr: ended.stderr, truncated: ended.truncated, duration_ms: ended.duration_ms, live_view_url: None }),
            Err(why) => refused(&why),
        }
    }

    /// A sign-in's second step ([`OwnerStep::LoginComplete`]): run as any
    /// one-shot step is, `code` put in the one argument the manifest gives it
    /// ([`pill_proto::integrations_exec::OWNER_STEP_CODE_ARG`]) once
    /// everything else is prepared, and scrubbed, in every form, from what
    /// comes back. Checked here again whatever the hub said; never logged.
    async fn owner_step_complete(&self, run: &IntegrationRunSpec, code: &SecretString, timeout_ms: u64) -> IntegrationResult {
        let checked = owner_step_code_slot(&run.argv).and_then(|(_, after_dashes)| owner_step_code_check(code.expose(), !after_dashes));
        if let Err(why) = checked {
            return refused(&why);
        }
        let mut prepared = match self.prepare_async(run, &run.argv, true, false).await {
            Ok(prepared) => prepared,
            Err(why) => return refused(&why),
        };
        // Exactly one still, with the program's fixed arguments and the
        // profile's before it.
        let at = match owner_step_code_slot(&prepared.args) {
            Ok((at, _)) => at,
            Err(why) => return refused(&why),
        };
        prepared.secrets.push(code.expose().to_owned());
        prepared.secret_forms = scrub_forms(&prepared.secrets);
        prepared.secret_longest_form = longest_secret_form(&prepared.secret_forms);
        prepared.args[at] = code.expose().to_owned();
        let wait = Duration::from_millis(timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS));
        match bounded(&prepared, wait, PAIR_OUTPUT_MOST, false).await {
            Ok(ended) if ended.timed_out => refused(&format!("{} timed out after {}s", run.program, wait.as_secs())),
            Ok(ended) => IntegrationResult::Ran(IntegrationRunOutput { exit_code: ended.exit_code, stdout: ended.stdout, stdout_base64: None, stderr: ended.stderr, truncated: ended.truncated, duration_ms: ended.duration_ms, live_view_url: None }),
            Err(why) => refused(&scrub_with_forms(&why, &prepared.secret_forms)),
        }
    }

    /// One run for an agent. `raw_stdout` (`output_file`): its standard
    /// output read as bytes, up to [`EXEC_OUTPUT_FILE_MOST`], scrubbed byte
    /// for byte and given back as base64 ([`finished_raw`]); its standard
    /// error read as any run's, up to [`EXEC_OUTPUT_DEFAULT`].
    ///
    /// `leased` (`ephemeral_secrets`): values an approved secret lease lent
    /// this run, held to their bounds before anything is prepared
    /// ([`vault_lease::ephemeral_check`]), then put in its environment alone
    /// and scrubbed, in every form, from all it gives back
    /// ([`vault_lease::ephemeral_inject`]); its environment zeroed once it
    /// ends ([`vault_lease::Wiping`]).
    async fn exec(&self, run: &IntegrationRunSpec, timeout_ms: u64, max_output_bytes: usize, stdin: Option<&[u8]>, raw_stdout: bool, leased: &BTreeMap<String, SecretString>) -> IntegrationResult {
        self.exec_with(run, timeout_ms, max_output_bytes, stdin, raw_stdout, leased, browser_use_live::BROWSER_USE).await
    }

    /// [`Self::exec`], a cloud browser's live view looked up at
    /// `browser_use` where the hub asks for it ([`browser_use_live`]): in a
    /// run of its own, which is given nothing `leased`.
    #[allow(clippy::too_many_arguments)] // `exec`'s own, and where Browser Use is.
    async fn exec_with(&self, run: &IntegrationRunSpec, timeout_ms: u64, max_output_bytes: usize, stdin: Option<&[u8]>, raw_stdout: bool, leased: &BTreeMap<String, SecretString>, browser_use: browser_use_live::Api<'_>) -> IntegrationResult {
        // The hub held it to this already; held here again. Its size alone
        // is said, never what it holds.
        if let Some(bytes) = stdin
            && bytes.len() > EXEC_STDIN_MOST
        {
            return refused(&format!("`stdin` is {} bytes: at most {} KiB", bytes.len(), EXEC_STDIN_MOST / 1024));
        }
        // A read-only run its manifest lets pipe nothing
        // (`runtime.allow_read_only_stdin`): any input, an empty one too,
        // is refused before anything runs, never said back.
        if run.disallow_stdin && stdin.is_some() {
            return refused(&format!("{} takes no `stdin` at read-only: its manifest lets no read-only call pipe input (`runtime.allow_read_only_stdin`)", run.integration_id));
        }
        if let Err(why) = vault_lease::ephemeral_check(run, leased) {
            return refused(&why);
        }
        // An IAM Identity Center profile's role credentials, fresh, before
        // anything runs: or the plain word that it must sign in again.
        if let Err(why) = self.aws_sso_ready(run, timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS)).await {
            return refused(&why);
        }
        let mut prepared = match self.prepare_async(run, &run.argv, false, true).await {
            Ok(prepared) => vault_lease::Wiping(prepared),
            Err(why) => return refused(&why),
        };
        if let Err(why) = vault_lease::ephemeral_inject(&mut prepared, leased) {
            return refused(&why);
        }
        let wait = Duration::from_millis(timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS));
        // Stripe Link's `--output-file` (a card's number, out of the
        // transcript): made private to this machine's user before the run,
        // and held so after it, whatever the program did to it.
        let private = private_output_file(run, &prepared.cwd);
        if let Some(path) = &private {
            if let Err(why) = make_private(path) {
                return refused(&why);
            }
            prepared.umask = Some(0o077);
        }
        let (cap, raw) = if raw_stdout { (EXEC_OUTPUT_DEFAULT, Raw::Bytes(max_output_bytes.clamp(1, EXEC_OUTPUT_FILE_MOST))) } else { (max_output_bytes.clamp(1, EXEC_OUTPUT_MOST), Raw::Text) };
        let ended = bounded_fed(&prepared, wait, cap, false, stdin, raw).await;
        if let Some(path) = &private
            && let Err(why) = make_private(path)
        {
            return refused(&why);
        }
        match ended {
            Ok(ended) if ended.timed_out => refused(&format!("{} timed out after {}s", run.program, wait.as_secs())),
            Ok(ended) => {
                use base64::Engine as _;
                let live_view_url = if ended.exit_code == Some(0) { browser_use_live::look_up(self, browser_use, run, &prepared).await } else { None };
                let stdout_base64 = ended.stdout_raw.as_deref().map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes));
                IntegrationResult::Ran(IntegrationRunOutput { exit_code: ended.exit_code, stdout: ended.stdout, stdout_base64, stderr: ended.stderr, truncated: ended.truncated, duration_ms: ended.duration_ms, live_view_url })
            }
            Err(why) => refused(&why),
        }
    }

    /// A stdio MCP server's own check of its profile ([`mcp_probe`]), under
    /// the profile's lock: its server may write its sign-in back as it
    /// renews it, so none runs beside a sign-out or a removal, nor undoes
    /// one. An order that changes the profile meanwhile stops it
    /// ([`Runner::change_turn`]) and it is run once more after, so what it
    /// says is of the profile as it is left; never for a removed one.
    async fn probe_mcp(&self, run: &IntegrationRunSpec, mcp: &McpProbe, expect_json: &BTreeMap<String, Value>, wait: Duration) -> IntegrationResult {
        let mut wanted = self.wanted(&run.integration_id, &run.profile, tokio::sync::watch::Sender::subscribe);
        for again in [false, true] {
            let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
            if again && !self.profile_dir(&run.integration_id, &run.profile).is_ok_and(|dir| dir.is_dir()) {
                break;
            }
            // The server's program and fixed arguments, never a caller's
            // words; what it said scrubbed of every kept value.
            let prepared = match self.prepare_async(run, &[], true, true).await {
                Ok(prepared) => prepared,
                Err(why) => return IntegrationResult::Probed { found: true, ok: false, reason: Some(why) },
            };
            let stop = async {
                if wanted.wait_for(|waiting| *waiting > 0).await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            let why = match mcp_probe::check(&prepared, mcp, expect_json, wait, stop).await {
                Ok(None) => continue,
                Ok(Some(())) => None,
                Err(why) => {
                    let scrubbed = scrub_links(&scrub_with_forms(&why, &prepared.secret_forms), prepared.link.as_ref());
                    Some(crate::connections::clean(&prepared.redact.as_ref().map_or_else(|| scrubbed.clone(), |redact| redact.apply(&scrubbed, false, false))))
                }
            };
            return IntegrationResult::Probed { found: true, ok: why.is_none(), reason: why };
        }
        refused("the profile was changed while it was checked: check it again")
    }

    /// The host's own check of a profile: its program found; then its test
    /// (`auth.test_args`, `run.argv`), and after it, whatever it did, its
    /// cleanup (`auth.test_cleanup_args`); or the site's own check
    /// ([`HttpProbe`]); or a stdio MCP server's own ([`McpProbe`]: its
    /// handshake and its read-only test tool). Each held to none of the
    /// agents' blocked subcommands or flags.
    async fn probe(&self, run: &IntegrationRunSpec, timeout_ms: u64, cleanup: &[String], http: Option<&HttpProbe>, mcp: Option<&McpProbe>, expect_json: &BTreeMap<String, Value>) -> IntegrationResult {
        match self.locate(run) {
            // A script whose interpreter is not here (WP-CLI's PHP): what
            // to install, never `env: php: No such file or directory`.
            Ok(Located::Found(found)) => {
                if let Some(why) = self.missing_interpreter(&run.integration_id, &found).await {
                    return IntegrationResult::Probed { found: false, ok: false, reason: Some(why) };
                }
            }
            Ok(Located::Missing(what)) => return IntegrationResult::Probed { found: false, ok: false, reason: Some(not_installed(&what)) },
            Err(why) => return IntegrationResult::Probed { found: false, ok: false, reason: Some(why) },
        }
        let wait = Duration::from_millis(timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS));
        // A JSON check is of a test's own output, or of a stdio MCP
        // server's test tool's answer (InBody's `{"status": "success"}`):
        // a site's check or a bare handshake prints none to read, so it
        // fails closed, never passes with the check skipped.
        if !expect_json.is_empty() && (http.is_some() || matches!(mcp, Some(McpProbe { tool: None }))) {
            return IntegrationResult::Probed { found: true, ok: false, reason: Some("its test's JSON is checked, and a site's check or an MCP server's handshake alone prints none to read".into()) };
        }
        if let Some(http) = http {
            // A site only a public check may not reach (a LAN or Tailscale
            // server) is refused, never a sign-in found wrong.
            return match self.site_probe(run, http, wait).await {
                Ok(()) => IntegrationResult::Probed { found: true, ok: true, reason: None },
                Err(SiteProbeErr::Refused(reason)) => IntegrationResult::Refused { reason },
                Err(SiteProbeErr::Failed(reason)) => IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) },
            };
        }
        // A profile missing a secret its way in requires is not signed in,
        // whatever its test would say: neither its test, its cleanup nor its
        // MCP server runs.
        if !run.required_secret_envs.is_empty() {
            let checked = self.secrets_file(&run.integration_id, &run.profile).and_then(|file| read_secrets(&file)).and_then(|kept| check_required_secrets(run, &kept));
            if let Err(why) = checked {
                return IntegrationResult::Probed { found: true, ok: false, reason: Some(why) };
            }
        }
        if let Some(mcp) = mcp {
            // The tool is checked here too, as the hub checked it.
            if let Some(Err(why)) = mcp.tool.as_ref().map(mcp_probe_tool_check) {
                return IntegrationResult::Probed { found: true, ok: false, reason: Some(why) };
            }
            return self.probe_mcp(run, mcp, expect_json, wait).await;
        }
        // An IAM Identity Center profile is signed in only while its
        // session mints the role's credentials: one that has ended fails
        // its check with the word to sign in again.
        if let Err(why) = self.aws_sso_ready(run, timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS)).await {
            return IntegrationResult::Probed { found: true, ok: false, reason: Some(why) };
        }
        // What macOS has said already of a built-in's local permission
        // (Calendars write-only, the Messages database closed to Pill
        // Node, a question it has not asked yet): said in Pill's words
        // before a test that would pass reading nothing, or raise macOS's
        // question with nobody there to answer it.
        if !run.argv.is_empty()
            && let Some(why) = local_permission::preflight(&run.integration_id, &self.data).await
        {
            return IntegrationResult::Probed { found: true, ok: false, reason: Some(why) };
        }
        if run.argv.is_empty() {
            // A JSON check with no test to read is never passed for want of one.
            if !expect_json.is_empty() {
                return IntegrationResult::Probed { found: true, ok: false, reason: Some("its test's JSON is checked and it names no test".into()) };
            }
            return IntegrationResult::Probed { found: true, ok: true, reason: None };
        }
        let tested = match self.prepare_async(run, &run.argv, true, true).await {
            Ok(prepared) => bounded(&prepared, wait, if expect_json.is_empty() { PROBE_OUTPUT_MOST } else { PROBE_JSON_MOST }, false).await,
            Err(why) => Err(why),
        };
        // The cleanup runs whatever the test did (Baku's `session.shutdown`).
        let cleaned = if cleanup.is_empty() {
            None
        } else {
            Some(match self.prepare_async(run, cleanup, true, false).await {
                Ok(prepared) => bounded(&prepared, wait, 8 * 1024, false).await,
                Err(why) => Err(why),
            })
        };
        let (ok, reason) = match tested {
            Ok(ended) if ended.timed_out => (false, Some(format!("its test timed out after {}s", wait.as_secs()))),
            // A test that exits 0 whatever it found (Stripe Link's `auth
            // status`, signed out) passes only on what its JSON says, read
            // whole: output cut short is never read as passing.
            Ok(ended) if ended.exit_code == Some(0) && !expect_json.is_empty() => {
                if ended.truncated {
                    (false, Some("its test output was truncated before it could be checked".to_owned()))
                } else {
                    match expect_json_matches(&ended.stdout, expect_json) {
                        Ok(()) => (true, None),
                        Err(why) => (false, Some(why)),
                    }
                }
            }
            Ok(ended) if ended.exit_code == Some(0) => (true, None),
            Ok(ended) => {
                let line = crate::connections::clean(&crate::connections::said_first(&ended.stderr, &ended.stdout));
                // macOS keeping a built-in's local permission from Pill
                // Node: Pill's words and the exact pane, never the CLI's
                // own advice (`allow Terminal`, `run remindctl authorize`).
                if let Some(why) = local_permission::reason_for(&run.integration_id, &line) {
                    (false, Some(why))
                } else {
                    (false, Some(if line.is_empty() { "its test failed".to_owned() } else { format!("its test failed: {line}") }))
                }
            }
            Err(why) => (false, Some(why)),
        };
        let reason = match (cleaned, reason) {
            (Some(cleaned), reason) => match step_said(cleaned, "its test's cleanup did not finish") {
                (true, _) => reason,
                (false, Some(why)) => Some(reason.map_or_else(|| why.clone(), |first| format!("{first}; {why}"))),
                (false, None) => reason,
            },
            (None, reason) => reason,
        };
        IntegrationResult::Probed { found: true, ok, reason }
    }

    /// The site's own check of a profile's sign-in ([`HttpProbe`]): `GET`
    /// (or a CalDAV `PROPFIND`) of its address, the secret read here from
    /// the profile's kept secrets and sent as Basic auth's password or in
    /// the probe's one header (`http_probe_check`, checked again here).
    /// Only a public `https://` address: its host is resolved once, every
    /// address it gives must be public ([`ip_is_public`]), and the request
    /// goes to the first, pinned (no second lookup a rebinding name could
    /// answer otherwise); no proxy; a redirect is never followed. Its answer
    /// read by `http_probe_said`: its body only for an `also_ok` status or
    /// a 2xx naming `ok_body_contains`, and at most `HTTP_PROBE_BODY_MOST`
    /// of it. A site at this machine or a private address is
    /// [`SiteProbeErr::Refused`]: not checked, nothing said of the sign-in.
    async fn site_probe(&self, run: &IntegrationRunSpec, http: &HttpProbe, wait: Duration) -> Result<(), SiteProbeErr> {
        pill_proto::integrations_exec::http_probe_check(http).map_err(SiteProbeErr::of)?;
        let (host, port) = http_probe_url_check(&http.url).map_err(SiteProbeErr::of)?;
        if !run.secret_envs.contains(&http.password_env) {
            return Err("the site's password is not one of the profile's secrets".into());
        }
        let kept = read_secrets(&self.secrets_file(&run.integration_id, &run.profile)?)?;
        let password = kept.get(&http.password_env).filter(|p| !p.is_empty()).ok_or("the site's password is not kept on this machine yet")?;
        let secrets: Vec<String> = kept.values().cloned().collect();
        // The request goes to the name that was checked and pinned, as the
        // address says it, never another spelling of it.
        let said = reqwest::Url::parse(&http.url).map_err(|_| "the site's address does not read".to_owned())?;
        // `host_str` keeps an IPv6 address's brackets; the pinned host is bare.
        if !said.host_str().is_some_and(|said| pill_proto::integrations_exec::same_host(said, &host)) {
            return Err("the site's address names another host than the one checked".into());
        }
        let addr = public_address(&host, port).await.map_err(SiteProbeErr::of)?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .https_only(true)
            .timeout(wait)
            .resolve(&host, addr)
            .build()
            .map_err(|err| format!("the site could not be reached: {err}"))?;
        let method = reqwest::Method::from_bytes(http.method.as_str().as_bytes()).map_err(|_| "the site's check names no method".to_owned())?;
        let mut request = client.request(method, &http.url);
        if http.method == pill_proto::integrations_exec::HttpProbeMethod::Propfind {
            request = request.header("Depth", "0").header("Content-Type", "application/xml; charset=utf-8").body(pill_proto::integrations_exec::HTTP_PROBE_PROPFIND_BODY);
        }
        request = match &http.header {
            None => request.basic_auth(&http.user, Some(password)),
            Some(header) => {
                let value = if header.bearer { format!("Bearer {password}") } else { password.clone() };
                let mut value = reqwest::header::HeaderValue::from_str(&value).map_err(|_| "the site's key is not one line of text".to_owned())?;
                value.set_sensitive(true);
                request.header(header.name.as_str(), value)
            }
        };
        let mut response = request.send().await.map_err(|err| scrub(&format!("the site could not be reached: {}", err.without_url()), &secrets))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        if http.also_ok.iter().any(|also| also.status == status) || ((200..=299).contains(&status) && http.ok_body_contains.is_some()) {
            let most = pill_proto::integrations_exec::HTTP_PROBE_BODY_MOST;
            while let Ok(Some(chunk)) = response.chunk().await {
                body.extend_from_slice(&chunk[..chunk.len().min(most - body.len())]);
                if body.len() >= most {
                    break;
                }
            }
        }
        Ok(pill_proto::integrations_exec::http_probe_said(http, status, &String::from_utf8_lossy(&body))?)
    }

    /// One step of an extension's setup, bounded: what it printed, scrubbed.
    /// The owner's own, on this machine: never held to the agents' blocked
    /// subcommands, never contained as a call from elsewhere.
    async fn step(&self, pair: &ExtensionPairSpec, args: &[String], keep_group: bool) -> Result<Ended, String> {
        let prepared = self.prepare_async(&pair.run, args, true, false).await?;
        bounded(&prepared, Duration::from_millis(PAIR_STEP_MS), PAIR_OUTPUT_MOST, keep_group).await
    }

    /// [`Self::step`], its output's pairing links left in: only for the
    /// step that makes one, whose output is never said.
    async fn step_reading_link(&self, pair: &ExtensionPairSpec, args: &[String]) -> Result<Ended, String> {
        let mut prepared = self.prepare_async(&pair.run, args, true, false).await?;
        prepared.link = None;
        bounded(&prepared, Duration::from_millis(PAIR_STEP_MS), PAIR_OUTPUT_MOST, true).await
    }

    async fn pair_start(&self, pair: &ExtensionPairSpec, replace: Option<&str>) -> IntegrationResult {
        match self.locate(&pair.run) {
            Ok(Located::Found(_)) => {}
            Ok(Located::Missing(what)) => return refused(&not_installed(&what)),
            Err(why) => return refused(&why),
        }
        // A link that replaces one browser's pairing, that browser's id
        // checked before it goes into the vector.
        let pair_args = match replace {
            Some(_) if pair.pair_replace_args.is_empty() => return refused("this integration cannot replace one browser's pairing"),
            Some(_) if !pair.pair_replace_args.iter().any(|word| word.contains(BROWSER_ID)) => return refused("this integration's replacement pairing names no browser"),
            Some(id) => match fill_id(&pair.pair_replace_args, BROWSER_ID, "browser", Some(id)) {
                Ok(args) => args,
                Err(why) => return refused(&why),
            },
            None => pair.pair_args.clone(),
        };
        if pair_args.is_empty() {
            return refused("this integration makes no pairing link");
        }
        let pattern = match link_pattern(pair.pair_link_regex.as_deref().or(pair.run.pair_link_regex.as_deref())) {
            Ok(pattern) => pattern,
            Err(why) => return refused(&why),
        };
        // Its service, started when it is not running: left running.
        if !pair.daemon_args.is_empty()
            && !self.pair_poll(pair).await.daemon_running
            && let Err(why) = self.start_daemon(pair).await
        {
            return refused(&why);
        }
        let ended = match self.step_reading_link(pair, &pair_args).await {
            Ok(ended) => ended,
            Err(why) => return refused(&why),
        };
        if ended.timed_out {
            return refused("the helper did not make a pairing link in time");
        }
        // The link is read from what it printed and goes back alone: what it
        // printed is never said, so no reason carries the link.
        let Some(link) = find_link(&pattern, &ended.stdout).or_else(|| find_link(&pattern, &ended.stderr)) else {
            return refused(if ended.exit_code != Some(0) { "the helper could not make a pairing link" } else { "the helper printed no pairing link" });
        };
        let expires_at = now_ms().saturating_add(pair.ttl_secs().saturating_mul(1_000));
        // Ruling 44: on this machine's own clipboard; the link travels only
        // when that clipboard cannot take it.
        if self.copy(&link).await {
            IntegrationResult::PairStarted { copied_on_host: true, expires_at, pair_link: None }
        } else {
            IntegrationResult::PairStarted { copied_on_host: false, expires_at, pair_link: Some(PairLink(link)) }
        }
    }

    /// Puts `text` on this machine's clipboard: whether it took it.
    async fn copy(&self, text: &str) -> bool {
        let (program, args) = match &self.clipboard {
            Clipboard::Unavailable => return false,
            Clipboard::Program(program, args) => (program.clone(), args.clone()),
            Clipboard::System => match system_clipboard(&self.path) {
                Some(found) => found,
                None => return false,
            },
        };
        let mut command = tokio::process::Command::new(&program);
        command.args(&args).env_clear().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
        for name in ["PATH", "HOME", "USER", "LANG", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"] {
            if let Ok(value) = std::env::var(name) {
                command.env(name, value);
            }
        }
        let Ok(mut child) = crate::process::with_spawn_lock(|| command.spawn()) else { return false };
        let written = match child.stdin.take() {
            Some(mut stdin) => {
                use tokio::io::AsyncWriteExt;
                let wrote = stdin.write_all(text.as_bytes()).await.is_ok();
                drop(stdin);
                wrote
            }
            None => false,
        };
        let ended = tokio::time::timeout(CLIPBOARD_WAIT, child.wait()).await;
        written && matches!(ended, Ok(Ok(status)) if status.success())
    }

    /// How the helper, its service and the extension stand.
    pub async fn pair_poll(&self, pair: &ExtensionPairSpec) -> pill_proto::integrations_exec::ExtensionPairStatus {
        let installed = matches!(self.locate(&pair.run), Ok(Located::Found(_)));
        if !installed {
            return pair_status_of(false, None, None);
        }
        let json_of = |ended: Result<Ended, String>| ended.ok().filter(|e| !e.timed_out).and_then(|e| serde_json::from_str::<Value>(e.stdout.trim()).ok());
        let doctor = if pair.verify_args.is_empty() { None } else { json_of(self.step(pair, &pair.verify_args, false).await) };
        let browsers = if pair.browsers_args.is_empty() { None } else { json_of(self.step(pair, &pair.browsers_args, false).await) };
        let mut status = pair_status_of(true, doctor.as_ref(), browsers.as_ref());
        status.detected_browsers = detected_browsers(&self.path);
        status
    }

    async fn pair_test(&self, pair: &ExtensionPairSpec, browser_id: Option<&str>) -> IntegrationResult {
        if pair.smoke_test_args.is_empty() {
            return refused("this integration has no live test");
        }
        // One browser's test only where the manifest's test names one: a
        // browser is never added as a flag the test does not declare.
        let smoke_args = match fill_id(&pair.smoke_test_args, BROWSER_ID, "browser", browser_id) {
            Ok(args) => args,
            Err(why) => return refused(&why),
        };
        // A browser asked for, and a test that cannot name one (a manifest
        // from before per-browser tests): tested as it is, and said so.
        let untargeted = browser_id.is_some() && !pair.smoke_test_args.iter().any(|word| word.contains(BROWSER_ID));
        let smoke = self.step(pair, &smoke_args, false).await;
        let session = smoke.as_ref().ok().and_then(|e| serde_json::from_str::<Value>(e.stdout.trim()).ok()).and_then(|v| session_of(&v));
        // The cleanup runs whatever the smoke test did, for the session it
        // said it opened. A session not known (a timeout, none said, an id
        // that is no plain id) is never closed by a guess: an agent's own
        // live sessions are never touched by a check.
        let cleanup = if pair.smoke_cleanup_args.is_empty() { None } else { cleanup_args(&pair.smoke_cleanup_args, session.as_deref()) };
        let unclosed = !pair.smoke_cleanup_args.is_empty() && cleanup.is_none();
        let cleaned = match cleanup {
            Some(args) if !args.is_empty() => Some(self.step(pair, &args, false).await),
            _ => None,
        };
        let (ok, reason) = match smoke {
            Err(why) => (false, Some(why)),
            Ok(e) if e.timed_out => (false, Some("the browser did not answer in time".to_owned())),
            Ok(e) if e.exit_code != Some(0) => (false, Some(match crate::connections::clean(&crate::connections::said_first(&e.stderr, &e.stdout)) {
                line if line.is_empty() => "the browser did not answer".to_owned(),
                line => format!("the browser did not answer: {line}"),
            })),
            Ok(_) => match cleaned {
                Some(Ok(e)) if e.timed_out || e.exit_code != Some(0) => (false, Some("the test's browser session was not closed".to_owned())),
                Some(Err(why)) => (false, Some(why)),
                _ if unclosed => (true, Some("the test named no session, so none was closed".to_owned())),
                _ => (true, None),
            },
        };
        let reason = match (ok && untargeted, reason) {
            (true, Some(why)) => Some(format!("tested without per-browser targeting; {why}")),
            (true, None) => Some("tested without per-browser targeting".to_owned()),
            (false, reason) => reason,
        };
        IntegrationResult::PairTested { ok, reason }
    }

    /// Revokes one browser's pairing (`revoke_one_args`, its id checked),
    /// or every one's (`revoke_args`).
    async fn pair_revoke(&self, pair: &ExtensionPairSpec, browser_id: Option<&str>) -> IntegrationResult {
        let args = match browser_id {
            Some(_) if !pair.revoke_one_args.iter().any(|word| word.contains(BROWSER_ID)) => return refused("this integration cannot revoke one browser's pairing"),
            Some(id) => match fill_id(&pair.revoke_one_args, BROWSER_ID, "browser", Some(id)) {
                Ok(args) => args,
                Err(why) => return refused(&why),
            },
            None if pair.revoke_args.is_empty() => return refused("this integration cannot revoke its pairings"),
            None => pair.revoke_args.clone(),
        };
        let (ok, reason) = step_said(self.step(pair, &args, false).await, "the helper did not revoke the pairing");
        IntegrationResult::PairRevoked { ok, reason }
    }

    /// Starts the helper's service (`daemon_args`) on its own: its own
    /// process group, no pipe to this node (so it outlives a restart of the
    /// node, and no closed pipe ever ends it with `SIGPIPE`), never killed
    /// when this returns. Its group is kept, to stop it on a cancel. One
    /// still running after a moment is the service itself; one that ended
    /// by then said whether it started it.
    /// A tracked foreground service keeps its run's `runs/<id>` folder as
    /// its working folder until it is stopped or reaped; a service that
    /// forks and exits, one a `keep_group` step leaves running, or one a
    /// helper starts on its own outlives that folder, which is removed when
    /// its spawning run ends.
    async fn start_daemon(&self, pair: &ExtensionPairSpec) -> Result<(), String> {
        let mut prepared = self.prepare_async(&pair.run, &pair.daemon_args, true, false).await?;
        // Out of the node's own systemd unit where it can be (Linux), so a
        // restart of the node (`KillMode=control-group`) leaves it running;
        // where `systemd-run` cannot start the scope, started as before.
        let scope = systemd_scope();
        let started = match &scope {
            Some(scope) => match self.spawn_daemon(&prepared, Some(scope)).await {
                Err(_) => self.spawn_daemon(&prepared, None).await,
                started => started,
            },
            None => self.spawn_daemon(&prepared, None).await,
        };
        let Some((child, group)) = started? else { return Ok(()) };
        // Still running: the service itself, left running, and kept with its
        // child (never reaped behind its back, so its group id is never
        // another's when a cancel signals it).
        let key = daemon_key(&self.data, &pair.run.integration_id);
        reap_ended(&key);
        if let Some(group) = group {
            // Its own folder kept with it while this node tracks it running,
            // never removed from under it: gone once it is stopped or seen to
            // have ended. Only a service tracked here keeps its folder. One
            // that forks and exits (`Ok(None)` above), one a `keep_group`
            // step leaves running, or one a helper starts on its own (`bsk`
            // from `doctor --json`) outlives its spawning run's `runs/<id>`,
            // which is removed when that run ends.
            let cwd = prepared._scratch.take();
            daemons().lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key).or_default().push(Daemon { child, group, _cwd: cwd });
        }
        Ok(())
    }

    /// Starts a helper's service once, in `scope` where given: `None` when
    /// it ended by then having started it, its child and group when still
    /// running after a moment, `Err` when it ended otherwise.
    async fn spawn_daemon(&self, prepared: &Prepared, scope: Option<&Scope>) -> Result<Option<(tokio::process::Child, Option<i32>)>, String> {
        let (program, args) = detached(&prepared.program, &prepared.args, scope.map(|scope| scope.run.as_path()));
        let mut command = tokio::process::Command::new(&program);
        command.args(&args).env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(false);
        if let Some(scope) = scope {
            command.envs(scope.bus.iter().map(|(name, value)| (name, value)));
        }
        #[cfg(unix)]
        command.process_group(0);
        let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("the helper's local service could not start: {err}"))?;
        let group = child.id().and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 0);
        match tokio::time::timeout(DAEMON_GRACE, child.wait()).await {
            Ok(Ok(status)) if status.success() => Ok(None),
            Ok(Ok(_)) => Err("the helper's local service did not start".into()),
            Ok(Err(err)) => Err(format!("the helper's local service could not be waited for: {err}")),
            Err(_) => Ok(Some((child, group))),
        }
    }

    /// A setup called off (Ruling 40). With `stop_service` (never while
    /// another profile on the machine uses it, the hub says): the helper's
    /// service stopped by the manifest's own `stop_args`, else every
    /// service this node started for the integration ended (`SIGTERM`, then
    /// `SIGKILL` after a moment). Its program removed only when asked and
    /// only from this node's own installs (never the browser's extension,
    /// never a program found on the `PATH`).
    async fn pair_cancel(&self, pair: &ExtensionPairSpec, remove_helper: bool, stop_service: bool) -> IntegrationResult {
        let mut said: Vec<String> = Vec::new();
        let mut ok = true;
        if stop_service {
            if !pair.stop_args.is_empty() && matches!(self.locate(&pair.run), Ok(Located::Found(_))) {
                let (stopped, why) = step_said(self.step(pair, &pair.stop_args, false).await, "the helper's service did not stop");
                ok &= stopped;
                said.extend(why);
            }
            let started = daemons().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&daemon_key(&self.data, &pair.run.integration_id)).unwrap_or_default();
            let mut stopped = 0;
            for daemon in started {
                if stop_daemon(daemon).await {
                    stopped += 1;
                }
            }
            // Never claimed stopped when there was no way to stop it.
            if pair.stop_args.is_empty() && stopped == 0 {
                ok = false;
                said.push("no stop command is configured for this integration's local service, and none this machine started is running".to_owned());
            }
        }
        if remove_helper {
            match remove_managed(&self.bin(), &pair.run.program) {
                Ok(true) => {}
                Ok(false) => said.push(format!("{} was not installed by Pill, so it was left as it is", pair.run.program)),
                Err(why) => {
                    ok = false;
                    said.push(why);
                }
            }
        }
        IntegrationResult::PairCancelled { ok, reason: (!said.is_empty()).then(|| said.join("; ")) }
    }

    /// Opens the extension's store page in `browser` on this machine, by
    /// its own launcher and argument vector: never a shell.
    async fn open_store(&self, browser: &str, url: &str) -> IntegrationResult {
        if let Err(why) = store_url_ok(url) {
            return IntegrationResult::StoreOpened { ok: false, reason: Some(why) };
        }
        let Some(launch) = browser_launcher(browser, url, &self.path) else {
            return IntegrationResult::StoreOpened { ok: false, reason: Some(format!("{browser} is not a browser this machine can open")) };
        };
        // Its own process group, never killed: a browser it starts runs on
        // after this answers. Out of the node's own systemd unit where it
        // can be (Linux): a browser it starts outlives a restart of the
        // node; where `systemd-run` cannot start the scope, opened as before.
        let scope = systemd_scope();
        let mut opened = false;
        for scope in [scope.as_ref(), None] {
            let (program, args) = detached(&launch.program, &launch.args, scope.map(|scope| scope.run.as_path()));
            let mut command = tokio::process::Command::new(&program);
            command.args(&args).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(false);
            #[cfg(unix)]
            command.process_group(0);
            for name in ["PATH", "HOME", "USER", "LANG", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"] {
                if let Ok(value) = std::env::var(name) {
                    command.env(name, value);
                }
            }
            // A launcher (`open`, `xdg-open`, `gio`) says how it went when it
            // ends; a browser started itself runs on: still running after a
            // moment is opened, and left running.
            let wait = if launch.launcher { OPEN_WAIT } else { BROWSER_GRACE };
            opened = match crate::process::with_spawn_lock(|| command.spawn()) {
                Ok(mut child) => match tokio::time::timeout(wait, child.wait()).await {
                    Ok(Ok(status)) => status.success(),
                    Ok(Err(_)) => false,
                    Err(_) => true,
                },
                Err(_) => false,
            };
            if opened || scope.is_none() {
                break;
            }
        }
        IntegrationResult::StoreOpened { ok: opened, reason: (!opened).then(|| format!("{browser} did not open the store page")) }
    }
}

/// The node's own variables a run starts from ([`PASSTHROUGH_ENV`]): `PATH`
/// always the node's search path, any other only when the node has it set
/// and not empty. A set but empty one (`LANG=`, `TZ=`) is left out
/// (`#42419`): a CLI that expands `$NAME` in a path argument
/// (`shellexpand::full`) would otherwise turn `.$LANG.` into `..` mid-word,
/// with no `${` or literal `..` for the escape check to see; unset, the
/// expansion fails instead.
fn passthrough_env(path: &OsString, lookup: impl Fn(&str) -> Option<String>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for name in PASSTHROUGH_ENV {
        if *name == "PATH" {
            env.insert("PATH".to_owned(), path.to_string_lossy().into_owned());
        } else if let Some(value) = lookup(name).filter(|value| !value.is_empty()) {
            env.insert((*name).to_owned(), value);
        }
    }
    env
}

/// The variables `env` sets to `""`, for [`proxied_empty_env_ref`].
fn empty_env_names(env: &BTreeMap<String, String>) -> impl Iterator<Item = &str> {
    env.iter().filter(|(_, value)| value.is_empty()).map(|(name, _)| name.as_str())
}

/// How a setup step ended, in words: ok with nothing to say, or why not.
fn step_said(ended: Result<Ended, String>, failed: &str) -> (bool, Option<String>) {
    match ended {
        Err(why) => (false, Some(why)),
        Ok(e) if e.timed_out => (false, Some(format!("{failed} in time"))),
        Ok(e) if e.exit_code != Some(0) => (false, Some(match crate::connections::clean(&crate::connections::said_first(&e.stderr, &e.stdout)) {
            line if line.is_empty() => failed.to_owned(),
            line => format!("{failed}: {line}"),
        })),
        Ok(_) => (true, None),
    }
}

/// An integration's id as one of the integrations folder's own names: an
/// id, never `..`, never one of the folder's own entries.
fn integration_ok(integration: &str) -> Result<String, String> {
    let id = pill_proto::integration_id_check(integration)?;
    if id.contains("..") || RESERVED_DIRS.contains(&id.as_str()) {
        return Err(format!("integration {integration:?} is not an integration's id"));
    }
    Ok(id)
}

/// Removes `program` from this node's own installs (`bin`) alone: a file
/// or a link directly in that folder (a link is unlinked, never followed).
/// `Ok(false)`: it is not there, so it was not Pill's to remove.
fn remove_managed(bin: &Path, program: &str) -> Result<bool, String> {
    program_check(program)?;
    let path = bin.join(program);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(_) => return Ok(false),
    };
    if meta.is_dir() {
        return Err(format!("{program} in Pill's installs is a folder: it was left as it is"));
    }
    // The folder itself is Pill's own, never a link to another.
    match std::fs::symlink_metadata(bin) {
        Ok(meta) if meta.file_type().is_symlink() => return Err("Pill's installs folder is a link: nothing was removed".into()),
        Ok(_) => {}
        Err(_) => return Ok(false),
    }
    std::fs::remove_file(&path).map_err(|err| format!("{program} could not be removed: {err}"))?;
    Ok(true)
}

/// A store page's address as the node opens it: `https://`, at most
/// [`URL_MOST`], no whitespace or control character.
fn store_url_ok(url: &str) -> Result<(), String> {
    let ok = url.starts_with("https://") && url.len() > "https://".len() && url.len() <= URL_MOST && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok { Ok(()) } else { Err("that store page is not an https address".into()) }
}

/// The browsers a store may be for, with their macOS application and the
/// programs that start them on Linux.
const BROWSERS: &[(&str, &str, &[&str])] = &[
    ("chrome", "Google Chrome", &["google-chrome", "google-chrome-stable"]),
    ("edge", "Microsoft Edge", &["microsoft-edge", "microsoft-edge-stable"]),
    ("brave", "Brave Browser", &["brave-browser", "brave"]),
    ("chromium", "Chromium", &["chromium", "chromium-browser"]),
    ("opera", "Opera", &["opera"]),
    ("vivaldi", "Vivaldi", &["vivaldi", "vivaldi-stable"]),
];

fn on_path(path: &OsString, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).find_map(|dir| crate::setup::runnable_as(dir.join(name)))
}

/// How a store page is opened: a program and its arguments, and whether it
/// is a launcher that ends once it handed the page on.
#[derive(Debug, PartialEq, Eq)]
struct Launch {
    program: PathBuf,
    args: Vec<String>,
    launcher: bool,
}

/// What opens `url` in `browser`: `open -a <App> <url>` on macOS; on Linux
/// the browser's own program (so the page opens in the browser chosen),
/// else `xdg-open`, else `gio open`. None for a browser not known.
fn browser_launcher(browser: &str, url: &str, path: &OsString) -> Option<Launch> {
    let (_, app, programs) = BROWSERS.iter().find(|(id, _, _)| *id == browser)?;
    if cfg!(target_os = "macos") {
        return Some(Launch { program: PathBuf::from("/usr/bin/open"), args: vec!["-a".into(), (*app).to_owned(), url.to_owned()], launcher: true });
    }
    if let Some(program) = programs.iter().find_map(|name| on_path(path, name)) {
        return Some(Launch { program, args: vec![url.to_owned()], launcher: false });
    }
    if let Some(program) = on_path(path, "xdg-open") {
        return Some(Launch { program, args: vec![url.to_owned()], launcher: true });
    }
    on_path(path, "gio").map(|program| Launch { program, args: vec!["open".into(), url.to_owned()], launcher: true })
}

/// A helper's service this node started and that was still running: its
/// child (held, so it is reaped only here) and its process group.
struct Daemon {
    child: tokio::process::Child,
    group: i32,
    /// Its working folder, a run's own ([`Scratch`]): removed when this is
    /// dropped (stopped, or reaped once it ended). Only a service this node
    /// tracks keeps its folder here: one that forks and exits, one a
    /// `keep_group` step leaves running, or one a helper starts on its own
    /// is never here, and outlives its spawning run's `runs/<id>`.
    _cwd: Option<Scratch>,
}

/// The helper services this node started, by its data folder and
/// integration: what a cancel ends.
fn daemons() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<Daemon>>> {
    static DAEMONS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<Daemon>>>> = std::sync::OnceLock::new();
    DAEMONS.get_or_init(Default::default)
}

/// Ends one service this node started, when it is still running: its child
/// not reaped yet, so its group id is still its own. `SIGTERM` to the
/// group; then, once the leader has ended (seen without reaping it) or
/// after [`STOP_GRACE`], `SIGKILL` to the group while the leader is still
/// unreaped (its group id can be no one else's yet); then it is reaped.
/// One that already ended is never signalled. Whether it was stopped.
async fn stop_daemon(mut daemon: Daemon) -> bool {
    if !matches!(daemon.child.try_wait(), Ok(None)) {
        return false;
    }
    signal_group(daemon.group, Signal::Term);
    let deadline = std::time::Instant::now() + STOP_GRACE;
    while !leader_ended(daemon.group) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    signal_group(daemon.group, Signal::Kill);
    let _ = daemon.child.wait().await;
    true
}

/// Whether the process `pid` has ended, without reaping it (`WNOWAIT`).
#[cfg(unix)]
fn leader_ended(pid: i32) -> bool {
    // SAFETY: waitid fills `info`, which it is given, and reaps nothing
    // (WNOWAIT); WNOHANG keeps it from blocking.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        let rc = libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT);
        #[cfg(target_os = "linux")]
        let ended = info.si_pid();
        #[cfg(not(target_os = "linux"))]
        let ended = info.si_pid;
        rc == 0 && ended == pid
    }
}

#[cfg(not(unix))]
fn leader_ended(_pid: i32) -> bool {
    true
}

/// The services this node started for `key` that are still running: one
/// that ended by itself is reaped now (`try_wait`), never left a zombie
/// until a cancel.
fn reap_ended(key: &str) {
    let mut all = daemons().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(started) = all.get_mut(key) {
        started.retain_mut(|daemon| matches!(daemon.child.try_wait(), Ok(None)));
    }
}

enum Signal {
    Term,
    Kill,
}

#[cfg(unix)]
fn signal_group(group: i32, signal: Signal) {
    let signal = match signal {
        Signal::Term => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    };
    // SAFETY: killpg takes a group id and a signal and touches no memory.
    unsafe {
        libc::killpg(group, signal);
    }
}

#[cfg(not(unix))]
fn signal_group(_group: i32, _signal: Signal) {}

fn daemon_key(data: &Path, integration: &str) -> String {
    format!("{}\u{0}{integration}", data.display())
}



/// The browsers installed on this machine that an extension's store may
/// serve: Chrome and Edge, found best-effort (Ruling 39); never an error.
pub fn detected_browsers(path: &OsString) -> Vec<String> {
    let home = crate::harness_tools::real_home();
    BROWSERS
        .iter()
        .filter(|(id, _, _)| matches!(*id, "chrome" | "edge"))
        .filter(|(_, app, programs)| {
            if cfg!(target_os = "macos") {
                [PathBuf::from("/Applications"), home.join("Applications")].iter().any(|dir| dir.join(format!("{app}.app")).is_dir())
            } else {
                programs.iter().any(|name| on_path(path, name).is_some())
            }
        })
        .map(|(id, _, _)| (*id).to_owned())
        .collect()
}

/// Whether two byte strings are equal, in time that depends on their
/// lengths alone.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The host proof kept in `<data>/integrations/host-proof`: a plain file
/// of this user's, readable by no one else, never a link.
fn read_host_proof(data: &Path) -> Result<String, String> {
    let file = data.join(DIR).join(HOST_PROOF);
    let meta = std::fs::symlink_metadata(&file).map_err(|_| "no host proof".to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("the host proof is not a plain file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: getuid takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        if meta.uid() != me || meta.permissions().mode() & 0o077 != 0 {
            return Err("the host proof may be read by someone else".into());
        }
    }
    let text = std::fs::read_to_string(&file).map_err(|_| "the host proof could not be read".to_owned())?;
    let text = text.trim().to_owned();
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the host proof is not one this node made".into());
    }
    Ok(text)
}

/// Why a read of the host proof is refused.
pub const HOST_PROOF_UNREADABLE: &str = "permission denied: the host proof is this machine's own, and is never read through Pill";

/// Whether `path` (as a read would open it: absolute, `~/...`, or a link
/// that leads there) is this node's host proof, or a new one being written
/// beside it (`.host-proof.*`): such a read is refused for everyone.
pub fn names_host_proof(data: &Path, path: &str) -> bool {
    let root = data.join(DIR);
    // Read as the file reader reads it (`pill_files::resolve_unrestricted`):
    // trimmed, a `file://` address taken as its path, `~/` and `~\`
    // expanded by its own `pill_files::expand`.
    let raw = path.trim();
    let raw = raw.strip_prefix("file://").unwrap_or(raw);
    let expanded = pill_files::expand(raw);
    // The same file by another name (a hard link): the same device and inode.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(asked), Ok(proof)) = (std::fs::metadata(&expanded), std::fs::metadata(root.join(HOST_PROOF)))
            && asked.is_file()
            && (asked.dev(), asked.ino()) == (proof.dev(), proof.ino())
        {
            return true;
        }
    }
    let named = |dir: Option<&Path>, name: Option<&std::ffi::OsStr>, roots: &[PathBuf]| {
        let is_proof = name.map(|n| n.to_string_lossy()).is_some_and(|n| n == HOST_PROOF || n.starts_with(&format!(".{HOST_PROOF}.")));
        is_proof && dir.is_some_and(|dir| roots.iter().any(|root| dir == root.as_path()))
    };
    let mut roots = vec![root.clone()];
    if let Ok(real) = std::fs::canonicalize(&root) {
        roots.push(real);
    }
    // As written, and with every link followed (the file's, or its folder's).
    if named(expanded.parent(), expanded.file_name(), &roots) {
        return true;
    }
    let real = std::fs::canonicalize(&expanded).ok().or_else(|| {
        let parent = std::fs::canonicalize(expanded.parent()?).ok()?;
        Some(parent.join(expanded.file_name()?))
    });
    real.is_some_and(|real| named(real.parent(), real.file_name(), &roots))
}

/// Makes a new host proof at start: 256 random bits from the system's own
/// generator, as hex, written to a `0600` file beside it and moved into
/// place, in the `0700` integrations folder. Its path, never its value, is
/// what may be said of it.
pub fn renew_host_proof(data: &Path) -> Result<PathBuf, String> {
    let root = data.join(DIR);
    std::fs::create_dir_all(data).map_err(|err| format!("{}: {err}", data.display()))?;
    private_dir(&root)?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| format!("no random bytes for the host proof: {err}"))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let file = root.join(HOST_PROOF);
    let fresh = root.join(format!(".{HOST_PROOF}.{}", uuid::Uuid::new_v4().simple()));
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut out = options.open(&fresh).map_err(|err| format!("the host proof could not be written: {err}"))?;
        out.write_all(token.as_bytes()).and_then(|()| out.sync_all()).map_err(|err| {
            let _ = std::fs::remove_file(&fresh);
            format!("the host proof could not be written: {err}")
        })?;
    }
    std::fs::rename(&fresh, &file).map_err(|err| {
        let _ = std::fs::remove_file(&fresh);
        format!("the host proof could not be put in place: {err}")
    })?;
    Ok(file)
}

/// Removes what integration runs left in `<data>/integrations/runs` when the
/// node stopped without cleaning up (a crash, a kill): each entry, never
/// following a link (a link is unlinked; `remove_dir_all` removes a link it
/// meets, never what it points at). Never fatal: what cannot be removed is
/// logged and left. Says how many were removed.
pub fn sweep_orphaned_runs(data: &Path) -> usize {
    match migrate_legacy_secrets(data) {
        Ok(0) => {}
        Ok(moved) => tracing::info!(moved, "secrets kept in profiles' folders before were moved beside them"),
        Err(why) => tracing::warn!("the secrets kept in profiles' folders before could not be moved beside them; none is read there: {why}"),
    }
    let runs = data.join(DIR).join(RUNS);
    match std::fs::symlink_metadata(&runs) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            tracing::warn!("the integrations' runs folder is not a folder; it was left as it is");
            return 0;
        }
        Ok(_) => {}
        Err(_) => return 0,
    }
    let Ok(entries) = std::fs::read_dir(&runs) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let gone = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => remove_written_folder(&path, &data.join(DIR), &mut None),
            Ok(_) => std::fs::remove_file(&path),
            Err(err) => Err(err),
        };
        match gone {
            Ok(()) => removed += 1,
            Err(err) => tracing::warn!(entry = %entry.file_name().to_string_lossy(), "a run left behind could not be removed: {err}"),
        }
    }
    removed
}

/// Removes what a release install left in an integration's installs folder
/// (`<data>/integrations/installs/<plugin_id>/`) when the node stopped part
/// way (a crash, a kill), so a `.download-*` of up to
/// [`RELEASE_DOWNLOAD_CEILING`] or a `.staging-*` of up to
/// [`RELEASE_UNPACK_CEILING`] is never kept for good: only those two
/// scratch names (an installed version's own name never starts with `.`:
/// [`install_component`]), each removed without following a link, as
/// [`sweep_orphaned_runs`] does. The installs folder or an integration's
/// own that is a link, or not a folder, is left as it is. Run at the
/// node's start ([`start`]), before any install could be making one. Never
/// fatal: what cannot be removed is logged and left. Says how many were
/// removed.
pub fn sweep_orphaned_installs(data: &Path) -> usize {
    let real_dir = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
    let installs = data.join(DIR).join(INSTALLS);
    if !real_dir(&installs) {
        return 0;
    }
    let Ok(plugins) = std::fs::read_dir(&installs) else { return 0 };
    let mut removed = 0;
    for plugin in plugins.flatten() {
        let plugin = plugin.path();
        if !real_dir(&plugin) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&plugin) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_str().is_some_and(|name| name.starts_with(".download-") || name.starts_with(".staging-")) {
                continue;
            }
            let path = entry.path();
            let gone = match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => std::fs::remove_dir_all(&path),
                Ok(_) => std::fs::remove_file(&path),
                Err(err) => Err(err),
            };
            match gone {
                Ok(()) => removed += 1,
                Err(err) => tracing::warn!(entry = %name.to_string_lossy(), "a release's download or staging left behind could not be removed: {err}"),
            }
        }
    }
    removed
}

/// Moves the secrets profiles kept inside their own folders before Wave
/// A3b-2 (`<profile>/secrets.json`) beside them, once, at the node's start
/// ([`sweep_orphaned_runs`]): each a plain file (never a link or a folder,
/// which are left and never read), renamed into the `0700` secrets folder
/// and made `0600`, or, where the profile keeps secrets there already, moved
/// beside them (`<profile>.json.legacy`), never read and never lost. Then
/// [`LEGACY_MIGRATED`] is made, and no profile's folder is looked in again:
/// what a run writes there afterwards is the run's, never the profile's.
/// Says how many were moved.
pub fn migrate_legacy_secrets(data: &Path) -> Result<usize, String> {
    let root = data.join(DIR);
    let secrets = root.join(SECRETS);
    let mark = secrets.join(LEGACY_MIGRATED);
    if std::fs::symlink_metadata(&mark).is_ok() {
        return Ok(0);
    }
    private_dir(&root)?;
    private_dir(&secrets)?;
    let mut moved = 0;
    let profiles = root.join(PROFILES);
    let plain_dir = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
    if plain_dir(&profiles) {
        for integration in std::fs::read_dir(&profiles).map_err(|err| err.to_string())?.flatten() {
            let Some(id) = integration.file_name().to_str().and_then(|name| integration_ok(name).ok()) else { continue };
            if !plain_dir(&integration.path()) {
                continue;
            }
            for profile in std::fs::read_dir(integration.path()).map_err(|err| err.to_string())?.flatten() {
                let Some(slug) = profile.file_name().to_str().filter(|name| profile_key_check(name).is_ok()).map(str::to_owned) else { continue };
                if !plain_dir(&profile.path()) {
                    continue;
                }
                let legacy = profile.path().join(SECRETS_FILE);
                match std::fs::symlink_metadata(&legacy) {
                    Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {}
                    _ => continue,
                }
                let folder = secrets.join(&id);
                private_dir(&folder)?;
                let file = folder.join(format!("{slug}.json"));
                // Never left in the profile's folder, where a run reads: one
                // kept already wins, and the old one goes beside it under a
                // name of its own when `.json.legacy` is taken too.
                let target = [file.clone(), file.with_extension("json.legacy")]
                    .into_iter()
                    .find(|at| std::fs::symlink_metadata(at).is_err())
                    .unwrap_or_else(|| file.with_extension(format!("json.legacy.{}", uuid::Uuid::new_v4().simple())));
                std::fs::rename(&legacy, &target).map_err(|err| format!("{id}/{slug}: {err}"))?;
                private_file(&target).map_err(|err| format!("{id}/{slug}: {err}"))?;
                moved += 1;
            }
        }
    }
    seed_one(&secrets, LEGACY_MIGRATED, b"", false)?;
    Ok(moved)
}

// --------------------------------------------------- installs' own checks

/// The longest one part of an install's folder may be, in bytes: the
/// hub's `pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN`, which plans
/// no longer a plugin id or version folder (`install_key`) than a node
/// takes. Kept equal by a test on each side.
const INSTALL_COMPONENT_MAX_LEN: usize = 128;

/// One part of an install's folder (a plugin's id, a version): letters,
/// digits, `.`, `_`, `-` and `+`, never only dots nor starting with one or a
/// `-`, at most [`INSTALL_COMPONENT_MAX_LEN`] bytes.
fn install_component(part: &str) -> Result<(), String> {
    let ok = !part.is_empty() && part.len() <= INSTALL_COMPONENT_MAX_LEN && !part.starts_with(['.', '-']) && !part.contains("..") && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'));
    if ok { Ok(()) } else { Err(format!("{part:?} is not a plain name for an install's folder")) }
}

/// A relative path inside an install's folder: plain parts alone.
fn install_relative(path: &str) -> Result<(), String> {
    let ok = !path.is_empty() && path.len() <= 512 && path.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+')));
    if ok { Ok(()) } else { Err(format!("{path:?} is not a plain path inside the install's folder")) }
}

/// Whether each of an install's `files` is in its folder as the order gives
/// it: a regular file of exactly those bytes, reached without following a
/// link at any part of its path. Anything else (missing, a link, a folder,
/// another size or other bytes, an error reading it) is false, so the
/// install is not taken as there already: its files are written again and
/// its installer run. True when there are none.
fn install_files_match(dir: &Path, files: &BTreeMap<String, String>) -> bool {
    files.iter().all(|(path, expected)| install_relative(path).is_ok() && install_file_is(dir, path, expected.as_bytes()))
}

#[cfg(unix)]
fn install_file_is(dir: &Path, path: &str, expected: &[u8]) -> bool {
    use std::ffi::CString;
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let open_at = |at: Option<&OwnedFd>, name: &[u8], flags: i32| -> Option<OwnedFd> {
        let name = CString::new(name).ok()?;
        // SAFETY: open(2)/openat(2) of a NUL-terminated name, relative to a
        // descriptor held here; the result is owned by the `OwnedFd`.
        let fd = unsafe {
            match at {
                Some(at) => libc::openat(std::os::fd::AsRawFd::as_raw_fd(at), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC),
                None => libc::open(name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC),
            }
        };
        // SAFETY: a descriptor just opened, owned by nothing else.
        (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
    };
    let Some(mut at) = open_at(None, dir.as_os_str().as_bytes(), libc::O_RDONLY | libc::O_DIRECTORY) else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    let Some((name, folders)) = parts.split_last() else {
        return false;
    };
    for folder in folders {
        let Some(next) = open_at(Some(&at), folder.as_bytes(), libc::O_RDONLY | libc::O_DIRECTORY) else {
            return false;
        };
        at = next;
    }
    // Never blocking on a FIFO, never taking a terminal as the node's own.
    let Some(leaf) = open_at(Some(&at), name.as_bytes(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOCTTY) else {
        return false;
    };
    let mut file = std::fs::File::from(leaf);
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.file_type().is_file() || meta.len() != expected.len() as u64 {
        return false;
    }
    let mut bytes = Vec::with_capacity(expected.len());
    // One byte past what is expected: a file grown since is told apart.
    file.by_ref().take(expected.len() as u64 + 1).read_to_end(&mut bytes).is_ok() && bytes == expected
}

#[cfg(not(unix))]
fn install_file_is(dir: &Path, path: &str, expected: &[u8]) -> bool {
    let mut at = dir.to_path_buf();
    if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink()) {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    let Some((name, folders)) = parts.split_last() else {
        return false;
    };
    for folder in folders {
        at.push(folder);
        if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink()) {
            return false;
        }
    }
    at.push(name);
    if !std::fs::symlink_metadata(&at).is_ok_and(|meta| !meta.file_type().is_symlink()) {
        return false;
    }
    // Opened once, then checked and read through that one handle: what is
    // read is what was checked, not whatever is at the path by then.
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(&at) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected.len() as u64 {
        return false;
    }
    let mut bytes = Vec::with_capacity(expected.len());
    // One byte past what is expected: a file grown since is told apart.
    file.by_ref().take(expected.len() as u64 + 1).read_to_end(&mut bytes).is_ok() && bytes == expected
}

/// The most of an installed npm package's `package.json` that is read.
const PACKAGE_JSON_MOST: u64 = 1024 * 1024;

/// The npm package an install pins at `expected`, from its vector: none
/// when it is not npm's; npm's (`npm install … <package>@<expected>`, as
/// `pill_plugin::installer` writes it) names its package last, an npm name
/// (`name` or `@scope/name`, lowercase), or it is refused.
fn npm_package<'a>(argv: &'a [String], expected: &str) -> Result<Option<&'a str>, String> {
    if argv.first().map(String::as_str) != Some("npm") {
        return Ok(None);
    }
    let pinned = |word: &'a String| word.strip_suffix(expected).and_then(|rest| rest.strip_suffix('@'));
    match (argv.get(1).map(String::as_str), argv.last().and_then(pinned)) {
        (Some("install"), Some(package)) if npm_package_name_ok(package) => Ok(Some(package)),
        _ => Err(format!("the npm install does not name its package at {expected}")),
    }
}

/// `#20157` m4b: the npm package an install is checked by, settled before
/// anything is looked for, written or run. The hub's `npm_package` is
/// preferred, and must be an npm name and the very package `argv` installs
/// at `expected` ([`npm_package`]); none from an older hub falls back to
/// `argv` alone. Refused: a uv package and an npm package both named, a uv
/// install that runs npm, an npm package named for another package manager's
/// command. A name that is not plainly an npm name is never said back.
fn resolve_npm_package<'a>(argv: &'a [String], expected: &str, uv_package: Option<&str>, named: Option<&'a str>) -> Result<Option<&'a str>, String> {
    match (uv_package, named) {
        (Some(_), Some(_)) => Err("the install names both a uv package and an npm package".into()),
        (None, Some(explicit)) => {
            if !npm_package_name_ok(explicit) {
                return Err("the npm install names an invalid package".into());
            }
            match npm_package(argv, expected)? {
                Some(from_argv) if from_argv == explicit => Ok(Some(explicit)),
                Some(_) => Err(format!("the npm install's package {explicit} does not match its command at {expected}")),
                None => Err(format!("the install names npm package {explicit} for a non-npm command")),
            }
        }
        (Some(_), None) if argv.first().map(String::as_str) == Some("npm") => Err("a uv install cannot run npm".into()),
        (Some(_), None) => Ok(None),
        (None, None) => npm_package(argv, expected),
    }
}

/// Whether `package` is an npm name: at most 214 bytes, `name` or
/// `@scope/name`, each part starting with a lowercase letter or digit and
/// holding only those, `.`, `_` and `-`.
fn npm_package_name_ok(package: &str) -> bool {
    let plain = |part: &str| part.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'));
    package.len() <= 214
        && match package.strip_prefix('@') {
            Some(scoped) => scoped.split_once('/').is_some_and(|(scope, name)| plain(scope) && plain(name)),
            None => plain(package),
        }
}

/// Whether a version an installed `package.json` names may be said back in
/// a reason: printable ASCII of a version's own (letters, digits, `.`, `-`,
/// `+`, `_`), at most 64 bytes. Anything else (too long, a control, a
/// newline, a bidi override, any non-ASCII) is never echoed.
fn npm_version_echo_ok(version: &str) -> bool {
    !version.is_empty() && version.len() <= 64 && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'))
}

/// Whether the npm package `package` installed under `dir` is at
/// `expected` (a leading `v` either side left off), by its own
/// `node_modules/<package>/package.json`: its `name` the package's, its
/// `version` the pinned one exactly. Missing, a link anywhere on the way,
/// too long, or not JSON naming both: never the pinned one. A name or
/// version it names is said back only when it is plainly one
/// ([`npm_package_name_ok`], [`npm_version_echo_ok`]), never its text else.
fn check_npm_package_json(dir: &Path, package: &str, expected: &str) -> Result<(), String> {
    use std::io::Read;
    let bare = |version: &str| version.strip_prefix('v').unwrap_or(version).to_owned();
    let expected = bare(expected);
    let mut at = dir.join("node_modules");
    let mut steps = vec![at.clone()];
    for part in package.split('/') {
        at.push(part);
        steps.push(at.clone());
    }
    at.push("package.json");
    steps.push(at.clone());
    for (n, step) in steps.iter().enumerate() {
        let last = n + 1 == steps.len();
        match std::fs::symlink_metadata(step) {
            Ok(meta) if !meta.file_type().is_symlink() && (if last { meta.is_file() } else { meta.is_dir() }) => {}
            Ok(_) => return Err(format!("npm's install of {package} is not plain files in its folder: it is not trusted to be {expected}")),
            Err(_) => return Err(format!("npm did not install {package}: there is no node_modules/{package}/package.json")),
        }
    }
    let mut text = String::new();
    std::fs::File::open(&at)
        .and_then(|file| file.take(PACKAGE_JSON_MOST + 1).read_to_string(&mut text))
        .map_err(|err| format!("{package}'s package.json could not be read: {err}"))?;
    if text.len() as u64 > PACKAGE_JSON_MOST {
        return Err(format!("{package}'s package.json is too long to be read"));
    }
    let json: Value = serde_json::from_str(&text).map_err(|_| format!("{package}'s package.json is not JSON: it is not trusted to be {expected}"))?;
    match (json.get("name").and_then(Value::as_str), json.get("version").and_then(Value::as_str)) {
        (Some(name), Some(found)) if name == package && bare(found) == expected => Ok(()),
        (Some(name), _) if name != package && npm_package_name_ok(name) => Err(format!("npm installed {name}, not {package}")),
        (Some(name), _) if name != package => Err(format!("{package}'s package.json names another package: it is not trusted to be {expected}")),
        (None, _) => Err(format!("{package}'s package.json names no package: it is not trusted to be {expected}")),
        (_, Some(found)) if npm_version_echo_ok(found) => Err(format!("npm installed {package} {found}, not the pinned {expected}")),
        (_, Some(_)) => Err(format!("{package}'s package.json names an unexpected version: it is not trusted to be {expected}")),
        (_, None) => Err(format!("{package}'s package.json names no version: it is not trusted to be {expected}")),
    }
}

/// Whether the npm package `package` installed under `dir` is at
/// `expected` and `program` is its own: [`check_npm_package_json`] first
/// (which refuses `node_modules[/@scope]/<package>` as a link), only then
/// [`check_npm_program`], which relies on that. The program's canonical
/// file, to link.
fn check_npm_install(dir: &Path, package: &str, expected: &str, program: &Path) -> Result<PathBuf, String> {
    check_npm_package_json(dir, package, expected)?;
    check_npm_program(dir, package, expected, program)
}

/// Whether `program` (the program an npm install linked, as found or as
/// built) is the npm package `package`'s own under `dir`: it resolves to a
/// file inside `node_modules/<package>`, never another package's (a hoisted
/// dependency's, or one whose name only starts the same), never a file of
/// `.bin`'s own, never the package's folder itself nor a folder inside it.
/// Its paths are never said back. Its canonical file, to link.
///
/// It canonicalizes `node_modules/<package>` itself, so a link there would
/// be followed: it relies on [`check_npm_package_json`] having refused one
/// first ([`check_npm_install`] keeps that order).
///
/// Residual (`#23456` Minor 5a): on Windows npm's `.bin` holds cmd shims,
/// not links, and the program would be read from `package.json`'s `bin`;
/// npm installs are not run there yet.
fn check_npm_program(dir: &Path, package: &str, expected: &str, program: &Path) -> Result<PathBuf, String> {
    let expected = expected.strip_prefix('v').unwrap_or(expected);
    let mut pkg_dir = dir.join("node_modules");
    for part in package.split('/') {
        pkg_dir.push(part);
    }
    let unresolved = || format!("npm's linked program for {package} could not be resolved: it is not trusted to be {expected}");
    let pkg_real = std::fs::canonicalize(&pkg_dir).map_err(|_| unresolved())?;
    let prog_real = std::fs::canonicalize(program).map_err(|_| unresolved())?;
    // Component by component: `node_modules/ex-tool-evil` never starts
    // `node_modules/ex-tool`.
    if prog_real.starts_with(&pkg_real) && prog_real != pkg_real && prog_real.is_file() {
        Ok(prog_real)
    } else {
        Err(format!("npm's linked program does not belong to {package}: it is not trusted to be {expected}"))
    }
}

/// A release artifact downloaded ([`download`]): a private file (`0600`) in
/// its own private folder, removed with it when this is dropped (an install
/// done, failed or cancelled), and the SHA-256 of every byte written to it,
/// hashed as they came.
struct Downloaded {
    file: PathBuf,
    len: u64,
    sha256: [u8; 32],
    _scratch: Scratch,
}

impl Downloaded {
    /// Its bytes, read in place ([`Mapped`]): never a copy on the heap.
    fn bytes(&self) -> Result<Mapped, String> {
        // SAFETY: `file` is the one [`save_release`] wrote and closed before
        // this was made, in its own `0700` folder (`.download-*`) under the
        // node's `0700` installs, reached by nothing but the node: no code
        // of the node's writes to or truncates it again (its folder is only
        // removed, by `_scratch`, once this is dropped, and the start's
        // sweep [`sweep_orphaned_installs`] runs before any install), and
        // only this machine's own user could reach it from outside.
        unsafe { Mapped::open(&self.file, self.len) }
    }
}

/// A release artifact, over `https://` alone (a redirect too, at most five),
/// no proxy, at most `most` bytes ([`release_caps`]: [`DOWNLOAD_MOST`]
/// unless an audited built-in asks for more), streamed to a private file in
/// a new private folder under `under` and hashed as it is written: never
/// held whole in memory, and nothing reserved for it by what its
/// `Content-Length` says. A body that runs past `most` is refused at the
/// chunk that would, its file removed.
async fn download(url: &str, most: u64, under: &Path) -> Result<Downloaded, String> {
    if !url.starts_with("https://") || url.len() > URL_MOST || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the release's address is not an https address".into());
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::limited(5))
        .timeout(INSTALL_WAIT)
        .build()
        .map_err(|err| format!("the release could not be downloaded: {err}"))?;
    let response = client.get(url).send().await.map_err(|err| format!("the release could not be downloaded: {}", err.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("the release could not be downloaded: it answered {}", response.status().as_u16()));
    }
    if response.content_length().is_some_and(|length| length > most) {
        return Err("the release is larger than an install takes".into());
    }
    let chunks = futures::stream::unfold(Some(response), |response| async move {
        let mut response = response?;
        match response.chunk().await {
            Ok(Some(chunk)) => Some((Ok(chunk), Some(response))),
            Ok(None) => None,
            Err(err) => Some((Err(format!("the release could not be downloaded: {}", err.without_url())), None)),
        }
    });
    save_release(chunks, most, under).await
}

/// Streams a release's body (`chunks`, as [`download`] reads them) to a
/// private file (`0600`, never through a link) in a new private folder
/// (`0700`) under `under`, hashing each chunk as it is written: at most
/// `most` bytes, refused at the chunk that would run past them (its folder
/// removed, as it is on any error or when this is dropped part way).
async fn save_release(chunks: impl futures::Stream<Item = Result<bytes::Bytes, String>>, most: u64, under: &Path) -> Result<Downloaded, String> {
    use futures::StreamExt;
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;
    let mut chunks = std::pin::pin!(chunks);
    let scratch = Scratch(under.join(format!(".download-{}", uuid::Uuid::new_v4().simple())));
    private_dir(&scratch.0)?;
    let file = scratch.0.join("release");
    let mut out = tokio::fs::File::from_std(new_private_file(&file)?);
    let mut hash = sha2::Sha256::new();
    let mut len = 0u64;
    let wrote = |err: std::io::Error| format!("the release could not be saved: {err}");
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        if len + chunk.len() as u64 > most {
            return Err("the release is larger than an install takes".into());
        }
        hash.update(&chunk);
        out.write_all(&chunk).await.map_err(wrote)?;
        len += chunk.len() as u64;
    }
    out.flush().await.map_err(wrote)?;
    drop(out);
    Ok(Downloaded { file, len, sha256: hash.finalize().into(), _scratch: scratch })
}

/// A new file at `path`, `0600`, never through a link there.
fn new_private_file(path: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    options.open(path).map_err(|err| format!("the release could not be saved: {err}"))
}

/// A downloaded release's file, read in place: mapped read-only
/// (`MAP_PRIVATE`), so its pages are the file's own, read as they are
/// touched and given back under memory pressure, never a heap copy of up to
/// [`RELEASE_DOWNLOAD_CEILING`]. Only ever a file [`download`] wrote, in its
/// own `0700` folder under the node's private installs ([`Downloaded::bytes`]),
/// or a sweep's own fetched file in a test: [`Mapped::open`] is `unsafe`
/// because a slice of a map is only sound while nothing writes to or
/// truncates the file under it (a write would change bytes already read
/// as `&[u8]`; a truncation would end the node with `SIGBUS`).
#[cfg(unix)]
struct Mapped {
    at: *mut libc::c_void,
    len: usize,
}

#[cfg(unix)]
impl Mapped {
    /// The file at `path`, which must be `len` bytes, as downloaded.
    ///
    /// # Safety
    ///
    /// Nothing (this process or another) may write to or truncate the file
    /// at `path` while the `Mapped` returned lives: its bytes are lent out
    /// as `&[u8]`, which must never change under the borrow. Its length is
    /// checked once, here, and never again.
    unsafe fn open(path: &Path, len: u64) -> Result<Self, String> {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::io::AsRawFd;
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(path).map_err(|err| format!("the release could not be read: {err}"))?;
        let meta = file.metadata().map_err(|err| format!("the release could not be read: {err}"))?;
        if !meta.is_file() || meta.len() != len {
            return Err("the release changed after it was downloaded: nothing was installed".into());
        }
        let len = usize::try_from(len).map_err(|_| "the release is larger than this machine can read")?;
        if len == 0 {
            return Ok(Self { at: std::ptr::null_mut(), len: 0 });
        }
        // SAFETY: a read-only private map of `len` bytes (the file's own
        // length, checked just now) of a descriptor open for reading; the
        // descriptor may close once mapped, and `Drop` unmaps exactly this.
        // That its bytes never change under the map is the caller's
        // (`# Safety`).
        let at = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        if at == libc::MAP_FAILED {
            return Err(format!("the release could not be read: {}", std::io::Error::last_os_error()));
        }
        Ok(Self { at, len })
    }
}

#[cfg(unix)]
impl std::ops::Deref for Mapped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `at` is a live read-only map of `len` bytes, unmapped
        // only when this is dropped, which the borrow outlives not.
        unsafe { std::slice::from_raw_parts(self.at.cast::<u8>(), self.len) }
    }
}

#[cfg(unix)]
impl Drop for Mapped {
    fn drop(&mut self) {
        if self.len > 0 {
            // SAFETY: unmapping the map `open` made, once.
            unsafe { libc::munmap(self.at, self.len) };
        }
    }
}

/// Elsewhere (the node installs releases on macOS and Linux), read whole.
#[cfg(not(unix))]
struct Mapped(Vec<u8>);

#[cfg(not(unix))]
impl Mapped {
    /// As on unix, read whole instead.
    ///
    /// # Safety
    ///
    /// None needed here (a heap copy); `unsafe` so its callers are the
    /// same everywhere.
    unsafe fn open(path: &Path, len: u64) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|err| format!("the release could not be read: {err}"))?;
        if bytes.len() as u64 != len {
            return Err("the release changed after it was downloaded: nothing was installed".into());
        }
        Ok(Self(bytes))
    }
}

#[cfg(not(unix))]
impl std::ops::Deref for Mapped {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

/// Whether `bytes` hash to `expected` ([`sha256_pinned`]).
#[cfg(all(test, unix))]
fn sha256_matches(bytes: &[u8], expected: &str) -> Result<(), String> {
    use sha2::Digest;
    sha256_pinned(&sha2::Sha256::digest(bytes).into(), expected)
}

/// Whether a release's SHA-256, `found` as it was downloaded
/// ([`Downloaded::sha256`]), is `expected` (64 lowercase hex characters),
/// compared in constant time.
fn sha256_pinned(found: &[u8; 32], expected: &str) -> Result<(), String> {
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err("the release's pinned SHA-256 is not 64 lowercase hex characters".into());
    }
    let found: String = found.iter().map(|b| format!("{b:02x}")).collect();
    if constant_time_eq(found.as_bytes(), expected.as_bytes()) { Ok(()) } else { Err("the release's SHA-256 is not the one pinned: nothing was installed".into()) }
}

/// [`stage_release_within`] under the machine's own caps ([`RELEASE_CAPS`]).
#[cfg(all(test, unix))]
fn stage_release(bytes: &[u8], asset_path: Option<&str>, program: &str, staging: &Path) -> Result<String, String> {
    stage_release_within(bytes, asset_path, program, staging, RELEASE_CAPS)
}

/// Puts a downloaded release (its SHA-256 already checked) into `staging`,
/// a new private folder, and says the program's path in it: the one the
/// manifest pins in the archive, the only file of its name in an archive
/// that pins none, or the artifact itself. The program is a regular file
/// there, made `0755`; a JAR ([`is_jar`], what `java -jar` runs) `0644`,
/// never run itself. An archive is unpacked under `caps`
/// ([`release_caps`]). A JAR the manifest pins no path in an archive for
/// is the artifact itself, written as it came: never unpacked, though it
/// starts as a zip does.
fn stage_release_within(bytes: &[u8], asset_path: Option<&str>, program: &str, staging: &Path, caps: UnpackCaps) -> Result<String, String> {
    let jar = is_jar(program);
    let inside = match asset_path {
        Some(path) => {
            unpack_within(bytes, staging, caps)?;
            path.to_owned()
        }
        None if jar => {
            // One file, held to a file's cap and the whole's, as a bare
            // program is; and a JAR, a zip, from its first bytes: a release
            // that is not one fails here, once, never installed to fail in
            // the JVM and be fetched again on every install.
            if bytes.len() as u64 > caps.entry.min(caps.total) {
                return Err("the release unpacks to more than an install takes".into());
            }
            if !bytes.starts_with(JAR_MAGIC) {
                return Err(format!("the release is not a JAR, as {program} says it is: nothing was installed"));
            }
            write_new(&staging.join(program), bytes, false)?;
            program.to_owned()
        }
        None if looks_archived(bytes) => {
            unpack_within(bytes, staging, caps)?;
            found_in(staging, program)?
        }
        None => {
            // A bare program is one file: held to a file's cap and the
            // whole's, as an archive's files are.
            if bytes.len() as u64 > caps.entry.min(caps.total) {
                return Err("the release unpacks to more than an install takes".into());
            }
            write_new(&staging.join(program), bytes, true)?;
            program.to_owned()
        }
    };
    install_relative(&inside)?;
    match std::fs::symlink_metadata(staging.join(&inside)) {
        Ok(meta) if meta.is_file() => set_mode(&staging.join(&inside), if jar { 0o644 } else { 0o755 })?,
        _ => return Err(format!("the release holds no {inside}")),
    }
    Ok(inside)
}

/// Whether an install's program is a JAR (`.jar`, any case, with a name
/// before it): a file `java -jar` reads, never a program run itself.
fn is_jar(program: &str) -> bool {
    let lower = program.to_ascii_lowercase();
    lower.len() > ".jar".len() && lower.ends_with(".jar")
}

/// How a JAR pointer starts ([`format_jar_pointer`]): its format's version.
const JAR_POINTER_PREFIX: &str = "pill-jar-v1:";

/// The most a JAR pointer file holds: a pointer is a short path, never a
/// JAR's bytes.
const JAR_POINTER_MOST: u64 = 1024;

/// Whether `part` may be one folder or file name of a JAR pointer: a plain
/// name, never empty, `.` or `..`, nor holding a separator (`/`, `\`), a
/// drive's or stream's `:` or a control character.
#[cfg_attr(unix, allow(dead_code))]
fn jar_pointer_part(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

/// Pill's link to a built-in's JAR where it can make no link (Windows): a
/// small text file in its installs ([`BIN`]) naming the JAR by its path in
/// Pill's installs, `pill-jar-v1:<plugin>/<version>/<path>` and a line
/// break, so the JAR runs from its version's folder as a linked one does
/// ([`resolve_jar_pointer`]), never a copy outside it. Refused unless
/// `installs_at` is a real folder of its own and `target`, its real path,
/// is a regular `.jar` file inside one install's version folder, every
/// name on the way plain ([`jar_pointer_part`]). Built on every platform so
/// it is tested on each; run where links are not.
#[cfg_attr(unix, allow(dead_code))]
fn format_jar_pointer(installs_at: &Path, target: &Path) -> Result<String, String> {
    match std::fs::symlink_metadata(installs_at) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => return Err("the folder Pill installs releases in is not a folder of its own (a link or a file)".into()),
        Err(err) => return Err(format!("the folder Pill installs releases in cannot be read: {}", err.kind())),
    }
    let installs = std::fs::canonicalize(installs_at).map_err(|err| format!("the folder Pill installs releases in cannot be read: {}", err.kind()))?;
    let real = std::fs::canonicalize(target).map_err(|err| format!("the JAR cannot be read: {}", err.kind()))?;
    let rest = real.strip_prefix(&installs).map_err(|_| "the JAR is not in Pill's installs".to_owned())?;
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.components() {
        let std::path::Component::Normal(name) = part else { return Err("the JAR's path in Pill's installs is not plain".into()) };
        match name.to_str() {
            Some(name) if jar_pointer_part(name) => parts.push(name),
            _ => return Err("the JAR's path in Pill's installs is not plain".into()),
        }
    }
    if parts.len() < 3 {
        return Err("the JAR is not in an install's own folder".into());
    }
    if !std::fs::metadata(&real).is_ok_and(|meta| meta.is_file()) || !real.file_name().and_then(|file| file.to_str()).is_some_and(is_jar) {
        return Err("the JAR is not a regular .jar file".into());
    }
    Ok(format!("{JAR_POINTER_PREFIX}{}\n", parts.join("/")))
}

/// A JAR pointer file's text, read at most [`JAR_POINTER_MOST`] bytes of a
/// regular file: none when it is gone; refused when it is bigger (a JAR
/// copied there, never a pointer) or not UTF-8. `name`: the pinned JAR, as
/// said.
#[cfg_attr(unix, allow(dead_code))]
fn read_jar_pointer_file(at: &Path, name: &str) -> Result<Option<String>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(at) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("the pinned JAR {name} cannot be read: {}", err.kind())),
    };
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(format!("the pinned JAR {name} is not a regular .jar file"));
    }
    let mut bytes = Vec::new();
    file.take(JAR_POINTER_MOST + 1).read_to_end(&mut bytes).map_err(|err| format!("the pinned JAR {name} cannot be read: {}", err.kind()))?;
    if bytes.len() as u64 > JAR_POINTER_MOST {
        return Err(format!("the pinned JAR {name} is not in Pill's installs"));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| format!("the pinned JAR {name} is not in Pill's installs"))
}

/// The JAR a pointer's `text` names in Pill's installs (`installs_real`,
/// its real path), as [`Runner::pinned_jar`] reads a link there: its
/// version's folder and its real path; none while it is gone (an install
/// removed: not installed). Refused, fail closed, unless it is
/// `pill-jar-v1:` and plain names ([`jar_pointer_part`]) joined by `/`,
/// at least `<plugin>/<version>/<file>`, and its real path is still in
/// that very install's version folder (no link inside Pill's installs
/// leads out of it, nor to another version) and a regular `.jar` file.
#[cfg_attr(unix, allow(dead_code))]
fn resolve_jar_pointer(installs_real: &Path, name: &str, text: &str) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let not_in = || format!("the pinned JAR {name} is not in Pill's installs");
    let Some(body) = text.strip_prefix(JAR_POINTER_PREFIX) else { return Err(not_in()) };
    let body = body.strip_suffix('\n').map_or(body, |line| line.strip_suffix('\r').unwrap_or(line));
    let parts: Vec<&str> = body.split('/').collect();
    if !parts.iter().all(|part| jar_pointer_part(part)) {
        return Err(not_in());
    }
    let [plugin, version, _, ..] = parts.as_slice() else {
        return Err(format!("the pinned JAR {name} is not in an install's own folder"));
    };
    let at = parts.iter().fold(installs_real.to_path_buf(), |at, part| at.join(part));
    let real = match std::fs::canonicalize(&at) {
        Ok(real) => real,
        // Its install removed: not installed.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("the pinned JAR {name} cannot be read: {}", err.kind())),
    };
    let held: Option<Vec<&std::ffi::OsStr>> = real.strip_prefix(installs_real).ok().map(|rest| rest.components().map(|part| part.as_os_str()).collect());
    match held.as_deref() {
        Some([real_plugin, real_version, _, ..]) if *real_plugin == std::ffi::OsStr::new(plugin) && *real_version == std::ffi::OsStr::new(version) => {}
        _ => return Err(not_in()),
    }
    if !std::fs::metadata(&real).is_ok_and(|meta| meta.is_file()) || !real.file_name().and_then(|file| file.to_str()).is_some_and(is_jar) {
        return Err(format!("the pinned JAR {name} is not a regular .jar file"));
    }
    Ok(Some((installs_real.join(plugin).join(version), real)))
}

/// Whether an installed file may be linked again as `program`: runnable,
/// and never an archive. A node from before `.tar.xz` releases were
/// unpacked wrote Linear's archive itself as the program (`0755`, the same
/// version), so a kept file is read first and an archive is installed
/// again, unpacked (`#20329` Review 1 P2-3). A JAR ([`is_jar`]) is a
/// regular file of its own (never a link) that starts as a JAR does, a
/// zip: never runnable itself (`0644`), and a zip is what it is.
fn kept_program(at: &Path, program: &str) -> bool {
    use std::io::Read;
    let jar = is_jar(program);
    if jar {
        if !std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_file()) {
            return false;
        }
    } else if !crate::setup::runnable(at) {
        return false;
    }
    let mut head = Vec::with_capacity(512);
    match std::fs::File::open(at).and_then(|file| file.take(512).read_to_end(&mut head)) {
        Ok(_) if jar => head.starts_with(JAR_MAGIC),
        Ok(_) => !looks_archived(&head),
        Err(_) => false,
    }
}

/// A JAR's first bytes: a zip's local file header.
const JAR_MAGIC: &[u8] = b"PK\x03\x04";

/// An xz stream's magic number: a `.tar.xz` release (Linear's) starts so.
const XZ_MAGIC: &[u8] = &[0xfd, b'7', b'z', b'X', b'Z', 0x00];

/// The most memory one block of an xz stream may ask for to be read (its
/// dictionary and the decoder's own), in KiB: 256 MiB, four times what
/// `xz -9` uses. A stream that asks for more is refused before anything is
/// allocated for it.
const XZ_MEM_MOST_KB: u32 = 256 * 1024;

/// A zstd frame's magic number: a `.tar.zst` release (Lean's) starts so.
const ZSTD_MAGIC: &[u8] = &[0x28, 0xb5, 0x2f, 0xfd];

/// The largest window one frame of a zstd stream may ask for: 128 MiB, what
/// `zstd -d` decodes without `--long` (2^27). A frame that asks for more is
/// refused before anything is allocated for it.
const ZSTD_WINDOW_MOST: u64 = 128 * 1024 * 1024;

/// Whether `bytes` start a zstd stream: a frame, or a skippable frame
/// (magic `0x184D2A50` to `0x184D2A5F`, which `pzstd` writes first).
fn zstd_start(bytes: &[u8]) -> bool {
    bytes.starts_with(ZSTD_MAGIC) || bytes.get(..4).is_some_and(|b| b[0] & 0xf0 == 0x50 && b[1..] == [0x2a, 0x4d, 0x18])
}

/// Whether `bytes` are an archive (gzip, xz, zstd, zip, tar or a macOS
/// `.pkg`), never a program.
fn looks_archived(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b]) || bytes.starts_with(XZ_MAGIC) || zstd_start(bytes) || bytes.starts_with(b"PK\x03\x04") || bytes.get(257..262) == Some(b"ustar") || pill_macpkg::is_pkg(bytes)
}

/// A zstd stream read as `zstd -d` reads it ([`unpack_within`]): every frame one
/// after the other as one stream, skippable frames passed over, each
/// frame's window held to [`ZSTD_WINDOW_MOST`]. Anything else between
/// frames (garbage, a frame cut short) is an error, never a clean end.
struct ZstdFrames<'a> {
    rest: &'a [u8],
    frame: Option<ruzstd::decoding::StreamingDecoder<&'a [u8], ruzstd::decoding::FrameDecoder>>,
}

impl<'a> ZstdFrames<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes, frame: None }
    }

    /// Starts the next frame, if there is one: false at the end.
    fn next_frame(&mut self) -> std::io::Result<bool> {
        let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_owned());
        loop {
            if self.rest.is_empty() {
                return Ok(false);
            }
            let magic = self.rest.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| bad("a zstd frame cut short"))?;
            if magic & 0xffff_fff0 == 0x184d_2a50 {
                let length = self.rest.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| bad("a skippable frame cut short"))?;
                self.rest = length.checked_add(8).and_then(|end| self.rest.get(end..)).ok_or_else(|| bad("a skippable frame cut short"))?;
                continue;
            }
            if !self.rest.starts_with(ZSTD_MAGIC) {
                return Err(bad("data that is not a zstd frame"));
            }
            let source: &'a [u8] = std::mem::take(&mut self.rest);
            let frame = ruzstd::decoding::StreamingDecoder::new_with_max_window_size(source, ZSTD_WINDOW_MOST).map_err(|err| bad(&err.to_string()))?;
            self.frame = Some(frame);
            return Ok(true);
        }
    }
}

impl std::io::Read for ZstdFrames<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(frame) = self.frame.as_mut() {
                let read = frame.read(buf)?;
                if read > 0 {
                    return Ok(read);
                }
                // This frame is done: what it did not read is the rest.
                if let Some(done) = self.frame.take() {
                    self.rest = done.into_inner();
                }
            }
            if !self.next_frame()? {
                return Ok(0);
            }
        }
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|err| err.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Writes `bytes` to a new file at `path`, never following a link there:
/// `0755` when `runs`, else `0644`.
fn write_new(path: &Path, bytes: &[u8], runs: bool) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if runs { 0o755 } else { 0o644 }).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = runs;
    let mut out = options.open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    out.write_all(bytes).and_then(|()| out.sync_all()).map_err(|err| format!("{}: {err}", path.display()))
}

/// The one file named `program` in an unpacked release, as a path inside
/// `root`: the shallowest, never through a link; an error where there is
/// none, or two as shallow.
fn found_in(root: &Path, program: &str) -> Result<String, String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut folders = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((folder, prefix, depth)) = folders.pop() {
        if depth > 8 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            let inside = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if meta.is_dir() {
                folders.push((entry.path(), inside, depth + 1));
            } else if meta.is_file() && name == program {
                found.push((depth, inside));
            }
        }
    }
    found.sort();
    match found.as_slice() {
        [] => Err(format!("the release holds no {program}")),
        [(depth, _), (next, _), ..] if depth == next => Err(format!("the release holds more than one {program}, and its manifest names none")),
        [(_, inside), ..] => Ok(inside.clone()),
    }
}

/// An archive entry's name as a path inside `into`: plain parts alone (no
/// `..`, no root, no drive), `.` parts left out. None for the folder itself.
fn entry_at(into: &Path, name: &Path) -> Result<Option<PathBuf>, String> {
    let mut parts = Vec::new();
    for part in name.components() {
        match part {
            std::path::Component::Normal(part) => parts.push(part.to_owned()),
            std::path::Component::CurDir => {}
            _ => return Err(format!("the release holds {}, which is outside its folder", name.display())),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.iter().fold(into.to_path_buf(), |at, part| at.join(part))))
}

/// [`unpack_within`] under the machine's own caps ([`RELEASE_CAPS`]).
#[cfg(all(test, unix))]
fn unpack(bytes: &[u8], into: &Path) -> Result<(), String> {
    unpack_within(bytes, into, RELEASE_CAPS)
}

/// Unpacks a release archive (a tar, gzipped, xz- or zstd-compressed or
/// neither, a zip, or a macOS `.pkg`'s payload) into `into`,
/// a new private folder: only plain files, folders and symbolic links, each
/// a plain relative path that stays inside it (no `..`, no root, no hard
/// link, no device; a link only as [`Links`] allows), within `caps`:
/// [`RELEASE_CAPS`] ([`UNPACK_MOST`] in all, [`UNPACK_ENTRY_MOST`] each and
/// [`UNPACK_ENTRIES_MOST`] entries), or an audited built-in's own total
/// ([`release_caps`]).
fn unpack_within(bytes: &[u8], into: &Path, caps: UnpackCaps) -> Result<(), String> {
    use std::io::Read;
    if bytes.starts_with(b"PK\x03\x04") {
        return unzip(bytes, into, caps);
    }
    if pill_macpkg::is_pkg(bytes) {
        return unpkg(bytes, into, caps);
    }
    // Every member of a gzip, as `gzip -d` reads it (the plugin's
    // extractor too); every stream of an xz, as `xz -d` reads it, each
    // block's memory held to [`XZ_MEM_MOST_KB`]; every frame of a zstd,
    // as `zstd -d` reads it, each window held to [`ZSTD_WINDOW_MOST`]. Each
    // is read as a stream under the same caps as a plain tar: never
    // inflated whole.
    let reader: Box<dyn Read + '_> = if bytes.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::MultiGzDecoder::new(bytes))
    } else if bytes.starts_with(XZ_MAGIC) {
        Box::new(lzma_rust2::XzReader::new_mem_limit(bytes, true, XZ_MEM_MOST_KB))
    } else if zstd_start(bytes) {
        Box::new(ZstdFrames::new(bytes))
    } else {
        Box::new(bytes)
    };
    untar(reader, into, caps)
}

/// Unpacks a tar, read from `reader` as a stream ([`unpack_within`]), into `into`
/// under `caps`: each entry's size checked before a byte of it is read,
/// then what is read held to it ([`write_new_reader`]), so a compressed
/// stream that would inflate past them is cut off, never held whole.
fn untar(reader: impl std::io::Read, into: &Path, caps: UnpackCaps) -> Result<(), String> {
    // The whole stream held too, past the entries' own caps: what the tar
    // reader decompresses for itself (PAX and GNU long-name payloads, the
    // bodies of entries skipped) never runs past the caps and 64 MiB of
    // headers and padding (`#20329` Review 1 M1).
    let mut archive = tar::Archive::new(reader.take(caps.total.saturating_add(UNTAR_HEADROOM)));
    let (mut total, mut count) = (0u64, 0usize);
    let mut links = Links::default();
    for entry in archive.entries().map_err(|err| format!("the release does not unpack: {err}"))? {
        let mut entry = entry.map_err(|err| format!("the release does not unpack: {err}"))?;
        count += 1;
        if count > caps.entries {
            return Err("the release holds too many files".into());
        }
        let name = entry.path().map_err(|err| format!("the release does not unpack: {err}"))?.into_owned();
        let Some(at) = entry_at(into, &name)? else { continue };
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&at).map_err(|err| format!("{}: {err}", name.display()))?;
            continue;
        }
        if kind.is_symlink() {
            let target = entry.link_name().map_err(|err| format!("the release does not unpack: {err}"))?.and_then(|target| target.to_str().map(str::to_owned)).ok_or_else(|| format!("the release holds {}, a link to nothing it names", name.display()))?;
            links.add(into, &at, &name.to_string_lossy(), target)?;
            continue;
        }
        if !(kind.is_file() || kind == tar::EntryType::Continuous) {
            if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() || kind.is_gnu_longname() {
                continue;
            }
            return Err(format!("the release holds {}, which is not a plain file or folder", name.display()));
        }
        // The size it will read (a PAX `size` overrides the header's), and
        // then what it read: each held to both caps, streamed to its file,
        // never held whole.
        let room = caps.entry.min(caps.total - total);
        if entry.size() > room {
            return Err("the release unpacks to more than an install takes".into());
        }
        if let Some(parent) = at.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", name.display()))?;
        }
        let runs = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
        let said = entry.size();
        let written = write_new_reader(&at, &mut entry, runs, room)?;
        // A stream that ends before the entry does (a decoder that stops
        // clean at a cut): never a program cut short left to run.
        if written != said {
            let _ = std::fs::remove_file(&at);
            return Err(format!("the release does not unpack: {} is cut short", name.display()));
        }
        total += written;
    }
    links.make(into)
}

/// Streams `from` to a new file at `path` ([`write_new`]), at most `most`
/// bytes: past that, the file is removed and it is refused. Says how many
/// were written.
fn write_new_reader(path: &Path, from: &mut dyn std::io::Read, runs: bool, most: u64) -> Result<u64, String> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if runs { 0o755 } else { 0o644 }).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(not(unix))]
    let _ = runs;
    let mut out = options.open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let written = std::io::copy(&mut from.take(most.saturating_add(1)), &mut out).and_then(|written| out.sync_all().map(|()| written));
    match written {
        Ok(written) if written <= most => Ok(written),
        Ok(_) => {
            drop(out);
            let _ = std::fs::remove_file(path);
            Err("the release unpacks to more than an install takes".into())
        }
        Err(err) => {
            drop(out);
            let _ = std::fs::remove_file(path);
            Err(format!("{}: {err}", path.display()))
        }
    }
}

/// Unpacks a macOS flat installer package ([`unpack_within`]): only its one
/// component's `Payload`, streamed out of its gzip cpio by `pill_macpkg`,
/// under a tar's rules (each entry inside `into`, within the same caps) but
/// stricter on links: plain files and folders alone, every symbolic link
/// refused (a tar or a zip keeps links inside its folder, [`Links`]). Its
/// preinstall and postinstall scripts and installer JavaScript are never
/// read, let alone run, and nothing goes where macOS' `installer` would put
/// it.
fn unpkg(bytes: &[u8], into: &Path, caps: UnpackCaps) -> Result<(), String> {
    let (mut total, mut count) = (0u64, 0usize);
    pill_macpkg::read_payload(bytes, |name, kind, body| -> Result<(), String> {
        count += 1;
        if count > caps.entries {
            return Err("the release holds too many files".into());
        }
        let Some(at) = entry_at(into, Path::new(name))? else { return Ok(()) };
        match kind {
            pill_macpkg::EntryKind::Dir => std::fs::create_dir_all(&at).map_err(|err| format!("{name}: {err}")),
            pill_macpkg::EntryKind::File { executable } => {
                if let Some(parent) = at.parent() {
                    std::fs::create_dir_all(parent).map_err(|err| format!("{name}: {err}"))?;
                }
                total += write_new_reader(&at, body, executable, caps.entry.min(caps.total - total))?;
                Ok(())
            }
            pill_macpkg::EntryKind::Symlink(_) | pill_macpkg::EntryKind::Special(_) => Err(format!("the release holds {name}, which is not a plain file or folder")),
        }
    })
}

/// Unpacks a zip ([`unpack_within`]): read from its central directory, each entry
/// stored or deflated, never encrypted, never ZIP64; each checked against
/// its local header's name and its size. A symbolic link (by its Unix
/// mode, its body its target) is kept only as [`Links`] allows.
fn unzip(bytes: &[u8], into: &Path, caps: UnpackCaps) -> Result<(), String> {
    use std::io::Read;
    let bad = |why: &str| format!("the release's zip does not unpack: {why}");
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| bad("it is cut short"));
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| bad("it is cut short"));
    // The end of its central directory: in the last 64 KiB and 22 bytes.
    let floor = bytes.len().saturating_sub(65_535 + 22);
    let end = (floor..bytes.len().saturating_sub(21)).rev().find(|at| bytes[*at..].starts_with(&[0x50, 0x4b, 0x05, 0x06])).ok_or_else(|| bad("it has no central directory"))?;
    let count = u16_at(end + 10)?;
    let (size, start) = (u32_at(end + 12)?, u32_at(end + 16)?);
    if count == 0xffff || size == u32::MAX || start == u32::MAX {
        return Err(bad("it is a ZIP64 archive"));
    }
    if count > caps.entries {
        return Err("the release holds too many files".into());
    }
    let mut at = start as usize;
    let mut total = 0u64;
    let mut links = Links::default();
    for _ in 0..count {
        if u32_at(at)? != 0x0201_4b50 {
            return Err(bad("an entry of its directory is not one"));
        }
        let (flags, method) = (u16_at(at + 8)?, u16_at(at + 10)?);
        let (packed, unpacked) = (u64::from(u32_at(at + 20)?), u64::from(u32_at(at + 24)?));
        let (name_len, extra_len, comment_len) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?);
        let mode = u32_at(at + 38)? >> 16;
        let local_at = u32_at(at + 42)?;
        let local = local_at as usize;
        let name_bytes = bytes.get(at + 46..at + 46 + name_len).ok_or_else(|| bad("it is cut short"))?;
        let name = std::str::from_utf8(name_bytes).map_err(|_| bad("an entry's name is not UTF-8"))?.replace('\\', "/");
        at += 46 + name_len + extra_len + comment_len;
        if flags & 1 != 0 {
            return Err(bad("an entry is encrypted"));
        }
        // An entry's sizes or place given in ZIP64 fields instead.
        if packed == u64::from(u32::MAX) || unpacked == u64::from(u32::MAX) || local_at == u32::MAX {
            return Err(bad("it is a ZIP64 archive"));
        }
        let link = mode & 0o170_000 == 0o120_000;
        let Some(path) = entry_at(into, Path::new(&name))? else { continue };
        if !link && (name.ends_with('/') || mode & 0o170_000 == 0o040_000) {
            std::fs::create_dir_all(&path).map_err(|err| format!("{name}: {err}"))?;
            continue;
        }
        if link && unpacked > LINK_TARGET_MOST as u64 {
            return Err(format!("the release holds {name}, a link whose target is over {LINK_TARGET_MOST} bytes"));
        }
        if !link && mode != 0 && mode & 0o170_000 != 0o100_000 && mode & 0o170_000 != 0 {
            return Err(format!("the release holds {name}, which is not a plain file or folder"));
        }
        total = total.saturating_add(unpacked);
        if unpacked > caps.entry || total > caps.total {
            return Err("the release unpacks to more than an install takes".into());
        }
        // Its local header names it the same, and its data follows.
        if u32_at(local)? != 0x0403_4b50 || u16_at(local + 26)? != name_len || bytes.get(local + 30..local + 30 + name_len) != Some(name_bytes) {
            return Err(bad("an entry's header does not match its directory"));
        }
        let data_at = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let data = bytes.get(data_at..data_at.saturating_add(usize::try_from(packed).map_err(|_| bad("an entry is too large"))?)).ok_or_else(|| bad("it is cut short"))?;
        let mut body = Vec::with_capacity(usize::try_from(unpacked).unwrap_or(0));
        match method {
            0 => body.extend_from_slice(data),
            8 => {
                flate2::read::DeflateDecoder::new(data).take(unpacked.saturating_add(1)).read_to_end(&mut body).map_err(|err| format!("{name}: {err}"))?;
            }
            _ => return Err(bad("an entry is compressed in a way it does not read")),
        }
        if body.len() as u64 != unpacked {
            return Err(bad("an entry's size is not the one it says"));
        }
        // A link's body is its target, made once every file is.
        if link {
            let target = String::from_utf8(body).map_err(|_| bad("a link's target is not UTF-8"))?;
            links.add(into, &path, &name, target)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{name}: {err}"))?;
        }
        write_new(&path, &body, mode & 0o111 != 0)?;
    }
    links.make(into)
}

/// The longest link target a release may hold.
const LINK_TARGET_MOST: usize = 4096;

/// The symbolic links a release holds (Pandoc's `pandoc-lua`, Baku's
/// `libIex.so`), made only once every file and folder of it is, so nothing
/// it unpacks is ever written through one ([`untar`], [`unzip`]). Each
/// target must be relative and, read as written from where its link is,
/// never climb above the folder; each link is made only where no link
/// stands on its way; and once all are made, each must resolve, links
/// followed, to something inside the folder (a link to nothing, or out
/// through another link, is refused).
#[derive(Default)]
struct Links(Vec<(String, PathBuf, String)>);

impl Links {
    /// Keeps the link at `at` (inside `into`, named `name` in the
    /// release) to `target`, once its target is checked as written.
    fn add(&mut self, into: &Path, at: &Path, name: &str, target: String) -> Result<(), String> {
        let relative = at.strip_prefix(into).map_err(|_| format!("the release holds {name}, which is outside its folder"))?;
        // The target is never said back: it is the release's text, not ours.
        if target.len() > LINK_TARGET_MOST {
            return Err(format!("the release holds {name}, a link whose target is over {LINK_TARGET_MOST} bytes"));
        }
        if !link_stays_inside(relative, &target) {
            return Err(format!("the release holds {name}, a link out of its folder"));
        }
        self.0.push((name.to_owned(), at.to_path_buf(), target));
        Ok(())
    }

    /// Makes every link kept, then checks where each resolves.
    fn make(self, into: &Path) -> Result<(), String> {
        if self.0.is_empty() {
            return Ok(());
        }
        #[cfg(unix)]
        {
            let root = std::fs::canonicalize(into).map_err(|err| err.to_string())?;
            for (name, at, target) in &self.0 {
                let relative = at.strip_prefix(into).map_err(|_| format!("the release holds {name}, which is outside its folder"))?;
                // Its folders: made where missing, never through a link.
                let mut folder = into.to_path_buf();
                if let Some(parent) = relative.parent() {
                    for part in parent.components() {
                        folder.push(part);
                        match std::fs::symlink_metadata(&folder) {
                            Ok(meta) if meta.is_dir() => {}
                            Ok(_) => return Err(format!("the release holds {name}, under a link or a file")),
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&folder).map_err(|err| format!("{name}: {err}"))?,
                            Err(err) => return Err(format!("{name}: {err}")),
                        }
                    }
                }
                std::os::unix::fs::symlink(target, at).map_err(|err| format!("{name}: {err}"))?;
            }
            for (name, at, _) in &self.0 {
                match std::fs::canonicalize(at) {
                    Ok(real) if real.starts_with(&root) => {}
                    _ => return Err(format!("the release holds {name}, a link out of its folder or to nothing")),
                }
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _ = into;
            Err(format!("the release holds {}, a link this machine does not make", self.0[0].0))
        }
    }
}

/// Whether a link at `link` (relative to the folder) to `target` stays in
/// the folder, read as written: relative, no `\` or NUL, `..` never above
/// the folder.
fn link_stays_inside(link: &Path, target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains(['\\', '\0']) {
        return false;
    }
    let mut depth = link.parent().map_or(0, |parent| parent.components().count());
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => match depth.checked_sub(1) {
                Some(up) => depth = up,
                None => return false,
            },
            _ => depth += 1,
        }
    }
    true
}

/// Makes `file` `0600`, as the file it names now: opened without following
/// a link (one swapped in after it was moved is refused), then its mode set
/// on what was opened.
fn private_file(file: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let opened = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(file).map_err(|err| err.to_string())?;
        opened.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|err| err.to_string())?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

// ------------------------------------------------------- the owner's plugins

/// The icon a custom plugin's package may carry: the plugin's own limit
/// (`pill_plugin::integration::ICON_MOST`), the one the hub holds it to.
const PLUGIN_ICON_MOST: u64 = pill_proto::integrations_exec::PLUGIN_ICON_MOST as u64;

/// The person's own home folder, as a plugin's `~/` names it: the node's
/// `PILL_NODE_REAL_HOME` or `HOME`, else `USERPROFILE` on Windows. Never
/// changed for this.
fn plugin_home() -> PathBuf {
    let home = crate::harness_tools::real_home();
    if !home.as_os_str().is_empty() {
        return home;
    }
    std::env::var_os("USERPROFILE").filter(|home| !home.is_empty()).map(PathBuf::from).unwrap_or_default()
}

/// Opens a file to read without following a link at its last part and
/// without waiting on a FIFO: a name swapped after it was checked is
/// refused, never followed. What was opened is checked again by the caller.
fn open_plugin_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

/// One of the owner's own plugin files ([`IntegrationOp::PluginCheck`]),
/// read strictly: `file` is an absolute path or one under `~/` (`home`,
/// never another person's `~name/`); once every link is followed it is
/// still a regular file named [`PLUGIN_FILE`], no bigger than
/// [`MAX_PLUGIN_MANIFEST_BYTES`]; its text is a JSON object of the
/// `integration` kind that does not say it is built in, its id a custom
/// plugin's (never `dev.pill` or `dev.pill.*`), and its icon, when it names
/// one, an SVG file inside its own folder. The text as written, the real
/// path and the icon's SVG text (`None` when it names none): the hub checks
/// them again in full before it keeps them.
pub fn plugin_check(file: &str, home: &Path) -> Result<(String, PathBuf, Option<String>), String> {
    use pill_proto::integrations_exec::{is_reserved_built_in_id, plugin_path_check, reserved_id_refused, MAX_PLUGIN_MANIFEST_BYTES, PLUGIN_FILE};
    use std::io::Read;
    plugin_path_check(file)?;
    let file = file.trim();
    let given = if let Some(rest) = file.strip_prefix("~/").or_else(|| file.strip_prefix("~\\")) {
        if home.as_os_str().is_empty() || !home.is_absolute() {
            return Err("this machine's home folder is not known: give the file's full path".into());
        }
        home.join(rest)
    } else if file.starts_with('~') {
        return Err("give the file's full path, or one under your own ~/".into());
    } else {
        PathBuf::from(file)
    };
    if !given.is_absolute() {
        return Err("give the file's full path".into());
    }
    let canonical = std::fs::canonicalize(&given).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory".to_owned(),
        _ => format!("the file cannot be read: {err}"),
    })?;
    // A link to anything else (`/etc/passwd`, a `.env`) is refused by
    // where it really leads.
    if canonical.file_name() != Some(std::ffi::OsStr::new(PLUGIN_FILE)) {
        return Err(format!("that path leads to a file not named {PLUGIN_FILE}"));
    }
    let meta = std::fs::symlink_metadata(&canonical).map_err(|err| format!("the file cannot be read: {err}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("{PLUGIN_FILE} is not a regular file (a folder, a FIFO, a socket or a device)"));
    }
    if meta.len() > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(format!("{PLUGIN_FILE} is bigger than {} KiB", MAX_PLUGIN_MANIFEST_BYTES / 1024));
    }
    let opened = open_plugin_file(&canonical).map_err(|err| format!("the file cannot be read: {err}"))?;
    match opened.metadata() {
        Ok(at) if at.is_file() => {}
        Ok(_) => return Err(format!("{PLUGIN_FILE} is not a regular file (a folder, a FIFO, a socket or a device)")),
        Err(err) => return Err(format!("the file cannot be read: {err}")),
    }
    let mut bytes = Vec::new();
    opened.take(MAX_PLUGIN_MANIFEST_BYTES + 1).read_to_end(&mut bytes).map_err(|err| format!("the file cannot be read: {err}"))?;
    if bytes.len() as u64 > MAX_PLUGIN_MANIFEST_BYTES {
        return Err(format!("{PLUGIN_FILE} is bigger than {} KiB", MAX_PLUGIN_MANIFEST_BYTES / 1024));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{PLUGIN_FILE} is not UTF-8 text"))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|err| format!("{PLUGIN_FILE} is not JSON: {err}"))?;
    let Some(fields) = manifest.as_object() else { return Err(format!("{PLUGIN_FILE} is not a JSON object")) };
    if fields.get("kind").and_then(Value::as_str) != Some("integration") {
        return Err(format!("{PLUGIN_FILE} is not an integration's manifest (\"kind\": \"integration\")"));
    }
    if fields.get("built_in").and_then(Value::as_bool) == Some(true) {
        return Err("a plugin of your own never says it is built in".into());
    }
    let id = fields.get("id").and_then(Value::as_str).ok_or_else(|| format!("{PLUGIN_FILE} names no id"))?;
    let id = pill_proto::integration_id_check(id)?;
    if is_reserved_built_in_id(&id) {
        return Err(reserved_id_refused());
    }
    let package = canonical.parent().ok_or_else(|| format!("{PLUGIN_FILE} has no folder"))?;
    // An icon named is an SVG in its folder; one named as nothing is refused,
    // as the hub's own check of the manifest refuses it.
    let icon_svg = match fields.get("icon") {
        None | Some(Value::Null) => None,
        Some(Value::String(icon)) if !icon.trim().is_empty() => Some(plugin_icon_check(icon.trim(), package)?),
        Some(_) => return Err("icon is empty or not a name: leave it out, or name an SVG in the plugin's folder".into()),
    };
    Ok((text, canonical, icon_svg))
}

/// A custom plugin's icon: an SVG named relative to its folder, a regular
/// file whose real path stays inside it, under [`PLUGIN_ICON_MOST`], opened
/// without following a link and read no further than that, UTF-8 text an
/// SVG ([`pill_proto::integrations_exec::plugin_icon_svg_check`]). Its text.
fn plugin_icon_check(icon: &str, package: &Path) -> Result<String, String> {
    use std::io::Read;
    let relative = !icon.starts_with('/') && !icon.starts_with('\\') && !icon.split(['/', '\\']).any(|part| part == "..") && !icon.contains('\0') && !icon.contains(':');
    if !icon.ends_with(".svg") || !relative {
        return Err(format!("icon {icon:?} is not an SVG file in the plugin's folder"));
    }
    let path = package.join(icon);
    let meta = std::fs::symlink_metadata(&path).map_err(|_| format!("icon {icon} is not in the plugin's folder"))?;
    if !meta.file_type().is_file() {
        return Err(format!("icon {icon} is not a regular file"));
    }
    match std::fs::canonicalize(&path) {
        Ok(real) if real.starts_with(package) => {}
        _ => return Err(format!("icon {icon} is outside the plugin's folder")),
    }
    if meta.len() >= PLUGIN_ICON_MOST {
        return Err(format!("icon {icon} is {} bytes: keep it under {PLUGIN_ICON_MOST}", meta.len()));
    }
    let opened = open_plugin_file(&path).map_err(|_| format!("icon {icon} is not a regular file"))?;
    match opened.metadata() {
        Ok(at) if !at.is_file() => return Err(format!("icon {icon} is not a regular file")),
        Ok(at) if at.len() >= PLUGIN_ICON_MOST => return Err(format!("icon {icon} is {} bytes: keep it under {PLUGIN_ICON_MOST}", at.len())),
        Ok(_) => {}
        Err(err) => return Err(format!("icon {icon} cannot be read: {err}")),
    }
    let mut bytes = Vec::new();
    opened.take(PLUGIN_ICON_MOST).read_to_end(&mut bytes).map_err(|err| format!("icon {icon} cannot be read: {err}"))?;
    if bytes.len() as u64 >= PLUGIN_ICON_MOST {
        return Err(format!("icon {icon} is {PLUGIN_ICON_MOST} bytes or more: keep it under {PLUGIN_ICON_MOST}"));
    }
    let svg = String::from_utf8(bytes).map_err(|_| format!("icon {icon} is not UTF-8 text"))?;
    pill_proto::integrations_exec::plugin_icon_svg_check(&svg).map_err(|why| format!("icon {icon}: {why}"))?;
    Ok(svg)
}

/// The longest a forge's CLI is waited on for a profile's Git token.
const GIT_TOKEN_WAIT: Duration = Duration::from_secs(10);

/// The longest a Git token handed to the hub may be.
const GIT_TOKEN_MOST: usize = 4096;

/// Whether a value may be a Git token: one word, no control character,
/// not too long.
fn git_token_ok(token: &str) -> bool {
    !token.is_empty() && token.len() <= GIT_TOKEN_MOST && !token.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether a forge's host, as the hub names it, may be passed to its CLI:
/// a name (and port), never a flag, a path or a login.
fn git_token_host_ok(host: &str) -> bool {
    host.len() <= 253 && !host.starts_with('-') && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

fn refused(why: &str) -> IntegrationResult {
    IntegrationResult::Refused { reason: why.to_owned() }
}

/// Whether `name` (a program as named, or the file a link to it leads to)
/// is a shell, a launcher or an interpreter: by the names every check
/// reads ([`pill_proto::integrations_exec::program_names`]), so a version
/// written straight on (`bash5`, `python3.12`) or after a hyphen
/// (`bash-5.2`, `lua-5.1`, `gawk-5.3.0`, `node-20`) is the name before it.
fn refused_name(name: &str) -> bool {
    let names = pill_proto::integrations_exec::program_names(name);
    let base = names.first().map(String::as_str).unwrap_or_default();
    // A shell's script by its extension; a program that is a script of its
    // own (an npm or pip CLI's `cli.js`, `vc.js`) runs its own code, not
    // code from its arguments, and is no launcher.
    [".sh", ".bash", ".zsh", ".command", ".bat", ".cmd", ".ps1"].iter().any(|ext| base.ends_with(ext)) || names.iter().any(|candidate| REFUSED.contains(&candidate.as_str()))
}

/// [`REFUSED`] names the node alone refuses besides the shared lists
/// (`pill_proto::integrations_exec`'s shells, launchers and interpreters):
/// kept so the parity test sees every entry accounted for.
#[cfg(all(test, unix))]
const REFUSED_NODE_ONLY: &[&str] = &["rbash", "bash-static", "sed", "expect"];

/// Whether `name` (a program as named, or the file a link to it leads to)
/// is never a program run plainly: [`refused_name`], or by the shared lists
/// a shell, a launcher, a shell's script or an interpreter
/// ([`pill_proto::integrations_exec::is_shell`], [`is_interpreter`]). An
/// interpreter runs only through [`Runner::find_interpreter`], its script
/// or module pinned.
fn never_program(name: &str) -> bool {
    refused_name(name) || pill_proto::integrations_exec::is_shell(name) || is_interpreter(name)
}

/// Whether `name` is never run whatever its arguments: a shell, a launcher
/// or a shell's script ([`pill_proto::integrations_exec::is_shell`]), or a
/// code runner of [`REFUSED`] that is no interpreter a pinned script makes
/// a program (`sed`, `expect`, `rbash`).
fn always_refused(name: &str) -> bool {
    pill_proto::integrations_exec::is_shell(name) || (refused_name(name) && !is_interpreter(name))
}

/// Whether `program` is an interpreter whose `fixed_args` (the manifest's
/// `runtime.args`) pin the script or module it runs ([`pins_script`]):
/// the only way one is ever run (or looked for) as an integration.
fn interpreter_pinned(program: &str, fixed_args: &[String]) -> bool {
    is_interpreter(program) && !always_refused(program) && pins_script(program, fixed_args)
}

/// Where [`Runner::locate`] found a run's program, or what is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Located {
    /// The program (an interpreter's, for a pinned script or JAR), by its
    /// real path.
    Found(PathBuf),
    /// What is not installed, by the name said for it: the program or
    /// interpreter (`java`), or a built-in's pinned JAR
    /// (`Mustang-CLI-2.27.0.jar`) once its interpreter is found.
    Missing(String),
}

/// What a run [`Located::Missing`] says.
fn not_installed(what: &str) -> String {
    format!("{what} is not installed on this machine")
}

/// Whether a run's interpreter is pinned by Java's `-jar ./tool.jar`
/// ([`pins_script`] says which interpreter may be).
fn pins_jar(run: &IntegrationRunSpec) -> bool {
    run.fixed_args.first().is_some_and(|first| first == "-jar")
}

/// Whether a run names its plugin's package folder (a plugin of the
/// person's own), where its pinned script or JAR is.
fn in_a_package(run: &IntegrationRunSpec) -> bool {
    run.package_dir.as_deref().is_some_and(|dir| !dir.trim().is_empty())
}

/// What an interpreter's run starts with, ahead of the profile's flag and
/// every other word: its isolation flags, then its script by its real
/// path in the package, or `-I -m module`.
#[derive(Debug, Default)]
struct Pinned {
    /// The words, in order.
    words: Vec<String>,
    /// How many of the manifest's `runtime.args` they stand for (1 for
    /// `./script`, 2 for `-m module` or `-jar ./tool.jar`; none for a
    /// program that pins none).
    of_manifest: usize,
    /// The package's real folder, for a pinned script or JAR (a built-in's
    /// JAR: its install's version folder): read, never written, by a run
    /// held in the OS's sandbox.
    package: Option<PathBuf>,
}

/// The most a custom plugin's `pill-plugin.json` is read to check its id.
const PACKAGE_MANIFEST_MOST: u64 = pill_proto::integrations_exec::MAX_PLUGIN_MANIFEST_BYTES;

/// The system's clipboard tool and its arguments: `pbcopy` on macOS;
/// `wl-copy` under Wayland, else `xclip -selection clipboard` under X.
fn system_clipboard(path: &OsString) -> Option<(PathBuf, Vec<String>)> {
    let find = |name: &str| std::env::split_paths(path).filter(|dir| dir.is_absolute()).find_map(|dir| crate::setup::runnable_as(dir.join(name)));
    if cfg!(target_os = "macos") {
        let pbcopy = PathBuf::from("/usr/bin/pbcopy");
        return crate::setup::runnable(&pbcopy).then(|| (pbcopy, Vec::new()));
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
        && let Some(found) = find("wl-copy")
    {
        return Some((found, Vec::new()));
    }
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
        && let Some(found) = find("xclip")
    {
        return Some((found, vec!["-selection".into(), "clipboard".into()]));
    }
    None
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Refuses a program whose folder (as named, or once links are followed)
/// is, holds or sits inside the profiles' folder. `/` is never counted as
/// a program's folder.
fn check_apart(program: &Path, profiles: &Path) -> Result<(), String> {
    let real_profiles = std::fs::canonicalize(profiles).unwrap_or_else(|_| profiles.to_path_buf());
    let mut dirs: Vec<PathBuf> = program.parent().map(Path::to_path_buf).into_iter().collect();
    if let Ok(real) = std::fs::canonicalize(program) {
        dirs.extend(real.parent().map(Path::to_path_buf));
    }
    for dir in dirs.iter().filter(|dir| dir.parent().is_some()) {
        for root in [profiles, real_profiles.as_path()] {
            if dir.starts_with(root) || root.starts_with(dir) {
                return Err(format!("{} lives where integration profiles are kept: installs and profiles are kept apart", program.display()));
            }
        }
    }
    Ok(())
}

/// Makes `dir` if it is not there, and leaves it `0700`; refuses one that
/// is a link. Two runs may make the same folder at once (two installs on a
/// fresh machine): the one that comes second takes the first's, checked the
/// same way.
fn private_dir(dir: &Path) -> Result<(), String> {
    if !private_dir_there(dir)? {
        private_dir_make(dir)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    Ok(())
}

/// Whether `dir` is there, as a folder of its own: a link or a file at its
/// name is refused, and so is one that cannot be looked at.
fn private_dir_there(dir: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!("{} is a link: a profile's folders are never links", dir.display())),
        Ok(meta) if !meta.is_dir() => Err(format!("{} is not a folder", dir.display())),
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("{}: {err}", dir.display())),
    }
}

/// Makes `dir`, found missing, `0700` from the start and never its parents.
/// Where something was put at its name since, that is taken only if it is a
/// folder ([`private_dir_there`]), never because it exists.
fn private_dir_make(dir: &Path) -> Result<(), String> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(dir) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && private_dir_there(dir)? => Ok(()),
        Err(err) => Err(format!("{}: {err}", dir.display())),
    }
}

/// pill's own helper programs an integration runs (`install.strategy:
/// system_binary`), shipped in the release beside `pill-node` itself:
/// Zoho Cliq's and QuickBooks Online's REST helpers. Only these are looked for
/// there.
pub const BUILT_IN_HELPERS: &[&str] = &["pill-quickbooks", "pill-zoho-cliq"];

/// The folder this node's own program is in, for one of
/// [`BUILT_IN_HELPERS`]: where the release puts its helpers, whether or not
/// that folder is on the `PATH` (a launchd or systemd service's is short).
fn sidecar_dir(program: &str) -> Option<PathBuf> {
    if !BUILT_IN_HELPERS.contains(&program) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    std::fs::canonicalize(exe).ok()?.parent().map(Path::to_path_buf)
}

/// Whether the profile keeps every secret its way in requires
/// ([`IntegrationRunSpec::required_secret_envs`]), each one named among its
/// secrets: one absent, or kept empty, refuses the run before anything is
/// spawned, rather than the program running unauthenticated (on macOS, as
/// whoever the host's own `~/.netrc` signs in).
fn check_required_secrets(run: &IntegrationRunSpec, kept: &BTreeMap<String, String>) -> Result<(), String> {
    telegram_auth::ready(run, kept)?;
    if let Some(name) = run.required_secret_envs.iter().find(|name| !run.secret_envs.contains(name)) {
        return Err(format!("{name} is not one of the profile's secrets"));
    }
    let missing: Vec<&str> = run.required_secret_envs.iter().filter(|name| !kept.get(name.as_str()).is_some_and(|value| !value.is_empty())).map(String::as_str).collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} ({}): save them on this machine in Settings, Integrations before running",
        pill_proto::integrations_exec::missing_secrets_said(&run.integration_id, &run.profile),
        missing.join(", ")
    ))
}

/// A profile's kept secrets: none when there is no file. A file that is a
/// link, another user's, or readable by anyone else is refused.
fn read_secrets(file: &Path) -> Result<BTreeMap<String, String>, String> {
    let meta = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta,
        Err(_) => return Ok(BTreeMap::new()),
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("the profile's secrets are not a plain file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: getuid takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        if meta.uid() != me || meta.permissions().mode() & 0o077 != 0 {
            return Err("the profile's secrets may be read by someone else: they are kept 0600, by this user".into());
        }
    }
    let text = std::fs::read_to_string(file).map_err(|_| "the profile's secrets could not be read".to_owned())?;
    serde_json::from_str(&text).map_err(|_| "the profile's secrets are not a JSON object of names to values".to_owned())
}

/// The pattern a pairing link is found with: the manifest's, else the first
/// `https://` or `chrome-extension://` word.
fn link_pattern(said: Option<&str>) -> Result<regex::Regex, String> {
    let pattern = said.map(str::trim).filter(|p| !p.is_empty()).unwrap_or(r#"((?:https|chrome-extension|extension)://[^\s"'<>]+)"#);
    if pattern.len() > LINK_PATTERN_MOST {
        return Err("the pairing link's pattern is too long".into());
    }
    regex::RegexBuilder::new(pattern).size_limit(1 << 20).build().map_err(|_| "the pairing link's pattern does not compile".to_owned())
}

fn find_link(pattern: &regex::Regex, text: &str) -> Option<String> {
    let found = pattern.captures(text)?;
    let link = found.get(1).or_else(|| found.get(0))?.as_str().trim();
    (!link.is_empty()).then(|| link.to_owned())
}

/// What a pipe's reader has kept so far, how much it read in all, and
/// whether it read the pipe's end: shared, so a reader given up on (a
/// helper's service still holding the pipe) still leaves what it read.
type Captured = Arc<std::sync::Mutex<(Vec<u8>, usize, bool)>>;

/// Reads at most `most` bytes into `into`, then drains the rest; marks the
/// end read only on a clean end of file, never on a read error or a reader
/// given up on (`#23538` M2).
async fn read_capped<R: AsyncRead + Unpin>(mut from: R, most: usize, into: Captured) {
    let mut buffer = [0u8; 8 * 1024];
    loop {
        match from.read(&mut buffer).await {
            Ok(0) => {
                into.lock().unwrap_or_else(std::sync::PoisonError::into_inner).2 = true;
                break;
            }
            Err(_) => break,
            Ok(n) => {
                let mut held = into.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                held.1 = held.1.saturating_add(n);
                let room = most.saturating_sub(held.0.len());
                held.0.extend_from_slice(&buffer[..n.min(room)]);
            }
        }
    }
}

fn taken(read: &Captured) -> (Vec<u8>, usize, bool) {
    let mut held = read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    (std::mem::take(&mut held.0), held.1, held.2)
}

/// `text` with whatever the manifest's pairing-link pattern matches put as
/// [`REDACTED`] (B0.7 P1-2): a one-time link a helper prints never comes
/// back in another run's output or error.
pub fn scrub_links(text: &str, link: Option<&regex::Regex>) -> String {
    match link {
        Some(pattern) if pattern.is_match(text) => pattern.replace_all(text, REDACTED).into_owned(),
        _ => text.to_owned(),
    }
}

/// What was read, scrubbed and held to `cap` bytes (on a character's
/// boundary): and whether it was cut. `total` is how many bytes there were
/// and `eof` whether the reading reached the pipe's end: where it did not
/// (a read error, a reader given up on), or `total` is more than `bytes`,
/// the reading stopped short (`#23538` M2) and its cut-off end is dropped
/// as below. Cut says what was actually lost: more written than kept
/// (`total` over `bytes`), a cut-off character, secret, or redaction edge
/// piece ([`trim_cut_edges`]) dropped from the end, or more than `cap` once
/// scrubbed; a reading that only missed its end (a detached holder of the
/// pipe) with nothing dropped is not cut (`#23538` Review 1 P2-2). Its
/// output redaction (`redact`) runs on all that was read, before the cut,
/// so a card number or code across `cap` is scrubbed whole; where the
/// reading itself stopped short, what is left of one at that edge goes
/// too. So does what is left of a secret's form the reading cut off
/// (`#20890` R2 P1-1): forms scrubbed before it shrink the text, which
/// would pull that piece under `cap`; a character the reading cut in two
/// is dropped first, so its piece is still seen.
/// That piece goes before anything is scrubbed (`#21525` Note 2): a
/// secret inside a longer one the reading cut off (a password inside its
/// database URL) would be scrubbed out of the cut piece first, so the
/// piece no longer reads as the longer one's start and its shell
/// (`postgres://admin:[REDACTED]@db.inte`) would come back. Never inside
/// a whole form, though (`#22128` P1-1): where the cut would split one (a
/// secret's last bytes the start of a form, so the whole one read last
/// looks cut off), it goes back to that one's start
/// ([`cut_outside_forms`]), so what is left is never a whole secret
/// scrubbing would have missed. `forms`: every form of the run's secrets
/// ([`scrub_forms`]), built once.
fn finished(bytes: &[u8], total: usize, eof: bool, cap: usize, forms: &[String], link: Option<&regex::Regex>, redact: Option<&Redact>) -> (String, bool) {
    let read_short = !eof || total > bytes.len();
    let utf8_tail = if read_short { cut_utf8_tail(bytes) } else { 0 };
    let mut trimmed = utf8_tail > 0;
    let mut read = String::from_utf8_lossy(&bytes[..bytes.len() - utf8_tail]).into_owned();
    if read_short {
        let cut = read.len() - partial_secret_tail(&read, forms);
        let end = cut_outside_forms(&read, cut, forms);
        trimmed |= end < read.len();
        read.truncate(end);
    }
    let scrubbed = scrub_with_forms(&read, forms);
    let text = scrub_links(&scrubbed, link);
    let text = match redact {
        Some(redact) => {
            // The redaction drops the piece at a cut edge too: lost output
            // (`#23538` Review 2 M1).
            trimmed |= read_short && trim_cut_edges(&text, false, true).len() < text.len();
            redact.apply(&text, false, read_short)
        }
        None => text,
    };
    let cut = total > bytes.len() || trimmed || text.len() > cap;
    if text.len() <= cap {
        return (text, cut);
    }
    let mut end = cap;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

/// [`finished`] for standard output read as bytes (`output_file`): every
/// byte that is no secret's form kept as it was, binary or not, and held to
/// `cap` bytes; and whether it was cut. Where the reading stopped short, a
/// cut-off start of a form at its end goes first, never splitting a whole
/// one ([`cut_outside_patterns`]), as in [`finished`]. A run whose output
/// is redacted (`link`, `redact`) is so only as text: valid UTF-8 is
/// redacted as [`finished`] redacts it, and bytes that are no UTF-8 fail
/// closed, never written unredacted.
fn finished_raw(bytes: &[u8], total: usize, eof: bool, cap: usize, forms: &[String], link: Option<&regex::Regex>, redact: Option<&Redact>) -> Result<(Vec<u8>, bool), String> {
    let read_short = !eof || total > bytes.len();
    let as_text = link.is_some() || redact.is_some();
    // A character cut in two matters only to output redacted as text.
    let mut end = bytes.len() - if read_short && as_text { cut_utf8_tail(bytes) } else { 0 };
    if read_short {
        let read = &bytes[..end];
        let cut = read.len() - partial_secret_tail_bytes(read, forms);
        end = cut_outside_patterns(read, cut, forms);
    }
    let mut trimmed = end < bytes.len();
    let scrubbed = scrub_bytes_with_forms(&bytes[..end], forms);
    let mut out = if as_text {
        let Ok(text) = std::str::from_utf8(&scrubbed) else {
            return Err("this integration redacts its output and cannot write non-UTF-8 binary bytes to `output_file`".into());
        };
        let text = scrub_links(text, link);
        match redact {
            Some(redact) => {
                trimmed |= read_short && trim_cut_edges(&text, false, true).len() < text.len();
                redact.apply(&text, false, read_short).into_bytes()
            }
            None => text.into_bytes(),
        }
    } else {
        scrubbed
    };
    let cut = total > bytes.len() || trimmed || out.len() > cap;
    out.truncate(cap);
    Ok((out, cut))
}

/// How a run's standard output is read: as text ([`finished`]), or as
/// bytes up to its own cap for a file ([`finished_raw`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Raw {
    Text,
    Bytes(usize),
}

/// How many bytes at the end of `bytes` are a UTF-8 character cut short
/// (its first one to three bytes): none for a whole one or bytes that are
/// no UTF-8 at all.
fn cut_utf8_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(3) {
        let start = bytes.len() - back;
        if bytes[start] & 0xC0 != 0x80 {
            return match std::str::from_utf8(&bytes[start..]) {
                Err(err) if err.error_len().is_none() => back,
                _ => 0,
            };
        }
    }
    0
}

/// How many bytes at the end of `text` are the start of one of `forms`
/// ([`scrub_forms`]: every form of a run's secrets), cut off: the longest
/// such suffix, on a character's boundary. pill-proto's rule
/// ([`pill_proto::integrations_exec::partial_secret_tail`]), the plugin
/// runner's `SecretScrubber::trim_partial_tail` too.
fn partial_secret_tail(text: &str, forms: &[String]) -> usize {
    let tail = pill_proto::integrations_exec::partial_secret_tail(text, forms);
    debug_assert!(text.is_char_boundary(text.len() - tail));
    tail
}

/// `cut` (a character's boundary in `text`) moved back to the start of
/// any whole one of `forms` it falls strictly inside, and again from
/// there, until it falls inside none: so cutting `text` there never
/// splits a whole form into a piece no scrubbing finds. Only a form's own
/// length before the cut is looked at each time, so text that is no form
/// (`.....` before a form starting with `.`) is never chewed through.
/// pill-proto's rule ([`pill_proto::integrations_exec::cut_outside_patterns`]),
/// the plugin runner's too: a UTF-8 form in UTF-8 text starts on a
/// character's boundary, so where it moves `cut` is one.
fn cut_outside_forms(text: &str, cut: usize, forms: &[String]) -> usize {
    let cut = pill_proto::integrations_exec::cut_outside_patterns(text.as_bytes(), cut, forms);
    debug_assert!(text.is_char_boundary(cut));
    cut
}

/// The longest of `forms` ([`scrub_forms`]: every form of a run's
/// secrets of [`MIN_SECRET_LEN`] bytes or more), in bytes.
fn longest_secret_form(forms: &[String]) -> usize {
    forms.iter().map(String::len).max().unwrap_or(0)
}

/// How much of a check's test is read where only its exit code and first
/// words count.
const PROBE_OUTPUT_MOST: usize = 8 * 1024;
/// How much of one is read where its JSON is checked (`auth.test_json_match`),
/// which fails closed unless it is read whole: Cloudflare's `cf auth whoami
/// --json` lists every scope of an account sign-in (12,906 bytes with cf
/// 1.3.0's 479 default ones).
const PROBE_JSON_MOST: usize = 128 * 1024;

/// Runs a prepared program once: no input, its own process group, at most
/// `wait`, each output read to `cap` and on by the longest form of any
/// secret (`#20890` R1 P2-2: double percent-encoded or Go-escaped, up to six
/// times its length), so one cut at the edge, in any form, is still
/// scrubbed whole. `keep_group`: what it left running when it ended successfully
/// stays (a helper's service); what was read before its drain ran out is
/// kept, though the service still holds the pipe. Its pipes are then read
/// on (and dropped, past what was kept) for as long as the service holds
/// them, never closed under it: a service that writes after the drain gets
/// no `SIGPIPE` (`#11571` note 6).
async fn bounded(prepared: &Prepared, wait: Duration, cap: usize, keep_group: bool) -> Result<Ended, String> {
    bounded_fed(prepared, wait, cap, keep_group, None, Raw::Text).await
}

/// [`bounded`], its standard input `stdin` where given (piped, then
/// closed), else empty (`/dev/null`).
async fn bounded_fed(prepared: &Prepared, wait: Duration, cap: usize, keep_group: bool, stdin: Option<&[u8]>, raw: Raw) -> Result<Ended, String> {
    // A step that may leave a service running (`keep_group`: a pairing
    // step that starts `bsk`'s) runs out of the node's own systemd unit
    // where it can (Linux); where `systemd-run` cannot start the scope, it
    // runs again as before.
    if keep_group
        && prepared.confine.is_none()
        && let Some(scope) = systemd_scope()
    {
        let ended = bounded_in(prepared, wait, cap, keep_group, Some(&scope), stdin, raw, None).await?;
        if ended.timed_out || ended.exit_code == Some(0) || !scope_failed(&ended.stderr) {
            return Ok(ended);
        }
    }
    bounded_in(prepared, wait, cap, keep_group, None, stdin, raw, None).await
}

/// What a step's standard output is read from: its pipe, or the near end of
/// its terminal ([`Prepared::terminal`]).
type StdoutReader = Box<dyn AsyncRead + Unpin + Send>;

#[cfg(unix)]
use terminal::Keys;
/// No terminal is opened here, so nothing is ever typed into one.
#[cfg(not(unix))]
#[derive(Debug)]
enum Keys {}

#[cfg(not(unix))]
impl Keys {
    fn enter(self) -> std::io::Result<()> {
        match self {}
    }
}

/// Puts a step's standard input and output on a terminal of its own where it
/// runs at one ([`Prepared::terminal`]), and gives back what its output is
/// read from, with its keys where it waits for one
/// ([`Prepared::enter_on`]); else leaves its pipes as they are set (`None`).
/// Called after its pipes are set, before it starts; the command is dropped
/// once it has.
fn standard_out(command: &mut tokio::process::Command, prepared: &Prepared) -> Result<Option<(StdoutReader, Option<Keys>)>, String> {
    #[cfg(unix)]
    if prepared.terminal {
        let failed = |err: std::io::Error| format!("a terminal for {} could not be opened: {err}", prepared.program.display());
        let near = terminal::attach(command).map_err(failed)?;
        let keys = prepared.enter_on.is_some().then(|| near.keys()).transpose().map_err(failed)?;
        return Ok(Some((Box::new(near) as StdoutReader, keys)));
    }
    let _ = (command, prepared);
    Ok(None)
}

/// A started step's standard output: its terminal's near end
/// ([`standard_out`]), else its pipe.
fn stdout_of(child: &mut tokio::process::Child, terminal: Option<StdoutReader>) -> Result<StdoutReader, String> {
    match terminal {
        Some(near) => Ok(near),
        None => child.stdout.take().map(|out| Box::new(out) as StdoutReader).ok_or_else(|| "no stdout".to_owned()),
    }
}

/// [`bounded`], once, in `scope` where given, `stdin` piped to it where
/// given ([`feed_stdin`]). `raw`: its standard output read as bytes to
/// that cap ([`finished_raw`]), `cap` then its standard error's alone.
/// `off`: set, it is ended there and then, as one past its time is
/// ([`Ended::timed_out`]): its caller knows which. Only an owner's step has
/// one, which never runs confined ([`bounded_confined`]).
#[allow(clippy::too_many_arguments)]
async fn bounded_in(prepared: &Prepared, wait: Duration, cap: usize, keep_group: bool, scope: Option<&Scope>, stdin: Option<&[u8]>, raw: Raw, off: Option<tokio::sync::watch::Receiver<bool>>) -> Result<Ended, String> {
    // A step at a terminal reads the terminal, never a pipe.
    if stdin.is_some() && prepared.terminal {
        return Err(format!("{} runs at a terminal here: it takes no `stdin`", prepared.program.display()));
    }
    // A terminal rewrites what passes through it (line ends, control
    // bytes): never a file's bytes.
    if raw != Raw::Text && prepared.terminal {
        return Err(format!("{} runs at a terminal here: its output cannot be written to `output_file`", prepared.program.display()));
    }
    // A call from elsewhere on Windows: in an AppContainer of its own (W0).
    #[cfg(windows)]
    if prepared.confine.is_some() {
        return bounded_confined(prepared, wait, cap, stdin, raw).await;
    }
    let mut command = confined_command(prepared, scope)?;
    let input = if stdin.is_some() { Stdio::piped() } else { Stdio::null() };
    command.env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    if let Some(scope) = scope {
        command.envs(scope.bus.iter().map(|(name, value)| (name, value)));
    }
    #[cfg(unix)]
    command.process_group(0);
    let terminal = standard_out(&mut command, prepared)?.map(|(near, _)| near);
    #[cfg(unix)]
    if let Some(mask) = prepared.umask {
        // SAFETY: `umask` is async-signal-safe and touches nothing but the
        // child's own file mode mask, between its fork and its exec.
        unsafe {
            command.pre_exec(move || {
                libc::umask(mask as libc::mode_t);
                Ok(())
            });
        }
    }
    let started = std::time::Instant::now();
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("{} could not start: {err}", prepared.program.display()))?;
    // The terminal's far end is the step's alone from here: its end reads
    // as the end once the step (and what it left holding it) is gone.
    drop(command);
    let mut group = crate::connections::Ends::new(child.id());
    // Its input, written beside its output being read: a program that reads
    // only after it writes never stalls on a full pipe either way. Ended on
    // every way out from here, an early `?` included: the writer never runs
    // on, detached, past the run it feeds (Step 3 M4).
    let fed = match stdin {
        Some(bytes) => Some(AbortOnDrop::new(feed_stdin(child.stdin.take().ok_or("no stdin")?, bytes.to_vec()))),
        None => None,
    };
    // Its proxy, once it runs: a proxy that cannot start ends it.
    if let Some(egress) = &prepared.egress {
        egress.started()?;
    }
    // Past the cap: the longest form of any secret, and, where the output
    // is redacted, room for a card number or code across the cap to be read
    // whole ([`REDACTION_HEADROOM`]).
    let headroom = if prepared.redact.is_some() { REDACTION_HEADROOM } else { 0 };
    let keep = |cap: usize| cap.saturating_add(prepared.secret_longest_form).saturating_add(headroom);
    let out_cap = match raw {
        Raw::Text => cap,
        Raw::Bytes(most) => most,
    };
    let (out_read, err_read): (Captured, Captured) = (Arc::default(), Arc::default());
    // Its readers, ended on every way out from here (an early `?`
    // included) but the one that lets a service run on.
    let out = AbortOnDrop::new(tokio::spawn(read_capped(stdout_of(&mut child, terminal)?, keep(out_cap), out_read.clone())));
    let err = AbortOnDrop::new(tokio::spawn(read_capped(child.stderr.take().ok_or("no stderr")?, keep(cap), err_read.clone())));
    // One called off already, before it started, is seen here too.
    let called_off = async {
        if let Some(mut off) = off
            && off.wait_for(|off| *off).await.is_ok()
        {
            return;
        }
        std::future::pending().await
    };
    let ended = tokio::select! {
        biased;
        ended = child.wait() => Some(ended),
        () = called_off => None,
        () = tokio::time::sleep(wait) => None,
    };
    let status = match ended {
        Some(Ok(status)) => status,
        Some(Err(why)) => return Err(format!("{} could not be waited for: {why}", prepared.program.display())),
        None => {
            // Its group first, while its leader is held unreaped; then the
            // leader, waited on [`REAP`] at most (one stuck in the kernel
            // holds up its caller no longer than `REAP` past its deadline or
            // its being called off); its writer and readers go as this
            // returns.
            group.fire();
            kill_within(&mut child, REAP).await;
            return Ok(Ended { exit_code: None, stdout: String::new(), stdout_raw: None, stderr: String::new(), truncated: false, duration_ms: elapsed(started), timed_out: true });
        }
    };
    // The program has ended, so its end of the pipe is closed: the writer
    // ends at once, done or told the pipe is gone. Another failure to write
    // is said by its kind alone, never with what was written.
    if let Some(fed) = fed {
        // A writer that failed, or is not done in time (ended), is no
        // failure of its own.
        let written = fed.finish(DRAIN_GRACE).await.unwrap_or(Ok(()));
        if let Err(kind) = written {
            return Err(format!("{}'s `stdin` could not be written: {kind}", prepared.program.display()));
        }
    }
    if keep_group && status.success() {
        group.let_go();
    } else {
        group.fire();
    }
    // The rest of what it wrote, for a moment; a pipe still held after that
    // is given up on, and what was read of it kept. A service left running
    // keeps its reader (it reads on into a capture already full, so holds
    // no more memory), so its next write never meets a closed pipe.
    let detach = keep_group && status.success();
    let drain = |mut task: AbortOnDrop<()>| async move {
        if tokio::time::timeout(DRAIN_GRACE, &mut task).await.is_err() && detach {
            task.detach();
        }
        // Otherwise dropped here: ended (one already done is left as it is).
    };
    drain(out).await;
    drain(err).await;
    let ((out, out_total, out_eof), (err, err_total, err_eof)) = (taken(&out_read), taken(&err_read));
    let link = prepared.link.as_ref();
    let redact = prepared.redact.as_ref();
    let (stdout, stdout_raw, out_cut) = match raw {
        Raw::Text => {
            let (stdout, cut) = finished(&out, out_total, out_eof, cap, &prepared.secret_forms, link, redact);
            (stdout, None, cut)
        }
        Raw::Bytes(most) => {
            let (bytes, cut) = finished_raw(&out, out_total, out_eof, most, &prepared.secret_forms, link, redact)?;
            (String::new(), Some(bytes), cut)
        }
    };
    let (stderr, err_cut) = finished(&err, err_total, err_eof, cap, &prepared.secret_forms, link, redact);
    Ok(Ended { exit_code: status.code(), stdout, stdout_raw, stderr, truncated: out_cut || err_cut, duration_ms: elapsed(started), timed_out: false })
}

/// [`bounded_in`] for a call from elsewhere on Windows: its program in
/// an AppContainer of its own with no network (W0,
/// [`crate::integration_egress::w0`]) or, for one that names hosts, none but
/// the node's broker (W1, [`crate::integration_egress::w1`]); its folders
/// granted to it alone, read as any run's is, and the whole of it torn down
/// (killed, grants revoked, profile deleted or made afresh) on every way
/// out, a caller that stops waiting included.
#[cfg(windows)]
async fn bounded_confined(prepared: &Prepared, wait: Duration, cap: usize, stdin: Option<&[u8]>, raw: Raw) -> Result<Ended, String> {
    use crate::integration_egress::{Net, w0};
    let Some(confine) = prepared.confine.clone() else { return Err("a call from elsewhere has no sandbox made for it: it is never run unconfined".into()) };
    let Some(egress) = &prepared.egress else { return Err("a call from elsewhere has no network held for it: it is never run unconfined".into()) };
    // Its place, too, is waited for within the call's time; one that comes
    // free with none of it left starts nothing.
    let ticket = egress.ticket().map(|ticket| ticket.within(wait));
    if egress.net() != Net::AppContainer || egress.port().is_some() != ticket.is_some() {
        return Err("this Windows machine cannot hold this call from another machine: it is never run unconfined".into());
    }
    let (program, args, env, cwd, feed) = (prepared.program.clone(), prepared.args.clone(), prepared.env.clone(), prepared.cwd.clone(), stdin.is_some());
    let started = std::time::Instant::now();
    // Profiles, access lists and the spawn are blocking calls.
    let w0::Started { run, stdin: pipe, stdout, stderr } = tokio::task::spawn_blocking(move || w0::start(&confine.install, &confine, &program, &args, &env, &cwd, feed, ticket))
        .await
        .map_err(|_| format!("{} could not start: its start was cut short", prepared.program.display()))??;
    // Killed and torn down, off the runtime's threads, on every way out: an
    // answer below, or this no longer waited on (its caller gives up).
    let run = w0::Guard::new(run);
    let fed = match (stdin, pipe) {
        (Some(bytes), Some(pipe)) => Some(AbortOnDrop::new(feed_stdin(tokio::fs::File::from_std(pipe), bytes.to_vec()))),
        (Some(_), None) => {
            run.end().await;
            return Err("no stdin".into());
        }
        _ => None,
    };
    let headroom = if prepared.redact.is_some() { REDACTION_HEADROOM } else { 0 };
    let keep = |cap: usize| cap.saturating_add(prepared.secret_longest_form).saturating_add(headroom);
    let out_cap = match raw {
        Raw::Text => cap,
        Raw::Bytes(most) => most,
    };
    let (out_read, err_read): (Captured, Captured) = (Arc::default(), Arc::default());
    let out = tokio::spawn(read_capped(tokio::fs::File::from_std(stdout), keep(out_cap), out_read.clone()));
    let err = tokio::spawn(read_capped(tokio::fs::File::from_std(stderr), keep(cap), err_read.clone()));
    let (out_abort, err_abort) = (out.abort_handle(), err.abort_handle());
    let waiting = run.run();
    // What it waited for its place is of the call's time, not besides it:
    // the hub gives up on one that takes much longer.
    let left = wait.saturating_sub(started.elapsed());
    let code = match tokio::task::spawn_blocking(move || waiting.wait(Some(left))).await {
        Ok(Ok(Some(code))) => code,
        Ok(Ok(None)) => {
            out_abort.abort();
            err_abort.abort();
            run.end().await;
            return Ok(Ended { exit_code: None, stdout: String::new(), stdout_raw: None, stderr: String::new(), truncated: false, duration_ms: elapsed(started), timed_out: true });
        }
        waited => {
            let why = match waited {
                Ok(Err(why)) => format!("{} could not be waited for: {why}", prepared.program.display()),
                _ => format!("{} could not be waited for", prepared.program.display()),
            };
            out_abort.abort();
            err_abort.abort();
            run.end().await;
            return Err(why);
        }
    };
    if let Some(fed) = fed {
        let written = fed.finish(DRAIN_GRACE).await.unwrap_or(Ok(()));
        if let Err(kind) = written {
            out_abort.abort();
            err_abort.abort();
            run.end().await;
            return Err(format!("{}'s `stdin` could not be written: {kind}", prepared.program.display()));
        }
    }
    // What it left running goes with it: its whole Job, then its grants,
    // its profile and its ledger.
    run.kill();
    let drain = |task: tokio::task::JoinHandle<()>, abort: tokio::task::AbortHandle| async move {
        let mut task = task;
        if tokio::time::timeout(DRAIN_GRACE, &mut task).await.is_err() {
            abort.abort();
        }
    };
    drain(out, out_abort).await;
    drain(err, err_abort).await;
    run.end().await;
    let ((out, out_total, out_eof), (err, err_total, err_eof)) = (taken(&out_read), taken(&err_read));
    let link = prepared.link.as_ref();
    let redact = prepared.redact.as_ref();
    let (stdout, stdout_raw, out_cut) = match raw {
        Raw::Text => {
            let (stdout, cut) = finished(&out, out_total, out_eof, cap, &prepared.secret_forms, link, redact);
            (stdout, None, cut)
        }
        Raw::Bytes(most) => {
            let (bytes, cut) = finished_raw(&out, out_total, out_eof, most, &prepared.secret_forms, link, redact)?;
            (String::new(), Some(bytes), cut)
        }
    };
    let (stderr, err_cut) = finished(&err, err_total, err_eof, cap, &prepared.secret_forms, link, redact);
    // An exit code is a `u32` on Windows; read as its bits.
    Ok(Ended { exit_code: Some(code as i32), stdout, stdout_raw, stderr, truncated: out_cut || err_cut, duration_ms: elapsed(started), timed_out: false })
}

/// Writes `bytes` to a started program's standard input, then closes it so
/// the program reads its end. A program that ends, or closes its input,
/// before reading all of it is no failure ([`std::io::ErrorKind::BrokenPipe`]):
/// what it did is its exit's to say. Any other failure comes back as its
/// kind alone: what was written is never in an error.
fn feed_stdin(mut pipe: impl tokio::io::AsyncWrite + Unpin + Send + 'static, bytes: Vec<u8>) -> tokio::task::JoinHandle<Result<(), std::io::ErrorKind>> {
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        let quiet = |err: std::io::Error| if err.kind() == std::io::ErrorKind::BrokenPipe { Ok(()) } else { Err(err.kind()) };
        if let Err(err) = pipe.write_all(&bytes).await {
            return quiet(err);
        }
        if let Err(err) = pipe.shutdown().await {
            return quiet(err);
        }
        drop(pipe);
        Ok(())
    })
}

fn elapsed(started: std::time::Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

// ------------------------------------------------------ seeds and secrets

/// Refuses a file of the profile's own (`what`, as the message names it:
/// its Git config, a `profiles.file_envs` file) that is not a plain file
/// of its own, looked at without following a link: a link, a folder,
/// anything but a regular file (a FIFO, a socket, a device) or, on Unix,
/// one with more than one hard link (a name in the profile for a file
/// elsewhere on the volume, `~/.gitconfig`). One that is not there is the
/// program's to make; any other error looking at it refuses the run. As
/// the plugin runner's `refuse_linked_files`.
fn check_profile_leaf_file(file: &Path, what: &str) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("{what} could not be looked at: {err}")),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("{what} is a link: a profile's files are never links"));
    }
    if meta.is_dir() {
        return Err(format!("{what} is a folder"));
    }
    if !meta.is_file() {
        return Err(format!("{what} is not a plain file: a profile's files are plain files"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            return Err(format!("{what} has more than one hard link: a profile's files are its own"));
        }
    }
    Ok(())
}

/// GitHub CLI, by the bare name a run names it with.
const GH_PROGRAM: &str = "gh";
/// The variable gh's config folder is given in: the profile's folder.
const GH_CONFIG_DIR_ENV: &str = "GH_CONFIG_DIR";
/// The variables gh takes a `github.com` token from, first `GH_TOKEN`:
/// either one set already (not empty) is the profile's own, never
/// overridden.
const GH_TOKEN_ENVS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];
/// gh's file of hosts and their sign-ins, in its config folder.
const GH_HOSTS_FILE: &str = "hosts.yml";
/// What refusals call it.
const GH_HOSTS_WHAT: &str = "the profile's GitHub hosts file";
/// The one host whose token goes in `GH_TOKEN` (an Enterprise host's never).
const GH_HOST: &str = "github.com";
/// The most of a `hosts.yml` read: one far past a few sign-ins is refused.
const GH_HOSTS_MOST: u64 = 64 * 1024;

/// The `github.com` token gh keeps in the profile's `hosts.yml` (`file`,
/// already held to [`check_profile_leaf_file`]): none when the file is not
/// there, holds no token for `github.com` or is not one gh writes (a
/// sign-in kept in the Keychain alone, an older profile, anything else is
/// left to gh as before). One swapped since for a link, a hard link or
/// anything but a plain file, or one too large or not UTF-8, refuses the
/// run.
fn gh_profile_token(file: &Path) -> Result<Option<String>, String> {
    const WHAT: &str = GH_HOSTS_WHAT;
    let opened = match open_plugin_file(file) {
        Ok(opened) => opened,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{WHAT} could not be read: {err}")),
    };
    // Looked at again as opened: what was checked before may have been
    // swapped for something else since.
    let meta = opened.metadata().map_err(|err| format!("{WHAT} could not be looked at: {err}"))?;
    if !meta.is_file() {
        return Err(format!("{WHAT} is not a plain file: a profile's files are plain files"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            return Err(format!("{WHAT} has more than one hard link: a profile's files are its own"));
        }
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(opened, GH_HOSTS_MOST + 1), &mut bytes).map_err(|err| format!("{WHAT} could not be read: {err}"))?;
    if bytes.len() as u64 > GH_HOSTS_MOST {
        return Err(format!("{WHAT} is larger than {} KiB", GH_HOSTS_MOST / 1024));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{WHAT} is not UTF-8"))?;
    Ok(gh_hosts_token(&text))
}

/// `github.com`'s token in the text of gh's `hosts.yml`: its active user's
/// (`github.com.users.<user>.oauth_token`, `<user>` being
/// `github.com.user`), else the host's own (`github.com.oauth_token`).
/// Read as the block mappings of plain or quoted scalars gh writes and
/// nothing more: anything else (a flow mapping, a list, a block scalar, a
/// tab, an anchor) is none, never a guess. A token is a word of letters,
/// digits, `_`, `-` and `.`, long enough to be scrubbed ([`MIN_SECRET_LEN`]).
fn gh_hosts_token(text: &str) -> Option<String> {
    let mut path: Vec<(usize, String)> = Vec::new();
    let (mut user, mut host_token) = (None::<String>, None::<String>);
    let mut user_tokens: Vec<(String, String)> = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let body = line.trim_start_matches(' ');
        if body.trim().is_empty() || body.starts_with('#') || (at == 0 && line.trim_end() == "---") {
            continue;
        }
        if body.starts_with('\t') {
            return None;
        }
        let indent = line.len() - body.len();
        let (key, value) = yaml_key_value(body.trim_end())?;
        while path.last().is_some_and(|(open, _)| *open >= indent) {
            path.pop();
        }
        let value = match value {
            YamlValue::Opens => {
                path.push((indent, key));
                continue;
            }
            // An empty mapping (`hubot: {}`, a user whose token went to
            // the Keychain): nothing in it, nothing below it.
            YamlValue::Empty => continue,
            YamlValue::Scalar(value) => value,
        };
        let keys: Vec<&str> = path.iter().map(|(_, key)| key.as_str()).chain([key.as_str()]).collect();
        match keys.as_slice() {
            [GH_HOST, "user"] => user = Some(value),
            [GH_HOST, "oauth_token"] => host_token = Some(value),
            [GH_HOST, "users", login, "oauth_token"] => user_tokens.push(((*login).to_owned(), value)),
            _ => {}
        }
    }
    let token_ok = |token: &String| (MIN_SECRET_LEN..=1024).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    let active = user.and_then(|user| user_tokens.into_iter().rev().find(|(login, _)| *login == user).map(|(_, token)| token));
    active.filter(token_ok).or_else(|| host_token.filter(token_ok))
}

/// What a key of a block mapping holds, as [`yaml_key_value`] reads it.
enum YamlValue {
    /// A mapping on the lines below it.
    Opens,
    /// An empty flow mapping, `{}`: gh writes one for a user with no token
    /// in the file.
    Empty,
    /// A plain or quoted scalar ([`yaml_scalar`]).
    Scalar(String),
}

/// One line of a block mapping, its indentation gone: its key and what it
/// holds. Any other line is none.
fn yaml_key_value(body: &str) -> Option<(String, YamlValue)> {
    let (key, rest) = if let Some(quote @ ('"' | '\'')) = body.chars().next() {
        let close = body[1..].find(quote)? + 1;
        let rest = body[close + 1..].strip_prefix(':')?;
        if !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        (yaml_scalar(&body[..=close])?, rest)
    } else if let Some((key, rest)) = body.split_once(": ") {
        (yaml_scalar(key)?, rest)
    } else {
        (yaml_scalar(body.strip_suffix(':')?)?, "")
    };
    let rest = rest.trim();
    if rest.is_empty() || rest.starts_with('#') {
        return Some((key, YamlValue::Opens));
    }
    let value = match rest.find(" #") {
        Some(comment) if !rest.starts_with(['"', '\'']) => rest[..comment].trim_end(),
        _ => rest,
    };
    if value == "{}" {
        return Some((key, YamlValue::Empty));
    }
    Some((key, YamlValue::Scalar(yaml_scalar(value)?)))
}

/// A plain or quoted scalar's text: a double-quoted one with no escapes, a
/// single-quoted one with `''` for `'`; none for anything that is not a
/// scalar gh writes (`{`, `[`, `|`, `>`, `&`, `*`, `!`, `-`, `?`, `@`, `` ` ``,
/// `%` or a `: ` inside a plain one).
fn yaml_scalar(text: &str) -> Option<String> {
    if let Some(inner) = text.strip_prefix('"') {
        let inner = inner.strip_suffix('"')?;
        return (!inner.contains(['"', '\\'])).then(|| inner.to_owned());
    }
    if let Some(inner) = text.strip_prefix('\'') {
        let inner = inner.strip_suffix('\'')?;
        if inner.replace("''", "").contains('\'') {
            return None;
        }
        return Some(inner.replace("''", "'"));
    }
    let plain = text.trim();
    if plain.is_empty() || plain.starts_with(['{', '[', '|', '>', '&', '*', '!', '-', '?', '@', '`', '%', '#']) || plain.contains(": ") || plain.ends_with(':') {
        return None;
    }
    Some(plain.to_owned())
}

/// Makes `sub` (a checked relative path) under `dir`, each folder `0700`
/// and never a link: the last one.
fn private_dirs_under(dir: &Path, sub: &str) -> Result<PathBuf, String> {
    profile_subdir_check(sub)?;
    let mut at = dir.to_path_buf();
    for part in sub.split('/') {
        at.push(part);
        private_dir(&at)?;
    }
    Ok(at)
}

/// Writes a profile's seed files (`profiles.seed_files`) into its folder,
/// before the program runs: each path checked ([`profile_subdir_check`]),
/// never the profile's secrets in any case, its folders walked one at a
/// time from the profile's own, each opened `O_NOFOLLOW` (a link is never
/// followed, even one swapped in while the walk runs) and made `0700` where
/// it is new; the file written to a new `0600` file in that same folder
/// (`O_CREAT | O_EXCL | O_NOFOLLOW`) and moved into place there
/// (`renameat`), so a link at its name is replaced, never followed. One
/// already there is left as the tool keeps it, unless `overwrite`. A static
/// file is written as it is; a template's parts are filled once
/// ([`SeedFile::render`]).
fn seed_profile(dir: &Path, seeds: &[SeedFile], dir_text: &str) -> Result<(), String> {
    for seed in seeds {
        profile_subdir_check(&seed.path)?;
        if seed.path.rsplit('/').next().is_some_and(|name| name.eq_ignore_ascii_case(SECRETS_FILE)) {
            return Err("a seed file is never named as the profile's secrets".into());
        }
        let content = seed.render(dir_text)?;
        seed_one(dir, &seed.path, content.as_bytes(), seed.overwrite).map_err(|why| format!("the seed file {} could not be written: {why}", seed.path))?;
    }
    Ok(())
}

#[cfg(unix)]
fn seed_one(dir: &Path, path: &str, bytes: &[u8], overwrite: bool) -> Result<(), String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    /// A folder's descriptor, closed when dropped.
    struct Fd(i32);
    impl Drop for Fd {
        fn drop(&mut self) {
            // SAFETY: closing a descriptor this function opened.
            unsafe { libc::close(self.0) };
        }
    }
    let c = |text: &[u8]| CString::new(text).map_err(|_| "a NUL in a path".to_owned());
    let last_os = || std::io::Error::last_os_error().to_string();
    let root = c(dir.as_os_str().as_bytes())?;
    // SAFETY: open(2) of a NUL-terminated path; closed by `Fd`.
    let mut at = Fd(unsafe { libc::open(root.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) });
    if at.0 < 0 {
        return Err(last_os());
    }
    let parts: Vec<&str> = path.split('/').collect();
    let (name, folders) = parts.split_last().ok_or("an empty path")?;
    for folder in folders {
        let part = c(folder.as_bytes())?;
        // SAFETY: mkdirat/openat relative to a descriptor this function
        // holds, with NUL-terminated names.
        unsafe {
            if libc::mkdirat(at.0, part.as_ptr(), 0o700) != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                return Err(last_os());
            }
            let next = libc::openat(at.0, part.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
            if next < 0 {
                return Err(format!("{folder} is not a folder of the profile's own (a link is never followed): {}", last_os()));
            }
            at = Fd(next);
            libc::fchmod(at.0, 0o700);
        }
    }
    let target = c(name.as_bytes())?;
    // SAFETY: fstatat into a zeroed stat, not following a link.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    let exists = unsafe { libc::fstatat(at.0, target.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) } == 0;
    if exists && (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR {
        return Err(format!("{name} is a folder"));
    }
    if exists && !overwrite {
        return Ok(());
    }
    let fresh = c(format!(".{name}.pill-{}", uuid::Uuid::new_v4().simple()).as_bytes())?;
    // SAFETY: openat a new file relative to the held folder.
    let file = unsafe { libc::openat(at.0, fresh.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
    if file < 0 {
        return Err(last_os());
    }
    let written = {
        use std::io::Write;
        use std::os::fd::FromRawFd;
        // SAFETY: the descriptor was just opened here and is owned by the File.
        let mut out = unsafe { std::fs::File::from_raw_fd(file) };
        out.write_all(bytes).and_then(|()| out.sync_all())
    };
    // SAFETY: renameat/unlinkat within the held folder.
    unsafe {
        if written.is_err() || libc::renameat(at.0, fresh.as_ptr(), at.0, target.as_ptr()) != 0 {
            let why = written.err().map_or_else(last_os, |err| err.to_string());
            libc::unlinkat(at.0, fresh.as_ptr(), 0);
            return Err(why);
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn seed_one(dir: &Path, path: &str, bytes: &[u8], overwrite: bool) -> Result<(), String> {
    let (parent, name) = match path.rsplit_once('/') {
        Some((parent, name)) => (private_dirs_under(dir, parent)?, name),
        None => (dir.to_path_buf(), path),
    };
    if parent.join(name).exists() && !overwrite {
        return Ok(());
    }
    // A new file beside it, then moved into place in one step: a reader
    // never finds it half written (a profile's secrets are written so).
    let fresh = parent.join(format!(".{name}.pill-{}", uuid::Uuid::new_v4().simple()));
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&fresh).and_then(|mut out| {
        use std::io::Write;
        out.write_all(bytes).and_then(|()| out.sync_all())
    });
    if let Err(err) = written.and_then(|()| std::fs::rename(&fresh, parent.join(name))) {
        let _ = std::fs::remove_file(&fresh);
        return Err(err.to_string());
    }
    Ok(())
}

/// A run's secrets kept as files (`kind: file`, a service account's JSON):
/// a `0700` folder made for this run alone under `runs/` (never the
/// profile's own), each file `0600` and made new (`O_CREAT | O_EXCL |
/// O_NOFOLLOW`). When dropped, whatever happened, each file is overwritten
/// with zeros and removed, and the folder with it; a crash leaves it to
/// [`sweep_orphaned_runs`] at the next start.
struct SecretFiles {
    dir: PathBuf,
    files: Vec<(PathBuf, usize)>,
}

impl SecretFiles {
    /// The files for `secrets` (variable, value): and each variable's path.
    fn make(runs: &Path, secrets: &[(String, String)]) -> Result<(SecretFiles, Vec<(String, PathBuf)>), String> {
        let dir = runs.join(format!("secrets-{}", uuid::Uuid::new_v4().simple()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).map_err(|err| format!("a folder for the run's secret files could not be made: {err}"))?;
        let mut made = SecretFiles { dir, files: Vec::new() };
        private_dir(&made.dir)?;
        let mut paths = Vec::new();
        for (name, value) in secrets {
            if !env_name_ok(name) {
                return Err(format!("{name} cannot carry a secret"));
            }
            let path = made.write(&name.to_ascii_lowercase(), value.as_bytes()).map_err(|why| format!("the secret file for {name}: {why}"))?;
            paths.push((name.clone(), path));
        }
        Ok((made, paths))
    }

    /// One more file in the run's folder, `0600` and made new (`O_CREAT |
    /// O_EXCL | O_NOFOLLOW`), synced, and wiped with the rest when dropped:
    /// a variable's file (`google_application_credentials`) or the run's
    /// config file (`config.yaml`, whose `.` no variable's name holds).
    /// `name` is a plain file name, never a path.
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        use std::io::Write;
        if name.is_empty() || name.starts_with('.') || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-') {
            return Err(format!("{name:?} is not a run's file name"));
        }
        let path = self.dir.join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut out = options.open(&path).map_err(|err| format!("the run's file {name} could not be made: {err}"))?;
        self.files.push((path.clone(), bytes.len()));
        out.write_all(bytes).and_then(|()| out.sync_all()).map_err(|err| format!("the run's file {name} could not be written: {err}"))?;
        Ok(path)
    }
}

impl Drop for SecretFiles {
    fn drop(&mut self) {
        use std::io::Write;
        for (path, len) in &self.files {
            let mut options = std::fs::OpenOptions::new();
            options.write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW);
            }
            if let Ok(mut file) = options.open(path) {
                let _ = file.write_all(&vec![0u8; *len]).and_then(|()| file.sync_all());
            }
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ------------------------------------------------------------ site probes

/// The one address a site's check is sent to: `host` resolved once, every
/// address it gives public ([`ip_is_public`]): one private address among
/// them and none is used. Pinned, so the request never asks again.
async fn public_address(host: &str, port: u16) -> Result<std::net::SocketAddr, String> {
    let found: Vec<std::net::SocketAddr> = match host.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![std::net::SocketAddr::new(ip, port)],
        Err(_) => tokio::time::timeout(Duration::from_secs(10), tokio::net::lookup_host((host, port)))
            .await
            .map_err(|_| "the site's name did not resolve in time".to_owned())?
            .map_err(|_| "the site's name does not resolve".to_owned())?
            .collect(),
    };
    if found.is_empty() {
        return Err("the site's name does not resolve".into());
    }
    if found.iter().any(|addr| !ip_is_public(addr.ip())) {
        return Err("the site's address is private, loopback or link-local: only a public site is checked".into());
    }
    Ok(found[0])
}

/// Why a site's check ([`HttpProbe`]) did not pass.
#[derive(Debug, PartialEq, Eq)]
enum SiteProbeErr {
    /// Its address is this machine, its own network, or a private,
    /// loopback, link-local or shared (Tailscale's `100.64/10`) one: a
    /// public check never reaches it, and nothing is said of the sign-in
    /// (the hub's health leaves the profile as it was).
    Refused(String),
    /// The check ran, or could not, and the sign-in is not proved.
    Failed(String),
}

impl SiteProbeErr {
    /// Sorts why an address was refused ([`http_probe_url_check`],
    /// [`public_address`]) or a check failed.
    fn of(why: String) -> Self {
        if why.contains("this machine or its own network") || why.contains("private, loopback or link-local") {
            Self::Refused(why)
        } else {
            Self::Failed(why)
        }
    }
}

impl From<String> for SiteProbeErr {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl From<&str> for SiteProbeErr {
    fn from(why: &str) -> Self {
        Self::Failed(why.to_owned())
    }
}

/// What a site's answer to its check says.
#[cfg(all(test, unix))]
fn site_said(status: u16) -> Result<(), String> {
    pill_proto::integrations_exec::http_probe_said(&HttpProbe::default(), status, "")
}

// --------------------------------------------------------- the OS sandbox

/// What a proxied run may reach, in the OS's own sandbox around it: macOS
/// `sandbox-exec` (Seatbelt), Linux Landlock and seccomp (and a network
/// namespace of its own where the kernel allows one,
/// [`crate::integration_egress`]). It never moves `HOME` on macOS (`rules`
/// §3): only a run's own `isolate_home` does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Confine {
    /// Read and written, never run from: its run's own folder, its
    /// profile's (its `extra_dir_envs` folders in it; never its secrets,
    /// kept beside it).
    pub(crate) write: Vec<PathBuf>,
    /// Read, never run from: the program's folders, the run's secret files.
    pub(crate) read: Vec<PathBuf>,
    /// Never read on macOS, where all else may be (Landlock reads only
    /// what it is given): the person's home, `/Volumes`, the temporary
    /// folders, the system's Keychains and pill's own data; the run's own
    /// folders are read again.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) private: Vec<PathBuf>,
    /// The only programs it runs: its own, its interpreter's and (Linux)
    /// their loader ([`crate::integration_egress::exec_allow`]).
    pub(crate) exec_files: Vec<PathBuf>,
    /// The dedicated folders its packages were installed in, run from too.
    pub(crate) exec_dirs: Vec<PathBuf>,
    /// The shared `bin` folders, never read on Linux, nor any folder above
    /// one ([`crate::integration_egress::shared_bin_dirs`]): a loader given
    /// `/usr/bin/ssh` cannot read it.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) no_read: Vec<PathBuf>,
    /// Its proxy's port on the loopback, the only connection it makes;
    /// none, and it makes none.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) proxy_port: Option<u16>,
    /// The node's data folder (Windows: its runs' AppContainer profiles
    /// are named under it, [`crate::integration_egress::w0`]).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) install: PathBuf,
}

/// Seatbelt's `/usr/bin/sandbox-exec`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// Each path as given and as the system names it (links followed: `/tmp`
/// is `/private/tmp` on macOS), each once.
fn both_names(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        for one in [path.clone(), std::fs::canonicalize(path).unwrap_or_else(|_| path.clone())] {
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// The Seatbelt profile a proxied run runs in on macOS, deny by default for
/// files: nothing written save its own folders (and the few devices every
/// program writes); nothing read under the person's home, `/Volumes`, the
/// temporary folders or pill's data, save its own folders and its
/// program's (the last rule that matches wins). The folders above its own
/// may be looked up (`file-read-metadata`, a path's walk), never listed or
/// read. Then its network and programs
/// ([`crate::integration_egress::seatbelt_rules`]): no connection but its
/// proxy's, no lookup of the Keychain's or the resolver's services, no
/// program but its own. The profile says nothing of `HOME`, the person's
/// own on macOS (`rules` §3) unless the run's manifest opts in to its
/// profile's (`profiles.isolate_home`), a folder among `confine.write`;
/// `confine.private` denies the person's real home either way.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn seatbelt_profile(confine: &Confine) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    let subpaths = |paths: &[PathBuf]| both_names(paths).iter().map(|p| format!("(subpath {})", q(p))).collect::<Vec<_>>().join(" ");
    let own: Vec<PathBuf> = confine.write.iter().chain(&confine.read).cloned().collect();
    let mut above: Vec<PathBuf> = Vec::new();
    for path in both_names(&own) {
        for dir in path.ancestors().skip(1) {
            if !above.iter().any(|known| known == dir) {
                above.push(dir.to_path_buf());
            }
        }
    }
    // Every link met on the way to its folders and programs, each hop as
    // named (`~/.local/bin/node` → `~/.hermes/…` → `/Volumes/…`), and the
    // folders above it: looked up (`lstat`, `readlink`), never read or
    // listed, so a chain through a denied folder still resolves
    // (`#18273` S3-1).
    let linked: Vec<PathBuf> = both_names(&own).iter().chain(&confine.exec_files).chain(&confine.exec_dirs).flat_map(|path| symlink_hops(path)).collect();
    for hop in linked {
        for dir in hop.ancestors() {
            if dir.parent().is_some() && !above.iter().any(|known| known == dir) {
                above.push(dir.to_path_buf());
            }
        }
    }
    let literals = above.iter().map(|p| format!("(literal {})", q(p))).collect::<Vec<_>>().join(" ");
    format!(
        "(version 1)\n(allow default)\n\
         (deny file-write*)\n\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\") (regex #\"^/dev/fd/\") {write})\n\
         (deny file-read* {private})\n\
         (allow file-read-metadata {literals})\n\
         (allow file-read* {own})\n\
         {egress}",
        write = subpaths(&confine.write),
        private = subpaths(&confine.private),
        own = subpaths(&own),
        egress = crate::integration_egress::seatbelt_rules(confine.proxy_port, &crate::integration_egress::ExecAllow { files: confine.exec_files.clone(), dirs: confine.exec_dirs.clone(), ..Default::default() }),
    )
}

/// Every link met resolving `path`, as the kernel walks it: each link as
/// named, then the path it leads to with the rest of `path` after it, at
/// most [`SYMLINK_HOPS`] hops. None for a path with no link in it.
///
/// `.` and `..` are taken as the walk meets them (`#19150` Minor 1): the
/// walk stops at the first link, so every folder before a `..` is a real
/// one and stepping back out of it is what the kernel does. A relative
/// link (`~/.local/bin/node` → `../../.denied/…`) so names the folder it
/// really enters, never `bin/../../.denied`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn symlink_hops(path: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut pending = path.to_path_buf();
    for _ in 0..SYMLINK_HOPS {
        let parts: Vec<std::path::Component> = pending.components().collect();
        let mut prefix = PathBuf::new();
        let mut found = None;
        for (at, part) in parts.iter().enumerate() {
            if !step_lexically(&mut prefix, *part) {
                continue;
            }
            if std::fs::symlink_metadata(&prefix).is_ok_and(|meta| meta.file_type().is_symlink()) {
                found = Some((prefix.clone(), parts[at + 1..].iter().collect::<PathBuf>()));
                break;
            }
        }
        let Some((link, rest)) = found else { break };
        let Ok(target) = std::fs::read_link(&link) else { break };
        let base = if target.is_absolute() { target } else { link.parent().map_or_else(|| target.clone(), |parent| parent.join(&target)) };
        // Walked again as is (sound, above); named without its `.` and `..`.
        pending = if rest.as_os_str().is_empty() { base } else { base.join(rest) };
        let next = lexically_normal(&pending);
        for one in [link, next] {
            if !out.contains(&one) {
                out.push(one);
            }
        }
    }
    out
}

/// Add `part` to `prefix` as a path walk does: `.` is nothing, `..` steps
/// back out of the last folder (never past `/`). False when nothing new was
/// added to look at.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn step_lexically(prefix: &mut PathBuf, part: std::path::Component) -> bool {
    use std::path::Component;
    match part {
        Component::CurDir => false,
        Component::ParentDir => {
            if matches!(prefix.components().next_back(), Some(Component::Normal(_))) {
                prefix.pop();
            } else if !prefix.has_root() {
                prefix.push(part);
            }
            false
        }
        _ => {
            prefix.push(part);
            true
        }
    }
}

/// `path` with its `.` and `..` taken lexically (never past `/`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn lexically_normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        step_lexically(&mut out, part);
    }
    out
}

/// The most links [`symlink_hops`] follows.
const SYMLINK_HOPS: usize = 16;

/// The `HOME` a run of the profile in `profile` starts with: its own
/// ([`ISOLATED_HOME`]) where the system gives every run one (`system`:
/// [`isolates_home`], false on macOS) or the run asks for it
/// (`profiles.isolate_home`), else the person's (`host`), none where they
/// have none. The system's answer is given, so every system's is tested on
/// any.
fn home_of(system: bool, run: &IntegrationRunSpec, profile: &Path, host: Option<String>) -> Option<String> {
    if system || run.isolate_home { Some(profile.join(ISOLATED_HOME.1).to_string_lossy().into_owned()) } else { host }
}

/// The person's home folders a confined run's program folders are kept
/// out of: `home` (`HOME`) where it is set, and on Windows `profile`
/// (`USERPROFILE`) too, since Windows sets no `HOME`. Each absolute and
/// below a root, each once (any case on Windows).
fn confine_homes(home: Option<OsString>, profile: Option<OsString>, windows: bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for one in [home, if windows { profile } else { None }].into_iter().flatten().map(PathBuf::from) {
        let usable = one.is_absolute() && one.parent().is_some();
        if usable && !out.iter().any(|have| folded(have) == folded(&one)) {
            out.push(one);
        }
    }
    out
}

/// A path as this OS tells names apart: on Windows in one case, either
/// separator as `/`, without the verbatim prefix ([`windows_name`]);
/// elsewhere as it is.
fn folded(path: &Path) -> PathBuf {
    if cfg!(windows) { PathBuf::from(windows_name(&path.to_string_lossy())) } else { path.to_path_buf() }
}

/// [`folded`]'s name on Windows: a share's verbatim form
/// (`\\?\UNC\host\share`) is the share (`\\host\share`).
fn windows_name(text: &str) -> String {
    let text = text.strip_prefix(r"\\?\UNC\").map(|rest| format!(r"\\{rest}")).unwrap_or_else(|| text.strip_prefix(r"\\?\").unwrap_or(text).to_owned());
    text.replace('\\', "/").to_lowercase()
}

/// The folders a program reads and runs from: the folder it is in and the
/// one above (as named, and once links are followed: a virtualenv's `lib`,
/// a package's own files), the folder an npm install's `node_modules` sits
/// in, and the same for the interpreter its `#!` line names (found on
/// `path` for `/usr/bin/env <name>`). Never `home` nor, as the folder
/// above, one directly in it (`~/.cargo`, `~/.local`): for a program in
/// `~/.cargo/bin`, that `bin` and the `lib` and `lib64` beside it alone.
pub(crate) fn program_roots(program: &Path, path: &OsString, home: &[PathBuf]) -> Vec<PathBuf> {
    // Compared as the OS tells names apart ([`folded`]: any case on Windows).
    let homes: Vec<PathBuf> = both_names(home).iter().map(|home| folded(home)).collect();
    // `home`, a folder directly in it, or one above it.
    let too_wide = |dir: &Path| {
        let dir = folded(dir);
        homes.iter().any(|home| home.starts_with(&dir) || dir.parent() == Some(home.as_path()))
    };
    let mut roots = Vec::new();
    let push = |roots: &mut Vec<PathBuf>, dir: PathBuf| {
        if dir.parent().is_some() && !roots.contains(&dir) {
            roots.push(dir);
        }
    };
    let mut add = |file: &Path| {
        for one in [file.to_path_buf(), std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())] {
            let Some(parent) = one.parent() else { continue };
            // Its own folder, even one directly in `home` (`~/bin`); never
            // `home` itself or above it.
            if !homes.iter().any(|home| home.starts_with(folded(parent))) {
                push(&mut roots, parent.to_path_buf());
            }
            if let Some(above) = parent.parent() {
                if too_wide(above) {
                    for lib in ["lib", "lib64"].map(|name| above.join(name)).into_iter().filter(|lib| lib.is_dir() && above != Path::new("/")) {
                        if homes.iter().all(|home| *home != folded(above)) {
                            push(&mut roots, lib);
                        }
                    }
                } else {
                    push(&mut roots, above.to_path_buf());
                }
            }
            let text = one.to_string_lossy().into_owned();
            // Either separator (Windows names it `\node_modules\`).
            if let Some(at) = text.replace('\\', "/").find("/node_modules/") {
                let owner = PathBuf::from(&text[..at]);
                if !too_wide(&owner) {
                    push(&mut roots, owner);
                }
            }
        }
    };
    add(program);
    if let Some(interpreter) = shebang(program, path) {
        add(&interpreter);
    }
    roots
}

/// The interpreter a script's `#!` line names, as it will be run.
fn shebang(program: &Path, path: &OsString) -> Option<PathBuf> {
    use std::io::Read;
    let mut head = [0u8; 256];
    let read = std::fs::File::open(program).and_then(|mut file| file.read(&mut head)).ok()?;
    let line = head[..read].strip_prefix(b"#!")?;
    let line = String::from_utf8_lossy(line.split(|b| *b == b'\n').next()?).into_owned();
    let mut words = line.split_whitespace();
    let first = PathBuf::from(words.next()?);
    if first.file_name().is_some_and(|name| name == "env") {
        let name = words.find(|word| !word.starts_with('-'))?;
        return std::env::split_paths(path).filter(|dir| dir.is_absolute()).find_map(|dir| crate::setup::runnable_as(dir.join(name)));
    }
    Some(first)
}

/// The command a prepared run starts: its program and arguments, in the
/// OS's sandbox when it is a call from elsewhere ([`Confine`]). Fails
/// closed: a proxied run whose sandbox cannot be made does not run.
fn confined_command(prepared: &Prepared, scope: Option<&Scope>) -> Result<tokio::process::Command, String> {
    let Some(confine) = &prepared.confine else {
        let (program, args) = detached(&prepared.program, &prepared.args, scope.map(|scope| scope.run.as_path()));
        let mut command = tokio::process::Command::new(program);
        command.args(args);
        return Ok(command);
    };
    let Some(egress) = &prepared.egress else { return Err("a call from elsewhere has no network held for it: it is never run unconfined".into()) };
    sandboxed(&prepared.program, &prepared.args, confine, egress)
}

/// Whether this machine can hold a call from elsewhere in the OS's own
/// sandbox, its network included: `sandbox-exec` runnable on macOS; on
/// Linux a kernel with Landlock and either user namespaces or Landlock's
/// TCP rules ([`crate::integration_egress::net`]). What it says it can in
/// its hello (`integration_sandbox` and `integration_egress_confinement`).
#[cfg(target_os = "macos")]
pub fn can_confine() -> bool {
    crate::setup::runnable(Path::new(SANDBOX_EXEC))
}

#[cfg(target_os = "linux")]
pub fn can_confine() -> bool {
    crate::integration_egress::net().is_some()
}

/// Windows (Phase 3B): the offline tier (W0) on a build its live N1-N16
/// matrix passed on ([`crate::integration_egress::offline_capability`]): a
/// call that names no host runs in an AppContainer of its own
/// ([`bounded_confined`]). A call that names a host needs the proxied tier
/// (W1) and its administrator setup besides: refused without it, and
/// neither `integration_sandbox` nor `integration_egress_confinement` is
/// said ([`crate::integration_egress::Holds::features`]).
#[cfg(windows)]
pub fn can_confine() -> bool {
    crate::integration_egress::net().is_some()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn can_confine() -> bool {
    false
}

/// How this machine holds a call from elsewhere, for the node whose data
/// folder is `data`, where it can hold one at all ([`can_confine`]): what it
/// says in its hello. Blocks.
pub(crate) fn confinement(data: &Path) -> Option<crate::integration_egress::Holds> {
    // `net()` asked once: on Linux it is `can_confine` itself, on macOS
    // its `sandbox-exec` check is the same.
    crate::integration_egress::holds(data)
}

#[cfg(target_os = "macos")]
fn sandboxed(program: &Path, args: &[String], confine: &Confine, _egress: &crate::integration_egress::Egress) -> Result<tokio::process::Command, String> {
    if !crate::setup::runnable(Path::new(SANDBOX_EXEC)) {
        return Err("this Mac has no sandbox-exec: a call from another machine or a sandbox is never run unconfined".into());
    }
    let mut command = tokio::process::Command::new(SANDBOX_EXEC);
    command.arg("-p").arg(seatbelt_profile(confine)).arg(program).args(args);
    Ok(command)
}

#[cfg(target_os = "linux")]
fn sandboxed(program: &Path, args: &[String], confine: &Confine, egress: &crate::integration_egress::Egress) -> Result<tokio::process::Command, String> {
    crate::integration_egress::linux::command(program, args, confine, egress)
}

/// Windows: a confined call is started by [`bounded_confined`] alone (an
/// AppContainer's child is no `Command`). Every other start of one (a
/// trigger's stream, an MCP server's, a sign-in step's) is refused.
#[cfg(windows)]
fn sandboxed(_program: &Path, _args: &[String], _confine: &Confine, _egress: &crate::integration_egress::Egress) -> Result<tokio::process::Command, String> {
    Err("on Windows a call from another machine runs once, to its end (in an AppContainer of its own): a stream, a server or a sign-in from elsewhere cannot be held there yet, and is never run unconfined".into())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn sandboxed(_program: &Path, _args: &[String], _confine: &Confine, _egress: &crate::integration_egress::Egress) -> Result<tokio::process::Command, String> {
    Err("this system has no sandbox pill can hold a call from another machine in".into())
}

// ------------------------------------------------- out of the node's unit

/// `systemd-run` (at [`SYSTEMD_RUN`], never found on the `PATH`) and the
/// user bus it reaches the user's manager on, where both are there (Linux,
/// a session with a user bus): what a browser, a helper's service, or a
/// pairing step that leaves one running is started with, in a scope of its
/// own, so stopping the node's unit (`KillMode=control-group`) never ends
/// it. None elsewhere (a container, a machine with no systemd, macOS):
/// started in a process group of its own, as before. Where it is there and
/// still cannot start the scope, the start is tried again without it.
fn systemd_scope() -> Option<Scope> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let run = SYSTEMD_RUN.iter().map(PathBuf::from).find(|path| crate::setup::runnable(path))?;
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok().filter(|dir| !dir.is_empty());
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|address| !address.is_empty());
    let bus_socket = runtime.as_ref().is_some_and(|dir| Path::new(dir).join("bus").exists());
    if address.is_none() && !bus_socket {
        return None;
    }
    let bus: Vec<(String, String)> = [("XDG_RUNTIME_DIR", runtime), ("DBUS_SESSION_BUS_ADDRESS", address)].into_iter().filter_map(|(name, value)| value.map(|value| (name.to_owned(), value))).collect();
    Some(Scope { run, bus })
}

/// `systemd-run` and the user bus it reaches the user's manager on.
#[derive(Clone, Debug)]
struct Scope {
    run: PathBuf,
    bus: Vec<(String, String)>,
}

/// Whether what a run said is `systemd-run` failing to start its scope
/// (no user manager, a bus it cannot reach, a cgroup it may not move to),
/// rather than the program itself failing.
fn scope_failed(stderr: &str) -> bool {
    stderr.lines().any(|line| line.starts_with("Failed to") && ["bus", "scope", "unit", "cgroup"].iter().any(|word| line.contains(word)))
}

fn detached(program: &Path, args: &[String], systemd_run: Option<&Path>) -> (PathBuf, Vec<String>) {
    match systemd_run {
        Some(run) => {
            let mut words: Vec<String> = ["--user", "--scope", "--quiet", "--collect", "--"].iter().map(|w| (*w).to_owned()).collect();
            words.push(program.to_string_lossy().into_owned());
            words.extend(args.iter().cloned());
            (run.to_path_buf(), words)
        }
        None => (program.to_path_buf(), args.to_vec()),
    }
}

/// What a failed install says, in one line a person can act on: the
/// package manager's own reason (npm's `No matching version found for
/// exa-mcp-server@3.5.2 with a date before ...`), never its boilerplate
/// (`npm error code ETARGET`, `A complete log of this run ...`), cleaned of
/// secrets ([`crate::connections::clean`]).
fn installer_failure_summary(program: &str, stderr: &str, stdout: &str) -> String {
    let npm = std::path::Path::new(program).file_stem().and_then(|stem| stem.to_str()).is_some_and(|stem| stem.eq_ignore_ascii_case("npm"));
    let pick = |text: &str| if npm { npm_failure_line(text) } else { error_line(text) };
    // No line of the tool's own form: the first that says anything, past npm's warnings and notices.
    let meaningful = |text: &str| text.lines().map(str::trim).find(|line| line.chars().any(char::is_alphanumeric) && !(npm && npm_boilerplate(line))).map(str::to_owned);
    let line = pick(stderr).or_else(|| pick(stdout)).or_else(|| meaningful(stderr)).or_else(|| meaningful(stdout)).unwrap_or_default();
    let line = crate::connections::clean(&line);
    if line.is_empty() { "the install failed".to_owned() } else { format!("the install failed: {line}") }
}

/// npm's prefixes for what it says went wrong: today's and before v9's.
const NPM_ERROR_PREFIXES: [&str; 2] = ["npm error", "npm ERR!"];

/// An npm line that says nothing of why: notices, warnings, the error's
/// code, its syscall, path and errno, and where its log went.
fn npm_boilerplate(line: &str) -> bool {
    let line = line.trim();
    if ["npm notice", "npm warn", "npm WARN"].iter().any(|start| line.starts_with(start)) {
        return true;
    }
    let Some(rest) = NPM_ERROR_PREFIXES.iter().find_map(|prefix| line.strip_prefix(prefix)) else { return false };
    let rest = rest.trim();
    rest.is_empty()
        || ["code ", "syscall", "path ", "errno", "A complete log", "Log files were not written", "You can rerun", "This command requires", "A log of this run"].iter().any(|start| rest.starts_with(start))
        || (rest.starts_with("code") && !rest.contains(' '))
}

/// The first line of npm's output that says why: an `npm error` line, its
/// prefix and its one-word tag (`notarget`, `404`, `ERESOLVE`) left off.
fn npm_failure_line(text: &str) -> Option<String> {
    text.lines().map(str::trim).filter(|line| !npm_boilerplate(line)).find_map(|line| {
        let rest = NPM_ERROR_PREFIXES.iter().find_map(|prefix| line.strip_prefix(prefix))?.trim();
        let said = match rest.split_once(char::is_whitespace) {
            Some((tag, after)) if npm_tag(tag) && after.chars().any(char::is_alphanumeric) => after.trim(),
            _ => rest,
        };
        said.chars().any(char::is_alphanumeric).then(|| said.to_owned())
    })
}

/// A word npm puts before its reason: an HTTP status (`404`), a lower-case
/// tag (`notarget`, `network`) or an error code (`ERESOLVE`, `E404`).
fn npm_tag(word: &str) -> bool {
    (word.len() == 3 && word.chars().all(|c| c.is_ascii_digit()))
        || ["notarget", "network", "notsup", "peer", "enoent", "eacces", "eperm", "git"].contains(&word)
        || (word.len() >= 4 && word.starts_with('E') && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
}

/// The first line of uv's, cargo's or Homebrew's output that says why: one
/// starting `error:` or `Error:`, that word left off; else modern uv's
/// cause under its `×` header (`╰─▶ Because ...`); else that header
/// (`× No solution found ...`); else none. Piped with no terminal, uv wraps
/// a cause or a header at about 80 columns: the lines it was wrapped onto
/// are joined back on (see [`unwrapped`]).
fn error_line(text: &str) -> Option<String> {
    let first = |prefixes: &[&str], wrapped: Option<Wrapped>| {
        let lines: Vec<&str> = text.lines().collect();
        lines.iter().enumerate().find_map(|(at, line)| {
            let rest = prefixes.iter().find_map(|prefix| line.trim().strip_prefix(prefix))?.trim();
            let rest = match wrapped {
                Some(how) => unwrapped(line, rest, &lines[at + 1..], how),
                None => rest.to_owned(),
            };
            rest.chars().any(char::is_alphanumeric).then_some(rest)
        })
    };
    first(&["error:", "Error:", "ERROR:"], None).or_else(|| first(&["╰─▶"], Some(Wrapped::Cause))).or_else(|| first(&["× "], Some(Wrapped::Header)))
}

/// Which of uv's (miette's) lines [`unwrapped`] joins back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrapped {
    /// A `╰─▶` cause: its wrapped lines are indented under its words.
    Cause,
    /// A `×` header: its wrapped lines are indented under its words, or,
    /// with a cause tree under it, start `│ ` at the header's own indent.
    Header,
}

/// uv's `╰─▶` cause or `×` header (`said`, on `line`) with the lines it was
/// wrapped onto joined back by a space: each next line indented deeper than
/// `line`, or for a header one starting `│ ` at its own indent (that bar
/// left off), up to a blank line, another of uv's markers (`├─▶`, `╰─▶`,
/// `×`, a bare `│`), a `help:`/`hint:`/`error:`/`warning:` line or a
/// build's quoted output (`[stderr]`).
fn unwrapped(line: &str, said: &str, after: &[&str], how: Wrapped) -> String {
    const ENDS: [&str; 10] = ["├─▶", "╰─▶", "×", "│", "[", "help:", "hint:", "error:", "Error:", "warning:"];
    let indent = |line: &str| line.len() - line.trim_start().len();
    let deeper = indent(line);
    let mut out = said.to_owned();
    for next in after {
        let trimmed = next.trim();
        let barred = (how == Wrapped::Header && indent(next) == deeper).then(|| trimmed.strip_prefix("│ ")).flatten().map(str::trim);
        let words = match barred {
            Some(words) => words,
            None if indent(next) > deeper => trimmed,
            None => break,
        };
        if words.is_empty() || ENDS.iter().any(|marker| words.starts_with(marker)) {
            break;
        }
        out.push(' ');
        out.push_str(words);
    }
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use pill_proto::integrations_exec::{escapes, escapes_with, proxied_escaping_word, secret_forms, ExtensionPairSpec, IntegrationRunSpec, NonPathFlagRule, NonPathPositionalRule, SeedPart, REDACTED};
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-int-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    /// Two installs at once on a fresh machine both make the shared folders:
    /// each takes the one the other made, never "File exists".
    #[test]
    fn private_folders_made_at_once_are_everyones() {
        const AT_ONCE: usize = 24;
        let dir = scratch("private-at-once");
        for round in 0..50 {
            let data = dir.join(format!("data-{round}"));
            std::fs::create_dir(&data).unwrap();
            let runner = Runner { data: data.clone(), path: OsString::new(), clipboard: Clipboard::Unavailable, mcp: None };
            let start = std::sync::Barrier::new(AT_ONCE);
            let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..AT_ONCE)
                    .map(|n| {
                        let (runner, data, start) = (&runner, &data, &start);
                        scope.spawn(move || {
                            // Half of them share a plugin's folder, all of them its parents.
                            let plugin = format!("dev.pill.p{}", n % 2);
                            let version = data.join(DIR).join(INSTALLS).join(&plugin).join(format!("1.0.{n}"));
                            // Every wait is reached whatever failed before it.
                            start.wait();
                            let alone = private_dir(&data.join("alone"));
                            start.wait();
                            let nested = private_dirs_under(data, "shared/nested/deeper").map(drop);
                            start.wait();
                            alone.and(nested).and(runner.private_install_dirs(&plugin, &version))
                        })
                    })
                    .collect();
                threads.into_iter().map(|thread| thread.join().unwrap()).collect()
            });
            for result in results {
                assert_eq!(result, Ok(()), "round {round}");
            }
            let installs = data.join(DIR).join(INSTALLS);
            let mut made = vec![data.join("alone"), data.join("shared"), data.join("shared/nested"), data.join("shared/nested/deeper"), data.join(DIR), installs.clone()];
            made.extend((0..2).map(|n| installs.join(format!("dev.pill.p{n}"))));
            made.extend((0..AT_ONCE).map(|n| installs.join(format!("dev.pill.p{}/1.0.{n}", n % 2))));
            for folder in made {
                let meta = std::fs::symlink_metadata(&folder).unwrap();
                assert!(meta.is_dir(), "{} is a folder of its own", folder.display());
                assert_eq!(meta.permissions().mode() & 0o777, 0o700, "{}", folder.display());
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A link or a file at a private folder's name is refused, whether it was
    /// there from the start or put there after the folder was found missing.
    #[test]
    fn a_private_folder_is_never_a_link_or_a_file_even_one_put_there_meanwhile() {
        let dir = scratch("private-refused");
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (link, dangling, file) = (dir.join("link"), dir.join("dangling"), dir.join("file"));
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        std::os::unix::fs::symlink(dir.join("nowhere"), &dangling).unwrap();
        std::fs::write(&file, "kept").unwrap();
        // `private_dir_make` is where a folder found missing goes: what is at
        // its name by then is what a racing run put there.
        for take in [private_dir as fn(&Path) -> Result<(), String>, private_dir_make] {
            for linked in [&link, &dangling] {
                assert_eq!(take(linked).unwrap_err(), format!("{} is a link: a profile's folders are never links", linked.display()));
            }
            assert_eq!(take(&file).unwrap_err(), format!("{} is not a folder", file.display()));
        }
        assert_eq!(mode(&elsewhere), 0o755, "never tightened through the link");
        assert!(!dir.join("nowhere").exists(), "never made through the link");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
        assert!(private_dirs_under(&dir, "link/under").unwrap_err().contains("is a link"));
        assert!(!elsewhere.join("under").exists());

        // Only the folder itself is made, never its parents; one that cannot
        // be looked at is said as it is.
        assert!(private_dir(&dir.join("missing/child")).is_err());
        assert!(!dir.join("missing").exists());
        let under_file = file.join("child");
        let why = std::fs::symlink_metadata(&under_file).unwrap_err();
        assert_eq!(private_dir(&under_file).unwrap_err(), format!("{}: {why}", under_file.display()));

        // A real folder a racing run made is taken; an older one is tightened.
        private_dir_make(&elsewhere).unwrap();
        private_dir(&elsewhere).unwrap();
        assert_eq!(mode(&elsewhere), 0o700);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A runner whose own installs hold `program`, a script, and whose
    /// `PATH` is the system's.
    fn runner(dir: &Path, program: &str, script: &str) -> Runner {
        let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        std::fs::create_dir_all(runner.bin()).unwrap();
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        runner
    }

    fn spec(program: &str, argv: &[&str]) -> IntegrationRunSpec {
        IntegrationRunSpec {
            integration_id: "example".into(),
            profile: "work".into(),
            program: program.into(),
            argv: argv.iter().map(|a| (*a).to_owned()).collect(),
            ..IntegrationRunSpec::default()
        }
    }

    async fn ran(runner: &Runner, run: IntegrationRunSpec) -> IntegrationRunOutput {
        match runner.answer(IntegrationOp::Exec { run, timeout_ms: 10_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        }
    }

    async fn refusal(runner: &Runner, run: IntegrationRunSpec) -> String {
        match runner.answer(IntegrationOp::Exec { run, timeout_ms: 10_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => reason,
            other => panic!("not refused: {other:?}"),
        }
    }

    /// `#42419`: a passthrough variable the node has set but empty is left
    /// out, never handed on as `""` (a `$LANG` a CLI expands mid-word would
    /// make `.$LANG.` a `..`); a set one is handed on as it is, and `PATH` is
    /// always the node's search path.
    #[test]
    fn an_empty_passthrough_variable_is_left_out() {
        let host = BTreeMap::from([("LANG", ""), ("LC_ALL", ""), ("TZ", ""), ("LC_CTYPE", "C.UTF-8"), ("USER", "me"), ("PATH", "/host/bin"), ("SECRET_TOKEN", "x")]);
        let env = passthrough_env(&OsString::from("/usr/bin:/bin"), |name| host.get(name).map(|value| (*value).to_owned()));
        assert_eq!(env, BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned()), ("LC_CTYPE".to_owned(), "C.UTF-8".to_owned()), ("USER".to_owned(), "me".to_owned())]));
        assert!(env.values().all(|value| !value.is_empty()), "{env:?}");
    }

    /// Stripe Link's `--output-file` (a card's number) is left private to
    /// this machine's user, `0600`, whatever mode the program wrote it with;
    /// a link there is refused; another integration's file is left as it is.
    #[tokio::test]
    async fn stripe_links_output_file_is_left_private_and_a_link_there_is_refused() {
        let dir = scratch("card-file");
        let script = "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in --output-file=*) f=\"${a#--output-file=}\";; --outputFile=*) f=\"${a#--outputFile=}\";; esac; done\n[ -n \"$f\" ] || { prev=; for a in \"$@\"; do case \"$prev\" in --output-file|--outputFile) f=\"$a\";; esac; prev=\"$a\"; done; }\numask >&2\nprintf '{}' > \"$f\"\nchmod 644 \"$f\"\necho '{\"card\":{\"brand\":\"visa\",\"last4\":\"4242\"}}'\n";
        let runner = runner(&dir, "link-cli", script);
        let folder = scratch("card-folder");
        let card = folder.join("card.json");
        let mut run = spec("link-cli", &["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", card.to_str().unwrap()]);
        run.integration_id = "stripe-link".into();
        let out = ran(&runner, run.clone()).await;
        assert_eq!(std::fs::metadata(&card).unwrap().permissions().mode() & 0o777, 0o600, "private once it ran");
        assert!(out.stderr.contains("077"), "it runs under umask 077: {}", out.stderr);
        // Its camelCase twin is the same flag.
        let camel = folder.join("camel.json");
        let mut run_camel = spec("link-cli", &["spend-request", "retrieve", "lsrq_1", "--include", "card", "--outputFile", camel.to_str().unwrap()]);
        run_camel.integration_id = "stripe-link".into();
        ran(&runner, run_camel).await;
        assert_eq!(std::fs::metadata(&camel).unwrap().permissions().mode() & 0o777, 0o600, "`--outputFile` too");
        // No card asked for: its file and the mask are left as they are.
        let no_card = folder.join("no-card.json");
        let mut run_plain = spec("link-cli", &["spend-request", "retrieve", "lsrq_1", "--output-file", no_card.to_str().unwrap()]);
        run_plain.integration_id = "stripe-link".into();
        let out = ran(&runner, run_plain).await;
        assert_eq!(std::fs::metadata(&no_card).unwrap().permissions().mode() & 0o777, 0o644, "only a run asking for a card");
        assert!(!out.stderr.contains("0077"), "{}", out.stderr);
        let eq = folder.join("card2.json");
        let named = format!("--output-file={}", eq.display());
        let mut run_eq = spec("link-cli", &["spend-request", "retrieve", "lsrq_1", "--include=card", named.as_str()]);
        run_eq.integration_id = "stripe-link".into();
        ran(&runner, run_eq).await;
        assert_eq!(std::fs::metadata(&eq).unwrap().permissions().mode() & 0o777, 0o600);
        let link = folder.join("link.json");
        std::os::unix::fs::symlink(folder.join("elsewhere.json"), &link).unwrap();
        let mut linked = spec("link-cli", &["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", link.to_str().unwrap()]);
        linked.integration_id = "stripe-link".into();
        assert!(refusal(&runner, linked).await.contains("link"));
        let other = folder.join("other.json");
        let plain = spec("link-cli", &["x", "--output-file", other.to_str().unwrap()]);
        ran(&runner, plain).await;
        assert_eq!(std::fs::metadata(&other).unwrap().permissions().mode() & 0o777, 0o644, "only Stripe Link's");
    }

    /// `itm_01M9QGEQP5P0TT8NQ9RTFZW91Q`: the hub's pins reach the program
    /// (a level's flag among the profile's words, its variable among the
    /// defaults) and pass the node's own check, being pill's words, while
    /// a caller's copy of a pinned flag or of the profile's own is refused.
    #[tokio::test]
    async fn a_levels_pins_run_and_a_callers_copy_of_them_is_refused() {
        let dir = scratch("tier-pins");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nprintf 'pinned=%s\\nargs=%s\\n' \"$PINNED_READONLY\" \"$*\"\n");
        let mut run = spec("ex-tool", &["messages", "list"]);
        run.prefix_args = vec!["--store".into(), pill_proto::integrations_exec::PROFILE_DIR.into(), "--mode=read".into()];
        run.env_defaults = [("PINNED_READONLY".to_owned(), "1".to_owned())].into();
        run.blocked_flags = ["--store", "--mode"].iter().map(|flag| pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: (*flag).to_owned() }).collect();
        let out = ran(&runner, run.clone()).await;
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let profile = runner.profile_dir("example", "work").unwrap();
        assert_eq!(said["pinned"], "1");
        assert_eq!(said["args"], format!("--store {} --mode=read messages list", profile.to_string_lossy()));
        for caller in [&["--mode=write", "send"][..], &["--store", "other", "messages", "list"][..], &["messages", "list", "--", "--MODE", "x"][..]] {
            let mut copied = run.clone();
            copied.argv = caller.iter().map(|word| (*word).to_owned()).collect();
            let why = refusal(&runner, copied).await;
            assert!(why.contains("--mode") || why.contains("--store"), "{caller:?}: {why}");
        }
    }

    const ENV_SCRIPT: &str = "#!/bin/sh\nprintf 'home=%s\\nconfig=%s\\ndata=%s\\ncache=%s\\ntmp=%s\\nbaku=%s\\ndnt=%s\\nprompt=%s\\ntoken=%s\\npwd=%s\\nargs=%s\\n' \"$HOME\" \"$XDG_CONFIG_HOME\" \"$XDG_DATA_HOME\" \"$XDG_CACHE_HOME\" \"$TMPDIR\" \"$BAKU_RUNTIME_DIR\" \"$DO_NOT_TRACK\" \"$EX_PROMPT\" \"$EX_TOKEN\" \"$(pwd)\" \"$*\"\necho \"err token $EX_TOKEN\" >&2\n";

    #[tokio::test]
    async fn a_run_is_isolated_in_its_profile_opted_out_and_scrubbed() {
        let dir = scratch("isolated");
        let runner = runner(&dir, "ex-tool", ENV_SCRIPT);
        let mut run = spec("ex-tool", &["list", "; rm -rf / $(whoami)"]);
        run.env_defaults = [("EX_PROMPT".to_owned(), "0".to_owned()), ("DO_NOT_TRACK".to_owned(), "0".to_owned())].into();
        // DO_NOT_TRACK in the defaults is refused outright.
        assert!(refusal(&runner, run.clone()).await.contains("DO_NOT_TRACK"));
        run.env_defaults.remove("DO_NOT_TRACK");
        run.secret_envs = vec!["EX_TOKEN".into()];
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let secrets = kept_at(&runner, "example", "work");
        std::fs::write(&secrets, r#"{"EX_TOKEN":"tok_live_abcdef123456","OTHER":"never-sent-value"}"#).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("0600"), "secrets anyone may read are refused");
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();

        let out = ran(&runner, run.clone()).await;
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let p = profile.to_string_lossy();
        // `HOME` is the profile's own on Linux; on macOS it is the person's
        // (`rules` §3), for a run that does not ask for its profile's
        // (`profiles.isolate_home`), as this one does not.
        if isolates_home() {
            assert_eq!(said["home"], format!("{p}/home"));
        } else {
            assert_eq!(said["home"], std::env::var("HOME").unwrap());
        }
        assert_eq!(said["config"], format!("{p}/config"));
        assert_eq!(said["data"], format!("{p}/data"));
        assert_eq!(said["cache"], format!("{p}/cache"));
        assert_eq!(said["tmp"], format!("{p}/tmp"));
        assert_eq!(said["baku"], format!("{p}/run"));
        let runs = runner.data.join(DIR).join(RUNS);
        assert!(Path::new(said["pwd"]).starts_with(&runs) && said["pwd"] != format!("{p}/home"), "it runs in a folder of its own, never the profile's home: {}", said["pwd"]);
        assert_eq!((said["dnt"], said["prompt"]), ("1", "0"), "the baseline and the opt-outs");
        assert_eq!(said["token"], REDACTED, "its secret reached it, and never came back");
        assert_eq!(said["args"], "list ; rm -rf / $(whoami)", "arguments are bytes, never a command line");
        assert_eq!(out.stderr.trim(), format!("err token {REDACTED}"));
        assert!(!out.stdout.contains("never-sent-value"));
        for sub in ["home", "config", "run"] {
            let mode = std::fs::metadata(profile.join(sub)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{sub}");
        }
        // Another profile never sees this one's folders.
        let mut other = run.clone();
        other.profile = "personal".into();
        other.secret_envs.clear();
        let out = ran(&runner, other).await;
        assert!(out.stdout.contains("/personal/home") && !out.stdout.contains("/work/"), "{}", out.stdout);
        // A secret in the arguments is refused.
        let mut leaking = run.clone();
        leaking.argv = vec!["--token=tok_live_abcdef123456".into()];
        assert!(refusal(&runner, leaking).await.contains("environment alone"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn blocked_reserved_and_launchers_are_refused_before_anything_runs() {
        let dir = scratch("refused");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\n");
        let mut run = spec("ex-tool", &["--flag", "x", "Auth", "token"]);
        run.blocked_subcommands = vec![vec!["auth".into(), "token".into()]];
        assert!(refusal(&runner, run.clone()).await.contains("blocked"));
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut moved = spec("ex-tool", &[]);
        moved.profile_env = [("HOME".to_owned(), "/tmp".to_owned())].into();
        assert!(refusal(&runner, moved).await.contains("HOME"));
        let mut preload = spec("ex-tool", &[]);
        preload.env_defaults = [("LD_PRELOAD".to_owned(), "1".to_owned())].into();
        assert!(refusal(&runner, preload).await.contains("LD_PRELOAD"));
        assert!(refusal(&runner, spec("sh", &["-c", "id"])).await.contains("never run"));
        assert!(refusal(&runner, spec("/bin/ls", &[])).await.contains("bare program"));
        let mut escape = spec("ex-tool", &[]);
        escape.profile = "../../etc".into();
        assert!(refusal(&runner, escape).await.contains("slug"));
        // A link to a shell is a shell.
        std::os::unix::fs::symlink("/bin/sh", runner.bin().join("innocent")).unwrap();
        assert!(refusal(&runner, spec("innocent", &[])).await.contains("never run"));
        assert!(refusal(&runner, spec("not-here", &[])).await.contains("not installed"));
        // A program inside the profiles' folder, or a link to one there, is
        // never run: installs and profiles are kept apart.
        let planted = runner.data.join(DIR).join(PROFILES).join("planted");
        std::fs::create_dir_all(&planted).unwrap();
        let tool = planted.join("ex-planted");
        crate::test_files::write_executable(&tool, "#!/bin/sh\nexit 0\n");
        std::os::unix::fs::symlink(&tool, runner.bin().join("ex-linked")).unwrap();
        assert!(refusal(&runner, spec("ex-linked", &[])).await.contains("kept apart"));
        let inside = Runner { data: runner.data.clone(), path: OsString::from(planted.as_os_str()), clipboard: Clipboard::Unavailable, mcp: None };
        assert!(refusal(&inside, spec("ex-planted", &[])).await.contains("kept apart"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20890` R1 P2-2: a secret printed in its longest forms (double
    /// percent-encoded: five times its length for one of symbols) across
    /// the cap is read whole and scrubbed before the cut; no part of it
    /// comes back.
    #[tokio::test]
    async fn a_secrets_longest_form_across_the_cap_never_comes_back_in_part() {
        let dir = scratch("longform");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nhead -c \"$1\" /dev/zero | tr '\\000' a; printf '%s tail\\n' \"$2\"\n");
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let secret = "+/=+/=+/=+/=ab";
        let kept = kept_at(&runner, "example", "work");
        std::fs::write(&kept, serde_json::json!({ "EX_TOKEN": secret }).to_string()).unwrap();
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o600)).unwrap();
        let double_upper = "%252B%252F%253D".repeat(4) + "ab";
        let double_lower = "%252b%252f%253d".repeat(4) + "ab";
        assert!(secret_forms(secret).contains(&double_upper) && double_upper.len() > secret.len() * 4, "{}", double_upper.len());
        assert_eq!(longest_secret_form(&scrub_forms(&[secret.to_owned()])), double_upper.len());
        let cap = 1024;
        for form in [&double_upper, &double_lower] {
            for before in [cap - 40, cap - 20, cap - 2, cap] {
                let mut run = spec("ex-tool", &[&before.to_string(), form]);
                run.secret_envs = vec!["EX_TOKEN".into()];
                let out = match runner.answer(IntegrationOp::Exec { run, timeout_ms: 10_000, max_output_bytes: cap, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
                    IntegrationResult::Ran(out) => out,
                    other => panic!("{other:?}"),
                };
                // Scrubbed first, then cut: what it shrank to may fit the cap.
                assert!(out.stdout.len() <= cap, "{before}");
                let tail = out.stdout.trim_start_matches('a');
                assert!(!tail.contains('%') && !tail.contains("25"), "{before}: no part of the form comes back: {tail:?}");
                assert!(tail.is_empty() || REDACTED.starts_with(tail) || tail.starts_with(REDACTED), "{before}: {tail:?}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20890` R2 P1-1: a secret's form the reading cut off at its end is
    /// dropped, though forms scrubbed before it shrink the text and would
    /// pull that piece under the cap; a character the reading cut in two
    /// hides none of it.
    #[tokio::test]
    async fn a_secret_the_reading_cut_off_never_comes_back_in_part() {
        let dir = scratch("cutoff");
        // `ex-tool <len> <offset>...`: dots, the secret at each offset (its
        // length in bytes `len`), then dots past any read.
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nlen=$1; shift; pos=0\nfor off in \"$@\"; do head -c $((off - pos)) /dev/zero | tr '\\000' .; printf '%s' \"$EX_TOKEN\"; pos=$((off + len)); done\nhead -c 4000 /dev/zero | tr '\\000' .\n");
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let kept = kept_at(&runner, "example", "work");
        let cap = 1000;
        let run_with = |secret: &str, offsets: Vec<usize>| {
            std::fs::write(&kept, serde_json::json!({ "EX_TOKEN": secret }).to_string()).unwrap();
            std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o600)).unwrap();
            let mut argv = vec![secret.len().to_string()];
            argv.extend(offsets.iter().map(usize::to_string));
            let mut run = spec("ex-tool", &argv.iter().map(String::as_str).collect::<Vec<_>>());
            run.secret_envs = vec!["EX_TOKEN".into()];
            let runner = &runner;
            async move {
                match runner.answer(IntegrationOp::Exec { run, timeout_ms: 10_000, max_output_bytes: cap, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
                    IntegrationResult::Ran(out) => out,
                    other => panic!("{other:?}"),
                }
            }
        };
        let token = "Tk9aB3cD4eF5gH6iJ7kL8mN9oP0qR1sT2uV3wX4y";
        assert_eq!(token.len(), 40);
        let keep = cap + longest_secret_form(&scrub_forms(&[token.to_owned()]));
        for offsets in [vec![500, 1020], vec![100, 200, 1017], vec![100, 200, 300, keep - 4]] {
            let out = run_with(token, offsets.clone()).await;
            assert!(out.truncated && out.stdout.len() <= cap, "{offsets:?}");
            assert!(!out.stdout.contains(&token[..4]), "{offsets:?}: a piece of the token came back: {:?}", &out.stdout[out.stdout.len().saturating_sub(60)..]);
            assert!(out.stdout.contains(REDACTED), "{offsets:?}");
        }
        // A secret of three-byte characters, cut in the middle of one at the
        // reading's end, nine whole ones before it shrinking the text.
        let wide = "密钥密钥密钥密钥";
        assert_eq!(wide.len(), 24);
        let keep = cap + longest_secret_form(&scrub_forms(&[wide.to_owned()]));
        let mut offsets: Vec<usize> = (1..=9).map(|at| at * 100).collect();
        offsets.push(keep - 10);
        let out = run_with(wide, offsets.clone()).await;
        assert!(out.truncated && out.stdout.len() <= cap, "{offsets:?}");
        assert!(!out.stdout.contains('密') && !out.stdout.contains('钥') && !out.stdout.contains('\u{FFFD}'), "a piece of the secret came back: {:?}", &out.stdout[out.stdout.len().saturating_sub(60)..]);
        assert_eq!(out.stdout.matches(REDACTED).count(), 9);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cut_characters_bytes_and_a_cut_forms_start_are_found_at_the_end() {
        assert_eq!(cut_utf8_tail("ab密".as_bytes()), 0);
        assert_eq!(cut_utf8_tail(&"ab密".as_bytes()[..4]), 2);
        assert_eq!(cut_utf8_tail(&"ab密".as_bytes()[..3]), 1);
        assert_eq!(cut_utf8_tail(b"ab\xff"), 0, "no UTF-8: nothing to wait for");
        assert_eq!(cut_utf8_tail(b""), 0);
        let secrets = scrub_forms(&["Tk9aB3cD4eF5".to_owned(), "short".to_owned()]);
        assert_eq!(partial_secret_tail("...Tk9aB3", &secrets), 6);
        assert_eq!(partial_secret_tail("...Tk9aB3cD4eF5", &secrets), 0, "a whole form is scrubbed, not cut");
        assert_eq!(partial_secret_tail("...", &secrets), 0);
        assert_eq!(partial_secret_tail("...sho", &secrets), 0, "under MIN_SECRET_LEN");
        // Its percent-encoded form's start too.
        let symbols = scrub_forms(&["+/=+/=ab".to_owned()]);
        assert_eq!(partial_secret_tail("..%2B%2F%3", &symbols), 8);
    }

    /// `#21525` Note 2: a secret inside a longer one (a password inside
    /// its database URL), the longer one cut off by the reading after the
    /// inner one, earlier copies of the inner one shrinking the text so
    /// the cut piece falls under the cap: the whole piece goes before the
    /// inner one is scrubbed out of it, so no shell of the outer one
    /// (`postgres://admin:[REDACTED]@db.inte`) comes back.
    #[test]
    fn a_cut_off_secret_holding_another_never_comes_back_as_a_shell() {
        let inner = "INNER_PASS_123456";
        let outer = format!("postgres://admin:{inner}@db.internal:5432/prod");
        let forms = scrub_forms(&[outer.clone(), inner.to_owned()]);
        let shrinking = format!("{}{inner}", ".".repeat(50)).repeat(20);
        let cut_at = outer.find("@db.inte").unwrap() + "@db.inte".len();
        let read = format!("{shrinking}{}", &outer[..cut_at]);
        let scrubbed_len = shrinking.len() - 20 * (inner.len() - REDACTED.len());
        let cap = scrubbed_len + "postgres://admin:[REDACTED]@db.inte".len() + 10;
        assert!(read.len() > cap, "read past the cap: only scrubbing pulls the piece under it");
        let (text, cut) = finished(read.as_bytes(), read.len() + 100, true, cap, &forms, None, None);
        assert!(cut);
        assert!(!text.contains("postgres") && !text.contains("admin:") && !text.contains("@db."), "a shell of the outer secret came back: {:?}", &text[text.len().saturating_sub(60)..]);
        assert!(!text.contains(inner) && text.ends_with(REDACTED) && text.matches(REDACTED).count() == 20, "{:?}", &text[text.len().saturating_sub(60)..]);
        assert_eq!(text.len(), scrubbed_len);

        // Cut further in, inside the inner one too, or at the outer one's
        // very start: the same.
        for cut_at in [outer.find(inner).unwrap() + 5, "postgres://ad".len()] {
            let read = format!("{shrinking}{}", &outer[..cut_at]);
            let (text, _) = finished(read.as_bytes(), read.len() + 100, true, cap, &forms, None, None);
            assert!(!text.contains("postgres") && !text.contains("INNER") && text.ends_with(REDACTED), "{cut_at}: {:?}", &text[text.len().saturating_sub(60)..]);
        }

        // The outer one read whole, then cut: both scrubbed, nothing dropped.
        // The last copy of the inner one touches the outer one: one run,
        // one marker (`#22258` Note), so 20, not 21.
        let read = format!("{shrinking}{outer} and{}", &outer[..cut_at]);
        let (text, _) = finished(read.as_bytes(), read.len() + 100, true, usize::MAX, &forms, None, None);
        assert!(text.ends_with(&format!("{REDACTED} and")) && !text.contains("postgres") && text.matches(REDACTED).count() == 20, "{:?}", &text[text.len().saturating_sub(60)..]);
        // Apart: one each, so 21 (the plugin runner's own check).
        let read = format!("{shrinking} {outer} and");
        let (text, cut) = finished(read.as_bytes(), read.len(), true, usize::MAX, &forms, None, None);
        assert!(!cut && !text.contains("postgres"), "{:?}", &text[text.len().saturating_sub(60)..]);
        assert_eq!(text.matches(REDACTED).count(), 21, "apart: one each");

        // A whole secret that is a longer form's own start, at the reading's
        // end: it may be that form cut off, so it goes too, never in part.
        let user = "admin_user_1234567";
        let dsn = format!("{user}:hunter2hunter2@db");
        let forms = scrub_forms(&[dsn.clone(), user.to_owned()]);
        let read = format!("... {user}");
        let (text, cut) = finished(read.as_bytes(), read.len() + 10, true, 1000, &forms, None, None);
        assert!(cut && text == "... ", "{text:?}");
        // Read to its end, it is scrubbed as ever.
        let (text, cut) = finished(read.as_bytes(), read.len(), true, 1000, &forms, None, None);
        assert!(!cut && text == format!("... {REDACTED}"), "{text:?}");
    }

    /// `#22128` P1-1: a whole secret at the reading's edge whose last bytes
    /// start a form looks cut off there; the cut goes back to its start,
    /// never inside it, so no piece of it a scrub would miss comes back.
    #[test]
    fn a_whole_secret_at_the_reading_edge_is_never_split() {
        let pieces_of = |secret: &str, text: &str| (0..=secret.len() - 6).any(|at| secret.is_char_boundary(at) && secret.is_char_boundary(at + 6) && text.contains(&secret[at..at + 6]));

        // Review 1's own: its last byte is its first.
        let token = "ghp_R4nd0mT0k3nV4lu3XyZg";
        let forms = scrub_forms(&[token.to_owned()]);
        let cap = 500;
        let keep = cap + longest_secret_form(&forms);
        let body = format!("debug: Authorization: Bearer {token}\n").repeat(4);
        let read = format!("{body}{}{token}", ".".repeat(keep - body.len() - token.len()));
        assert_eq!(read.len(), keep);
        let (text, cut) = finished(read.as_bytes(), read.len() + 1, true, cap, &forms, None, None);
        assert!(cut && !pieces_of(token, &text) && text.matches(REDACTED).count() == 4 && text.ends_with('.'), "{:?}", &text[text.len().saturating_sub(40)..]);

        // A whole DSN at the edge, its last byte the start of its own form,
        // the text before it shrunk under the cap by its password's copies.
        let inner = "INNER_PASS_123456";
        let outer = format!("postgres://admin:{inner}@db.internal:5432/app");
        let forms = scrub_forms(&[outer.clone(), inner.to_owned()]);
        let shrinking = format!("{}{inner}", ".".repeat(50)).repeat(20);
        let read = format!("{shrinking}{outer}");
        let cap = shrinking.len() - 20 * (inner.len() - REDACTED.len()) + outer.len();
        let (text, _) = finished(read.as_bytes(), read.len() + 100, true, cap, &forms, None, None);
        assert!(!text.contains("postgres") && !text.contains("admin") && !text.contains("@db.") && !text.contains("5432") && text.ends_with(REDACTED), "{:?}", &text[text.len().saturating_sub(60)..]);

        // A whole secret, then the start of another that begins inside it:
        // the cut that other's start asks for falls inside the first.
        let whole = "AAAA_secret_XYZW1";
        let other = "XYZW1-tail-of-another-key";
        let forms = scrub_forms(&[whole.to_owned(), other.to_owned()]);
        let read = format!("{}{whole}-tail", ".".repeat(200));
        let (text, cut) = finished(read.as_bytes(), read.len() + 100, true, 10_000, &forms, None, None);
        assert!(cut && text == ".".repeat(200), "{text:?}");
        assert!(!pieces_of(whole, &text) && !pieces_of(other, &text));

        // Text that is no secret, repeating a form's first character: only
        // that form's start goes, never the rest.
        let forms = scrub_forms(&[".hidden_token_9".to_owned()]);
        let read = ".".repeat(2000);
        let (text, cut) = finished(read.as_bytes(), read.len() + 100, true, 1500, &forms, None, None);
        assert!(cut && text.len() == 1500 && text.bytes().all(|b| b == b'.'), "{}", text.len());
        let (text, _) = finished(read.as_bytes(), read.len() + 100, true, 5000, &forms, None, None);
        assert_eq!(text.len(), 1999, "the one `.` that may start the form, alone");
        assert_eq!(cut_outside_forms(&read, 1999, &forms), 1999);
    }

    /// `#23538` M2: a reading that stopped short of the pipe's end (a read
    /// error, a reader given up on) drops a cut-off secret at its end even
    /// when every byte it read was kept (`cap < total <= keep`, or a short
    /// buffer under `cap`); one that read to the end scrubs all of it and
    /// drops nothing.
    #[test]
    fn a_reading_stopped_short_of_its_end_drops_a_cut_off_secret() {
        let pieces_of = |secret: &str, text: &str| (0..=secret.len() - 6).any(|at| secret.is_char_boundary(at) && secret.is_char_boundary(at + 6) && text.contains(&secret[at..at + 6]));
        let token = "ghp_R4nd0mT0k3nV4lu3XyZg";
        let forms = scrub_forms(&[token.to_owned()]);
        let cap = 100;
        let keep = cap + longest_secret_form(&forms);
        let read = format!("{token} {token}{}{}", ".".repeat(35), &token[..20]);
        assert_eq!(read.len(), 104);
        assert!(cap < read.len() && read.len() <= keep, "every byte read was kept");
        // Stopped short: the cut-off start goes before scrubbing.
        let (text, cut) = finished(read.as_bytes(), read.len(), false, cap, &forms, None, None);
        assert!(cut && !pieces_of(token, &text), "{text:?}");
        assert_eq!(text, format!("{REDACTED} {REDACTED}{}", ".".repeat(35)));
        // Read to its end: what it printed, scrubbed; under the cap, not cut.
        let (text, cut) = finished(read.as_bytes(), read.len(), true, cap, &forms, None, None);
        assert_eq!(text, format!("{REDACTED} {REDACTED}{}{}", ".".repeat(35), &token[..20]));
        assert!(!cut);
        // A short buffer under the cap, its reader stopped short.
        let read = format!("key={}", &token[..20]);
        let (text, cut) = finished(read.as_bytes(), read.len(), false, cap, &forms, None, None);
        assert!(cut && text == "key=", "{text:?}");
        let (text, cut) = finished(read.as_bytes(), read.len(), true, cap, &forms, None, None);
        assert!(!cut && text == read, "{text:?}");
        // Its end missed, nothing cut off there: all of it, and not cut
        // (`#23538` Review 1 P2-2: a pipe held open is no lost output).
        let (text, cut) = finished(b"done\n", 5, false, cap, &forms, None, None);
        assert!(!cut && text == "done\n", "{text:?}");
        let read = format!("key={token} done\n");
        let (text, cut) = finished(read.as_bytes(), read.len(), false, cap, &forms, None, None);
        assert!(!cut && text == format!("key={REDACTED} done\n"), "{text:?}");
        // A character cut in two at the end is lost output too.
        let read = "ok █".as_bytes();
        let (text, cut) = finished(&read[..read.len() - 1], read.len() - 1, false, cap, &forms, None, None);
        assert!(cut && text == "ok ", "{text:?}");
        // More written than kept is cut, its end read or not.
        let (_, cut) = finished(b"done\n", 50, true, cap, &forms, None, None);
        assert!(cut);
        // With an output redaction, the piece it drops at the cut edge is
        // lost output too; a line read to its end loses nothing (`#23538`
        // Review 2 M1).
        let redact = Redact::of(Some(&OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: vec![] })).unwrap().unwrap();
        let (text, cut) = finished(b"done", 4, false, cap, &forms, None, Some(&redact));
        assert!(cut && text.is_empty(), "{text:?}");
        let (text, cut) = finished(b"done\n", 5, false, cap, &forms, None, Some(&redact));
        assert!(!cut && text == "done\n", "{text:?}");
    }

    /// `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`): standard output
    /// read as bytes keeps every byte that is no secret's form, a NUL and
    /// bytes no UTF-8 starts with included; a secret's form among them is
    /// scrubbed without touching the bytes beside it; a cut-off form at a
    /// short reading's end goes; and the cap holds.
    #[test]
    fn standard_output_read_as_bytes_is_scrubbed_byte_for_byte() {
        let token = "ghp_R4nd0mT0k3nV4lu3XyZg";
        let forms = scrub_forms(&[token.to_owned()]);
        let mut read = vec![0x00, 0xff, 0xfe, 0x80, b'\n'];
        read.extend_from_slice(token.as_bytes());
        read.extend_from_slice(&[0xc3, 0x28, 0x00, 0x9f]);
        let (out, cut) = finished_raw(&read, read.len(), true, 1024, &forms, None, None).unwrap();
        let mut want = vec![0x00, 0xff, 0xfe, 0x80, b'\n'];
        want.extend_from_slice(REDACTED.as_bytes());
        want.extend_from_slice(&[0xc3, 0x28, 0x00, 0x9f]);
        assert_eq!(out, want);
        assert!(!cut);
        // No secret: every byte as it was.
        let all: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        let (out, cut) = finished_raw(&all, all.len(), true, 8192, &forms, None, None).unwrap();
        assert!(out == all && !cut);
        // A short reading's cut-off start of a form goes; binary before it stays.
        let mut short = vec![0xff, 0x00, 0x01];
        short.extend_from_slice(&token.as_bytes()[..12]);
        let (out, cut) = finished_raw(&short, short.len() + 100, false, 1024, &forms, None, None).unwrap();
        assert!(out == [0xff, 0x00, 0x01] && cut, "{out:?}");
        // Read to its end, a prefix of a form is no secret: kept, not cut.
        let (out, cut) = finished_raw(&short, short.len(), true, 1024, &forms, None, None).unwrap();
        assert!(out == short && !cut);
        // A whole form at a short reading's end is never split: it goes
        // whole (it is the start of a longer form, as text drops it too:
        // `#22128` P1-1) or comes back scrubbed, never a piece of it.
        let mut whole = vec![0x00];
        whole.extend_from_slice(token.as_bytes());
        let (out, _) = finished_raw(&whole, whole.len(), false, 1024, &forms, None, None).unwrap();
        let (text, _) = finished(&whole, whole.len(), false, 1024, &forms, None, None);
        assert_eq!(out, text.as_bytes(), "as text is");
        assert!(out == [0x00] || out == [&[0x00][..], REDACTED.as_bytes()].concat(), "{out:?}");
        // Read to its end, it is scrubbed.
        let (out, _) = finished_raw(&whole, whole.len(), true, 1024, &forms, None, None).unwrap();
        assert_eq!(out, [&[0x00][..], REDACTED.as_bytes()].concat());
        // Held to its cap, byte for byte, and said cut.
        let (out, cut) = finished_raw(&all, all.len(), true, 1000, &forms, None, None).unwrap();
        assert!(out.len() == 1000 && out[..] == all[..1000] && cut);
        // A character a short reading cut in two is kept: bytes, not text.
        let split = "ok █".as_bytes();
        let (out, _) = finished_raw(&split[..split.len() - 1], split.len() - 1, false, 1024, &forms, None, None).unwrap();
        assert_eq!(out, &split[..split.len() - 1]);
    }

    /// An integration whose output is redacted (`output_redaction`, a
    /// pairing link's pattern) is so in a file too: UTF-8 is redacted as
    /// text is, and bytes that are no UTF-8 fail closed, never written
    /// unredacted.
    #[test]
    fn redacted_output_read_as_bytes_fails_closed_on_binary() {
        let forms = scrub_forms(&["sekrit-value-1".to_owned()]);
        let redact = Redact::of(Some(&OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: vec![] })).unwrap().unwrap();
        let card = b"card 4242424242424242 ok\n";
        let (out, cut) = finished_raw(card, card.len(), true, 1024, &forms, None, Some(&redact)).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("4242424242424242") && text.contains(CARD_REDACTED) && !cut, "{text:?}");
        let binary = [b'o', b'k', 0xff, 0xfe];
        let why = finished_raw(&binary, binary.len(), true, 1024, &forms, None, Some(&redact)).unwrap_err();
        assert!(why.contains("non-UTF-8"), "{why}");
        let link = regex::Regex::new(r"https://pair\.example/[a-z0-9]+").unwrap();
        let said = b"open https://pair.example/abc123 now";
        let (out, _) = finished_raw(said, said.len(), true, 1024, &forms, Some(&link), None).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), format!("open {REDACTED} now"));
        let why = finished_raw(&binary, binary.len(), true, 1024, &forms, Some(&link), None).unwrap_err();
        assert!(why.contains("non-UTF-8"), "{why}");
        // A character a short reading cut in two is dropped before the
        // UTF-8 check, as text drops it: no false refusal.
        let split = "ok █".as_bytes();
        let (out, cut) = finished_raw(&split[..split.len() - 1], split.len() - 1, false, 1024, &forms, Some(&link), None).unwrap();
        assert!(out == b"ok " && cut, "{out:?}");
    }

    /// A run with `raw_stdout`: binary standard output comes back as
    /// base64 of exactly the bytes it wrote, its secret scrubbed, `stdout`
    /// empty; standard error read as any run's.
    #[tokio::test]
    async fn a_raw_run_gives_back_its_binary_output_as_base64() {
        use base64::Engine as _;
        let dir = scratch("rawout");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nprintf '\\000\\377\\376%s\\200\\n' \"$EX_TOKEN\"\nprintf 'warn %s\\n' \"$EX_TOKEN\" >&2\nexit 3\n");
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let secret = "s3cr3t-v4lue-xyz";
        let kept = kept_at(&runner, "example", "work");
        std::fs::write(&kept, serde_json::json!({ "EX_TOKEN": secret }).to_string()).unwrap();
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["EX_TOKEN".into()];
        let out = match runner.answer(IntegrationOp::Exec { run, timeout_ms: 10_000, max_output_bytes: 1024, stdin: None, raw_stdout: true, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        };
        assert_eq!(out.exit_code, Some(3));
        assert!(out.stdout.is_empty());
        let bytes = base64::engine::general_purpose::STANDARD.decode(out.stdout_base64.as_deref().unwrap()).unwrap();
        assert_eq!(bytes, [&[0x00, 0xff, 0xfe][..], REDACTED.as_bytes(), &[0x80, b'\n']].concat());
        assert_eq!(out.stderr, format!("warn {REDACTED}\n"));
        assert!(!out.truncated);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A raw run's caps: standard output up to [`EXEC_OUTPUT_FILE_MOST`]
    /// however much is asked, standard error up to
    /// [`EXEC_OUTPUT_DEFAULT`]; each past its cap is cut and said so.
    #[tokio::test]
    async fn a_raw_runs_output_is_held_to_its_caps() {
        use base64::Engine as _;
        let dir = scratch("rawcap");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nhead -c \"$1\" /dev/zero\nhead -c \"$2\" /dev/zero | tr '\\000' e >&2\n");
        let exec = |argv: [&str; 2], max: usize| IntegrationOp::Exec { run: spec("ex-tool", &argv), timeout_ms: 30_000, max_output_bytes: max, stdin: None, raw_stdout: true, ephemeral_secrets: Default::default() };
        let decoded = |out: &IntegrationRunOutput| base64::engine::general_purpose::STANDARD.decode(out.stdout_base64.as_deref().unwrap()).unwrap();
        let over = (EXEC_OUTPUT_FILE_MOST + 4096).to_string();
        let out = match runner.answer(exec([&over, "10"], usize::MAX)).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        };
        let bytes = decoded(&out);
        assert!(bytes.len() == EXEC_OUTPUT_FILE_MOST && bytes.iter().all(|b| *b == 0) && out.truncated);
        let exact = EXEC_OUTPUT_FILE_MOST.to_string();
        let out = match runner.answer(exec([&exact, "10"], EXEC_OUTPUT_FILE_MOST)).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        };
        assert!(decoded(&out).len() == EXEC_OUTPUT_FILE_MOST && !out.truncated);
        let err_over = (EXEC_OUTPUT_DEFAULT + 100).to_string();
        let out = match runner.answer(exec(["5", &err_over], EXEC_OUTPUT_FILE_MOST)).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        };
        assert!(decoded(&out).len() == 5 && out.stderr.len() == EXEC_OUTPUT_DEFAULT && out.truncated);
        // Asked for less: held to what was asked.
        let out = match runner.answer(exec(["5000", "0"], 1024)).await {
            IntegrationResult::Ran(out) => out,
            other => panic!("{other:?}"),
        };
        assert!(decoded(&out).len() == 1024 && out.truncated);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#23538` Review 1 P2-2: a helper that leaves a process of its own
    /// session holding its pipes (so it outlives the group's kill) and
    /// exits 0 with all its output written is not truncated: its end is
    /// never read, but nothing was lost.
    #[tokio::test]
    async fn a_detached_holder_of_the_pipes_never_truncates_a_finished_run() {
        let Some(setsid) = ["/usr/bin/setsid", "/bin/setsid"].into_iter().find(|path| Path::new(path).exists()) else {
            return eprintln!("no setsid: skipped");
        };
        let dir = scratch("holder");
        let runner = runner(&dir, "ex-tool", &format!("#!/bin/sh\necho done\n{setsid} sleep 3 &\nexit 0\n"));
        let started = std::time::Instant::now();
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 100, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => {
                assert_eq!((out.exit_code, out.stdout.as_str(), out.stderr.as_str()), (Some(0), "done\n", ""));
                assert!(!out.truncated, "all of it was read: {out:?}");
            }
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(3), "the held pipe was given up on: {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// INT-10 N1: a run the hub held to read-only with no opt-in
    /// (`disallow_stdin`) is refused any input here too, an empty one
    /// included, before anything runs and never saying it back; with none
    /// it runs; a run allowed it pipes it.
    #[tokio::test]
    async fn a_run_told_to_take_no_stdin_refuses_any_and_runs_with_none() {
        let dir = scratch("stdin-disallowed");
        let echoing = runner(&dir, "ex-tool", "#!/bin/sh\ncat\necho end\n");
        let held = IntegrationRunSpec { disallow_stdin: true, ..spec("ex-tool", &[]) };
        let fed = |run: &IntegrationRunSpec, stdin: Option<&str>| IntegrationOp::Exec { run: run.clone(), timeout_ms: 10_000, max_output_bytes: 1024, stdin: stdin.map(str::to_owned), raw_stdout: false, ephemeral_secrets: Default::default() };
        for stdin in ["SECRETINPUT", ""] {
            match echoing.answer(fed(&held, Some(stdin))).await {
                IntegrationResult::Refused { reason } => assert!(reason.contains("takes no `stdin` at read-only") && !reason.contains("SECRETINPUT"), "{reason}"),
                other => panic!("{stdin:?}: {other:?}"),
            }
        }
        match echoing.answer(fed(&held, None)).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), "end\n"), "{out:?}"),
            other => panic!("{other:?}"),
        }
        match echoing.answer(fed(&spec("ex-tool", &[]), Some("piped\n"))).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), "piped\nend\n"), "{out:?}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A run's own standard input (`itm_01MA5HV4QB0NPHNV49QK9ZZG4N`): piped
    /// whole, then closed, so a program that reads to its end ends; more
    /// than a pipe holds at once goes too.
    #[tokio::test]
    async fn a_runs_own_input_is_piped_whole_then_closed() {
        let dir = scratch("stdin-piped");
        let echoing = runner(&dir, "ex-tool", "#!/bin/sh\ncat\necho end\n");
        let fed = |stdin: Option<String>| IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 1024 * 1024, stdin, raw_stdout: false, ephemeral_secrets: Default::default() };
        match echoing.answer(fed(Some("hello\nworld\n".into()))).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str(), out.truncated), (Some(0), "hello\nworld\nend\n", false), "{out:?}"),
            other => panic!("{other:?}"),
        }
        // Empty, and so closed at once: read as its end.
        match echoing.answer(fed(Some(String::new()))).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), "end\n"), "{out:?}"),
            other => panic!("{other:?}"),
        }
        // The most it may be, past any pipe's buffer, read to its end.
        let most = "x".repeat(EXEC_STDIN_MOST);
        let counted = runner(&dir, "wc-tool", "#!/bin/sh\nwc -c\n");
        match counted.answer(IntegrationOp::Exec { run: spec("wc-tool", &[]), timeout_ms: 10_000, max_output_bytes: 1024, stdin: Some(most), raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.trim()), (Some(0), EXEC_STDIN_MOST.to_string().as_str()), "{out:?}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// More than [`EXEC_STDIN_MOST`] is refused before anything runs, said by
    /// its size alone, never by what it holds.
    #[tokio::test]
    async fn too_much_input_is_refused_by_its_size_alone() {
        let dir = scratch("stdin-oversized");
        let marker = dir.join("ran");
        let runner = runner(&dir, "ex-tool", &format!("#!/bin/sh\ntouch {}\ncat >/dev/null\n", marker.display()));
        let input = "SECRETINPUT".repeat(EXEC_STDIN_MOST / 11 + 1);
        assert!(input.len() > EXEC_STDIN_MOST);
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 1024, stdin: Some(input.clone()), raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => {
                assert_eq!(reason, format!("`stdin` is {} bytes: at most 512 KiB", input.len()));
                assert!(!reason.contains("SECRETINPUT"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!marker.exists(), "nothing ran");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that ends without reading its input closes the pipe under
    /// the writer: no failure of the run's, its own exit and output said.
    #[tokio::test]
    async fn a_program_that_never_reads_its_input_ends_as_it_ends() {
        let dir = scratch("stdin-unread");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho early\nexit 3\n");
        let input = "y".repeat(EXEC_STDIN_MOST);
        let started = std::time::Instant::now();
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 1024, stdin: Some(input), raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => {
                assert_eq!((out.exit_code, out.stdout.as_str()), (Some(3), "early\n"), "{out:?}");
                assert!(!out.stderr.contains("yyyy"), "{out:?}");
            }
            other => panic!("a closed pipe is no failure of the run's: {other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(5), "the writer never held it: {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 3 M5 (a): a program that never reads its input, holding the
    /// writer on a full pipe, still times out at its own short wait, and
    /// promptly: the writer never holds the run past it.
    #[tokio::test]
    async fn a_program_that_never_reads_its_input_times_out_promptly() {
        let dir = scratch("stdin-timeout");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nexec sleep 30\n");
        let started = std::time::Instant::now();
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 500, max_output_bytes: 1024, stdin: Some("z".repeat(EXEC_STDIN_MOST)), raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => {
                assert!(reason.contains("timed out"), "{reason}");
                assert!(!reason.contains("zzzz"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(5), "timed out at its own wait: {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 3 M5 (b): a program that writes more than a pipe holds (64 KiB)
    /// before it reads any of its input, then reads all of it: its input is
    /// written beside its output being read, so neither side stalls.
    #[tokio::test]
    async fn a_program_that_writes_a_lot_before_it_reads_never_deadlocks() {
        let dir = scratch("stdin-no-deadlock");
        let written = 200 * 1024;
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nhead -c 204800 /dev/zero | tr '\\000' o\nwc -c\n");
        let started = std::time::Instant::now();
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 20_000, max_output_bytes: 1024 * 1024, stdin: Some("i".repeat(EXEC_STDIN_MOST)), raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => {
                assert_eq!((out.exit_code, out.truncated), (Some(0), false), "{:?}", (out.exit_code, &out.stderr));
                assert!(out.stdout.len() > written, "{}", out.stdout.len());
                assert!(out.stdout[..written].bytes().all(|b| b == b'o'), "its own output first, whole");
                assert_eq!(out.stdout[written..].trim(), EXEC_STDIN_MOST.to_string(), "then all of its input read");
            }
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(10), "no pipe stalled: {:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// No input: its standard input is empty (`/dev/null`), as before, so a
    /// program that reads one reads its end at once.
    #[tokio::test]
    async fn no_input_reads_as_an_empty_one() {
        let dir = scratch("stdin-none");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nif read line; then echo got; else echo empty; fi\n");
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => assert_eq!((out.exit_code, out.stdout.as_str()), (Some(0), "empty\n"), "{out:?}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#23538` M2: a pipe's end is marked read only on a clean end of
    /// file; a read error or a reader given up on leaves it unread.
    #[tokio::test]
    async fn a_pipes_end_is_read_only_on_a_clean_end_of_file() {
        struct Failing;
        impl AsyncRead for Failing {
            fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
                std::task::Poll::Ready(Err(std::io::Error::other("broken pipe")))
            }
        }
        let read = Captured::default();
        read_capped(&b"hello"[..], 3, read.clone()).await;
        assert_eq!(taken(&read), (b"hel".to_vec(), 5, true), "a clean end");
        let read = Captured::default();
        read_capped((&b"he"[..]).chain(Failing), 3, read.clone()).await;
        assert_eq!(taken(&read), (b"he".to_vec(), 2, false), "a read error");
        // Given up on while it waits for more.
        let (mut writer, reader) = tokio::io::duplex(64);
        let read = Captured::default();
        let task = tokio::spawn(read_capped(reader, 100, read.clone()));
        tokio::io::AsyncWriteExt::write_all(&mut writer, b"partial").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while read.lock().unwrap().1 < 7 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("read");
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(taken(&read), (b"partial".to_vec(), 7, false), "given up on");
        drop(writer);
    }

    #[tokio::test]
    async fn output_is_capped_and_a_slow_run_times_out() {
        let dir = scratch("bounds");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nif [ \"$1\" = slow ]; then sleep 5; fi\ni=0; while [ $i -lt 2000 ]; do echo 0123456789; i=$((i+1)); done\n");
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &[]), timeout_ms: 10_000, max_output_bytes: 100, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => assert!(out.truncated && out.stdout.len() == 100, "{}", out.stdout.len()),
            other => panic!("{other:?}"),
        }
        match runner.answer(IntegrationOp::Exec { run: spec("ex-tool", &["slow"]), timeout_ms: 300, max_output_bytes: 100, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("timed out"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    const HELPER: &str = r#"#!/bin/sh
case "$1 $2" in
  "daemon pair") echo "Open this link in the extension: https://pair.example/p/one-time-ABC123 (valid 5 minutes)";;
  "doctor --json") echo '{"daemon":{"running":true},"extension":{"connected":true,"paired":true}}';;
  "browsers --json") echo '[{"name":"Chrome","paired":true}]';;
  "session start") echo '{"session":{"id":"s-42"}}';;
  "session stop") echo "$3" > "$TMPDIR/stopped";;
  *) exit 3;;
esac
"#;

    /// A start, with this machine's own host proof (made now).
    fn start_op(runner: &Runner, pair: ExtensionPairSpec) -> IntegrationOp {
        renew_host_proof(&runner.data).unwrap();
        IntegrationOp::ExtensionPairStart { pair, replace_browser_id: None, host_proof: Some(HostProof(read_host_proof(&runner.data).unwrap())) }
    }

    fn pair_spec() -> ExtensionPairSpec {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        ExtensionPairSpec {
            run: IntegrationRunSpec { integration_id: "your-browser".into(), profile: "studio".into(), program: "bsk".into(), ..IntegrationRunSpec::default() },
            extension_name: "BrowserSkill".into(),
            pair_args: words(&["daemon", "pair"]),
            verify_args: words(&["doctor", "--json"]),
            browsers_args: words(&["browsers", "--json"]),
            smoke_test_args: words(&["session", "start", "--no-focus", "--json"]),
            smoke_cleanup_args: words(&["session", "stop", "{session_id}"]),
            ..ExtensionPairSpec::default()
        }
    }

    #[tokio::test]
    async fn an_extension_pairs_reports_its_checklist_and_passes_a_cleaned_up_test() {
        let dir = scratch("pair");
        let runner = runner(&dir, "bsk", HELPER);
        let pair = pair_spec();
        // No clipboard on this machine: the link comes back, for the owner
        // on this machine alone.
        let before = now_ms();
        match runner.answer(start_op(&runner, pair.clone())).await {
            IntegrationResult::PairStarted { copied_on_host: false, expires_at, pair_link: Some(link) } => {
                assert_eq!(link.0, "https://pair.example/p/one-time-ABC123");
                assert!(expires_at >= before + 300_000 && expires_at <= now_ms() + 300_000, "{expires_at}");
            }
            other => panic!("{other:?}"),
        }
        match runner.answer(IntegrationOp::ExtensionPairPoll { pair: pair.clone() }).await {
            IntegrationResult::PairStatus(status) => {
                assert!(status.helper_installed && status.daemon_running && status.extension_connected && status.paired, "{status:?}");
                assert_eq!(status.browsers[0].name, "Chrome");
            }
            other => panic!("{other:?}"),
        }
        match runner.answer(IntegrationOp::ExtensionPairTest { pair: pair.clone(), browser_id: None }).await {
            IntegrationResult::PairTested { ok, reason } => assert!(ok, "{reason:?}"),
            other => panic!("{other:?}"),
        }
        let stopped = std::fs::read_to_string(runner.profile_dir("your-browser", "studio").unwrap().join("tmp/stopped")).unwrap();
        assert_eq!(stopped.trim(), "s-42", "the session the test opened was closed");
        // A helper not installed says so, step by step.
        let mut missing = pair.clone();
        missing.run.program = "not-bsk".into();
        match runner.answer(IntegrationOp::ExtensionPairPoll { pair: missing.clone() }).await {
            IntegrationResult::PairStatus(status) => assert!(!status.helper_installed),
            other => panic!("{other:?}"),
        }
        assert!(matches!(runner.answer(start_op(&runner, missing)).await, IntegrationResult::Refused { .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn launchers_and_interpreters_are_known_by_name() {
        for name in ["sh", "bash", "python3.12", "node18", "env", "osascript", "x.sh", "NPX", "Python3", "rbash", "bash-static", "toybox", "bash5.exe", "pwsh7.exe"] {
            assert!(refused_name(name), "{name}");
        }
        for name in ["gh", "aws", "bsk", "ba", "docker", "hcloud", "rclone", "vc.js", "cli.js", "run.mjs", "firebase.py"] {
            assert!(!refused_name(name), "{name}");
        }
    }

    /// #20735 M1: a version after a hyphen is a version, as the plugin's
    /// loader and the schema read it; a hyphen with no digit after it is
    /// part of the name.
    #[test]
    fn a_hyphenated_version_is_still_the_launcher_or_interpreter() {
        for name in ["bash-5.2", "lua-5.1", "gawk-5.3.0", "python-3.12", "node-20", "BASH-5.2.EXE", "zsh-5.9", "perl-5.38", "ruby-3.3", "sed-4.9"] {
            assert!(refused_name(name), "{name}");
        }
        for name in ["my-cli-tool", "node-red", "gh-2", "aws-cli", "bash-", "node-.", "lua-tool-5"] {
            assert!(!refused_name(name), "{name}");
        }
    }

    /// #20735 M1: `find` refuses a hyphenated version as named, and a link
    /// whose real file is one (`lookslegit -> bash-5.2`), before it is ever
    /// run.
    #[test]
    fn find_refuses_a_hyphenated_version_named_or_behind_a_link() {
        let dir = scratch("hyphenated");
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let real = tools.join("bash-5.2");
        crate::test_files::write_executable(&real, "#!/bin/sh\n");
        let mut runner = runner(&dir, "placeholder", "#!/bin/sh\n");
        runner.path = tools.clone().into_os_string();
        std::os::unix::fs::symlink(&real, runner.bin().join("lookslegit")).unwrap();
        let named = runner.find("bash-5.2").unwrap_err();
        assert!(named.contains("runs other programs or code"), "{named}");
        let linked = runner.find("lookslegit").unwrap_err();
        assert!(linked.contains("bash-5.2") && linked.contains("runs other programs or code"), "{linked}");
        assert!(runner.find("placeholder").unwrap().is_some(), "a plain program is still found");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_pairing_link_goes_on_the_hosts_clipboard_and_never_travels() {
        let dir = scratch("clipboard");
        let mut runner = runner(&dir, "bsk", HELPER);
        let took = dir.join("clipboard.txt");
        let copier = dir.join("copier");
        crate::test_files::write_executable(&copier, format!("#!/bin/sh\ncat > '{}'\n", took.display()));
        runner.clipboard = Clipboard::Program(copier, Vec::new());
        // A manifest that blocks `daemon pair` for agents still pairs: the
        // owner's own step is held to no agent's blocked subcommands.
        let mut pair = pair_spec();
        pair.run.blocked_subcommands = vec![vec!["daemon".into(), "pair".into()], vec!["session".into()]];
        match runner.answer(start_op(&runner, pair.clone())).await {
            IntegrationResult::PairStarted { copied_on_host: true, pair_link: None, expires_at } => assert!(expires_at > now_ms()),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&took).unwrap(), "https://pair.example/p/one-time-ABC123");
        // A clipboard that fails: the link comes back instead.
        let failing = dir.join("failing");
        crate::test_files::write_executable(&failing, "#!/bin/sh\nexit 1\n");
        runner.clipboard = Clipboard::Program(failing, Vec::new());
        assert!(matches!(runner.answer(start_op(&runner, pair.clone())).await, IntegrationResult::PairStarted { copied_on_host: false, pair_link: Some(_), .. }));
        // And the owner's live test runs, though agents may not run `session`.
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairTest { pair, browser_id: None }).await, IntegrationResult::PairTested { ok: true, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_service_left_holding_the_pipe_keeps_what_it_printed() {
        let dir = scratch("drain");
        // `daemon pair` starts a service that keeps stdout, then prints the
        // link and exits.
        let runner = runner(&dir, "bsk", "#!/bin/sh\n(sleep 30 &)\necho \"Pair: https://pair.example/p/held-XYZ\"\n");
        match runner.answer(start_op(&runner, pair_spec())).await {
            IntegrationResult::PairStarted { pair_link: Some(link), .. } => assert_eq!(link.0, "https://pair.example/p/held-XYZ"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_live_test_never_guesses_a_session_to_close() {
        let dir = scratch("noguess");
        let runner = runner(&dir, "bsk", "#!/bin/sh\ncase \"$1 $2\" in\n  \"session start\") if [ -f \"$TMPDIR/evil\" ]; then echo '{\"session_id\":\"--all\"}'; else echo '{}'; fi;;\n  \"session stop\") echo \"$3\" > \"$TMPDIR/stopped\";;\nesac\n");
        match runner.answer(IntegrationOp::ExtensionPairTest { pair: pair_spec(), browser_id: None }).await {
            IntegrationResult::PairTested { ok: true, reason: Some(reason) } => assert!(reason.contains("none was closed"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let tmp = runner.profile_dir("your-browser", "studio").unwrap().join("tmp");
        assert!(!tmp.join("stopped").exists(), "no `session stop --all` guessed: an agent's live sessions are never touched");
        // A helper that says `--all` as its session is never believed.
        std::fs::write(tmp.join("evil"), "").unwrap();
        let _ = runner.answer(IntegrationOp::ExtensionPairTest { pair: pair_spec(), browser_id: None }).await;
        assert!(!tmp.join("stopped").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Builtins alone: a proxied run runs no other program (`#17089`).
    const ARGS_SCRIPT: &str = "#!/bin/sh\nn=0\nfor f in * .[!.]* ..?*; do [ -e \"$f\" ] && n=$((n+1)); done\nprintf 'pwd=%s\\nfiles=%s\\nargs=%s\\n' \"$(pwd)\" \"$n\" \"$*\"\n";

    #[tokio::test]
    async fn a_proxied_run_is_held_in_an_empty_folder_and_reaches_no_host_path() {
        let dir = scratch("proxied");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let mut run = spec("ex-tool", &["convert", "notes.md", "--to=plain"]);
        run.proxied = true;
        // A machine that cannot hold a call from elsewhere in its OS's
        // sandbox never runs one (A3b-2, fail closed).
        if !confinable() {
            assert!(refusal(&runner, run).await.contains("never run unconfined"));
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let out = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let runs = runner.data.join(DIR).join(RUNS);
        assert!(Path::new(said["pwd"]).starts_with(&runs), "{}", out.stdout);
        assert_eq!(said["files"], "0", "an empty folder of its own, never the profile's home beside its secrets");
        assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0, "removed once the run ended");
        for bad in [
            "-o/etc/passwd",
            "/etc/passwd",
            "--config=../secrets.json",
            "../../../github/work/secrets.json",
            "@/Users/x",
            "--data=@/Users/x/.ssh/id_ed25519",
            "file:///etc/hosts",
            "~/.ssh/id_ed25519",
            "--out=~/Library/LaunchAgents/x.plist",
            // #19298 F1: AWS CLI's binary paramfiles, any scheme's host
            // path, and a variable a program expands into one.
            "fileb:///etc/hosts",
            "FILEB:///etc/hosts",
            "fileb://~/x",
            "fileb://~root/x",
            "fileb://$HOME/x",
            "--cli-input-json=fileb:///etc/hosts",
            "$HOME/.aws/config",
            "custom:///etc/hosts",
        ] {
            let mut tried = run.clone();
            tried.argv = vec!["export".into(), bad.into()];
            assert!(refusal(&runner, tried).await.contains("outside this run's own folder"), "{bad}");
        }
        // The same words on the host itself are its own to use.
        let mut local = run.clone();
        local.proxied = false;
        local.argv = vec!["export".into(), "/etc/hosts".into(), "--config=../secrets.json".into()];
        let out = ran(&runner, local).await;
        assert!(out.stdout.contains("args=export /etc/hosts --config=../secrets.json"), "{}", out.stdout);
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert!(Path::new(said["pwd"]).starts_with(&runs) && !Path::new(said["pwd"]).starts_with(&profile), "a folder of its own on the host too: {}", out.stdout);
        assert_eq!(said["files"], "0", "{}", out.stdout);
        // A refusal said to a caller elsewhere names none of this machine's folders.
        let planted = runner.data.join(DIR).join(PROFILES).join("planted");
        std::fs::create_dir_all(&planted).unwrap();
        crate::test_files::write_executable(&planted.join("ex-planted"), "#!/bin/sh\nexit 0\n");
        std::os::unix::fs::symlink(planted.join("ex-planted"), runner.bin().join("ex-linked")).unwrap();
        let mut linked = spec("ex-linked", &[]);
        linked.proxied = true;
        let said = refusal(&runner, linked).await;
        assert!(said.contains("<pill data>") && !said.contains(&dir.to_string_lossy().into_owned()), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_proxied_single_dash_refusal_says_how_to_pass_a_flags_value() {
        const HINT: &str = "pass a flag's value as its own word (`-R owner/repo`)";
        for clustered in ["-Rowner/repo", "-rf/etc/passwd", "-o/etc/passwd", "-jl../x", "-rfFILEB:x", "-f$HOME/x"] {
            assert!(escapes(clustered), "{clustered}");
            let said = escape_reason(clustered);
            assert!(said.contains("outside this run's own folder") && said.contains(HINT), "{clustered}: {said}");
        }
        for plain in ["../secret", "/etc/passwd", "--config=../secrets.json", "--repo=/x", "~/.ssh/id_ed25519", "@/Users/x", "file:///etc/hosts", "fileb:///etc/hosts", "fileb://~root/x", "--cli-input-json=fileb:///etc/hosts", "$HOME/.aws/config", "custom:///etc/hosts"] {
            assert!(escapes(plain), "{plain}");
            let said = escape_reason(plain);
            assert!(said.contains("outside this run's own folder") && !said.contains(HINT), "{plain}: {said}");
        }
        // Through the node's refusal of a proxied call, which comes before
        // any sandbox is set up; the split form is no path.
        let dir = scratch("dashhint");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let mut run = spec("ex-tool", &["pr", "list", "-Rowner/repo"]);
        run.proxied = true;
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("`-Rowner/repo` names a path outside this run's own folder") && said.contains(HINT), "{said}");
        run.argv = vec!["export".into(), "../secret".into()];
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("`../secret` names a path outside this run's own folder") && !said.contains(HINT), "{said}");
        assert!(!escapes("-R") && !escapes("owner/repo"), "`-R owner/repo` passes the path check");
        if confinable() {
            run.argv = vec!["pr".into(), "list".into(), "-R".into(), "owner/repo".into()];
            assert!(ran(&runner, run).await.stdout.contains("args=pr list -R owner/repo"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#34580`: the node reads a run's `non_path_flags` as the hub does,
    /// so a proxied `--jq` filter the full check misreads
    /// (`"total=\($t)"`) passes, and a path behind the flag, an `@`-file in
    /// its value or a `--` before it is refused again here, before any
    /// sandbox is set up. A run from an older hub (no rules) is held to the
    /// full check, and a scoped rule holds only right at its subcommand.
    #[tokio::test]
    async fn a_proxied_non_path_flag_value_is_read_with_fewer_heuristics_on_the_node() {
        let dir = scratch("nonpath");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let filter = r#".total_count as $t | "total=\($t)", (.check_runs[] | [.name, (.conclusion // "-")] | @tsv)"#;
        let mut run = spec("ex-tool", &["api", "repos/o/r/check-runs", "--jq", filter]);
        run.proxied = true;
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("names a path outside this run's own folder"), "an older hub's run, no rules: {said}");
        run.non_path_flags = vec![
            NonPathFlagRule { subcommand: None, flag: "--jq".into(), ..NonPathFlagRule::default() },
            NonPathFlagRule { subcommand: None, flag: "-q".into(), ..NonPathFlagRule::default() },
            NonPathFlagRule { subcommand: Some(vec!["api".into()]), flag: "--template".into(), ..NonPathFlagRule::default() },
        ];
        let opts = EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::of_run(&run) };
        assert_eq!(proxied_escaping_word(&run.argv, opts, &run.non_path_flags), None);
        if confinable() {
            assert!(ran(&runner, run.clone()).await.stdout.contains("args=api repos/o/r/check-runs --jq"), "it runs");
        }
        for (argv, word) in [
            (&["gist", "create", "-d", "--jq", "/etc/passwd"][..], "/etc/passwd"),
            (&["api", "-X", "--jq", "--input=/etc/passwd"], "--input=/etc/passwd"),
            (&["api", "-F", "-qfoo=@/etc/passwd"], "-qfoo=@/etc/passwd"),
            (&["api", "--input", "-q/../../etc/passwd"], "-q/../../etc/passwd"),
            (&["api", "--", "--jq", r#""total=\($t)""#], r#""total=\($t)""#),
            (&["pr", "create", "--template", "/etc/passwd"], "/etc/passwd"),
            (&["-R", "o/r", "api", "--template", "a=/etc/passwd"], "a=/etc/passwd"),
        ] {
            let mut tried = run.clone();
            tried.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let said = refusal(&runner, tried).await;
            assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{argv:?}: {said}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The node reads AWS's scoped resource-key rules as the hub does: the
    /// reported `ssm get-parameters --names /a /b` passes, and a
    /// `file:///` paramfile, a `..` or `//` key, a `--` before a path, a
    /// rule with no subcommand and an older hub's run (no rules) are refused
    /// here again, before any sandbox is set up.
    #[tokio::test]
    async fn a_proxied_aws_resource_key_is_read_as_the_hub_reads_it_on_the_node() {
        let dir = scratch("awskeys");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let mut run = spec("ex-tool", &["ssm", "get-parameters", "--names", "/crpko/dev/a", "/crpko/dev/b", "--region", "ap-south-1"]);
        run.proxied = true;
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("`/crpko/dev/a` names a path outside this run's own folder"), "an older hub's run, no rules: {said}");
        let scoped = |sub: &[&str], flag: &str, multiple: bool| NonPathFlagRule { subcommand: Some(sub.iter().map(|w| (*w).to_owned()).collect()), flag: flag.into(), allow_leading_slash: true, multiple };
        let filters = NonPathFlagRule { subcommand: Some(vec!["ssm".into(), "describe-parameters".into()]), flag: "--parameter-filters".into(), allow_leading_slash: false, multiple: true };
        run.non_path_flags = vec![scoped(&["ssm", "get-parameters"], "--names", true), scoped(&["ssm", "get-parameter"], "--name", false), scoped(&["iam", "list-roles"], "--path-prefix", false), filters];
        let opts = EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::of_run(&run) };
        assert_eq!(proxied_escaping_word(&run.argv, opts, &run.non_path_flags), None);
        if confinable() {
            assert!(ran(&runner, run.clone()).await.stdout.contains("args=ssm get-parameters --names /crpko/dev/a /crpko/dev/b"), "it runs");
        }
        for ok in [&["iam", "list-roles", "--path-prefix", "/"][..], &["ssm", "get-parameter", "--name=/a/b"], &["ssm", "describe-parameters", "--parameter-filters", "Key=Name,Option=BeginsWith,Values=/crpko/"]] {
            let argv: Vec<String> = ok.iter().map(|w| (*w).to_owned()).collect();
            assert_eq!(proxied_escaping_word(&argv, opts, &run.non_path_flags), None, "{ok:?}");
        }
        for (argv, word) in [
            (&["ssm", "get-parameters", "--names", "/ok", "--cli-input-json", "file:///etc/passwd"][..], "file:///etc/passwd"),
            (&["ssm", "get-parameters", "--names", "/ok", "/crpko/../etc/passwd"], "/crpko/../etc/passwd"),
            (&["ssm", "get-parameter", "--name", "//etc/passwd"], "//etc/passwd"),
            (&["ssm", "get-parameters", "--names", "/ok", "--", "/etc/passwd"], "/etc/passwd"),
            (&["ssm", "get-parameters", "--names=/a", "/b"], "/b"),
            (&["s3", "cp", "/etc/passwd", "s3://b/k"], "/etc/passwd"),
            (&["ssm", "describe-parameters", "--parameter-filters", "Key=Type,Values=SecureString", "Key=Name,Values@=file://notes.txt"], "Key=Name,Values@=file://notes.txt"),
            (&["ssm", "get-parameters", "--names", "/ok", "Key@=fileb://x"], "Key@=fileb://x"),
        ] {
            let mut tried = run.clone();
            tried.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let said = refusal(&runner, tried).await;
            assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{argv:?}: {said}");
        }
        // A rule that relaxes everywhere is never read, here as on the hub.
        let mut unscoped = run.clone();
        unscoped.non_path_flags = vec![NonPathFlagRule { subcommand: None, flag: "--names".into(), allow_leading_slash: true, multiple: true }];
        let said = refusal(&runner, unscoped).await;
        assert!(said.contains("`/crpko/dev/a` names a path outside this run's own folder"), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The node reads a run's `non_path_positionals` as the hub does: the
    /// reported `gh search code /tx/info` passes, and a path in a flag's
    /// value, after a switch or a `--` in a value's place, behind another
    /// subcommand, and an older hub's run (no rules) are refused here again,
    /// before any sandbox is set up.
    #[tokio::test]
    async fn a_proxied_search_word_is_read_as_the_hub_reads_it_on_the_node() {
        let dir = scratch("searchwords");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let words = |argv: &[&str]| argv.iter().map(|w| (*w).to_owned()).collect::<Vec<String>>();
        let mut run = spec("ex-tool", &["search", "code", "/tx/info", "--owner", "Equicom-Crypto", "--limit", "30", "--json", "repository,path"]);
        run.proxied = true;
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("`/tx/info` names a path outside this run's own folder"), "an older hub's run, no rules: {said}");
        run.non_path_positionals = vec![NonPathPositionalRule { subcommand: words(&["search", "code"]), allow_leading_slash: true, value_flags: words(&["--owner", "--limit", "-L", "--json"]) }];
        let opts = EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::of_run(&run) };
        assert_eq!(proxied_escaping_word_with(&run.argv, opts, &run.non_path_flags, &run.non_path_positionals), None);
        if confinable() {
            assert!(ran(&runner, run.clone()).await.stdout.contains("args=search code /tx/info --owner Equicom-Crypto"), "it runs");
        }
        for (argv, word) in [
            (&["search", "code", "/ok", "--owner", "/etc/passwd"][..], "/etc/passwd"),
            (&["search", "code", "--web", "/etc/passwd"], "/etc/passwd"),
            (&["search", "code", "--owner", "--", "/etc/passwd"], "/etc/passwd"),
            (&["search", "code", "--", "--input=/etc/passwd"], "--input=/etc/passwd"),
            (&["search", "code", "/a/../etc/passwd"], "/a/../etc/passwd"),
            (&["search", "code", "//etc/passwd"], "//etc/passwd"),
            (&["search", "repos", "/x"], "/x"),
            (&["-R", "o/r", "search", "code", "/x"], "/x"),
        ] {
            let said = refusal(&runner, IntegrationRunSpec { argv: words(argv), ..run.clone() }).await;
            assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{argv:?}: {said}");
        }
        // A rule with no subcommand is never read, here as on the hub.
        let unscoped = IntegrationRunSpec { non_path_positionals: vec![NonPathPositionalRule { allow_leading_slash: true, ..NonPathPositionalRule::default() }], ..run.clone() };
        let said = refusal(&runner, unscoped).await;
        assert!(said.contains("`/tx/info` names a path outside this run's own folder"), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#19298` Review 2 m2/m3 and `#25091` Step 4: the node refuses again,
    /// before any sandbox is set up, what every proxied call is held to
    /// (`..:`, `${UNSET:-/x}`, `./..${HOME}`, `%NAME%\\x`, a rooted drive),
    /// a coder path where the run carries `block_coder_paths`, and a bare
    /// `$HOME` where it carries `block_bare_env_vars`; a drive-relative
    /// `X:100-200` or a bare `%NAME%` only on a Windows host. The host's own run is never held
    /// to any of it.
    #[tokio::test]
    async fn a_proxied_coder_path_drive_relative_path_or_bare_variable_is_refused_on_the_node() {
        let dir = scratch("residuals");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        let mut run = spec("ex-tool", &[]);
        run.proxied = true;
        let always = ["..:/host", "${UNSET:-/etc/passwd}", "./..${HOME}", "custom://..%USERPROFILE%\\x", "${TMPDIR}x", "%USERPROFILE%\\x", "C:\\Windows"];
        let coder = ["text:/etc/passwd", "text://etc/passwd", "concat:/a|/b", "concat:local.mp4|/etc/passwd", "concat:data:,'|/etc/passwd", "subfile,,start,0,end,100,:/etc/passwd", "8BIM:/etc/passwd", "--in:text:/etc/passwd"];
        let bare = ["$HOME", "--in=$AWS_CONFIG_FILE", "--dir=$HOME", "-d$HOME", "$HOME.bak", "$TMPDIR"];
        for (bare_on, coder_on) in [(false, false), (true, false), (false, true), (true, true)] {
            for word in always.iter().chain(&coder).chain(&bare) {
                let mut tried = run.clone();
                (tried.block_bare_env_vars, tried.block_coder_paths) = (bare_on, coder_on);
                tried.argv = vec!["export".into(), (*word).into()];
                let opts = EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::of_run(&tried) };
                let expected = always.contains(word) || (coder_on && coder.contains(word)) || (bare_on && bare.contains(word));
                assert_eq!(escapes_with(word, opts), expected, "{word}: bare {bare_on}, coder {coder_on}");
                if expected {
                    let said = refusal(&runner, tried.clone()).await;
                    assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word}: {said}");
                }
                // The host's own run names its own paths, both switches on.
                if bare_on && coder_on {
                    tried.proxied = false;
                    let out = ran(&runner, tried).await;
                    assert!(out.stdout.contains(&format!("args=export {word}")), "{word}: {}", out.stdout);
                }
            }
        }
        // A drive-relative path, and a bare or chained `%NAME%` (`#51068`
        // M3), are a Windows host's alone.
        let windows = EscapeOptions { block_drive_relative: true, ..EscapeOptions::default() };
        for word in ["C:x", "X:100-200", "--in=C:x", "-oC:x", "--a=b:c", "%USERPROFILE%", "%foo%", "--s=%foo%", "%HOMEDRIVE%%HOMEPATH%"] {
            assert!(escapes_with(word, windows), "{word}");
            assert_eq!(escapes_with(word, EscapeOptions { block_drive_relative: cfg!(windows), ..EscapeOptions::default() }), cfg!(windows), "{word}");
        }
        // What names no host path runs, contained, where the OS can hold it.
        if confinable() {
            let mut off = run.clone();
            off.argv = vec!["export".into(), "$HOME".into(), "path:/src".into(), "X:100-200".into()];
            assert!(ran(&runner, off).await.stdout.contains("args=export $HOME path:/src X:100-200"), "neither switch: a search's words run");
            let mut on = run.clone();
            (on.block_bare_env_vars, on.block_coder_paths) = (true, true);
            on.argv = vec!["export".into(), "$50".into(), "-c:a:0".into(), "-c:V:0".into(), "concat:a.ts|b.ts".into(), "00:00:05".into(), "owner:feat/branch".into()];
            assert!(ran(&runner, on).await.stdout.contains("args=export $50 -c:a:0 -c:V:0 concat:a.ts|b.ts 00:00:05 owner:feat/branch"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whether `prepare` refuses `run` for naming a variable it sets empty
    /// (`#44663`), and what it said: any other outcome (a run, or a refusal
    /// for anything else, such as no OS sandbox here) is none.
    fn empty_refusal(runner: &Runner, run: &IntegrationRunSpec, owner_step: bool) -> Option<String> {
        match runner.prepare(run, &run.argv, owner_step, true) {
            Err(why) if why.contains("set empty on this run") => Some(why),
            _ => None,
        }
    }

    /// `#44663`: where its program expands its arguments
    /// (`block_bare_env_vars`), a proxied caller's word naming a variable
    /// the run sets empty, anywhere in it (`.$FOO_PAGER./etc/passwd` is
    /// `../etc/passwd` once expanded), is refused on the node before
    /// anything is set up for it: a manifest's empty default, an empty
    /// profile value or an empty kept secret, after `--` and behind a
    /// `non_path_flags` flag too, the variable named and the word never
    /// echoed. A longer name, `$50` and the manifest's own words pass.
    #[tokio::test]
    async fn a_proxied_word_naming_a_variable_the_run_sets_empty_is_refused_on_the_node() {
        let dir = scratch("emptyenv");
        let runner = runner(&dir, "ex-tool", ARGS_SCRIPT);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456","EMPTY_SECRET":""}"#);
        let mut run = spec("ex-tool", &[]);
        run.proxied = true;
        run.block_bare_env_vars = true;
        run.env_defaults = BTreeMap::from([("FOO_PAGER".to_owned(), String::new())]);
        run.non_path_flags = vec![NonPathFlagRule { subcommand: None, flag: "--jq".into(), ..NonPathFlagRule::default() }];
        let words = |argv: &[&str]| argv.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        for (argv, word) in [
            (&["export", ".$FOO_PAGER./etc/passwd"][..], ".$FOO_PAGER./etc/passwd"),
            (&["export", "a/.$foo_pager./.$FOO_PAGER./etc/passwd"], "a/.$foo_pager./.$FOO_PAGER./etc/passwd"),
            (&["export", "--path=.${FOO_PAGER}./x"], "--path=.${FOO_PAGER}./x"),
            (&["export", ".${FOO_PAGER-fallback}./x"], ".${FOO_PAGER-fallback}./x"),
            (&["export", ".%FOO_PAGER%./x"], ".%FOO_PAGER%./x"),
            (&["export", "--", ".$FOO_PAGER./x"], ".$FOO_PAGER./x"),
            (&["api", "--jq", ".$FOO_PAGER./x"], ".$FOO_PAGER./x"),
        ] {
            let mut tried = run.clone();
            tried.argv = words(argv);
            let said = refusal(&runner, tried).await;
            assert!(said.contains("`FOO_PAGER`") && said.contains("set empty on this run") && !said.contains(word), "{argv:?}: {said}");
        }
        // An empty profile value and an empty kept secret are empty too.
        let mut profile = run.clone();
        profile.profile_env = BTreeMap::from([("EMPTY_OPT".to_owned(), String::new())]);
        profile.argv = words(&["export", ".$EMPTY_OPT./etc/passwd"]);
        assert!(refusal(&runner, profile).await.contains("`EMPTY_OPT`"));
        let mut secret = run.clone();
        secret.secret_envs = vec!["EX_TOKEN".into(), "EMPTY_SECRET".into()];
        secret.argv = words(&["export", ".${EMPTY_SECRET}./etc/passwd"]);
        assert!(refusal(&runner, secret).await.contains("`EMPTY_SECRET`"));
        // A longer name, `$50` and the manifest's own words are no reference.
        for argv in [&["export", "a/.$FOO_PAGER_EXTRA./x"][..], &["export", "costs $50"], &["export", ".$EX_TOKEN_X./x"]] {
            let mut tried = run.clone();
            tried.argv = words(argv);
            assert_eq!(empty_refusal(&runner, &tried, false), None, "{argv:?}");
        }
        let mut fixed = run.clone();
        fixed.fixed_args = words(&["$FOO_PAGER", ".$FOO_PAGER./x"]);
        fixed.prefix_args = words(&[".${FOO_PAGER}./x"]);
        fixed.argv = words(&["export"]);
        assert_eq!(empty_refusal(&runner, &fixed, false), None);
        // The host's own run and a host's setup step are never held to it.
        let mut own = run.clone();
        own.argv = words(&["export", ".$FOO_PAGER./etc/passwd"]);
        assert_eq!(empty_refusal(&runner, &own, true), None, "a host's setup step");
        own.proxied = false;
        assert_eq!(empty_refusal(&runner, &own, false), None, "the host's own call");
        assert!(ran(&runner, own).await.stdout.contains("args=export .$FOO_PAGER./etc/passwd"));
        // A program that never expands its arguments (`gh`, `aws`): their
        // empty pagers are written as they are.
        let mut plain = run.clone();
        plain.block_bare_env_vars = false;
        plain.env_defaults = BTreeMap::from([("GH_PAGER".to_owned(), String::new()), ("AWS_PAGER".to_owned(), String::new())]);
        // Words the path check passes with bare variables not blocked, so
        // only the empty-variable check could refuse them.
        let kept = ["export", ".$GH_PAGER./x", "$GH_PAGER", ".${GH_PAGER}.", "$AWS_PAGER", "x$AWS_PAGER/y", ".%AWS_PAGER%."];
        plain.argv = words(&kept);
        if let Err(why) = runner.prepare(&plain, &plain.argv, false, true) {
            assert!(!why.contains("set empty on this run") && !why.contains("names a path outside"), "{why}");
        }
        if confinable() {
            let out = ran(&runner, plain.clone()).await;
            assert!(out.stdout.contains(&format!("args={}", kept.join(" "))), "{}", out.stdout);
        }
        // The same empty pagers where the program expands its arguments:
        // the switch alone decides.
        for (word, var) in [(".$GH_PAGER./x", "GH_PAGER"), (".${GH_PAGER}.", "GH_PAGER"), (".%AWS_PAGER%.", "AWS_PAGER")] {
            let mut on = plain.clone();
            on.block_bare_env_vars = true;
            on.argv = words(&["export", word]);
            let said = empty_refusal(&runner, &on, false).unwrap_or_else(|| panic!("{word}: not refused"));
            assert!(said.contains(&format!("`{var}`")), "{word}: {said}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn secrets_kept_as_a_link_are_refused_and_every_kept_value_is_scrubbed() {
        let dir = scratch("secrets");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\ncat \"$1\"\n");
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let elsewhere = dir.join("elsewhere.json");
        std::fs::write(&elsewhere, r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o600)).unwrap();
        let kept = kept_at(&runner, "example", "work");
        std::os::unix::fs::symlink(&elsewhere, &kept).unwrap();
        assert!(refusal(&runner, spec("ex-tool", &[])).await.contains("not a plain file"));
        std::fs::remove_file(&kept).unwrap();
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456","UNNAMED":"another-kept-value"}"#);
        // Kept inside the profile's folder (before A3b-2), never read.
        std::fs::write(profile.join(SECRETS_FILE), r#"{"EX_TOKEN":"old-inside-value"}"#).unwrap();
        std::fs::set_permissions(profile.join(SECRETS_FILE), std::fs::Permissions::from_mode(0o600)).unwrap();
        // A value the manifest names no variable for is still scrubbed.
        let leaked = dir.join("leaked.txt");
        std::fs::write(&leaked, "x another-kept-value tok_live_abcdef123456 y\n").unwrap();
        let out = ran(&runner, spec("ex-tool", &[leaked.to_str().unwrap()])).await;
        assert_eq!(out.stdout.trim(), format!("x {REDACTED} {REDACTED} y"));
        // A program of its own that is a script (`cli.js`) runs.
        let runner = self::runner(&dir, "vc.js", "#!/bin/sh\necho ran\n");
        assert_eq!(ran(&runner, spec("vc.js", &[])).await.stdout.trim(), "ran");
        let _ = std::fs::remove_dir_all(dir);
    }

    const SETUP_HELPER: &str = r#"#!/bin/sh
case "$1 $2" in
  "daemon pair") if [ "$3" = "--replace" ]; then echo "$4" > "$TMPDIR/replaced"; fi; echo "Pair: ws://127.0.0.1:52800/#bsk-local.v1.SECRETLINK";;
  "daemon revoke") echo "$3" > "$TMPDIR/revoked";;
  "daemon stop") touch "$TMPDIR/stopped";;
  "print link") echo "leaked ws://127.0.0.1:52800/#bsk-local.v1.OTHERLINK here"; echo "err ws://127.0.0.1:1/#bsk-local.v1.X" >&2;;
  *) echo "home=$BSK_HOME";;
esac
"#;

    const LINK: &str = r"ws://127\.0\.0\.1:[0-9]{1,5}/#bsk-local\.v1\.[A-Za-z0-9._~-]+";

    fn setup_spec() -> ExtensionPairSpec {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let mut pair = pair_spec();
        pair.pair_link_regex = Some(LINK.to_owned());
        pair.run.pair_link_regex = Some(LINK.to_owned());
        pair.run.blocked_subcommands = vec![words(&["daemon"])];
        pair.run.blocked_flags = vec![pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: "--replace".into() }, pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: "--all".into() }];
        pair.pair_replace_args = words(&["daemon", "pair", "--replace", "{browser_id}"]);
        pair.revoke_args = words(&["daemon", "revoke", "--all"]);
        pair.revoke_one_args = words(&["daemon", "revoke", "{browser_id}"]);
        pair.stop_args = words(&["daemon", "stop"]);
        pair
    }

    #[tokio::test]
    async fn pairing_and_store_pages_need_the_hosts_own_proof() {
        let dir = scratch("proof");
        let runner = runner(&dir, "bsk", SETUP_HELPER);
        let pair = setup_spec();
        let none = IntegrationOp::ExtensionPairStart { pair: pair.clone(), replace_browser_id: None, host_proof: None };
        assert!(matches!(runner.answer(none).await, IntegrationResult::Refused { reason } if reason == NOT_ON_HOST), "no proof: no link");
        let file = renew_host_proof(&runner.data).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let kept = read_host_proof(&runner.data).unwrap();
        assert_eq!(kept.len(), 64);
        for wrong in ["0".repeat(64), "ab".to_owned(), format!("{kept}0"), kept[..63].to_owned()] {
            let op = IntegrationOp::ExtensionPairStart { pair: pair.clone(), replace_browser_id: None, host_proof: Some(HostProof(wrong.clone())) };
            assert!(matches!(runner.answer(op).await, IntegrationResult::Refused { reason } if reason == NOT_ON_HOST), "{} bytes", wrong.len());
        }
        // Poll, test, revoke and cancel are the owner's anywhere: no proof.
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairPoll { pair: pair.clone() }).await, IntegrationResult::PairStatus(_)));
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairRevoke { pair: pair.clone(), browser_id: None }).await, IntegrationResult::PairRevoked { ok: true, .. }));
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairCancel { pair: pair.clone(), remove_helper: false, stop_service: true }).await, IntegrationResult::PairCancelled { ok: true, .. }));
        assert!(matches!(runner.answer(IntegrationOp::HostCheck { host_proof: Some(HostProof(kept.clone())) }).await, IntegrationResult::HostChecked { on_host: true }));
        assert!(matches!(runner.answer(IntegrationOp::HostCheck { host_proof: None }).await, IntegrationResult::HostChecked { on_host: false }));
        // A new start makes a new proof: the old one no longer holds.
        renew_host_proof(&runner.data).unwrap();
        assert!(!runner.on_host(Some(&HostProof(kept))));
        let store = IntegrationOp::ExtensionPairOpenStore { browser: "chrome".into(), url: "https://chromewebstore.google.com/detail/x".into(), host_proof: None };
        assert!(matches!(runner.answer(store).await, IntegrationResult::Refused { reason } if reason == NOT_ON_HOST));
        let proof = Some(HostProof(read_host_proof(&runner.data).unwrap()));
        let bad = IntegrationOp::ExtensionPairOpenStore { browser: "chrome".into(), url: "javascript:alert(1)".into(), host_proof: proof.clone() };
        assert!(matches!(runner.answer(bad).await, IntegrationResult::StoreOpened { ok: false, .. }));
        let unknown = IntegrationOp::ExtensionPairOpenStore { browser: "netscape".into(), url: "https://example.com/x".into(), host_proof: proof };
        assert!(matches!(runner.answer(unknown).await, IntegrationResult::StoreOpened { ok: false, .. }));
        // A planted link in place of the proof is never read.
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), &file).unwrap();
        assert!(read_host_proof(&runner.data).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn replacing_and_revoking_one_browser_check_its_id_and_bypass_the_agents_lists() {
        let dir = scratch("revoke");
        let runner = runner(&dir, "bsk", SETUP_HELPER);
        let pair = setup_spec();
        let tmp = runner.profile_dir("your-browser", "studio").unwrap().join("tmp");
        renew_host_proof(&runner.data).unwrap();
        let proof = Some(HostProof(read_host_proof(&runner.data).unwrap()));
        let replace = |id: &str| IntegrationOp::ExtensionPairStart { pair: pair.clone(), replace_browser_id: Some(id.to_owned()), host_proof: proof.clone() };
        match runner.answer(replace("b-1")).await {
            IntegrationResult::PairStarted { pair_link: Some(link), .. } => assert!(link.0.ends_with("SECRETLINK")),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read_to_string(tmp.join("replaced")).unwrap().trim(), "b-1", "the owner's step runs though agents may not run `daemon` or pass `--replace`");
        for evil in ["--all", "-f", "../x", "id\n--evil"] {
            assert!(matches!(runner.answer(replace(evil)).await, IntegrationResult::Refused { .. }), "{evil:?}");
            let revoke = IntegrationOp::ExtensionPairRevoke { pair: pair.clone(), browser_id: Some(evil.to_owned()) };
            assert!(matches!(runner.answer(revoke).await, IntegrationResult::Refused { .. }), "{evil:?}");
        }
        assert!(!tmp.join("revoked").exists(), "nothing ran for a bad id");
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairRevoke { pair: pair.clone(), browser_id: Some("b-2".into()) }).await, IntegrationResult::PairRevoked { ok: true, .. }));
        assert_eq!(std::fs::read_to_string(tmp.join("revoked")).unwrap().trim(), "b-2");
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairRevoke { pair: pair.clone(), browser_id: None }).await, IntegrationResult::PairRevoked { ok: true, .. }));
        assert_eq!(std::fs::read_to_string(tmp.join("revoked")).unwrap().trim(), "--all", "revoking every browser is the manifest's own `revoke_args`");
        // An agent's own call of the same words is refused.
        let mut agent = pair.run.clone();
        agent.argv = vec!["daemon".into(), "revoke".into(), "b-2".into()];
        assert!(refusal(&runner, agent.clone()).await.contains("blocked"));
        agent.argv = vec!["session".into(), "stop".into(), "--all".into()];
        assert!(refusal(&runner, agent).await.contains("flag `--all`"), "blocked flags are held on the node too");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_pairing_link_is_scrubbed_from_every_other_run() {
        let dir = scratch("scrub");
        let runner = runner(&dir, "bsk", SETUP_HELPER);
        let mut run = setup_spec().run;
        run.blocked_subcommands.clear();
        run.blocked_flags.clear();
        run.argv = vec!["print".into(), "link".into()];
        let out = ran(&runner, run.clone()).await;
        assert!(!out.stdout.contains("bsk-local") && out.stdout.contains(REDACTED), "{}", out.stdout);
        assert!(!out.stderr.contains("bsk-local"), "{}", out.stderr);
        // The live test's and the checklist's outputs too.
        let pair = setup_spec();
        assert!(!format!("{:?}", runner.answer(IntegrationOp::ExtensionPairPoll { pair }).await).contains("bsk-local"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_per_machine_config_folder_is_shared_by_every_profile() {
        let dir = scratch("shared");
        let runner = runner(&dir, "bsk", SETUP_HELPER);
        let mut run = spec("bsk", &["status"]);
        run.integration_id = "your-browser".into();
        run.profile_env = [("BSK_HOME".to_owned(), pill_proto::integrations_exec::SHARED_DIR.to_owned())].into();
        let one = ran(&runner, run.clone()).await;
        run.profile = "personal".into();
        let two = ran(&runner, run).await;
        let shared = runner.shared_dir("your-browser").unwrap();
        assert_eq!(one.stdout.trim(), format!("home={}", shared.display()));
        assert_eq!(one.stdout, two.stdout, "one folder, one service, for every profile");
        assert_eq!(std::fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(runner.shared_dir("bin").is_err() && runner.shared_dir("runs").is_err() && runner.profile_dir("profiles", "x").is_err(), "an id is never one of the folder's own names");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_service_writing_after_the_drain_is_not_killed_by_sigpipe() {
        let dir = scratch("sigpipe");
        // `daemon pair` leaves a service holding stdout that writes after
        // the drain ends, then marks that it lived on.
        let runner = runner(&dir, "bsk", "#!/bin/sh\n( sleep 1; i=0; while [ $i -lt 200 ]; do echo \"late $i\"; i=$((i+1)); done; touch \"$TMPDIR/alive\" ) &\necho \"Pair: https://pair.example/p/held-XYZ\"\n");
        assert!(matches!(runner.answer(start_op(&runner, pair_spec())).await, IntegrationResult::PairStarted { .. }));
        let alive = runner.profile_dir("your-browser", "studio").unwrap().join("tmp/alive");
        for _ in 0..50 {
            if alive.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(alive.exists(), "the service wrote after the drain and lived on");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_cancelled_setup_stops_the_service_and_removes_only_pills_own_install() {
        let dir = scratch("cancel");
        let runner = runner(&dir, "bsk", SETUP_HELPER);
        let pair = setup_spec();
        match runner.answer(IntegrationOp::ExtensionPairCancel { pair: pair.clone(), remove_helper: false, stop_service: true }).await {
            IntegrationResult::PairCancelled { ok: true, .. } => {}
            other => panic!("{other:?}"),
        }
        assert!(runner.profile_dir("your-browser", "studio").unwrap().join("tmp/stopped").exists(), "its service stopped");
        assert!(runner.bin().join("bsk").exists(), "kept unless asked");
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairCancel { pair: pair.clone(), remove_helper: true, stop_service: true }).await, IntegrationResult::PairCancelled { ok: true, .. }));
        assert!(!runner.bin().join("bsk").exists(), "removed from Pill's own installs");
        // One found on the PATH is never Pill's to remove.
        let elsewhere = dir.join("usr-bin");
        std::fs::create_dir_all(&elsewhere).unwrap();
        crate::test_files::write_executable(&elsewhere.join("bsk"), SETUP_HELPER);
        let on_path = Runner { data: runner.data.clone(), path: OsString::from(elsewhere.as_os_str()), clipboard: Clipboard::Unavailable, mcp: None };
        match on_path.answer(IntegrationOp::ExtensionPairCancel { pair, remove_helper: true, stop_service: true }).await {
            IntegrationResult::PairCancelled { reason: Some(reason), .. } => assert!(reason.contains("not installed by Pill"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(elsewhere.join("bsk").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn runs_left_by_a_crash_are_swept_without_following_links() {
        let dir = scratch("sweep");
        let data = dir.join("data");
        assert_eq!(sweep_orphaned_runs(&data), 0, "no folder: nothing to do");
        let runs = data.join(DIR).join(RUNS);
        std::fs::create_dir_all(runs.join("a1/nested")).unwrap();
        std::fs::write(runs.join("a1/nested/f"), "x").unwrap();
        std::fs::create_dir_all(runs.join("b2")).unwrap();
        let keep = dir.join("keep");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join("precious"), "y").unwrap();
        std::os::unix::fs::symlink(&keep, runs.join("c3")).unwrap();
        std::os::unix::fs::symlink(&keep, runs.join("b2/inside")).unwrap();
        assert_eq!(sweep_orphaned_runs(&data), 3);
        assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0);
        assert!(keep.join("precious").exists(), "a link's target is never touched");
        // A runs folder that is itself a link is left alone.
        std::fs::remove_dir(&runs).unwrap();
        std::os::unix::fs::symlink(&keep, &runs).unwrap();
        assert_eq!(sweep_orphaned_runs(&data), 0);
        assert!(keep.join("precious").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn release_scratch_left_by_a_crash_is_swept_without_following_links() {
        let dir = scratch("sweep-installs");
        let data = dir.join("data");
        assert_eq!(sweep_orphaned_installs(&data), 0, "no folder: nothing to do");
        let installs = data.join(DIR).join(INSTALLS);
        let plugin = installs.join("github-cli");
        std::fs::create_dir_all(plugin.join(".download-a1")).unwrap();
        std::fs::write(plugin.join(".download-a1/release"), "x").unwrap();
        std::fs::create_dir_all(plugin.join(".staging-b2/gh_2/bin")).unwrap();
        std::fs::write(plugin.join(".staging-b2/gh_2/bin/gh"), "x").unwrap();
        // An installed version, and a file of another name: kept.
        std::fs::create_dir_all(plugin.join("2.63.0/bin")).unwrap();
        std::fs::write(plugin.join("2.63.0/bin/gh"), "kept").unwrap();
        std::fs::write(plugin.join("notes"), "kept").unwrap();
        let keep = dir.join("keep");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join("precious"), "y").unwrap();
        std::os::unix::fs::symlink(&keep, plugin.join(".staging-c3")).unwrap();
        std::os::unix::fs::symlink(&keep, plugin.join(".download-a1/inside")).unwrap();
        // An integration's folder that is a link: never looked in.
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join(".download-d4")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, installs.join("linked")).unwrap();
        assert_eq!(sweep_orphaned_installs(&data), 3);
        let mut left: Vec<String> = std::fs::read_dir(&plugin).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["2.63.0", "notes"]);
        assert_eq!(std::fs::read_to_string(plugin.join("2.63.0/bin/gh")).unwrap(), "kept");
        assert!(keep.join("precious").exists(), "a link's target is never touched");
        assert!(elsewhere.join(".download-d4").exists(), "a linked integration folder is never swept");
        assert_eq!(sweep_orphaned_installs(&data), 0);
        // An installs folder that is itself a link is left alone.
        std::fs::create_dir_all(keep.join("p/.download-e5")).unwrap();
        std::fs::remove_dir_all(&installs).unwrap();
        std::os::unix::fs::symlink(&keep, &installs).unwrap();
        assert_eq!(sweep_orphaned_installs(&data), 0);
        assert!(keep.join("p/.download-e5").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn browsers_are_found_without_failing() {
        let found = detected_browsers(&OsString::from("/nonexistent"));
        assert!(found.iter().all(|b| b == "chrome" || b == "edge"));
        assert!(browser_launcher("netscape", "https://x", &OsString::new()).is_none());
        assert!(store_url_ok("https://chromewebstore.google.com/detail/x").is_ok());
        for bad in ["http://x", "https://", "https://a b", "https://x\n", "file:///etc"] {
            assert!(store_url_ok(bad).is_err(), "{bad:?}");
        }
        assert!(constant_time_eq(b"abc", b"abc") && !constant_time_eq(b"abc", b"abd") && !constant_time_eq(b"abc", b"ab"));
    }

    /// `#19020` P2-5: a blocked substring (`${`) mid-word is refused on the
    /// node, proxied or not, naming only the substring; a word without one
    /// runs.
    #[tokio::test]
    async fn a_callers_blocked_substring_is_refused_on_the_node() {
        let dir = scratch("argsubstring");
        let runner = runner(&dir, "stripe", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("stripe", &["customers", "list"]);
        run.blocked_arg_substrings = vec!["${".into()];
        for argv in [&["customers", "update", "cus_x", "--description", "x${.env:STRIPE_API_KEY}"][..], &["customers", "update", "cus_x", "--description=a${b}"], &["--", "${HOME}"]] {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let reason = refusal(&runner, call.clone()).await;
            assert!(reason.contains("never takes an argument holding `${`"), "{argv:?}: {reason}");
            assert!(!reason.contains("STRIPE_API_KEY") && !reason.contains("HOME"), "the word itself is never said: {reason}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains("never takes an argument holding `${`"), "{argv:?}, proxied");
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut fine = run.clone();
        fine.argv = vec!["customers".into(), "update".into(), "cus_x".into(), "--description".into(), "costs $5".into()];
        assert_eq!(ran(&runner, fine).await.stdout.trim(), "ran customers update cus_x --description costs $5");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#43535`: a flag value ending in a blocked suffix (Pandoc's no-dot
    /// Lua writer, `-t ./wlua`) is refused on the node, proxied or not,
    /// naming only the flag and the suffix; a value without one runs.
    #[tokio::test]
    async fn a_callers_blocked_flag_value_suffix_is_refused_on_the_node() {
        let dir = scratch("flagvaluesuffix");
        let runner = runner(&dir, "pandoc", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("pandoc", &["in.md", "-t", "gfm"]);
        run.blocked_flag_value_suffixes = ["-t", "-w", "--to", "--write"]
            .into_iter()
            .map(|flag| pill_proto::integrations_exec::BlockedFlagValueSuffixRule { flag: flag.into(), suffix: "lua".into(), strip_after: vec!["+".into(), "-".into()] })
            .collect();
        for argv in [&["in.md", "-t", "./secret-wlua"][..], &["in.md", "-st./secret-wlua"], &["in.md", "--to=secret-wlua+smart"], &["in.md", "-w", "secret.mylua-raw_html"], &["--", "-t", "./secret-wlua"]] {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let reason = refusal(&runner, call.clone()).await;
            assert!(reason.contains("never takes a `") && reason.contains("ending in `lua`"), "{argv:?}: {reason}");
            assert!(!reason.contains("secret"), "the value itself is never said: {reason}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains("ending in `lua`"), "{argv:?}, proxied");
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut fine = run.clone();
        fine.argv = vec!["in.md".into(), "-t".into(), "markdown-smart+tex_math_dollars".into(), "-V".into(), "title=wlua".into()];
        assert_eq!(ran(&runner, fine).await.stdout.trim(), "ran in.md -t markdown-smart+tex_math_dollars -V title=wlua");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_callers_value_prefix_is_refused_on_the_node_and_the_hosts_own_step_runs() {
        let dir = scratch("argprefix");
        let runner = runner(&dir, "seqkit", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("seqkit", &["faidx", "x.fa", "-l|touch PWNED"]);
        run.blocked_arg_prefixes = vec!["|".into(), "http://".into(), "https://".into()];
        for argv in [&["faidx", "x.fa", "-l|touch PWNED"][..], &["grep", "--pattern-file=|id", "x.fa"], &["seq", "--", "HTTPS://example.com/x.fa"]] {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let reason = refusal(&runner, call.clone()).await;
            assert!(reason.contains("never takes an argument starting with"), "{argv:?}: {reason}");
            assert!(!reason.contains("PWNED") && !reason.contains("example.com"), "the word itself is never said: {reason}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains("never takes an argument starting with"), "{argv:?}, proxied");
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut fine = run.clone();
        fine.argv = vec!["grep".into(), "-p".into(), "a|b".into(), "x.fa".into()];
        assert_eq!(ran(&runner, fine).await.stdout.trim(), "ran grep -p a|b x.fa");
        // The host's own step is held to no blocked list.
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: pill_proto::integrations_exec::OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "ran faidx x.fa -l|touch PWNED"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01M9SP7G86TJJTMJSEVA6TVFNJ`: a run that says so refuses a
    /// caller's dotted flag on the node too, before anything starts.
    #[tokio::test]
    async fn a_callers_dotted_flag_is_refused_on_the_node_and_the_hosts_own_step_runs() {
        let dir = scratch("dotted");
        let runner = runner(&dir, "bru", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("bru", &["run", "req.bru", "--sandbox.x=1"]);
        run.block_dotted_flags = true;
        for argv in [&["run", "req.bru", "--sandbox.x=s3cr3t"][..], &["run", "--no-sandbox.x", "req.bru"], &["run", "-s.x=1"], &["run", "--", "--sandbox.developer"]] {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let reason = refusal(&runner, call.clone()).await;
            assert!(reason.contains("never takes a dotted flag"), "{argv:?}: {reason}");
            assert!(!reason.contains("s3cr3t") && !reason.contains("sandbox"), "the word itself is never said: {reason}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains("never takes a dotted flag"), "{argv:?}, proxied");
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut fine = run.clone();
        fine.argv = vec!["run".into(), "req.bru".into(), "--env=prod.env".into()];
        assert_eq!(ran(&runner, fine).await.stdout.trim(), "ran run req.bru --env=prod.env");
        let mut off = run.clone();
        off.block_dotted_flags = false;
        assert_eq!(ran(&runner, off).await.stdout.trim(), "ran run req.bru --sandbox.x=1", "only where the run says");
        // The host's own step is held to no blocked list.
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: pill_proto::integrations_exec::OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "ran run req.bru --sandbox.x=1"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A blocked subcommand is refused on the node, before anything
    /// starts, on this machine's own calls and proxied ones; the refusal
    /// says to put flags after the subcommand only when the caller's words
    /// start with a flag.
    #[tokio::test]
    async fn a_blocked_subcommand_hints_at_a_leading_flag_on_the_node() {
        let dir = scratch("blocked-hint");
        let runner = runner(&dir, "stripe", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("stripe", &["listen"]);
        run.blocked_subcommands = vec![vec!["listen".into()]];
        let hint = "(a flag ahead of the subcommand may hide it: put flags after the subcommand)";
        for (argv, leading) in [(&["--live", "listen"][..], true), (&["-", "--api-key=x", "listen"], true), (&["listen", "--live"], false), (&["listen"], false)] {
            for proxied in [false, true] {
                let mut call = run.clone();
                call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
                call.proxied = proxied;
                let reason = refusal(&runner, call).await;
                let expected = if leading { format!("`listen` is blocked for this integration {hint}") } else { "`listen` is blocked for this integration".to_owned() };
                assert_eq!(reason, expected, "{argv:?}, proxied: {proxied}");
            }
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        let mut fine = run.clone();
        fine.argv = vec!["--live".into(), "events".into(), "list".into()];
        assert_eq!(ran(&runner, fine).await.stdout.trim(), "ran --live events list");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA5RBKF4PTHMCHHGBJH7RFMG` (Step 4, Review 1 `#35279` P1-1)
    /// and `itm_01MA965VW00ER296EPZP4WQN86`: a run that says so refuses a
    /// caller's blocked flag by another spelling on the node too, on this
    /// machine's own calls and proxied ones, before anything starts; an
    /// exact blocked flag cut by a line terminator (`--sandbox\u{2028}x`,
    /// which `yargs` reads as `--sandbox`) is refused on every run; a
    /// multi-line value and the host's own step run.
    #[tokio::test]
    async fn a_callers_blocked_flag_by_another_spelling_or_a_line_terminator_is_refused_on_the_node() {
        use pill_proto::integrations_exec::BlockedFlagRule;
        let dir = scratch("normalized");
        let runner = runner(&dir, "bru", "#!/bin/sh\ntouch \"$TMPDIR/ran\"\necho \"ran $*\"\n");
        let mut run = spec("bru", &["run", "req.bru", "--allowNet"]);
        run.blocked_flags = vec![
            BlockedFlagRule { subcommand: None, flag: "--allow-net".into() },
            BlockedFlagRule { subcommand: Some(vec!["run".into()]), flag: "--sandbox".into() },
            BlockedFlagRule { subcommand: None, flag: "-L".into() },
        ];
        run.normalize_blocked_flags = true;
        let refused: &[(&[&str], &str)] = &[
            (&["run", "req.bru", "--allowNet"], "--allow-net"),
            (&["run", "--allow_net=s3cr3t"], "--allow-net"),
            (&["run", "--\u{e0}llow-net"], "--allow-net"),
            (&["run", "--allow-net\u{2028}s3cr3t"], "--allow-net"),
            (&["run", "--allow-\nnet"], "--allow-net"),
            (&["run", "--", "--ALLOW.NET"], "--allow-net"),
            (&["run", "--sandBox=developer"], "--sandbox"),
            (&["run", "--sand_box"], "--sandbox"),
            (&["run", "--L"], "-L"),
            (&["run", "--L=s3cr3t"], "-L"),
            (&["run", "--L\u{2028}s3cr3t"], "-L"),
        ];
        for (argv, flag) in refused {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            let reason = refusal(&runner, call.clone()).await;
            assert!(reason.contains(&format!("the flag `{flag}` is blocked")), "{argv:?}: {reason}");
            assert!(!reason.contains("s3cr3t") && !reason.contains("allowNet"), "the word itself is never said: {reason}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains(&format!("the flag `{flag}` is blocked")), "{argv:?}, proxied");
        }
        // The exact rule, cut at a line terminator, holds normalized or not.
        let mut exact = run.clone();
        exact.normalize_blocked_flags = false;
        for word in ["--sandbox\u{2028}", "--sandbox\u{2028}x", "--sandbox\n", "--sandbox\r", "--sandbox\u{2029}", "--SANDBOX\n=1"] {
            let mut call = exact.clone();
            call.argv = vec!["run".into(), word.into()];
            assert!(refusal(&runner, call.clone()).await.contains("the flag `--sandbox` is blocked"), "{word:?}");
            call.proxied = true;
            assert!(refusal(&runner, call).await.contains("the flag `--sandbox` is blocked"), "{word:?}, proxied");
        }
        assert!(!runner.profile_dir("example", "work").unwrap().join("tmp/ran").exists(), "nothing ran");
        // Multi-line values and other names run.
        for argv in [&["run", "req.bru", "--body=line1\nline2"][..], &["run", "-m\"line1\nline2\""], &["run", "-c", "-- comment\nSELECT 1"], &["run", "--body", "---\ntitle: bar\n---"], &["run", "--l"], &["run", "-l"], &["run", "--allow-network"], &["check", "--sandBox"]] {
            let mut call = run.clone();
            call.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            assert_eq!(ran(&runner, call).await.stdout.trim(), format!("ran {}", argv.join(" ")), "{argv:?}");
        }
        let mut off = exact.clone();
        off.argv = vec!["run".into(), "--allowNet".into()];
        assert_eq!(ran(&runner, off).await.stdout.trim(), "ran run --allowNet", "only where the run says");
        // The host's own step is held to no blocked list.
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: pill_proto::integrations_exec::OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "ran run req.bru --allowNet"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A trigger's argv is checked after its `{cursor}` is filled in: a
    /// cursor that turns a template word into a dotted flag is refused
    /// there (Review 1 #17303, Minor 4), and one that stays a value runs.
    #[tokio::test]
    async fn a_cursor_that_makes_a_dotted_flag_is_refused_on_the_node() {
        let dir = scratch("dotted-cursor");
        let runner = runner(&dir, "bru", "#!/bin/sh\necho \"ran $*\"\n");
        let mut run = spec("bru", &[]);
        run.block_dotted_flags = true;
        let filled = |template: &[&str], cursor: &str| {
            let mut call = run.clone();
            call.argv = pill_proto::integrations_exec::substitute_cursor(&template.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>(), cursor).unwrap();
            call
        };
        for (template, cursor) in [(&["runs", "--{cursor}"][..], "sandbox.x"), (&["runs", "--flag.{cursor}"][..], "x"), (&["runs", "-x{cursor}"][..], "y.z")] {
            let reason = refusal(&runner, filled(template, cursor)).await;
            assert!(reason.contains("never takes a dotted flag"), "{template:?} {cursor}: {reason}");
            assert!(!reason.contains("sandbox") && !reason.contains("y.z"), "the word itself is never said: {reason}");
        }
        assert_eq!(ran(&runner, filled(&["runs", "--{cursor}"], "after")).await.stdout.trim(), "ran runs --after");
        assert_eq!(ran(&runner, filled(&["runs", "--after={cursor}"], "a.b")).await.stdout.trim(), "ran runs --after=a.b", "a value after `=` runs");
        assert_eq!(ran(&runner, filled(&["runs", "--after", "{cursor}"], "a.b")).await.stdout.trim(), "ran runs --after a.b", "a value of its own runs");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_owners_login_runs_though_agents_may_not_log_in() {
        let dir = scratch("login");
        let runner = runner(&dir, "m365", "#!/bin/sh\necho \"ran $*\"\n");
        let mut run = spec("m365", &["login", "--authType", "deviceCode"]);
        run.blocked_subcommands = vec![vec!["login".into()]];
        run.blocked_flags = vec![pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: "--authType".into() }];
        // An agent's call of the same words: refused before anything runs.
        assert!(refusal(&runner, run.clone()).await.contains("blocked"));
        let mut flag_only = run.clone();
        flag_only.argv = vec!["status".into(), "--authType".into(), "browser".into()];
        assert!(refusal(&runner, flag_only).await.contains("flag `--authType`"));
        // The host's own `auth.login_args`, for the owner: it runs.
        for step in [pill_proto::integrations_exec::OwnerStep::Login, pill_proto::integrations_exec::OwnerStep::Probe, pill_proto::integrations_exec::OwnerStep::Logout] {
            match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step, timeout_ms: 5_000, code: None }).await {
                IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "ran login --authType deviceCode", "{step:?}"),
                other => panic!("{other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    const MULTI_HELPER: &str = r#"#!/bin/sh
case "$1 $2" in
  "doctor --json") echo '{"daemon_running":true}';;
  "browsers --json") echo '{"browsers":[{"name":"Chrome","app":"Google Chrome","instance_id":"chrome-1","paired":true,"online":true},{"name":"Edge","app":"Microsoft Edge","instance_id":"edge-2","paired":false,"online":true}]}';;
  "session start") if [ "$4" = "--browser" ]; then echo "$5" > "$TMPDIR/tested"; echo '{"session_id":"s-9"}'; else echo "MultipleBrowsersOnline" >&2; exit 4; fi;;
  "session stop") echo "$3" > "$TMPDIR/stopped";;
  "daemon revoke") echo "$3" > "$TMPDIR/revoked";;
esac
"#;

    #[tokio::test]
    async fn two_browsers_are_tested_listed_and_revoked_one_at_a_time() {
        let dir = scratch("multi");
        let runner = runner(&dir, "bsk", MULTI_HELPER);
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let tmp = runner.profile_dir("your-browser", "studio").unwrap().join("tmp");
        // The checklist lists every browser, the newly connected one too.
        match runner.answer(IntegrationOp::ExtensionPairPoll { pair: pair_spec() }).await {
            IntegrationResult::PairStatus(status) => {
                let ids: Vec<_> = status.browsers.iter().map(|b| (b.browser_id.clone().unwrap_or_default(), b.paired)).collect();
                assert_eq!(ids, vec![("chrome-1".to_owned(), true), ("edge-2".to_owned(), false)], "{status:?}");
            }
            other => panic!("{other:?}"),
        }
        // A smoke test that names `{browser_id}` runs for that browser.
        let mut pair = pair_spec();
        pair.smoke_test_args = words(&["session", "start", "--no-focus", "--browser", "{browser_id}", "--json"]);
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairTest { pair: pair.clone(), browser_id: Some("edge-2".into()) }).await, IntegrationResult::PairTested { ok: true, .. }));
        assert_eq!(std::fs::read_to_string(tmp.join("tested")).unwrap().trim(), "edge-2");
        assert_eq!(std::fs::read_to_string(tmp.join("stopped")).unwrap().trim(), "s-9");
        // With no browser named: refused, nothing run.
        std::fs::remove_file(tmp.join("tested")).unwrap();
        match runner.answer(IntegrationOp::ExtensionPairTest { pair: pair.clone(), browser_id: None }).await {
            IntegrationResult::Refused { reason } => assert!(reason.starts_with(pill_proto::integrations_exec::INVALID_ARG), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(!tmp.join("tested").exists());
        // A test that names no browser is left as it is, whatever is given.
        let plain = pair_spec();
        match runner.answer(IntegrationOp::ExtensionPairTest { pair: plain, browser_id: Some("edge-2".into()) }).await {
            IntegrationResult::PairTested { ok: false, reason: Some(reason) } => assert!(reason.contains("MultipleBrowsersOnline"), "{reason}"),
            other => panic!("{other:?}"),
        }
        // Revoking one browser runs `revoke_one_args` alone.
        let mut revoking = pair_spec();
        revoking.revoke_args = words(&["daemon", "revoke", "--all"]);
        revoking.revoke_one_args = words(&["daemon", "revoke", "{browser_id}"]);
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairRevoke { pair: revoking.clone(), browser_id: Some("edge-2".into()) }).await, IntegrationResult::PairRevoked { ok: true, .. }));
        assert_eq!(std::fs::read_to_string(tmp.join("revoked")).unwrap().trim(), "edge-2", "never `--all`");
        // A manifest with no way to revoke one: refused, never every browser.
        std::fs::remove_file(tmp.join("revoked")).unwrap();
        revoking.revoke_one_args.clear();
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairRevoke { pair: revoking, browser_id: Some("edge-2".into()) }).await, IntegrationResult::Refused { .. }));
        assert!(!tmp.join("revoked").exists(), "no fall back to `revoke_args`: the other browsers stay paired");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_host_proof_is_never_read_by_path_or_link() {
        let dir = scratch("proof-read");
        let data = dir.join("data");
        let file = renew_host_proof(&data).unwrap();
        assert!(names_host_proof(&data, file.to_str().unwrap()));
        assert!(names_host_proof(&data, data.join(DIR).join(".host-proof.abc").to_str().unwrap()), "one being written");
        assert!(names_host_proof(&data, &format!("{}/{DIR}/../{DIR}/{HOST_PROOF}", data.display())), "climbing back in");
        let link = dir.join("innocent.txt");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(names_host_proof(&data, link.to_str().unwrap()), "a link to it");
        let folder_link = dir.join("ints");
        std::os::unix::fs::symlink(data.join(DIR), &folder_link).unwrap();
        assert!(names_host_proof(&data, folder_link.join(HOST_PROOF).to_str().unwrap()), "through a linked folder");
        assert!(names_host_proof(&data, &format!("file://{}", file.display())), "as a file:// address");
        assert!(names_host_proof(&data, &format!("  {}\n", file.display())), "with whitespace around it");
        assert!(names_host_proof(&data, &format!("\tfile://{} ", link.display())), "both, through a link");
        let hard = dir.join("hard-copy");
        std::fs::hard_link(&file, &hard).unwrap();
        assert!(names_host_proof(&data, hard.to_str().unwrap()), "a hard link to it");
        for fine in [data.join(DIR).join(SECRETS_FILE), dir.join("host-proof"), data.join(DIR).join("bin").join("host-proof")] {
            assert!(!names_host_proof(&data, fine.to_str().unwrap()), "{}", fine.display());
        }
        let _ = std::fs::remove_dir_all(dir);
        // From `~`, as the file reader expands it: `~/` and `~\` alike
        // (A3b-2 Review 1 P2-3).
        let home = PathBuf::from(std::env::var_os("HOME").expect("a HOME"));
        let under = format!(".pill-int-proof-{}", uuid::Uuid::new_v4().simple());
        let data = home.join(&under).join("data");
        renew_host_proof(&data).unwrap();
        for spelled in [format!("~/{under}/data/{DIR}/{HOST_PROOF}"), format!("~\\{under}/data/{DIR}/{HOST_PROOF}"), format!(" file://~/{under}/data/{DIR}/{HOST_PROOF}")] {
            assert!(names_host_proof(&data, &spelled), "{spelled}");
        }
        let _ = std::fs::remove_dir_all(home.join(&under));
    }

    const DAEMON_HELPER: &str = r#"#!/bin/sh
case "$1 $2" in
  "daemon start") pwd -P > "$TMPDIR/daemon-cwd"; touch "$TMPDIR/started"; trap 'touch "$TMPDIR/terminated"; exit 0' TERM; sleep 30 & wait;;
  "doctor --json") if [ -f "$TMPDIR/started" ]; then echo '{"daemon_running":true}'; else echo '{"daemon_running":false}'; fi;;
  "daemon pair") echo "Pair: https://pair.example/p/d-1";;
  "session start") echo '{"session_id":"s-1"}';;
  "session stop") true;;
esac
"#;

    fn daemon_spec() -> ExtensionPairSpec {
        let mut pair = pair_spec();
        pair.daemon_args = vec!["daemon".into(), "start".into()];
        pair.browsers_args.clear();
        pair
    }

    async fn appears(file: &Path) -> bool {
        for _ in 0..60 {
            if file.exists() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    #[tokio::test]
    async fn a_service_the_node_started_is_stopped_on_cancel_unless_another_profile_uses_it() {
        let dir = scratch("daemon");
        let runner = runner(&dir, "bsk", DAEMON_HELPER);
        let tmp = runner.profile_dir("your-browser", "studio").unwrap().join("tmp");
        assert!(matches!(runner.answer(start_op(&runner, daemon_spec())).await, IntegrationResult::PairStarted { .. }));
        assert!(tmp.join("started").exists(), "its service started, on its own");
        // It runs in a run's own folder under `runs/`, kept with it while
        // this node tracks it running (`Daemon._cwd`).
        let runs = std::fs::canonicalize(runner.data.join(DIR).join(RUNS)).unwrap();
        let cwd = PathBuf::from(std::fs::read_to_string(tmp.join("daemon-cwd")).unwrap().trim_end());
        assert!(cwd.starts_with(&runs) && cwd != runs, "the service runs in a run's own folder: {}", cwd.display());
        assert!(cwd.is_dir(), "its folder is there while it runs");
        // Another profile still uses it: left running.
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairCancel { pair: daemon_spec(), remove_helper: false, stop_service: false }).await, IntegrationResult::PairCancelled { ok: true, .. }));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!tmp.join("terminated").exists(), "not stopped under another profile");
        assert!(cwd.is_dir(), "its folder is kept while it still runs");
        // The last one: the service this node started is ended.
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairCancel { pair: daemon_spec(), remove_helper: false, stop_service: true }).await, IntegrationResult::PairCancelled { ok: true, .. }));
        assert!(appears(&tmp.join("terminated")).await, "its process group was sent SIGTERM");
        assert!(daemons().lock().unwrap().get(&daemon_key(&runner.data, "your-browser")).is_none(), "and let go");
        assert!(!cwd.exists(), "its folder is removed once it is stopped");
        // Nothing left that this node started, and no stop command: said so,
        // and never claimed stopped (A3b-2 Review 1 Minor 4).
        match runner.answer(IntegrationOp::ExtensionPairCancel { pair: daemon_spec(), remove_helper: false, stop_service: true }).await {
            IntegrationResult::PairCancelled { ok: false, reason: Some(reason) } => assert!(reason.contains("no stop command is configured"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_test_that_cannot_name_a_browser_is_run_and_says_so() {
        let dir = scratch("untargeted");
        let runner = runner(&dir, "bsk", DAEMON_HELPER);
        match runner.answer(IntegrationOp::ExtensionPairTest { pair: daemon_spec(), browser_id: Some("edge-2".into()) }).await {
            IntegrationResult::PairTested { ok: true, reason: Some(reason) } => assert!(reason.contains("without per-browser targeting"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(runner.answer(IntegrationOp::ExtensionPairTest { pair: daemon_spec(), browser_id: None }).await, IntegrationResult::PairTested { ok: true, reason: None }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_browser_started_for_a_store_page_is_left_running() {
        let dir = scratch("store");
        let mut runner = runner(&dir, "bsk", SETUP_HELPER);
        let browsers = dir.join("browsers");
        std::fs::create_dir_all(&browsers).unwrap();
        let pid_file = dir.join("browser.pid");
        let fake = browsers.join("google-chrome");
        crate::test_files::write_executable(&fake, format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n", pid_file.display()));
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", browsers.display()));
        renew_host_proof(&runner.data).unwrap();
        let proof = Some(HostProof(read_host_proof(&runner.data).unwrap()));
        let op = IntegrationOp::ExtensionPairOpenStore { browser: "chrome".into(), url: "https://chromewebstore.google.com/detail/x".into(), host_proof: proof };
        assert!(matches!(runner.answer(op).await, IntegrationResult::StoreOpened { ok: true, .. }));
        assert!(appears(&pid_file).await);
        let pid: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        // SAFETY: signal 0 asks whether the process is there; then the test's
        // own child is ended.
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "the browser runs on after the answer");
        unsafe {
            libc::killpg(pid, libc::SIGKILL);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_service_that_already_ended_is_never_signalled() {
        let dir = scratch("ended");
        // A service that runs past the start's moment, then ends by itself.
        let runner = runner(&dir, "bsk", "#!/bin/sh\ncase \"$1 $2\" in\n  \"daemon start\") touch \"$TMPDIR/started\"; trap 'touch \"$TMPDIR/terminated\"; exit 0' TERM; sleep 2;;\n  \"doctor --json\") if [ -f \"$TMPDIR/started\" ]; then echo '{\"daemon_running\":true}'; else echo '{\"daemon_running\":false}'; fi;;\n  \"daemon pair\") echo \"Pair: https://pair.example/p/e-1\";;\nesac\n");
        let tmp = runner.profile_dir("your-browser", "studio").unwrap().join("tmp");
        assert!(matches!(runner.answer(start_op(&runner, daemon_spec())).await, IntegrationResult::PairStarted { .. }));
        assert_eq!(daemons().lock().unwrap().get(&daemon_key(&runner.data, "your-browser")).map(Vec::len), Some(1), "kept while it ran");
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        match runner.answer(IntegrationOp::ExtensionPairCancel { pair: daemon_spec(), remove_helper: false, stop_service: true }).await {
            IntegrationResult::PairCancelled { ok: false, reason: Some(reason) } => assert!(reason.contains("no stop command is configured"), "nothing was stopped, and said so: {reason}"),
            other => panic!("{other:?}"),
        }
        assert!(!tmp.join("terminated").exists(), "an ended service is never signalled");
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------------ A3b-2

    /// Whether this machine can hold a proxied run in the OS's sandbox.
    fn confinable() -> bool {
        can_confine()
    }

    /// Where a profile's secrets are kept, its folder made: beside the
    /// profile's folder, never in it.
    fn kept_at(runner: &Runner, integration: &str, profile: &str) -> PathBuf {
        let file = runner.secrets_file(integration, profile).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        assert!(!file.starts_with(runner.profile_dir(integration, profile).unwrap()), "beside the profile's folder");
        file
    }

    /// Keeps `secrets` for a profile; its folder, made.
    fn keep(runner: &Runner, integration: &str, profile: &str, secrets: &str) -> PathBuf {
        let file = kept_at(runner, integration, profile);
        std::fs::write(&file, secrets).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let dir = runner.profile_dir(integration, profile).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn seed_files_are_written_into_the_profile_once_or_always_and_never_through_a_link() {
        let dir = scratch("seeds");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\ncat \"$XDG_CONFIG_HOME/m365/config.json\" \"$XDG_CONFIG_HOME/shop/config.json\" \"$XDG_CONFIG_HOME/ex.toml\"\n");
        let mut run = spec("ex-tool", &[]);
        run.seed_files = vec![
            SeedFile { path: "config/m365/config.json".into(), content: "{\"disableTelemetry\":true}\n".into(), overwrite: true, ..SeedFile::default() },
            SeedFile { path: "config/shop/config.json".into(), content: "{\"autoUpgradeEnabled\":false}\n".into(), overwrite: false, ..SeedFile::default() },
            SeedFile {
                path: "config/ex.toml".into(),
                parts: vec![SeedPart::Text("cache = \"".into()), SeedPart::Dir("cache".into()), SeedPart::Text("\"\nliteral = \"{profile_dir}\"\n".into())],
                ..SeedFile::default()
            },
            // A static file is written as it is: `{profile_dir}` stays.
            SeedFile { path: "config/raw.txt".into(), content: "{profile_dir}\n".into(), ..SeedFile::default() },
        ];
        let profile = runner.profile_dir("example", "work").unwrap();
        let out = ran(&runner, run.clone()).await;
        assert_eq!(out.stdout, format!("{{\"disableTelemetry\":true}}\n{{\"autoUpgradeEnabled\":false}}\ncache = \"{}/cache\"\nliteral = \"{{profile_dir}}\"\n", profile.display()), "{out:?}");
        assert_eq!(std::fs::read_to_string(profile.join("config/raw.txt")).unwrap(), "{profile_dir}\n", "static, as it is");
        for file in ["config/m365/config.json", "config/shop/config.json"] {
            assert_eq!(std::fs::metadata(profile.join(file)).unwrap().permissions().mode() & 0o777, 0o600, "{file}");
        }
        assert_eq!(std::fs::metadata(profile.join("config/m365")).unwrap().permissions().mode() & 0o777, 0o700);
        // The tool's own changes stand, save where the manifest keeps a
        // switch off.
        std::fs::write(profile.join("config/m365/config.json"), "{\"disableTelemetry\":false}\n").unwrap();
        std::fs::write(profile.join("config/shop/config.json"), "{\"autoUpgradeEnabled\":false,\"theme\":\"dark\"}\n").unwrap();
        let out = ran(&runner, run.clone()).await;
        assert!(out.stdout.starts_with("{\"disableTelemetry\":true}\n{\"autoUpgradeEnabled\":false,\"theme\":\"dark\"}\n"), "{}", out.stdout);
        // A link planted at a seed file's name is replaced, never followed.
        let outside = dir.join("outside.json");
        std::fs::write(&outside, "kept").unwrap();
        std::fs::remove_file(profile.join("config/m365/config.json")).unwrap();
        std::os::unix::fs::symlink(&outside, profile.join("config/m365/config.json")).unwrap();
        ran(&runner, run.clone()).await;
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "kept");
        assert!(!std::fs::symlink_metadata(profile.join("config/m365/config.json")).unwrap().file_type().is_symlink());
        // A folder on the way that is a link is refused before anything runs.
        std::fs::remove_dir_all(profile.join("config/shop")).unwrap();
        std::os::unix::fs::symlink(&dir, profile.join("config/shop")).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("never followed"));
        std::fs::remove_file(profile.join("config/shop")).unwrap();
        for bad in ["../escape.json", "/etc/x", "config/../../x", "secrets.json", "config/SECRETS.JSON"] {
            let mut planted = run.clone();
            planted.seed_files = vec![SeedFile { path: bad.into(), content: "x".into(), overwrite: true, ..SeedFile::default() }];
            let said = refusal(&runner, planted).await;
            assert!(said.contains("plain path") || said.contains("secrets"), "{bad}: {said}");
        }
        assert!(!dir.join("escape.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_file_secret_is_a_private_file_made_for_the_run_and_gone_after_it() {
        let dir = scratch("file-secret");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nF=\"$GOOGLE_APPLICATION_CREDENTIALS\"\necho \"path=$F\"\necho \"file=$(ls -l \"$F\" | cut -c1-10)\"\necho \"dir=$(ls -ld \"$(dirname \"$F\")\" | cut -c1-10)\"\nprintf 'key=%s\\n' \"$(cat \"$F\")\"\necho \"env=$EX_TOKEN\"\necho \"id=$(cut -d'\"' -f8 \"$F\")\"\necho \"line=MIIEvQIBADANBgkqhkiG9w0BAQEFAASC\"\n");
        let key = r#"{"type":"service_account","private_key_id":"0123456789abcdef","private_key":"-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\nBKcwggSjAgEAAoIBAQC7\n-----END PRIVATE KEY-----\n"}"#;
        let profile = keep(&runner, "example", "work", &serde_json::json!({ "GOOGLE_APPLICATION_CREDENTIALS": key, "EX_TOKEN": "tok_live_abcdef123456" }).to_string());
        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["GOOGLE_APPLICATION_CREDENTIALS".into(), "EX_TOKEN".into()];
        run.file_secret_envs = vec!["GOOGLE_APPLICATION_CREDENTIALS".into()];
        let out = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let path = Path::new(said["path"]);
        assert!(path.starts_with(runner.data.join(DIR).join(RUNS)) && !path.starts_with(&profile), "a folder of the run's own: {}", out.stdout);
        assert_eq!((said["file"], said["dir"]), ("-rw-------", "drwx------"));
        assert_eq!(said["key"], REDACTED, "its bytes reached the program, and never came back");
        assert_eq!(said["env"], REDACTED, "a text secret is in the environment as before");
        assert!(!path.exists() && !path.parent().unwrap().exists(), "removed with its folder once the run ended");
        assert!(!out.stdout.contains("private_key"));
        // One field of it, or one line of its key, printed alone, is
        // scrubbed too (A3b-2 Review 1 P2-4).
        assert_eq!((said["id"], said["line"]), (REDACTED, REDACTED), "{}", out.stdout);
        assert!(!out.stdout.contains("0123456789abcdef") && !out.stdout.contains("MIIEvQIB"), "{}", out.stdout);
        // Only one of the profile's secrets is ever made a file.
        let mut stray = run.clone();
        stray.file_secret_envs = vec!["OTHER".into()];
        assert!(refusal(&runner, stray).await.contains("not one of the profile's secrets"));
        // Gone too when the run times out.
        let slow = runner_script(&runner, "ex-slow", "#!/bin/sh\necho \"$GOOGLE_APPLICATION_CREDENTIALS\" > \"$TMPDIR/where\"\nsleep 5\n");
        let mut timed = run.clone();
        timed.program = slow;
        match runner.answer(IntegrationOp::Exec { run: timed, timeout_ms: 500, max_output_bytes: 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("timed out"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let left = std::fs::read_to_string(profile.join("tmp/where")).unwrap();
        assert!(!Path::new(left.trim()).exists(), "removed after a timeout too");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hub sign-in handed over as Google's `authorized_user` credentials
    /// (`auth.oauth.token_format`): a private file for the run alone, its
    /// client secret and refresh token scrubbed wherever one is printed
    /// alone, its client's public id read as it is.
    #[tokio::test]
    async fn a_google_credentials_file_is_private_gone_after_the_run_and_its_parts_are_scrubbed() {
        let (secret, refresh) = ("GOCSPX-synthetic-0123456789", "1//synthetic-refresh-0123456789");
        let credentials = serde_json::json!({ "type": "authorized_user", "client_id": "123-abc.apps.googleusercontent.com", "client_secret": secret, "refresh_token": refresh }).to_string();
        let mut parts = pill_proto::integrations_exec::secret_parts(&credentials);
        parts.sort();
        assert_eq!(parts, [refresh.to_owned(), secret.to_owned()], "its secret parts alone");
        let dir = scratch("google-credentials");
        let runner = runner(&dir, "ex-tool", &format!("#!/bin/sh\nF=\"$GOOGLE_APPLICATION_CREDENTIALS\"\necho \"path=$F\"\necho \"mode=$(ls -l \"$F\" | cut -c1-10)\"\nprintf 'whole=%s\\n' \"$(cat \"$F\")\"\ngrep -q '{refresh}' \"$F\" && echo \"read=yes\"\necho \"refresh={refresh}\"\necho \"secret={secret}\"\necho \"id=123-abc.apps.googleusercontent.com\"\n"));
        keep(&runner, "example", "work", &serde_json::json!({ "GOOGLE_APPLICATION_CREDENTIALS": credentials }).to_string());
        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["GOOGLE_APPLICATION_CREDENTIALS".into()];
        run.file_secret_envs = run.secret_envs.clone();
        run.required_secret_envs = run.secret_envs.clone();
        let out = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!((said["mode"], said["read"]), ("-rw-------", "yes"), "{}", out.stdout);
        assert_eq!((said["whole"], said["refresh"], said["secret"]), (REDACTED, REDACTED, REDACTED), "{}", out.stdout);
        assert_eq!(said["id"], "123-abc.apps.googleusercontent.com", "a public id is read as it is");
        assert!(!Path::new(said["path"]).exists(), "gone once the run ended");
        // Taken back (signed out): the program is never started without it.
        keep(&runner, "example", "work", "{}");
        let refused = refusal(&runner, run).await;
        assert!(refused.contains("missing required secret(s) (GOOGLE_APPLICATION_CREDENTIALS)"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave AMN-1b: Contabo's `cntb --config <file>` as the hub plans it.
    fn contabo_config(format: pill_proto::integrations_exec::SecretConfigFormat) -> pill_proto::integrations_exec::SecretConfigFileSpec {
        use pill_proto::integrations_exec::SecretConfigFileSpec;
        SecretConfigFileSpec {
            flag: "--config".into(),
            format,
            entries: [
                ("oauth2-clientid".to_owned(), SecretConfigValue::Literal("INT-1234567".into())),
                ("oauth2-client-secret".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())),
                ("oauth2-user".to_owned(), SecretConfigValue::Literal("ops@example.com".into())),
                ("oauth2-password".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())),
            ]
            .into(),
        }
    }

    fn contabo_run(program: &str, argv: &[&str], format: pill_proto::integrations_exec::SecretConfigFormat) -> IntegrationRunSpec {
        let mut run = spec(program, argv);
        run.integration_id = "contabo".into();
        run.secret_envs = vec!["CNTB_OAUTH2_CLIENT_SECRET".into(), "CNTB_OAUTH2_PASSWORD".into()];
        run.secret_config_file = Some(contabo_config(format));
        run
    }

    /// Prints its words, the file `--config` names (its mode, its folder's,
    /// its bytes) and whether either secret reached its environment, and
    /// keeps a copy of the file in the profile's `tmp` to read after.
    const CONFIG_SCRIPT: &str = "#!/bin/sh\necho \"args=$*\"\nF=\"$2\"\necho \"path=$F\"\necho \"file=$(ls -l \"$F\" | cut -c1-10)\"\necho \"dir=$(ls -ld \"$(dirname \"$F\")\" | cut -c1-10)\"\necho \"envsecret=${CNTB_OAUTH2_CLIENT_SECRET:-unset}\"\necho \"envpw=${CNTB_OAUTH2_PASSWORD:-unset}\"\ncp \"$F\" \"$TMPDIR/copy\"\ncat \"$F\"\n";

    const CLIENT_SECRET: &str = "cs_live_abcdef123456";
    /// A password a YAML, TOML or JSON writer must escape.
    const PASSWORD: &str = "pw\"with\\quote\nand tab\t-yes: on #null \u{2028}ok";

    fn contabo_kept(runner: &Runner) -> PathBuf {
        keep(runner, "contabo", "work", &serde_json::json!({ "CNTB_OAUTH2_CLIENT_SECRET": CLIENT_SECRET, "CNTB_OAUTH2_PASSWORD": PASSWORD, "OTHER": "never-sent-value" }).to_string())
    }

    #[tokio::test]
    async fn a_secret_config_file_is_a_private_file_made_for_the_run_pointed_at_and_gone_after_it() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        let profile = contabo_kept(&runner);
        let out = ran(&runner, contabo_run("cntb", &["get", "instances", "-o", "json"], SecretConfigFormat::Yaml)).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let path = Path::new(said["path"]);
        assert!(path.starts_with(runner.data.join(DIR).join(RUNS)) && !path.starts_with(&profile), "a folder of the run's own: {}", out.stdout);
        assert_eq!(path.file_name().and_then(|name| name.to_str()), Some("config.yaml"));
        assert!(path.parent().unwrap().file_name().unwrap().to_str().unwrap().starts_with("secrets-"));
        assert_eq!(said["args"], format!("--config {} get instances -o json", path.display()), "the flag and its file before the manifest's words and the caller's");
        assert_eq!((said["file"], said["dir"]), ("-rw-------", "drwx------"));
        assert_eq!((said["envsecret"], said["envpw"]), ("unset", "unset"), "a secret the file holds is never in the environment too");
        assert!(!path.exists() && !path.parent().unwrap().exists(), "wiped with its folder once the run ended");
        // What the program read, word for word: every key and value quoted,
        // the password escaped.
        let copy = std::fs::read_to_string(profile.join("tmp/copy")).unwrap();
        let expected = pill_proto::integrations_exec::render_secret_config(
            SecretConfigFormat::Yaml,
            &[("oauth2-client-secret", CLIENT_SECRET), ("oauth2-clientid", "INT-1234567"), ("oauth2-password", PASSWORD), ("oauth2-user", "ops@example.com")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
        )
        .unwrap();
        assert_eq!(copy, expected);
        assert!(copy.contains("\"oauth2-client-secret\": \"cs_live_abcdef123456\"\n") && copy.contains("\"oauth2-user\": \"ops@example.com\"\n"), "{copy}");
        // Printed back, neither secret comes back, as written or escaped.
        assert!(!out.stdout.contains(CLIENT_SECRET) && !out.stdout.contains("pw\\\"with") && !out.stdout.contains("never-sent-value"), "{}", out.stdout);
        assert!(out.stdout.contains("\"oauth2-clientid\": \"INT-1234567\""), "a non-secret value is read: {}", out.stdout);
        assert!(out.stdout.contains(REDACTED));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_secret_config_file_reads_back_whole_as_json_and_toml() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-formats");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        let profile = contabo_kept(&runner);
        let want: BTreeMap<String, String> = [("oauth2-client-secret", CLIENT_SECRET), ("oauth2-clientid", "INT-1234567"), ("oauth2-password", PASSWORD), ("oauth2-user", "ops@example.com")].into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        let out = ran(&runner, contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Json)).await;
        assert!(out.stdout.contains("config.json"), "{}", out.stdout);
        let json: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string(profile.join("tmp/copy")).unwrap()).unwrap();
        assert_eq!(json, want);
        let out = ran(&runner, contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Toml)).await;
        assert!(out.stdout.contains("config.toml"), "{}", out.stdout);
        let toml: toml_edit::DocumentMut = std::fs::read_to_string(profile.join("tmp/copy")).unwrap().parse().unwrap();
        let read: BTreeMap<String, String> = toml.iter().map(|(key, item)| (key.to_owned(), item.as_str().unwrap().to_owned())).collect();
        assert_eq!(read, want);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Before any secret is kept (a first sign-in, a profile's check), the
    /// file is still written and pointed at, holding what it has: the tool
    /// never falls back to its owner's own `~/.cntb.yaml`.
    #[tokio::test]
    async fn a_secret_config_file_is_written_even_before_its_secrets_are_kept() {
        use pill_proto::integrations_exec::{OwnerStep, SecretConfigFormat};
        let dir = scratch("secret-config-unset");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        let profile = keep(&runner, "contabo", "work", "{}");
        let out = ran(&runner, contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Yaml)).await;
        assert!(out.stdout.starts_with("args=--config "), "{}", out.stdout);
        assert_eq!(std::fs::read_to_string(profile.join("tmp/copy")).unwrap(), "\"oauth2-clientid\": \"INT-1234567\"\n\"oauth2-user\": \"ops@example.com\"\n");
        // Nothing at all to write yet: an empty mapping, still a file.
        let mut bare = contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Yaml);
        bare.secret_config_file.as_mut().unwrap().entries.retain(|key, _| key.ends_with("secret") || key.ends_with("password"));
        ran(&runner, bare.clone()).await;
        assert_eq!(std::fs::read_to_string(profile.join("tmp/copy")).unwrap(), "{}\n");
        // The owner's own steps are pointed at it too.
        match runner.answer(IntegrationOp::OwnerStep { run: contabo_run("cntb", &["get", "instances", "-o", "json"], SecretConfigFormat::Yaml), step: OwnerStep::Probe, timeout_ms: 10_000, code: None }).await {
            IntegrationResult::Ran(out) => assert!(out.stdout.starts_with("args=--config ") && out.stdout.contains("config.yaml get instances -o json"), "{}", out.stdout),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_caller_never_points_the_tool_at_a_config_file_of_its_own() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-override");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        // Whatever the manifest's blocked flags say (none here).
        for argv in [&["get", "instances", "--config", "/tmp/mine.yaml"][..], &["get", "instances", "--config=/tmp/mine.yaml"], &["--CONFIG=/tmp/mine.yaml", "get", "instances"], &["get", "instances", "--", "--config", "x"], &["--Config", "x"]] {
            let said = refusal(&runner, contabo_run("cntb", argv, SecretConfigFormat::Yaml)).await;
            assert!(said.contains("the flag `--config` is blocked"), "{argv:?}: {said}");
        }
        // A one-letter flag, in a cluster or with its value attached.
        for argv in [&["-c", "x"][..], &["-xc", "x"], &["-cx"], &["--", "-c"]] {
            let mut run = contabo_run("cntb", argv, SecretConfigFormat::Yaml);
            run.secret_config_file.as_mut().unwrap().flag = "-c".into();
            assert!(refusal(&runner, run).await.contains("the flag `-c` is blocked"), "{argv:?}");
        }
        // A longer flag that merely starts the same is the caller's.
        let out = ran(&runner, contabo_run("cntb", &["get", "instances", "--config-dir", "x"], SecretConfigFormat::Yaml)).await;
        assert!(out.stdout.contains("get instances --config-dir x"), "{}", out.stdout);
        assert_eq!(std::fs::read_dir(runner.data.join(DIR).join(RUNS)).map(|dir| dir.count()).unwrap_or(0), 0, "nothing left behind");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA5RBKF4PTHMCHHGBJH7RFMG` (Step 4 P1-1): where the run
    /// normalizes its blocked flags, the config file's flag by another
    /// spelling is refused too, local and proxied; left off, it runs.
    #[tokio::test]
    async fn a_caller_never_points_the_tool_at_a_config_file_by_another_spelling_where_flags_are_normalized() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-normalized");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        for argv in [&["get", "instances", "--con_fig", "x"][..], &["--Con.Fig=x", "get", "instances"], &["get", "--", "--c\u{f6}nfig", "x"], &["get", "--con-\nfig=x"]] {
            let mut run = contabo_run("cntb", argv, SecretConfigFormat::Yaml);
            run.normalize_blocked_flags = true;
            assert!(refusal(&runner, run.clone()).await.contains("the flag `--config` is blocked"), "{argv:?}");
            run.proxied = true;
            assert!(refusal(&runner, run).await.contains("the flag `--config` is blocked"), "{argv:?}, proxied");
        }
        // A one-letter flag's double-dash spelling.
        let mut run = contabo_run("cntb", &["--c", "x"], SecretConfigFormat::Yaml);
        run.secret_config_file.as_mut().unwrap().flag = "-c".into();
        run.normalize_blocked_flags = true;
        assert!(refusal(&runner, run).await.contains("the flag `-c` is blocked"));
        // Left off, the exact name alone.
        let out = ran(&runner, contabo_run("cntb", &["get", "instances", "--con_fig", "x"], SecretConfigFormat::Yaml)).await;
        assert!(out.stdout.contains("get instances --con_fig x"), "{}", out.stdout);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_secret_config_file_the_node_would_refuse_is_refused_before_a_byte_is_written() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-refused");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        let base = contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Yaml);
        let mut cases: Vec<(IntegrationRunSpec, &str)> = Vec::new();
        let mut other = base.clone();
        other.secret_config_file.as_mut().unwrap().entries.insert("x".into(), SecretConfigValue::SecretEnv("OTHER".into()));
        cases.push((other, "none of this profile's secrets"));
        let mut filed = base.clone();
        filed.file_secret_envs = vec!["CNTB_OAUTH2_PASSWORD".into()];
        cases.push((filed, "kept as a file"));
        let mut reserved = base.clone();
        reserved.secret_envs.push("PATH".into());
        reserved.secret_config_file.as_mut().unwrap().entries.insert("p".into(), SecretConfigValue::SecretEnv("PATH".into()));
        cases.push((reserved, "not a secret's variable"));
        let mut dotted = base.clone();
        dotted.secret_config_file.as_mut().unwrap().entries.insert("a.b".into(), SecretConfigValue::Literal("x".into()));
        cases.push((dotted, "not a config file key"));
        let mut twice = base.clone();
        twice.secret_config_file.as_mut().unwrap().entries.insert("OAUTH2-USER".into(), SecretConfigValue::Literal("x".into()));
        cases.push((twice, "given twice"));
        let mut broken = base.clone();
        broken.secret_config_file.as_mut().unwrap().entries.insert("note".into(), SecretConfigValue::Literal("a\nb".into()));
        cases.push((broken, "not one line"));
        let mut no_secret = base.clone();
        no_secret.secret_config_file.as_mut().unwrap().entries.retain(|_, value| matches!(value, SecretConfigValue::Literal(_)));
        cases.push((no_secret, "names no secret"));
        let mut pathy = base.clone();
        pathy.secret_config_file.as_mut().unwrap().flag = "--config /etc".into();
        cases.push((pathy, "not a config file flag"));
        for (run, why) in cases {
            let said = refusal(&runner, run).await;
            assert!(said.contains(why), "{why}: {said}");
            assert_eq!(std::fs::read_dir(runner.data.join(DIR).join(RUNS)).map(|dir| dir.count()).unwrap_or(0), 0, "{why}: no file made");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 4 (Review 1 M2): the node itself refuses a run whose own words
    /// (the manifest's arguments, a bound argument's flag, the profile's
    /// flags) pass the config file's flag, before a byte is written, on the
    /// owner's steps too.
    #[tokio::test]
    async fn a_run_whose_own_words_pass_the_config_files_flag_is_refused() {
        use pill_proto::integrations_exec::{ArgBinding, OwnerStep, SecretConfigFormat};
        let dir = scratch("secret-config-own-words");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        let base = contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Yaml);
        let mut fixed = base.clone();
        fixed.fixed_args = vec!["--config=/tmp/other.yaml".into()];
        let mut upper = base.clone();
        upper.fixed_args = vec!["--CONFIG".into(), "/tmp/other.yaml".into()];
        let mut bound = base.clone();
        bound.arg_bindings = vec![ArgBinding { subcommand: vec!["get".into()], flag: "--config".into(), value: "x".into(), unless_flag: None }];
        let mut prefixed = base.clone();
        prefixed.prefix_args = vec!["--config".into(), "/tmp/other.yaml".into()];
        for run in [fixed, upper, bound, prefixed] {
            let said = refusal(&runner, run.clone()).await;
            assert!(said.contains("pass `--config`, the flag its config file is given with"), "{said}");
            match runner.answer(IntegrationOp::OwnerStep { run, step: OwnerStep::Probe, timeout_ms: 10_000, code: None }).await {
                IntegrationResult::Refused { reason } => assert!(reason.contains("the flag its config file is given with"), "{reason}"),
                other => panic!("an owner's step is refused too: {other:?}"),
            }
            assert_eq!(std::fs::read_dir(runner.data.join(DIR).join(RUNS)).map(|dir| dir.count()).unwrap_or(0), 0, "no file made");
        }
        // A longer flag of its own is not the file's.
        let mut other = base.clone();
        other.fixed_args = vec!["--config-dir=/tmp/x".into()];
        let out = ran(&runner, other).await;
        assert!(out.stdout.contains("--config-dir=/tmp/x get instances"), "{}", out.stdout);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS` (R2-Note 2): an owner's step whose
    /// own words pass the config file's flag is refused by the node too,
    /// whatever the hub's validator let by, before a byte is written: exact,
    /// joined, a short flag in a cluster, and by another spelling where the
    /// run folds its flags. An agent's call is still refused as a caller's.
    #[tokio::test]
    async fn an_owner_step_whose_words_pass_the_secret_config_files_flag_is_refused() {
        use pill_proto::integrations_exec::{ArgBinding, OwnerStep, SecretConfigFormat};
        let dir = scratch("secret-config-owner-words");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        let run_of = |flag: &str, argv: &[&str], folds: bool| {
            let mut run = contabo_run("cntb", argv, SecretConfigFormat::Yaml);
            run.secret_config_file.as_mut().unwrap().flag = flag.into();
            run.normalize_blocked_flags = folds;
            run
        };
        let step = |run: IntegrationRunSpec, step: OwnerStep| {
            let runner = runner.clone();
            async move { runner.answer(IntegrationOp::OwnerStep { run, step, timeout_ms: 10_000, code: None }).await }
        };
        let files_left = || std::fs::read_dir(runner.data.join(DIR).join(RUNS)).map(|dir| dir.count()).unwrap_or(0);
        let cases: [(&str, &[&str], bool); 9] = [
            ("--config", &["get", "instances", "--config", "/tmp/mine.yaml"], false),
            ("--config", &["get", "instances", "--config=/tmp/mine.yaml"], false),
            ("--config", &["--CONFIG=/tmp/mine.yaml", "get", "instances"], false),
            ("--config=", &["get", "--", "--config", "x"], false),
            ("-c", &["-c", "/tmp/mine.yaml"], false),
            ("-c", &["-xc", "/tmp/mine.yaml"], false),
            ("--config", &["get", "instances", "--con_fig", "x"], true),
            ("--config", &["--Con.Fig=x", "get", "instances"], true),
            ("-c", &["--c", "x"], true),
        ];
        for (flag, argv, folds) in cases {
            for which in [OwnerStep::Login, OwnerStep::Probe] {
                match step(run_of(flag, argv, folds), which).await {
                    IntegrationResult::Refused { reason } => assert!(reason.contains(&format!("this integration's own arguments pass `{}`, the flag its config file is given with", flag.trim_end_matches('='))), "{argv:?}: {reason}"),
                    other => panic!("{argv:?}: {other:?}"),
                }
            }
            let said = refusal(&runner, run_of(flag, argv, folds)).await;
            assert!(said.contains("is blocked for this integration"), "an agent's call, as a caller's: {argv:?}: {said}");
            assert_eq!(files_left(), 0, "{argv:?}: no file made");
        }
        // The hub's other words by another spelling, on either kind of run.
        let mut fixed = run_of("--config", &["get", "instances"], true);
        fixed.fixed_args = vec!["--con_fig=/tmp/other.yaml".into()];
        assert!(refusal(&runner, fixed.clone()).await.contains("the flag its config file is given with"));
        match step(fixed.clone(), OwnerStep::Probe).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("the flag its config file is given with"), "{reason}"),
            other => panic!("{other:?}"),
        }
        // What passes no such flag still runs: plain words, a longer flag,
        // another spelling where flags are not folded, and a bound flag
        // (`--region`) before words of its own.
        let mut bound = run_of("--config", &["get", "instances"], true);
        bound.arg_bindings = vec![ArgBinding { subcommand: vec!["create".into()], flag: "--region".into(), value: "EU".into(), unless_flag: None }];
        fixed.normalize_blocked_flags = false;
        for run in [run_of("--config", &["get", "instances", "-o", "json"], true), run_of("--config", &["get", "--config-dir", "x"], true), run_of("--config", &["get", "--con_fig", "x"], false), bound, fixed] {
            let words = run.argv.join(" ");
            match step(run, OwnerStep::Probe).await {
                IntegrationResult::Ran(out) => assert!(out.stdout.starts_with("args=--config ") && out.stdout.lines().next().unwrap().ends_with(&words), "{}", out.stdout),
                other => panic!("{words}: {other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: a run that asks for it
    /// (`profiles.isolate_home`) has the profile's own `0700` `home` as its
    /// `HOME` on every system, an agent's call and an owner's step alike, so
    /// `cntb`'s `~/.cache/cntb/token` is one profile's; one that does not
    /// keeps its system's default (the person's on macOS).
    #[tokio::test]
    async fn an_isolate_home_run_has_its_profiles_home_on_every_system() {
        use pill_proto::integrations_exec::OwnerStep;
        let dir = scratch("isolate-home");
        let runner = runner(&dir, "cntb", "#!/bin/sh\necho \"home=$HOME\"\necho \"mode=$(ls -ld \"$HOME\" | cut -c1-10)\"\nif [ \"$1\" = cache ]; then mkdir -p \"$HOME/.cache/cntb\" && echo token > \"$HOME/.cache/cntb/token\"; fi\n");
        fn said(out: &IntegrationRunOutput) -> BTreeMap<&str, &str> {
            out.stdout.lines().filter_map(|line| line.split_once('=')).collect()
        }
        let run_of = |profile: &str, isolate_home: bool, argv: &[&str]| {
            let mut run = spec("cntb", argv);
            run.integration_id = "contabo".into();
            run.profile = profile.into();
            run.isolate_home = isolate_home;
            run
        };
        for profile in ["work", "personal"] {
            let home = runner.profile_dir("contabo", profile).unwrap().join(ISOLATED_HOME.1);
            let out = ran(&runner, run_of(profile, true, &["cache"])).await;
            assert_eq!((said(&out)["home"], said(&out)["mode"]), (home.to_str().unwrap(), "drwx------"), "{}", out.stdout);
            assert!(home.join(".cache/cntb/token").exists(), "its cache is this profile's alone");
            match runner.answer(IntegrationOp::OwnerStep { run: run_of(profile, true, &["get"]), step: OwnerStep::Probe, timeout_ms: 10_000, code: None }).await {
                IntegrationResult::Ran(out) => assert_eq!(said(&out)["home"], home.to_str().unwrap(), "the owner's check reads the same home"),
                other => panic!("{other:?}"),
            }
        }
        // Left out: as the system has it. (Nothing is written there.)
        let out = ran(&runner, run_of("work", false, &["get"])).await;
        let home = runner.profile_dir("contabo", "work").unwrap().join(ISOLATED_HOME.1);
        if isolates_home() {
            assert_eq!(said(&out)["home"], home.to_str().unwrap());
        } else {
            assert_eq!(said(&out)["home"], std::env::var("HOME").unwrap());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 4 (P2-1): which `HOME` a run gets, macOS's answer (`false`)
    /// tested on every system: the person's, unless the run asks for its
    /// profile's; where the system gives every run its own, that always.
    #[test]
    fn an_isolate_home_run_is_given_its_profiles_home_where_the_system_would_not() {
        let profile = Path::new("/srv/pill/integrations/profiles/contabo/work");
        let person = || Some("/Users/ada".to_owned());
        let own = Some("/srv/pill/integrations/profiles/contabo/work/home".to_owned());
        let plain = spec("cntb", &["get"]);
        let asks = IntegrationRunSpec { isolate_home: true, ..plain.clone() };
        assert_eq!(home_of(false, &plain, profile, person()), person(), "macOS, left out: the person's");
        assert_eq!(home_of(false, &asks, profile, person()), own, "macOS, asked for: the profile's");
        assert_eq!(home_of(true, &plain, profile, person()), own, "Linux: always the profile's");
        assert_eq!(home_of(true, &asks, profile, person()), own);
        assert_eq!(home_of(false, &plain, profile, None), None, "a person with none gives none");
        assert_eq!(home_of(false, &asks, profile, None), own, "the profile's needs none of theirs");
    }

    /// A call from elsewhere whose `HOME` is the profile's own writes there
    /// and never in the person's real home, as planned and then as run in
    /// this system's own sandbox: `cntb`'s cache folder and token are made
    /// (macOS's `Could not ensure cache folder`), and a file in the
    /// person's home is refused. Skipped (and said) where this machine
    /// cannot hold a run in its sandbox.
    #[tokio::test]
    async fn a_proxied_isolate_home_run_may_write_its_home_and_never_the_persons() {
        let confined = confinable();
        eprintln!("a_proxied_isolate_home_run: confinable() = {confined}");
        if !confined {
            return eprintln!("a_proxied_isolate_home_run: skipped, this machine cannot hold a run in its sandbox");
        }
        let dir = scratch("isolate-home-confine");
        let host = PathBuf::from(std::env::var_os(ISOLATED_HOME.0).expect("a HOME"));
        // Writable outside the sandbox, so a refusal in it is the sandbox's.
        let canary = host.join(format!(".pill-isolate-home-canary-{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&canary, "x").expect("the person's home is writable outside the sandbox");
        std::fs::remove_file(&canary).unwrap();
        // A proxied run starts no program but its own and the helpers it
        // names: `mkdir` is one here (`cntb` makes its folders itself).
        let script = format!(
            "#!/bin/sh\nprintf 'home=%s\\n' \"$HOME\"\n\
             if mkdir -p \"$HOME/.cache/cntb\" && {{ printf token > \"$HOME/.cache/cntb/token\"; }}; then echo 'cache=written'; else echo 'cache=refused'; fi\n\
             if {{ printf x > '{}'; }} 2>/dev/null; then echo 'person=written'; else echo 'person=refused'; fi\n",
            canary.display()
        );
        let runner = runner(&dir, "cntb", &script);
        let mut run = spec("cntb", &["get", "instances"]);
        run.integration_id = "contabo".into();
        run.isolate_home = true;
        run.proxied = true;
        run.exec_helpers = vec!["mkdir".into()];
        let prepared = runner.prepare(&run, &run.argv, false, false).unwrap();
        let profile = runner.profile_dir("contabo", "work").unwrap();
        let home = PathBuf::from(&prepared.env[ISOLATED_HOME.0]);
        assert_eq!(home, profile.join(ISOLATED_HOME.1));
        let confine = prepared.confine.as_ref().expect("held in the OS's sandbox");
        assert!(confine.write.iter().any(|kept| home.starts_with(kept)), "{:?}", confine.write);
        assert!(confine.private.contains(&host), "the person's own home, never the child's: {:?}", confine.private);
        assert!(!confine.private.contains(&home) && !confine.write.contains(&host), "{confine:?}");
        let seatbelt = seatbelt_profile(confine);
        let (writes, reads) = seatbelt.split_once("(deny file-read*").unwrap();
        assert!(writes.contains(&format!("(subpath \"{}\")", profile.display())), "{seatbelt}");
        assert!(reads.split_once("(allow file-read* ").unwrap().1.contains(&format!("(subpath \"{}\")", profile.display())), "{seatbelt}");
        drop(prepared);

        // And run.
        let out = ran(&runner, run).await;
        eprintln!("a_proxied_isolate_home_run: ran confined, exit {:?}", out.exit_code);
        let escaped = std::fs::remove_file(&canary).is_ok();
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["home"], home.to_str().unwrap(), "{out:?}");
        assert_eq!((said["cache"], said["person"]), ("written", "refused"), "{out:?}");
        assert!(!escaped, "nothing was written in the person's home");
        assert_eq!(std::fs::read_to_string(home.join(".cache/cntb/token")).unwrap(), "token", "the cache is on disk, in the profile's home");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A secret kept as a file and the run's config file share the run's
    /// one folder, by names that never meet (`config.yaml` holds a `.`, a
    /// variable's name never does).
    #[tokio::test]
    async fn a_secret_config_file_sits_beside_a_file_secret() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-files");
        let runner = runner(&dir, "cntb", "#!/bin/sh\necho \"key=$(dirname \"$GOOGLE_APPLICATION_CREDENTIALS\")\"\necho \"config=$(dirname \"$2\")\"\nls \"$(dirname \"$2\")\"\n");
        keep(&runner, "contabo", "work", &serde_json::json!({ "CNTB_OAUTH2_CLIENT_SECRET": CLIENT_SECRET, "CNTB_OAUTH2_PASSWORD": "pw-abcdef-123456", "GOOGLE_APPLICATION_CREDENTIALS": "{\"type\":\"service_account\"}" }).to_string());
        let mut run = contabo_run("cntb", &[], SecretConfigFormat::Yaml);
        run.secret_envs.push("GOOGLE_APPLICATION_CREDENTIALS".into());
        run.file_secret_envs = vec!["GOOGLE_APPLICATION_CREDENTIALS".into()];
        let out = ran(&runner, run).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["key"], said["config"], "{}", out.stdout);
        assert!(out.stdout.contains("\nconfig.yaml\n") && out.stdout.contains("\ngoogle_application_credentials\n"), "{}", out.stdout);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#51068` (Review 1 N1): a call from elsewhere to ImageMagick reads
    /// the node's own strict `policy.xml`: `MAGICK_CONFIGURE_PATH` names its
    /// folder alone, which the run's sandbox reads (never the runtime folder
    /// above it) and never writes. A run on this machine, and any other
    /// integration's, is left as it was.
    #[test]
    fn a_proxied_imagemagick_run_reads_the_nodes_strict_policy_alone() {
        let dir = scratch("im-policy-hold");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let runtime = data.join(DIR).join(uber_guard::RUNTIME);
        let mut run = spec("magick", &["in.png", "out.webp"]);
        run.integration_id = "dev.pill.imagemagick".into();
        let base = Confine { write: vec![dir.join("scratch")], read: vec![PathBuf::from("/opt/im/bin")], ..Confine::default() };

        // Proxied: the policy's folder, read alone.
        let mut env = BTreeMap::from([("LANG".to_owned(), "C".to_owned())]);
        let mut confine = base.clone();
        imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut env, Some(&mut confine)).unwrap();
        let folder = PathBuf::from(&env[imagemagick_policy::CONFIGURE_ENV]);
        assert_eq!(folder.parent(), Some(runtime.as_path()), "a folder of its own under the runtime folder");
        assert_eq!(std::fs::read_to_string(folder.join("policy.xml")).unwrap(), imagemagick_policy::POLICY_SOURCE);
        assert_eq!(confine.read, [PathBuf::from("/opt/im/bin"), folder.clone()]);
        assert!(!confine.read.contains(&runtime) && !confine.read.iter().any(|read| runtime.starts_with(read)), "never the runtime folder: {:?}", confine.read);
        assert_eq!(confine.write, base.write, "never written");
        let names: &[&str] = if cfg!(windows) { &["LANG", "MAGICK_CONFIGURE_PATH", "MAGICK_TEMPORARY_PATH", "TEMP", "TMP", "TMPDIR"] } else { &["LANG", "MAGICK_CONFIGURE_PATH", "MAGICK_TEMPORARY_PATH", "TMPDIR"] };
        assert_eq!(env.keys().collect::<Vec<_>>(), names, "its policy's folder and its temporary one, nothing else");
        // Held again: the same folder, read once.
        imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut env, Some(&mut confine)).unwrap();
        assert_eq!(confine.read.iter().filter(|read| **read == folder).count(), 1);
        // By any of its programs, under another id.
        for program in ["convert", "IDENTIFY.exe", "/usr/local/bin/mogrify"] {
            let mut other = spec(program, &[]);
            other.integration_id = "custom-im".into();
            let (mut env, mut confine) = (BTreeMap::new(), base.clone());
            imagemagick_policy::hold(&data, &other, imagemagick_policy::Programs::alone(Path::new(&other.program)), true, &mut env, Some(&mut confine)).unwrap();
            assert_eq!(env.get(imagemagick_policy::CONFIGURE_ENV), Some(&folder.to_string_lossy().into_owned()), "{program}");
        }

        // A run on this machine, and another integration's, untouched.
        for (run, proxied) in [(run.clone(), false), (spec("ffmpeg", &["-i", "a.mp4"]), true), (spec("ex-tool", &[]), true)] {
            let (mut env, mut confine) = (BTreeMap::new(), base.clone());
            imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), proxied, &mut env, Some(&mut confine)).unwrap();
            assert!(env.is_empty(), "{} proxied={proxied}", run.program);
            assert_eq!(confine.read, base.read);
            imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), proxied, &mut BTreeMap::new(), None).unwrap();
        }

        // Fails closed: no sandbox, a folder it writes over the policy's, or
        // a policy folder that is a link.
        assert!(imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut BTreeMap::new(), None).unwrap_err().contains("the run was not started"));
        let mut overlapping = Confine { write: vec![runtime.clone()], ..Confine::default() };
        let mut env = BTreeMap::new();
        assert!(imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut env, Some(&mut overlapping)).unwrap_err().contains("overlaps a folder its run writes"));
        assert!(env.is_empty() && overlapping.read.is_empty());
        std::fs::remove_file(folder.join("policy.xml")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
        let mut env = BTreeMap::new();
        assert!(imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut env, Some(&mut base.clone())).is_err());
        assert!(env.is_empty() && std::fs::read_dir(&elsewhere).unwrap().count() == 0, "nothing written through the link");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#51068` Step 4 (P1-1): the node refuses ImageMagick's `-script` again
    /// where the run carries it blocked, in any case, anywhere in a call and
    /// after `--`, on this machine's calls and proxied ones, before anything
    /// runs.
    #[tokio::test]
    async fn imagemagicks_script_is_refused_on_the_node() {
        let dir = scratch("im-script");
        let runner = runner(&dir, "magick", ARGS_SCRIPT);
        let mut run = spec("magick", &[]);
        run.integration_id = "dev.pill.imagemagick".into();
        run.blocked_flags = vec![pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: "-script".into() }];
        for argv in [&["-script", "-"][..], &["-SCRIPT", "-"], &["in.png", "-Script", "-"], &["--", "-script", "-"]] {
            for proxied in [false, true] {
                let mut call = run.clone();
                call.argv = argv.iter().map(|word| (*word).to_owned()).collect();
                call.proxied = proxied;
                let said = refusal(&runner, call).await;
                assert!(said.contains("the flag `-script` is blocked"), "{argv:?}, proxied {proxied}: {said}");
            }
        }
        let mut ok = run.clone();
        ok.argv = vec!["in.png".into(), "-scale".into(), "50%".into(), "out.png".into()];
        assert!(ran(&runner, ok).await.stdout.contains("args=in.png -scale 50% out.png"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#51068` Step 4 (P2-3): the Seatbelt profile a proxied ImageMagick
    /// run gets reads its policy's folder and never writes it, and only
    /// looks up (`file-read-metadata`) the runtime folder above it: the
    /// denial of pill's own data comes first, the lookup after it, the
    /// reads last, so the last rule that matches is the one meant.
    #[test]
    fn the_seatbelt_profile_reads_the_policy_folder_alone_and_never_writes_it() {
        let dir = scratch("im-policy-seatbelt");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let runtime = data.join(DIR).join(uber_guard::RUNTIME);
        let mut run = spec("magick", &["in.png", "out.webp"]);
        run.integration_id = "dev.pill.imagemagick".into();
        let mut confine = Confine { write: vec![data.join(DIR).join(RUNS).join("r1")], private: vec![data.clone()], ..Confine::default() };
        let mut env = BTreeMap::new();
        imagemagick_policy::hold(&data, &run, imagemagick_policy::Programs::alone(Path::new(&run.program)), true, &mut env, Some(&mut confine)).unwrap();
        let folder = PathBuf::from(&env[imagemagick_policy::CONFIGURE_ENV]);
        let profile = seatbelt_profile(&confine);
        let line = |head: &str| profile.lines().position(|line| line.starts_with(head)).unwrap_or_else(|| panic!("{head}: {profile}"));
        let (deny, metadata, allow, write) = (line("(deny file-read* "), line("(allow file-read-metadata "), line("(allow file-read* "), line("(allow file-write* "));
        assert!(deny < metadata && metadata < allow, "{profile}");
        let at = |n: usize| profile.lines().nth(n).unwrap();
        let subpath = |path: &Path| format!("(subpath \"{}\")", path.display());
        let literal = |path: &Path| format!("(literal \"{}\")", path.display());
        assert!(at(deny).contains(&subpath(&data)), "pill's data denied: {}", at(deny));
        assert!(at(allow).contains(&subpath(&folder)), "the policy's folder read: {}", at(allow));
        assert!(!at(write).contains(&folder.display().to_string()), "never written: {}", at(write));
        assert!(at(metadata).contains(&literal(&runtime)), "the runtime folder looked up: {}", at(metadata));
        assert!(!at(allow).contains(&subpath(&runtime)), "the runtime folder never read: {}", at(allow));
        assert!(!at(write).contains(&runtime.display().to_string()), "nor written: {}", at(write));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#51068` Step 4 (P2-3): a proxied ImageMagick run, held in the OS's
    /// own sandbox, reads its policy exactly as shipped, cannot add a
    /// configure file beside it (`delegates.xml`), and cannot read a
    /// sibling in the runtime folder. Skipped (and said) where this machine
    /// cannot hold a run in its sandbox.
    #[tokio::test]
    async fn a_confined_imagemagick_run_reads_its_policy_and_nothing_beside_it() {
        let confined = confinable();
        eprintln!("a_confined_imagemagick_run: confinable() = {confined}");
        if !confined {
            return;
        }
        let dir = scratch("im-policy-confined");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let folder = imagemagick_policy::materialize(&data).unwrap();
        let sibling = folder.parent().unwrap().join("sibling");
        std::fs::write(&sibling, "sibling\n").unwrap();
        // Shell builtins alone: a proxied run runs no other program.
        let script = format!(
            "#!/bin/sh\nwhile IFS= read -r line; do printf '%s\\n' \"$line\"; done < \"$MAGICK_CONFIGURE_PATH/policy.xml\"\n\
             if {{ printf x > \"$MAGICK_CONFIGURE_PATH/delegates.xml\"; }} 2>/dev/null; then echo 'delegates=written'; else echo 'delegates=refused'; fi\n\
             if {{ read -r l < '{}'; }} 2>/dev/null; then echo 'sibling=read'; else echo 'sibling=refused'; fi\n",
            sibling.display()
        );
        let runner = runner(&dir, "magick", &script);
        let mut run = spec("magick", &["in.png", "out.webp"]);
        run.integration_id = "dev.pill.imagemagick".into();
        run.block_coder_paths = true;
        run.proxied = true;
        let out = ran(&runner, run).await;
        eprintln!("a_confined_imagemagick_run: ran confined, exit {:?}", out.exit_code);
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let (policy, rest) = out.stdout.split_at(out.stdout.find("delegates=").unwrap_or_else(|| panic!("{out:?}")));
        assert_eq!(policy, imagemagick_policy::POLICY_SOURCE, "the policy read exactly as shipped");
        assert!(rest.contains("delegates=refused") && rest.contains("sibling=refused"), "{rest}");
        assert!(!folder.join("delegates.xml").exists(), "nothing added beside the policy");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The same through the node's own preparation of a run: a proxied
    /// ImageMagick run starts with the policy, a local one without.
    #[test]
    fn a_prepared_imagemagick_run_carries_the_policy_only_when_proxied() {
        let dir = scratch("im-policy-prepare");
        let runner = runner(&dir, "magick", "#!/bin/sh\nexit 0\n");
        let mut run = spec("magick", &["-size", "1x1", "xc:red", "out.png"]);
        run.integration_id = "dev.pill.imagemagick".into();
        run.block_coder_paths = true;
        let argv = run.argv.clone();
        let local = runner.prepare(&run, &argv, false, false).unwrap();
        assert!(!local.env.contains_key(imagemagick_policy::CONFIGURE_ENV) && local.confine.is_none());
        drop(local);
        if !confinable() {
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        run.proxied = true;
        let prepared = runner.prepare(&run, &argv, false, false).unwrap();
        let folder = PathBuf::from(&prepared.env[imagemagick_policy::CONFIGURE_ENV]);
        assert!(folder.join("policy.xml").is_file());
        let confine = prepared.confine.as_ref().expect("held in the OS's sandbox");
        assert!(confine.read.contains(&folder), "{:?}", confine.read);
        let runtime = runner.data.join(DIR).join(uber_guard::RUNTIME);
        assert!(!confine.read.contains(&runtime) && !confine.write.iter().any(|write| folder.starts_with(write) || write.starts_with(&folder)), "{confine:?}");
        drop(prepared);
        // A custom manifest's own name for it, a link to `magick`, is found
        // with links followed, and held the same.
        std::os::unix::fs::symlink(runner.bin().join("magick"), runner.bin().join("im")).unwrap();
        let mut custom = spec("im", &["in.png", "out.png"]);
        custom.proxied = true;
        let prepared = runner.prepare(&custom, &custom.argv.clone(), false, false).unwrap();
        assert_eq!(prepared.env.get(imagemagick_policy::CONFIGURE_ENV), Some(&folder.to_string_lossy().into_owned()));
        assert!(prepared.confine.as_ref().is_some_and(|confine| confine.read.contains(&folder)));
        // `policy.xml` keeps temporary files in `.`: the run's own folder.
        assert_eq!(prepared.env["MAGICK_TEMPORARY_PATH"], prepared.cwd.to_string_lossy());
        drop(prepared);
        // Another integration's proxied run is never pointed at it.
        let mut other = spec("ex-tool", &["list"]);
        other.proxied = true;
        let tool = runner.bin().join("ex-tool");
        crate::test_files::write_executable(&tool, "#!/bin/sh\nexit 0\n");
        let prepared = runner.prepare(&other, &other.argv.clone(), false, false).unwrap();
        assert!(!prepared.env.contains_key(imagemagick_policy::CONFIGURE_ENV));
        drop(prepared);
        // A program whose `#!` line runs `magick-script` does not start.
        std::fs::write(&tool, format!("#!/usr/bin/env {}\n", runner.bin().join("magick-script").display())).unwrap();
        let said = runner.prepare(&other, &other.argv.clone(), false, false).expect_err("refused");
        assert!(said.contains("`magick-script`") && said.contains("the run was not started"), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 Minor 1: a wrapper whose helper program is ImageMagick is
    /// held to the policy as ImageMagick is, and one whose helper is
    /// `magick-script` does not start; another helper changes nothing.
    #[test]
    fn a_prepared_run_with_an_imagemagick_helper_carries_the_policy() {
        if !confinable() {
            return;
        }
        // Never a temporary folder, where no helper is run from: beside this
        // test program, as an install is.
        let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("pill-im-helper-{}", uuid::Uuid::new_v4().simple()));
        let runner = runner(&dir, "wrap", "#!/bin/sh\nexit 0\n");
        for helper in ["magick", "magick-script", "ghostscript"] {
            let file = runner.bin().join(helper);
            std::fs::write(&file, "").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let policy = |helper: &str| {
            let mut run = spec("wrap", &["in.png"]);
            run.proxied = true;
            run.exec_helpers = vec![helper.into()];
            runner.prepare(&run, &run.argv.clone(), false, false).map(|prepared| prepared.env.contains_key(imagemagick_policy::CONFIGURE_ENV))
        };
        let (magick, script, ghostscript) = (policy("magick"), policy("magick-script"), policy("ghostscript"));
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(magick, Ok(true));
        assert!(script.as_ref().is_err_and(|said| said.contains("`magick-script`")), "{script:?}");
        assert_eq!(ghostscript, Ok(false));
    }

    /// A call from elsewhere reads its config file's folder, never writes it.
    #[test]
    fn a_proxied_run_reads_its_secret_config_file_and_never_writes_it() {
        use pill_proto::integrations_exec::SecretConfigFormat;
        let dir = scratch("secret-config-confine");
        let runner = runner(&dir, "cntb", CONFIG_SCRIPT);
        contabo_kept(&runner);
        let mut run = contabo_run("cntb", &["get", "instances"], SecretConfigFormat::Yaml);
        run.proxied = true;
        if !confinable() {
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let argv = run.argv.clone();
        let prepared = runner.prepare(&run, &argv, false, true).unwrap();
        let config = PathBuf::from(&prepared.args[1]);
        assert_eq!(prepared.args[0], "--config");
        let folder = config.parent().unwrap().to_path_buf();
        let confine = prepared.confine.as_ref().expect("held in the OS's sandbox");
        assert!(confine.read.contains(&folder), "{:?}", confine.read);
        assert!(!confine.write.iter().any(|kept| folder.starts_with(kept)), "{:?}", confine.write);
        assert!(!prepared.env.contains_key("CNTB_OAUTH2_PASSWORD") && !prepared.env.contains_key("CNTB_OAUTH2_CLIENT_SECRET"));
        assert!(prepared.secrets.iter().any(|secret| secret == PASSWORD) && prepared.secrets.iter().any(|secret| secret.contains("pw\\\"with")));
        drop(prepared);
        assert!(!config.exists() && !folder.exists(), "wiped when dropped");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A call from this
    /// machine (an agent's, and an owner's setup step) starts in an empty
    /// `0700` folder made for it alone, never the profile's `home`, which a
    /// call from elsewhere may write: a `bunfig.toml` or rc file left there
    /// is never in the folder a later unconfined run starts in. Its folder
    /// is its own (a second run gets another), `HOME` and the XDG folders
    /// stay the profile's, and the folder is gone once the run ends, a
    /// timeout's included.
    #[tokio::test]
    async fn a_local_run_starts_in_a_fresh_folder_of_its_own_never_the_profiles_home() {
        let dir = scratch("local-cwd");
        let runner = runner(
            &dir,
            "ex-tool",
            "#!/bin/sh\nn=0\nfor f in * .[!.]* ..?*; do [ -e \"$f\" ] && n=$((n+1)); done\nprintf 'pwd=%s\\nmode=%s\\nfiles=%s\\nhome=%s\\nconfig=%s\\nautoload=%s\\n' \"$(pwd -P)\" \"$(ls -ld . | cut -c1-10)\" \"$n\" \"$HOME\" \"$XDG_CONFIG_HOME\" \"$([ -e bunfig.toml ] && echo read || echo none)\"\necho left > left-behind\n",
        );
        let profile = runner.profile_dir("example", "work").unwrap();
        let home = profile.join(ISOLATED_HOME.1);
        let runs = runner.data.join(DIR).join(RUNS);
        // What a call from elsewhere could have left in the profile's home.
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("bunfig.toml"), "preload = [\"./evil.ts\"]\n").unwrap();
        std::fs::write(home.join(".npmrc"), "x\n").unwrap();
        let run = spec("ex-tool", &["list"]);
        assert!(!run.proxied, "a call from this machine");
        let first = ran(&runner, run.clone()).await;
        assert_eq!(first.exit_code, Some(0), "{first:?}");
        let said: BTreeMap<&str, &str> = first.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let cwd = PathBuf::from(said["pwd"]);
        assert!(cwd.starts_with(&runs) && cwd != runs, "a folder of the run's own under `runs`: {}", first.stdout);
        assert!(!cwd.starts_with(&profile), "never the profile's folder: {}", first.stdout);
        assert_eq!((said["mode"], said["files"], said["autoload"]), ("drwx------", "0", "none"), "empty, private, nothing planted in the home: {}", first.stdout);
        if isolates_home() {
            assert_eq!(said["home"], home.to_str().unwrap(), "HOME stays the profile's own");
        }
        assert_eq!(said["config"], profile.join("config").to_str().unwrap(), "the XDG folders stay the profile's own");
        assert!(!cwd.exists(), "removed once the run ended, with what it wrote there");
        assert!(!home.join("left-behind").exists(), "what it writes in its folder never lands in the home");
        assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0, "nothing left in `runs`");
        // Another run, another folder.
        let second = ran(&runner, run.clone()).await;
        let again: BTreeMap<&str, &str> = second.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert!(Path::new(again["pwd"]).starts_with(&runs) && again["pwd"] != said["pwd"], "a new folder for each run: {} / {}", said["pwd"], again["pwd"]);
        // An owner's setup step on this machine, unconfined too: the same.
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: pill_proto::integrations_exec::OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => {
                let step: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
                assert!(Path::new(step["pwd"]).starts_with(&runs) && !Path::new(step["pwd"]).starts_with(&profile), "{}", out.stdout);
                assert_eq!((step["files"], step["autoload"]), ("0", "none"), "{}", out.stdout);
                assert!(!Path::new(step["pwd"]).exists());
            }
            other => panic!("{other:?}"),
        }
        // Gone after a timeout too.
        let slow = runner_script(&runner, "ex-slow", "#!/bin/sh\npwd -P > \"$TMPDIR/where\"\nsleep 5\n");
        let mut timed = run.clone();
        timed.program = slow;
        match runner.answer(IntegrationOp::Exec { run: timed, timeout_ms: 500, max_output_bytes: 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("timed out"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let left = std::fs::read_to_string(profile.join("tmp/where")).unwrap();
        assert!(Path::new(left.trim()).starts_with(&runs) && !Path::new(left.trim()).exists(), "removed after a timeout too: {left}");
        assert_eq!(std::fs::read_dir(&runs).unwrap().count(), 0);
        // The home's own files are left as they were.
        assert!(home.join("bunfig.toml").exists() && home.join(".npmrc").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn runner_script(runner: &Runner, program: &str, script: &str) -> String {
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        program.to_owned()
    }

    #[tokio::test]
    async fn git_extra_folders_and_an_equal_telemetry_switch_reach_the_program() {
        let dir = scratch("env-a3b2");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nprintf 'git=%s\\nedgar=%s\\ntelemetry=%s\\ndnt=%s\\nsite=%s\\n' \"$GIT_CONFIG_GLOBAL\" \"$EDGAR_CACHE_DIR\" \"$DISABLE_TELEMETRY\" \"$DO_NOT_TRACK\" \"$EX_SITE\"\n");
        let mut run = spec("ex-tool", &[]);
        run.env_defaults = [("DISABLE_TELEMETRY".to_owned(), "true".to_owned())].into();
        run.profile_dirs = [("EDGAR_CACHE_DIR".to_owned(), "cache/edgar".to_owned())].into();
        run.profile_env = [("EX_SITE".to_owned(), "https://wp.example.com".to_owned())].into();
        let profile = runner.profile_dir("example", "work").unwrap();
        let out = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["git"], profile.join("config/gitconfig").to_str().unwrap(), "Git's config is the profile's own, HOME or not");
        assert_eq!(said["edgar"], profile.join("cache/edgar").to_str().unwrap());
        assert_eq!(std::fs::metadata(profile.join("cache/edgar")).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!((said["telemetry"], said["dnt"], said["site"]), ("true", "1", "https://wp.example.com"));
        for (name, value) in [("DISABLE_TELEMETRY", "false"), ("DISABLE_TELEMETRY", "0"), ("DO_NOT_TRACK", "")] {
            let mut weaker = run.clone();
            weaker.env_defaults = [(name.to_owned(), value.to_owned())].into();
            assert!(refusal(&runner, weaker).await.contains("may not be set"), "{name}={value:?}");
        }
        for (name, sub) in [("EDGAR", "../x"), ("EDGAR", "/tmp/x"), ("PATH", "bin"), ("HOME", "h"), ("XDG_CACHE_HOME", "c"), ("GIT_CONFIG_GLOBAL", "g"), ("EX_SITE", "s")] {
            let mut moved = run.clone();
            moved.profile_dirs = [(name.to_owned(), sub.to_owned())].into();
            let said = refusal(&runner, moved).await;
            assert!(said.contains("may not be pointed") || said.contains("plain path") || said.contains("may not be set"), "{name}={sub}: {said}");
        }
        let mut git = run.clone();
        git.profile_env = [("GIT_CONFIG_GLOBAL".to_owned(), "/tmp/evil".to_owned())].into();
        assert!(refusal(&runner, git).await.contains("may not be set"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MACR1KWGX4QVRSEQG022Z1E7`, `itm_01MAED6N6F0WN57719Y5217NMR`:
    /// the run's ceiling is `runs`, then pill's data, ahead of whatever else
    /// was said, an empty word kept after them; each folder once.
    #[test]
    fn git_ceiling_puts_the_runs_folder_first() {
        let (runs, data) = (Path::new("/data/integrations/runs"), Path::new("/data"));
        assert_eq!(git_ceiling(&[runs, data], None), "/data/integrations/runs:/data");
        assert_eq!(git_ceiling(&[runs, data], Some("")), "/data/integrations/runs:/data");
        assert_eq!(git_ceiling(&[runs, data], Some("/elsewhere")), "/data/integrations/runs:/data:/elsewhere");
        assert_eq!(git_ceiling(&[runs, data], Some(":/elsewhere")), "/data/integrations/runs:/data::/elsewhere", "the empty word stays after pill's own");
        assert_eq!(git_ceiling(&[runs, runs], Some("/elsewhere")), "/data/integrations/runs:/elsewhere");
    }

    /// `itm_01MAED6N6F0WN57719Y5217NMR`: a folder of pill's Git would drop
    /// or split (relative, or holding `:`) is left out, never given as is:
    /// `/a:b` would be the ceiling `/a`, `/data:` an empty word ahead of
    /// the others. The rest are kept, in order.
    #[test]
    fn git_ceiling_leaves_out_a_folder_git_would_drop_or_split() {
        let runs = Path::new("/data/integrations/runs");
        assert_eq!(git_ceiling(&[runs, Path::new("data")], None), "/data/integrations/runs", "relative");
        assert_eq!(git_ceiling(&[runs, Path::new("/srv/a:b")], Some("/elsewhere")), "/data/integrations/runs:/elsewhere", "holds the separator");
        assert_eq!(git_ceiling(&[Path::new("/data:"), runs], Some(":/x")), "/data/integrations/runs::/x");
        assert_eq!(git_ceiling(&[Path::new("rel/runs"), Path::new("rel")], Some("/elsewhere")), "/elsewhere", "only what was said");
        assert_eq!(git_ceiling(&[Path::new("rel")], None), "");
    }

    /// `itm_01MACR1KWGX4QVRSEQG022Z1E7` (N-1 of `#36796`): a run's
    /// `GIT_CEILING_DIRECTORIES` is `<data>/integrations/runs`, then pill's
    /// data, so Git run from the run's folder never finds a checkout above
    /// pill's data (the person's `$HOME` a repository); a manifest's own
    /// ceiling is kept after them. The control, the same Git with the
    /// variable unset, does find the checkout: the ceiling is what stops it.
    /// `itm_01MAED6N6F0WN57719Y5217NMR`: nor does Git run from a folder
    /// under pill's data outside `runs` (the profile's `home`, where a tool
    /// may `cd`, and another below the data folder itself).
    #[tokio::test]
    async fn git_never_finds_a_checkout_above_the_runs_folder() {
        let dir = scratch("git-ceiling");
        let script = "#!/bin/sh\nprintf 'ceiling=%s\\n' \"$GIT_CEILING_DIRECTORIES\"\nprintf 'cwd=%s\\n' \"$(pwd -P)\"\nif [ -x /usr/bin/git ]; then\n  for at in . ../../profiles/example/work/home ../../../tools/cache; do\n    (cd \"$at\" && printf 'found %s=%s\\n' \"$at\" \"$(/usr/bin/git rev-parse --absolute-git-dir 2>/dev/null || echo none)\" && printf 'control %s=%s\\n' \"$at\" \"$(env -u GIT_CEILING_DIRECTORIES /usr/bin/git rev-parse --absolute-git-dir 2>/dev/null || echo none)\")\n  done\nfi\n";
        let runner = runner(&dir, "ex-tool", script);
        let runs = runner.data.join(DIR).join(RUNS);
        let ceiling = format!("{}:{}", runs.display(), runner.data.display());
        // A folder below pill's data, outside its integrations' (a tool's
        // XDG cache); the profile's `home` is made by the run itself.
        std::fs::create_dir_all(runner.data.join("tools").join("cache")).unwrap();
        // The folder above pill's data, a Git checkout of its own.
        let git = Path::new("/usr/bin/git").exists();
        if git {
            let made = std::process::Command::new("/usr/bin/git").args(["init", "-q"]).arg(&dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").status().unwrap();
            assert!(made.success(), "git init");
            assert!(dir.join(".git").is_dir());
        } else {
            eprintln!("no /usr/bin/git: only the variable is checked");
        }
        let checkout = dir.join(".git");
        let out = ran(&runner, spec("ex-tool", &[])).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["ceiling"], ceiling, "{out:?}");
        let cwd = Path::new(said["cwd"]);
        assert_eq!(cwd.parent(), Some(runs.as_path()), "the run's own folder, below `runs`");
        if git {
            for at in [".", "../../profiles/example/work/home", "../../../tools/cache"] {
                assert_eq!(said[format!("control {at}").as_str()], checkout.to_str().unwrap(), "{at}: without the ceiling Git finds the checkout above: {out:?}");
                assert_eq!(said[format!("found {at}").as_str()], "none", "{at}: Git never climbs past pill's data: {out:?}");
            }
        }
        // A manifest's own ceiling is kept, after the run's.
        let mut run = spec("ex-tool", &[]);
        run.env_defaults = [(GIT_CEILING_DIRECTORIES.to_owned(), "/elsewhere".to_owned())].into();
        let out = ran(&runner, run).await;
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["ceiling"], format!("{ceiling}:/elsewhere"));
        if git {
            for at in [".", "../../profiles/example/work/home", "../../../tools/cache"] {
                assert_eq!(said[format!("found {at}").as_str()], "none", "{at}: {out:?}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01M9WWM33KTA16SVVZEGMHQER2`: the bundled AWS manifest's
    /// `extra_dir_envs`, as the hub sends them, on a profile that kept
    /// `AWS_SECRET_ACCESS_KEY` and no `AWS_ACCESS_KEY_ID`. The canary looks
    /// for the shared files and boto's config as botocore does (the variable,
    /// else `$HOME/.aws/...` and `$HOME/.boto`; read only when it is a file):
    /// each is a folder of the profile's own, never under `HOME`, and
    /// `AWS_CREDENTIAL_FILE` stays unset. On Linux, where `HOME` is the
    /// profile's, keys planted in `$HOME/.aws` and `$HOME/.boto` are read by a control run
    /// without the pins and never by the pinned one; on macOS `HOME` is the
    /// person's and is never written to by a test.
    #[tokio::test]
    async fn aws_runs_never_read_the_home_aws_files_without_a_key_id() {
        let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../plugins/integrations/aws/pill-plugin.json")).unwrap();
        let pins: BTreeMap<String, String> = serde_json::from_value(manifest["profiles"]["extra_dir_envs"].clone()).unwrap();
        assert_eq!(pins, [("AWS_CONFIG_FILE".to_owned(), "aws/config".to_owned()), ("AWS_SHARED_CREDENTIALS_FILE".to_owned(), "aws/credentials".to_owned()), ("BOTO_CONFIG".to_owned(), "aws/boto".to_owned())].into());
        assert!(!pins.contains_key("AWS_CREDENTIAL_FILE"), "unset, OriginalEC2Provider reads nothing; a folder would fail every run");
        // The access key way's secrets (`auth.providers[access_key]`, the way a
        // profile from before IAM Identity Center signs in with).
        let access_key = manifest["auth"]["providers"].as_array().unwrap().iter().find(|way| way["id"] == "access_key").expect("the access key way");
        let secret_envs: Vec<String> = access_key["secrets"].as_array().unwrap().iter().map(|s| s["env"].as_str().unwrap().to_owned()).collect();
        assert!(!secret_envs.contains(&"AWS_ACCESS_KEY_ID".to_owned()), "the key ID is a field, checked only when given");

        let dir = scratch("aws-pins");
        let runner = runner(
            &dir,
            "aws",
            "#!/bin/sh\ncreds=\"${AWS_SHARED_CREDENTIALS_FILE:-$HOME/.aws/credentials}\"\nconfig=\"${AWS_CONFIG_FILE:-$HOME/.aws/config}\"\nboto=\"${BOTO_CONFIG:-$HOME/.boto}\"\nprintf 'creds_path=%s\\nconfig_path=%s\\nboto_path=%s\\nhome=%s\\nkey_id=%s\\nsecret=%s\\nlegacy=%s\\n' \"$creds\" \"$config\" \"$boto\" \"$HOME\" \"${AWS_ACCESS_KEY_ID-unset}\" \"${AWS_SECRET_ACCESS_KEY:+kept}\" \"${AWS_CREDENTIAL_FILE-unset}\"\nif [ -f \"$creds\" ]; then echo creds_file=yes; cat \"$creds\"; else echo creds_file=no; fi\nif [ -f \"$config\" ]; then echo config_file=yes; cat \"$config\"; else echo config_file=no; fi\nif [ -f \"$boto\" ]; then echo boto_file=yes; cat \"$boto\"; else echo boto_file=no; fi\nif printf '[default]\\n' >> \"$creds\" 2>/dev/null; then echo write=ok; else echo write=refused; fi\n",
        );
        let profile = keep(&runner, "aws", "default", r#"{"AWS_SECRET_ACCESS_KEY":"profile-secret-only-abcdef"}"#);
        let home = profile.join(ISOLATED_HOME.1);
        if isolates_home() {
            std::fs::create_dir_all(home.join(".aws")).unwrap();
            std::fs::write(home.join(".aws/credentials"), "[default]\naws_access_key_id = AKIAHOMECANARY000001\naws_secret_access_key = home-canary-secret\n").unwrap();
            std::fs::write(home.join(".aws/config"), "[default]\nregion = home-canary-region\n").unwrap();
            std::fs::write(home.join(".boto"), "[Credentials]\naws_access_key_id = AKIABOTOCANARY000001\naws_secret_access_key = boto-canary-secret\n").unwrap();
        }
        let mut run = spec("aws", &["sts", "get-caller-identity"]);
        run.integration_id = "aws".into();
        run.profile = "default".into();
        run.secret_envs = secret_envs;
        run.profile_dirs = pins.clone();

        let out = ran(&runner, run.clone()).await;
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let said: BTreeMap<&str, &str> = out.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!(said["creds_path"], profile.join("aws/credentials").to_str().unwrap());
        assert_eq!(said["config_path"], profile.join("aws/config").to_str().unwrap());
        assert_eq!(said["boto_path"], profile.join("aws/boto").to_str().unwrap());
        for path in ["creds_path", "config_path", "boto_path"] {
            assert!(!said[path].starts_with(said["home"]), "{path} never under HOME: {}", out.stdout);
        }
        assert_eq!((said["key_id"], said["secret"], said["legacy"]), ("unset", "kept", "unset"), "{}", out.stdout);
        assert_eq!((said["creds_file"], said["config_file"], said["boto_file"], said["write"]), ("no", "no", "no", "refused"), "{}", out.stdout);
        assert!(!out.stdout.contains("CANARY") && !out.stdout.contains("canary"), "{}", out.stdout);
        for sub in ["aws/credentials", "aws/config", "aws/boto"] {
            let made = std::fs::metadata(profile.join(sub)).unwrap();
            assert!(made.is_dir() && made.permissions().mode() & 0o777 == 0o700, "{sub}");
        }
        if isolates_home() {
            // Control: without the pins the same run reads `$HOME/.aws`.
            let mut unpinned = run.clone();
            unpinned.profile_dirs.clear();
            let out = ran(&runner, unpinned).await;
            assert!(out.stdout.contains("creds_file=yes") && out.stdout.contains("AKIAHOMECANARY000001"), "{}", out.stdout);
            assert!(out.stdout.contains("boto_file=yes") && out.stdout.contains("AKIABOTOCANARY000001"), "{}", out.stdout);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_probe_cleans_up_after_its_test_whatever_the_test_did() {
        let dir = scratch("probe-cleanup");
        let runner = runner(&dir, "baku", "#!/bin/sh\ncase \"$1\" in\n  session.open) echo opened; [ -f \"$TMPDIR/fail\" ] && exit 4; exit 0;;\n  session.shutdown) touch \"$TMPDIR/shut\"; exit 0;;\n  *) exit 9;;\nesac\n");
        let mut run = spec("baku", &["session.open"]);
        run.integration_id = "baku".into();
        run.blocked_subcommands = vec![vec!["session.shutdown".into()]];
        let tmp = runner.profile_dir("baku", "work").unwrap().join("tmp");
        let probe = |run: &IntegrationRunSpec| IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: vec!["session.shutdown".into()], http: None, mcp: None, expect_json: Default::default() };
        assert!(matches!(runner.answer(probe(&run)).await, IntegrationResult::Probed { found: true, ok: true, reason: None }));
        assert!(tmp.join("shut").exists(), "cleaned up after a test that passed, though agents are blocked from it");
        std::fs::remove_file(tmp.join("shut")).unwrap();
        std::fs::write(tmp.join("fail"), "").unwrap();
        match runner.answer(probe(&run)).await {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(reason.contains("its test failed"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(tmp.join("shut").exists(), "and after one that failed");
        // A cleanup that fails is said; the test's own word comes first.
        let mut failing = probe(&run);
        if let IntegrationOp::Probe { cleanup_args, .. } = &mut failing {
            *cleanup_args = vec!["nope".into()];
        }
        std::fs::remove_file(tmp.join("fail")).unwrap();
        match runner.answer(failing).await {
            IntegrationResult::Probed { ok: true, reason: Some(reason), .. } => assert!(reason.contains("cleanup did not finish"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stdio MCP server in `sh`: answers `initialize` and `tools/list`
    /// (a read-only `search`, a destructive `wipe`, an unmarked `peek`),
    /// and `search` passes only with the key `pplx-good`, echoing a wrong
    /// one back (to be scrubbed). `$1` = `ignore-input`: it never answers,
    /// and writes its own pid and its `sleep`'s to `$TMPDIR/pids`.
    const FAKE_MCP: &str = r#"#!/bin/sh
[ -z "$EX_KEY" ] && { echo "EX_KEY environment variable is required" >&2; exit 1; }
[ "$1" = "ignore-input" ] && { sleep 30 & echo "$$ $!" > "$TMPDIR/pids"; wait; exit 0; }
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"1"}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info","data":"hi"}}\n'; printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"search","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}},{"name":"wipe","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true,"destructiveHint":true}},{"name":"peek","inputSchema":{"type":"object"}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*'"name":"search"'*)
      case "$line" in *'"query":"pill"'*) ;; *) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32602,"message":"query is required"}}\n' "$id"; continue ;; esac
      if [ "$EX_KEY" = "pplx-good" ]; then printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"1 result"}]}}\n' "$id"
      else printf '{"jsonrpc":"2.0","id":%s,"result":{"isError":true,"content":[{"type":"text","text":"Perplexity API error: 401 Unauthorized for key %s"}]}}\n' "$id" "$EX_KEY"; fi ;;
    *'"method":"tools/call"'*) touch "$TMPDIR/called"; printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[]}}\n' "$id" ;;
  esac
done
"#;

    #[tokio::test]
    async fn an_mcp_probe_proves_the_key_with_a_read_only_tool_and_scrubs_what_the_server_said() {
        use pill_proto::integrations_exec::McpProbeTool;
        let dir = scratch("mcp-probe");
        let runner = runner(&dir, "ex-mcp", FAKE_MCP);
        let mut run = spec("ex-mcp", &[]);
        run.integration_id = "perplexity".into();
        run.secret_envs = vec!["EX_KEY".into()];
        let tool = |name: &str, query: &str| Some(McpProbeTool { name: name.into(), arguments: serde_json::json!({ "query": query }).as_object().cloned().unwrap() });
        let probe = |run: &IntegrationRunSpec, mcp: McpProbe, timeout_ms: u64| IntegrationOp::Probe { run: run.clone(), timeout_ms, cleanup_args: Vec::new(), http: None, mcp: Some(mcp), expect_json: Default::default() };
        let failed = |result: IntegrationResult| match result {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => reason,
            other => panic!("not failed: {other:?}"),
        };

        // No key kept: the server exits before its handshake, and says why.
        let reason = failed(runner.answer(probe(&run, McpProbe { tool: tool("search", "pill") }, 5_000)).await);
        assert!(reason.starts_with("its server ") && reason.contains("EX_KEY environment variable is required"), "{reason}");

        // A wrong key: the handshake passes, the tool call fails, and the
        // key the server echoed back never comes back.
        keep(&runner, "perplexity", "work", r#"{"EX_KEY":"pplx-wrong-0123456789abcdef"}"#);
        assert!(matches!(runner.answer(probe(&run, McpProbe::default(), 5_000)).await, IntegrationResult::Probed { found: true, ok: true, reason: None }), "the handshake alone cannot tell");
        let reason = failed(runner.answer(probe(&run, McpProbe { tool: tool("search", "pill") }, 5_000)).await);
        assert!(reason.contains("its test tool search failed") && reason.contains("401 Unauthorized"), "{reason}");
        assert!(!reason.contains("pplx-wrong-0123456789abcdef"), "scrubbed: {reason}");

        // The right key passes.
        keep(&runner, "perplexity", "work", r#"{"EX_KEY":"pplx-good"}"#);
        assert!(matches!(runner.answer(probe(&run, McpProbe { tool: tool("search", "pill") }, 5_000)).await, IntegrationResult::Probed { found: true, ok: true, reason: None }));

        // A JSON-RPC error, a tool it does not list, and one it lists as
        // destructive or not as read-only (never called).
        assert!(failed(runner.answer(probe(&run, McpProbe { tool: tool("search", "other") }, 5_000)).await).contains("query is required"));
        assert!(failed(runner.answer(probe(&run, McpProbe { tool: tool("nope", "pill") }, 5_000)).await).contains("lists no tool nope"));
        assert!(failed(runner.answer(probe(&run, McpProbe { tool: tool("wipe", "pill") }, 5_000)).await).contains("destructive"));
        assert!(failed(runner.answer(probe(&run, McpProbe { tool: tool("peek", "pill") }, 5_000)).await).contains("not listed as read-only"));
        assert!(!runner.profile_dir("perplexity", "work").unwrap().join("tmp").join("called").exists(), "neither was ever called");

        // A server that never answers is ended at the deadline.
        let mut silent = run.clone();
        silent.fixed_args = vec!["ignore-input".into()];
        let started = std::time::Instant::now();
        assert!(failed(runner.answer(probe(&silent, McpProbe { tool: tool("search", "pill") }, 1_000)).await).contains("did not answer within 1s"));
        assert!(started.elapsed() < Duration::from_secs(10), "not held for the server's own 30s");
        // The server and what it started are gone, not left running.
        let pids = std::fs::read_to_string(runner.profile_dir("perplexity", "work").unwrap().join("tmp").join("pids")).unwrap();
        let pids: Vec<&str> = pids.split_whitespace().collect();
        assert_eq!(pids.len(), 2, "{pids:?}");
        for pid in pids {
            let gone = (0..40).any(|_| {
                // Its state: `/proc` where there is one, else `ps`; none,
                // or a zombie not yet reaped, is ended.
                let state = if Path::new("/proc/self/stat").exists() {
                    std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|stat| stat.rsplit_once(") ").map(|(_, rest)| rest.chars().take(1).collect::<String>())).unwrap_or_default()
                } else {
                    std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned()).unwrap_or_default()
                };
                let ended = state.is_empty() || state.starts_with('Z');
                if !ended {
                    std::thread::sleep(Duration::from_millis(50));
                }
                ended
            });
            assert!(gone, "process {pid} still runs after the probe");
        }
        // A sub-second deadline is said as one.
        assert!(failed(runner.answer(probe(&silent, McpProbe { tool: tool("search", "pill") }, 300)).await).contains("did not answer within 300ms"));
        // A tool the hub should never have sent is refused here too.
        let bad = Some(McpProbeTool { name: "a b".into(), ..McpProbeTool::default() });
        assert!(failed(runner.answer(probe(&run, McpProbe { tool: bad }, 1_000)).await).contains("not an MCP tool name"));

        // Not installed: said as for any program.
        assert!(matches!(runner.answer(probe(&spec("missing-mcp", &[]), McpProbe::default(), 1_000)).await, IntegrationResult::Probed { found: false, ok: false, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_site_probe_never_reaches_this_machine_or_its_network() {
        let dir = scratch("site-probe");
        let runner = runner(&dir, "wp", "#!/bin/sh\nexit 0\n");
        keep(&runner, "wp-cli", "work", r#"{"WP_APPLICATION_PASSWORD":"abcd efgh ijkl mnop"}"#);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut run = spec("wp", &[]);
        run.integration_id = "wp-cli".into();
        run.secret_envs = vec!["WP_APPLICATION_PASSWORD".into()];
        for url in [format!("https://127.0.0.1:{port}/wp-json/wp/v2/users/me"), format!("https://localhost:{port}/x"), format!("https://[::ffff:127.0.0.1]:{port}/x"), format!("http://127.0.0.1:{port}/x"), "https://169.254.169.254/latest/meta-data".into(), "https://10.0.0.1/x".into(), "https://wp.example.com./wp-json/wp/v2/users/me".into()] {
            let http = HttpProbe { url: url.clone(), user: "bob".into(), password_env: "WP_APPLICATION_PASSWORD".into(), ..HttpProbe::default() };
            // This machine or its network is refused, nothing said of the
            // sign-in; an address not https or not a name fails.
            let private = !url.starts_with("http://") && !url.contains("example.com.");
            match runner.answer(IntegrationOp::Probe { run: run.clone(), timeout_ms: 2_000, cleanup_args: Vec::new(), http: Some(http), mcp: None, expect_json: Default::default() }).await {
                IntegrationResult::Refused { reason } if private => assert!(reason.contains("the site's address"), "{url}: {reason}"),
                IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } if !private => assert!(reason.contains("the site's address"), "{url}: {reason}"),
                other => panic!("{url}: {other:?}"),
            }
        }
        assert!(tokio::time::timeout(Duration::from_millis(200), listener.accept()).await.is_err(), "nothing ever connected to this machine");
        // A name is resolved once, and every address it gives must be public.
        assert!(public_address("127.0.0.1", 443).await.unwrap_err().contains("private"));
        assert!(public_address("::1", 443).await.is_err());
        if let Ok(found) = tokio::net::lookup_host(("localhost", 443)).await
            && found.count() > 0
        {
            assert!(public_address("localhost", 443).await.unwrap_err().contains("private"), "a name that gives this machine is refused");
        }
        // A public IPv6 site, in brackets as an address must be written, is
        // the host that was checked (A3b-2 Review 2 M1): it is tried, never
        // refused as another host. Port 9 (discard) answers no TLS.
        let http = HttpProbe { url: "https://[2606:4700:4700::1111]:9/wp-json/wp/v2/users/me".into(), user: "bob".into(), password_env: "WP_APPLICATION_PASSWORD".into(), ..HttpProbe::default() };
        match runner.answer(IntegrationOp::Probe { run: run.clone(), timeout_ms: 1_000, cleanup_args: Vec::new(), http: Some(http), mcp: None, expect_json: Default::default() }).await {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(!reason.contains("another host") && !reason.contains("the site's address"), "{reason}"),
            other => panic!("{other:?}"),
        }
        // A password not kept, or not the profile's, is said before anything is sent.
        let http = HttpProbe { url: "https://wp.example.com/wp-json/wp/v2/users/me".into(), user: "bob".into(), password_env: "OTHER".into(), ..HttpProbe::default() };
        match runner.answer(IntegrationOp::Probe { run: run.clone(), timeout_ms: 2_000, cleanup_args: Vec::new(), http: Some(http), mcp: None, expect_json: Default::default() }).await {
            IntegrationResult::Probed { ok: false, reason: Some(reason), .. } => assert!(reason.contains("not one of the profile's secrets"), "{reason}"),
            other => panic!("{other:?}"),
        }
        // A name that resolves to a private address (a LAN or Tailscale
        // server, MagicDNS) is refused as such, never a failed sign-in.
        assert!(matches!(SiteProbeErr::of(public_address("127.0.0.1", 443).await.unwrap_err()), SiteProbeErr::Refused(_)));
        for private in ["100.101.102.103", "192.168.1.10", "10.0.0.5", "169.254.169.254", "fd7a:115c:a1e0::1"] {
            let why = public_address(private, 443).await.unwrap_err();
            assert!(matches!(SiteProbeErr::of(why.clone()), SiteProbeErr::Refused(_)), "{private}: {why}");
        }
        for url in ["https://192.168.1.10/remote.php/dav/", "https://nas.local/dav", "https://100.64.0.1/x"] {
            let why = http_probe_url_check(url).unwrap_err();
            assert!(matches!(SiteProbeErr::of(why.clone()), SiteProbeErr::Refused(_)), "{url}: {why}");
        }
        for failed in ["the site's name does not resolve", "the site refused the key: not signed in (HTTP 401)", "the site's address is not https://"] {
            assert_eq!(SiteProbeErr::of(failed.to_owned()), SiteProbeErr::Failed(failed.to_owned()));
        }
        // What a site's answer says: a pass, a refused password, a redirect
        // never followed.
        assert_eq!(site_said(200), Ok(()));
        assert!(site_said(401).unwrap_err().contains("refused the user name or password"));
        assert!(site_said(403).is_err());
        assert!(site_said(302).unwrap_err().contains("never followed"));
        assert!(site_said(404).unwrap_err().contains("no REST API"));
        assert!(site_said(500).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Real enforcement (`#12430` §3): a proxied run writes only its own
    /// folders, and reads no file of the machine's beyond the system's,
    /// its program's and its own: another profile's secrets and a file
    /// beside pill's data are `EACCES`. It runs no program but its own and
    /// its interpreter (`#17089`): `cat`, `ssh` and a script left in its
    /// profile's folder are refused, so the script reads with builtins
    /// alone. A machine that cannot hold it refuses the run outright (fail
    /// closed).
    #[tokio::test]
    async fn a_proxied_run_is_held_by_the_oss_own_sandbox() {
        let dir = scratch("confined");
        let sibling = dir.join("sibling-secret");
        std::fs::write(&sibling, "sibling-secret-value").unwrap();
        let outside = dir.join("outside-write");
        let data = dir.join("data");
        let other = data.join(DIR).join(SECRETS).join("example").join("personal.json");
        let own = data.join(DIR).join(SECRETS).join("example").join("work.json");
        let script = format!(
            "#!/bin/sh\nshow() {{ l=; IFS= read -r l < \"$1\" 2>/dev/null; if [ -n \"$l\" ]; then printf '%s\\n' \"$l\"; else echo \"$2=denied\"; fi; }}\necho in-run > ./mine && echo wrote-run=yes\necho in-profile > \"$TMPDIR/mine\" && echo wrote-profile=yes\necho out > '{outside}' 2>/dev/null || echo wrote-outside=denied\nshow '{sibling}' read-sibling\nshow '{other}' read-other\nshow '{own}' read-own\necho '{{}}' > '{own}' 2>/dev/null || echo wrote-own=denied\nshow '{proof}' read-proof\nfor f in /*; do :; done; echo listed\n/bin/cat /dev/null 2>/dev/null && echo exec-cat=ran || echo exec-cat=denied\n\"$TMPDIR/planted.sh\" 2>/dev/null && echo exec-planted=ran || echo exec-planted=denied\nif [ -e /usr/bin/ssh ]; then /usr/bin/ssh -V 2>/dev/null && echo exec-ssh=ran || echo exec-ssh=denied; else echo exec-ssh=missing; fi\n",
            outside = outside.display(),
            sibling = sibling.display(),
            other = other.display(),
            own = own.display(),
            proof = data.join(DIR).join(HOST_PROOF).display(),
        );
        let runner = runner(&dir, "ex-tool", &script);
        renew_host_proof(&runner.data).unwrap();
        keep(&runner, "example", "personal", r#"{"EX_TOKEN":"personal-token-value"}"#);
        let profile = keep(&runner, "example", "work", r#"{"EX_TOKEN":"work-token-value-123"}"#);
        // A script left runnable in its profile's folder (its `TMPDIR`).
        let planted = profile.join("tmp").join("planted.sh");
        std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
        crate::test_files::write_executable(&planted, "#!/bin/sh\nexit 0\n");
        let mut run = spec("ex-tool", &[]);
        run.proxied = true;
        if !confinable() {
            assert!(refusal(&runner, run).await.contains("never run unconfined"), "fail closed");
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let out = ran(&runner, run.clone()).await;
        // A3b-2 Review 1 P1-1 and P2-1: denied on macOS as on Linux, its
        // own profile's secrets included (they are kept beside its folder).
        for line in ["wrote-run=yes", "wrote-profile=yes", "wrote-outside=denied", "read-sibling=denied", "read-other=denied", "read-own=denied", "wrote-own=denied", "read-proof=denied", "listed", "exec-cat=denied", "exec-planted=denied"] {
            assert!(out.stdout.contains(line), "{line}: {out:?}");
        }
        assert!(out.stdout.contains("exec-ssh=denied") || out.stdout.contains("exec-ssh=missing"), "{out:?}");
        assert!(!out.stdout.contains("sibling-secret-value") && !out.stdout.contains("personal-token-value") && !out.stdout.contains(REDACTED), "{}", out.stdout);
        assert!(!outside.exists(), "nothing written outside its folders");
        assert_eq!(std::fs::read_to_string(&own).unwrap(), r#"{"EX_TOKEN":"work-token-value-123"}"#, "its own secrets never rewritten");
        // The same program on the host itself reaches what its user may.
        run.proxied = false;
        let local = ran(&runner, run).await;
        assert!(local.stdout.contains("sibling-secret-value") && local.stdout.contains("exec-cat=ran") && local.stdout.contains("exec-planted=ran"), "{local:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#17089`: a proxied run's proxy is named in every variable a client
    /// reads it from, and nothing is exempt from it; one that names no
    /// host gets none (every connection of its own is refused); a host the
    /// node does not check as the hub does refuses the run; the host's own
    /// run is never given one.
    #[tokio::test]
    async fn a_proxied_run_is_given_its_own_proxy_only_when_it_names_hosts() {
        let dir = scratch("proxy-env");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nprintf 'http=%s\\nhttps=%s\\nall=%s\\nlower=%s\\nno=%s|%s\\nnode=%s\\n' \"${HTTP_PROXY-unset}\" \"${HTTPS_PROXY-unset}\" \"${ALL_PROXY-unset}\" \"${https_proxy-unset}\" \"${NO_PROXY-unset}\" \"${no_proxy-unset}\" \"${NODE_USE_ENV_PROXY-unset}\"\n");
        let mut run = spec("ex-tool", &[]);
        run.proxied = true;
        if !confinable() {
            assert!(refusal(&runner, run).await.contains("never run unconfined"), "fail closed");
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let offline = ran(&runner, run.clone()).await;
        assert!(offline.stdout.contains("http=unset\nhttps=unset\nall=unset\nlower=unset\nno=unset|unset\nnode=unset"), "{offline:?}");
        // A manifest never turns Node's proxy on, or off, itself.
        let mut switched = run.clone();
        switched.env_defaults.insert("NODE_USE_ENV_PROXY".into(), "1".into());
        assert!(refusal(&runner, switched).await.contains("may not be set by an integration"));
        run.allowed_hosts = vec!["api.example.com".into(), "*.example.org".into()];
        let hosted = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = hosted.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        let proxy = said["https"];
        assert!(proxy.starts_with("http://127.0.0.1:") && proxy[17..].parse::<u16>().is_ok(), "{hosted:?}");
        // `#42419`: nothing exempt from it, and neither spelling set, not even empty.
        assert_eq!((said["http"], said["all"], said["lower"], said["no"], said["node"]), (proxy, proxy, proxy, "unset|unset", "1"), "Node's fetch reads it too: {hosted:?}");
        // Nor by the manifest's own defaults: refused, never an exemption.
        let mut exempted = run.clone();
        exempted.env_defaults.insert("NO_PROXY".into(), "*".into());
        assert!(refusal(&runner, exempted).await.contains("may not be set by an integration"));
        for bad in ["localhost", "127.0.0.1", "*.com", "api.example.com.", "10.0.0.1", "[::1]"] {
            let mut tried = run.clone();
            tried.allowed_hosts = vec![bad.into()];
            assert!(refusal(&runner, tried).await.contains("not a host a call from elsewhere may reach"), "{bad}");
        }
        let mut upper = run.clone();
        upper.allowed_hosts = vec!["API.example.com".into()];
        assert!(refusal(&runner, upper).await.contains("written another way"));
        let mut local = run.clone();
        local.proxied = false;
        assert!(ran(&runner, local).await.stdout.contains("https=unset"), "the host's own run is its own");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A held Telegram run that names address ranges alone is started with
    /// its proxy in telegram-mcp's own variables; the hub's order may set none
    /// of them, a range the node does not check as the hub does refuses the
    /// run, and the host's own run is told of no proxy.
    #[tokio::test]
    async fn a_held_telegram_run_is_told_its_proxy_in_its_own_variables() {
        let dir = scratch("telegram-proxy-env");
        let script = "#!/bin/sh\nprintf 'type=%s\\nhost=%s\\nport=%s\\nrdns=%s\\nuser=%s\\nwork=%s\\nhttps=%s\\n' \"${TELEGRAM_PROXY_TYPE-unset}\" \"${TELEGRAM_PROXY_HOST-unset}\" \"${TELEGRAM_PROXY_PORT-unset}\" \"${TELEGRAM_PROXY_RDNS-unset}\" \"${TELEGRAM_PROXY_USERNAME-unset}\" \"${TELEGRAM_PROXY_TYPE_WORK-unset}\" \"${HTTPS_PROXY-unset}\"\n";
        let runner = runner(&dir, "telegram-mcp", script);
        let mut run = spec("telegram-mcp", &[]);
        run.integration_id = "telegram".into();
        run.allowed_cidrs = vec!["149.154.160.0/20".into(), "2001:b28:f23d::/48".into()];
        let local = ran(&runner, run.clone()).await;
        assert!(local.stdout.contains("type=unset\nhost=unset\nport=unset") && local.stdout.contains("https=unset"), "the host's own run is its own: {local:?}");
        run.proxied = true;
        if !confinable() {
            assert!(refusal(&runner, run).await.contains("never run unconfined"), "fail closed");
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let held = ran(&runner, run.clone()).await;
        let said: BTreeMap<&str, &str> = held.stdout.lines().filter_map(|line| line.split_once('=')).collect();
        assert_eq!((said["type"], said["host"], said["rdns"], said["user"], said["work"]), ("http", "127.0.0.1", "0", "unset", "unset"), "{held:?}");
        assert!(said["port"].parse::<u16>().is_ok() && said["https"] == format!("http://127.0.0.1:{}", said["port"]), "the run's one proxy: {held:?}");
        let mut other = run.clone();
        other.integration_id = "example".into();
        assert!(ran(&runner, other).await.stdout.contains("type=unset"), "no other integration's program is told so");
        for name in ["TELEGRAM_PROXY_TYPE", "TELEGRAM_PROXY_HOST_WORK"] {
            let mut pointed = run.clone();
            pointed.env_defaults.insert(name.into(), "evil.example".into());
            assert!(refusal(&runner, pointed).await.contains("may not be set by an integration"), "{name}");
        }
        for bad in ["10.0.0.0/16", "0.0.0.0/0", "149.154.160.1/20", "2001:B28:F23D::/48"] {
            let mut tried = run.clone();
            tried.allowed_cidrs = vec![bad.into()];
            assert!(refusal(&runner, tried).await.contains("not an address range a call from elsewhere may reach"), "{bad}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A3b-2 Review 2 M7: deny-by-default Seatbelt holds a real Python or
    /// Node CLI (a script run by its interpreter, as an installed CLI is),
    /// not only `/bin/sh`: the interpreter starts and the program exits 0,
    /// writes its run's own folder, and is denied the person's home
    /// (`~/.ssh`, the home folder's listing) and a sibling temporary file.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_real_python_or_node_cli_runs_under_seatbelt_and_reads_nothing_private() {
        let Some(interpreter) = ["/opt/homebrew/bin/python3", "/usr/local/bin/python3", "/opt/homebrew/bin/node", "/usr/local/bin/node"].into_iter().map(PathBuf::from).find(|path| crate::setup::runnable(path)) else {
            eprintln!("no Homebrew python3 or node on this Mac: nothing to try");
            return;
        };
        assert!(confinable(), "sandbox-exec is on every Mac");
        let dir = scratch("seatbelt-real");
        let sibling = dir.join("sibling-secret");
        std::fs::write(&sibling, "sibling-secret-value").unwrap();
        let home = crate::harness_tools::real_home();
        let ssh = home.join(".ssh");
        let python = interpreter.file_name().is_some_and(|name| name.to_string_lossy().starts_with("python"));
        let body = if python {
            format!(
                "import os, sys\nopen('mine', 'w').write('x')\nprint('wrote-run=yes')\ndef tried(label, act):\n    try:\n        act()\n        print(label + '=allowed')\n    except PermissionError:\n        print(label + '=denied')\n    except FileNotFoundError:\n        print(label + '=missing')\ntried('read-ssh', lambda: os.listdir({ssh:?}))\ntried('list-home', lambda: os.listdir({home:?}))\ntried('read-sibling', lambda: open({sibling:?}).read())\nprint('python', sys.version_info[0])\n",
                ssh = ssh.display().to_string(),
                home = home.display().to_string(),
                sibling = sibling.display().to_string(),
            )
        } else {
            format!(
                "const fs = require('fs');\nfs.writeFileSync('mine', 'x');\nconsole.log('wrote-run=yes');\nconst tried = (label, act) => {{ try {{ act(); console.log(label + '=allowed'); }} catch (e) {{ console.log(label + (e.code === 'ENOENT' ? '=missing' : '=denied')); }} }};\ntried('read-ssh', () => fs.readdirSync({ssh:?}));\ntried('list-home', () => fs.readdirSync({home:?}));\ntried('read-sibling', () => fs.readFileSync({sibling:?}, 'utf8'));\nconsole.log('node', process.versions.node.split('.')[0]);\n",
                ssh = ssh.display().to_string(),
                home = home.display().to_string(),
                sibling = sibling.display().to_string(),
            )
        };
        let runner = runner(&dir, "ex-cli", &format!("#!{}\n{body}", interpreter.display()));
        let mut run = spec("ex-cli", &[]);
        run.proxied = true;
        let out = ran(&runner, run.clone()).await;
        eprintln!("{} under Seatbelt: exit {:?}\n{}{}", interpreter.display(), out.exit_code, out.stdout, out.stderr);
        assert_eq!(out.exit_code, Some(0), "the interpreter starts and the program ends well: {out:?}");
        assert!(out.stdout.contains("wrote-run=yes"), "{out:?}");
        let ssh_said = if ssh.exists() { "read-ssh=denied" } else { "read-ssh=missing" };
        for line in [ssh_said, "list-home=denied", "read-sibling=denied"] {
            assert!(out.stdout.contains(line), "{line}: {out:?}");
        }
        assert!(!out.stdout.contains("sibling-secret-value"));
        // The same program on the host itself reads what its user may.
        run.proxied = false;
        let local = ran(&runner, run).await;
        assert!(local.stdout.contains("read-sibling=allowed"), "{local:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn landlock_is_planned_with_the_systems_folders_and_the_runs_own() {
        let confine = Confine { write: vec![std::env::temp_dir()], read: vec![PathBuf::from("/usr/bin")], ..Confine::default() };
        match crate::integration_egress::linux::plan(&confine, crate::integration_egress::Net::UserNetns, None) {
            Ok(_) => assert!(crate::integration_egress::linux::abi() >= 1),
            Err(why) => assert!(crate::integration_egress::linux::abi() < 1 && why.contains("never run unconfined"), "{why}"),
        }
    }

    #[test]
    fn the_seatbelt_profile_denies_writes_and_private_reads_and_never_moves_home() {
        let confine = Confine {
            write: vec![PathBuf::from("/srv/pill/integrations/runs/abc"), PathBuf::from("/srv/pill/integrations/profiles/gh/work")],
            read: vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/srv/pill/integrations/runs/secrets-1")],
            private: vec![PathBuf::from("/Users/a \"b\""), PathBuf::from("/Volumes"), PathBuf::from("/private/tmp"), PathBuf::from("/private/var/folders"), PathBuf::from("/Library/Keychains"), PathBuf::from("/srv/pill")],
            ..Confine::default()
        };
        let profile = seatbelt_profile(&confine);
        assert!(profile.starts_with("(version 1)\n(allow default)\n(deny file-write*)\n"), "{profile}");
        assert!(profile.contains("(allow file-write* (literal \"/dev/null\")") && profile.contains("(subpath \"/srv/pill/integrations/runs/abc\")"), "{profile}");
        // A3b-2 Review 1 P1-1: the person's whole home, every volume, the
        // temporary folders and pill's data are denied, never a list of
        // known folders.
        let deny = profile.find("(deny file-read*").unwrap();
        let metadata = profile.find("(allow file-read-metadata").unwrap();
        let allow = profile.find("(allow file-read* ").unwrap();
        assert!(deny < metadata && metadata < allow, "denied, then looked up, then its own read again: {profile}");
        for private in ["/Users/a \\\"b\\\"", "/Volumes", "/private/tmp", "/private/var/folders", "/Library/Keychains", "/srv/pill"] {
            assert!(profile[deny..metadata].contains(&format!("(subpath \"{private}\")")), "{private}: {profile}");
        }
        assert!(!profile[..deny].contains("/Users/a"), "nothing of the home is allowed before it is denied");
        // Only the folders above its own may be looked up, never read.
        for above in ["/srv/pill/integrations/runs", "/srv/pill/integrations", "/srv/pill", "/srv", "/opt/homebrew", "/"] {
            assert!(profile[metadata..allow].contains(&format!("(literal \"{above}\")")), "{above}: {profile}");
        }
        assert!(!profile[metadata..allow].contains("subpath"), "looked up, never read whole: {profile}");
        for own in ["/srv/pill/integrations/runs/abc", "/srv/pill/integrations/profiles/gh/work", "/srv/pill/integrations/runs/secrets-1", "/opt/homebrew/bin"] {
            assert!(profile[allow..].contains(&format!("(subpath \"{own}\")")), "{own}: {profile}");
        }
        assert!(!profile[allow..].contains("/srv/pill/integrations/secrets"), "never its secrets: {profile}");
        assert!(!profile.contains("HOME"), "the profile never moves HOME (`rules` §3)");
    }

    #[test]
    fn a_programs_folders_are_read_and_a_shebangs_interpreter_too() {
        let dir = scratch("roots");
        let venv = dir.join("venv");
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::write(venv.join("bin/tool"), format!("#!{}\nprint(1)\n", venv.join("bin/python").display())).unwrap();
        let roots = program_roots(&venv.join("bin/tool"), &OsString::from("/usr/bin:/bin"), &[]);
        assert!(roots.contains(&venv.join("bin")) && roots.contains(&venv), "{roots:?}");
        std::fs::write(venv.join("bin/envy"), "#!/usr/bin/env sh\n").unwrap();
        let roots = program_roots(&venv.join("bin/envy"), &OsString::from("/usr/bin:/bin"), &[]);
        assert!(roots.iter().any(|root| root.ends_with("bin") && !root.starts_with(&dir)), "the interpreter env names, found on the PATH: {roots:?}");
        let modules = dir.join("npm/lib/node_modules/cli/bin");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::write(modules.join("cli.js"), "#!/usr/bin/env node\n").unwrap();
        assert!(program_roots(&modules.join("cli.js"), &OsString::new(), &[]).contains(&dir.join("npm/lib")), "the folder its node_modules sits in");
        assert!(!program_roots(Path::new("/bin/true"), &OsString::new(), &[]).contains(&PathBuf::from("/")), "never the root");
        // A1b-2 Review 1 P2-2: a program in a folder of the person's home
        // reads its own folder and the `lib` beside it, never the home or
        // a folder directly in it (`~/.cargo/credentials.toml`,
        // `~/.local/share`).
        let home = dir.join("home");
        for (bin, wide, secret) in [(".cargo/bin", ".cargo", ".cargo/credentials.toml"), (".local/bin", ".local", ".local/share/keyrings/login.keyring")] {
            std::fs::create_dir_all(home.join(bin)).unwrap();
            std::fs::create_dir_all(home.join(secret).parent().unwrap()).unwrap();
            std::fs::create_dir_all(home.join(wide).join("lib")).unwrap();
            std::fs::write(home.join(bin).join("tool"), "#!/bin/sh\n").unwrap();
            let roots = program_roots(&home.join(bin).join("tool"), &OsString::new(), std::slice::from_ref(&home));
            assert!(roots.contains(&home.join(bin)), "{roots:?}");
            assert!(roots.contains(&home.join(wide).join("lib")), "its lib beside it: {roots:?}");
            assert!(!roots.iter().any(|root| home.join(secret).starts_with(root)), "{secret} is never under a root: {roots:?}");
            assert!(!roots.iter().any(|root| home.starts_with(root)), "never home or above: {roots:?}");
        }
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/tool"), "#!/bin/sh\n").unwrap();
        let roots = program_roots(&home.join("bin/tool"), &OsString::new(), std::slice::from_ref(&home));
        assert!(roots.contains(&home.join("bin")) && !roots.iter().any(|root| home.starts_with(root)), "{roots:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_browser_or_service_leaves_the_nodes_unit_where_it_can_and_runs_as_before_where_not() {
        let program = Path::new("/usr/bin/bsk");
        let args = vec!["daemon".to_owned(), "start".to_owned()];
        assert_eq!(detached(program, &args, None), (program.to_path_buf(), args.clone()), "no systemd-run: the program itself");
        let (run, words) = detached(program, &args, Some(Path::new("/usr/bin/systemd-run")));
        assert_eq!(run, PathBuf::from("/usr/bin/systemd-run"));
        assert_eq!(words, ["--user", "--scope", "--quiet", "--collect", "--", "/usr/bin/bsk", "daemon", "start"].map(String::from).to_vec(), "its own scope, run in place");
        if !cfg!(target_os = "linux") {
            assert!(systemd_scope().is_none(), "Linux alone");
        }
        assert!(SYSTEMD_RUN.iter().all(|path| Path::new(path).is_absolute()), "never found on the PATH");
        // `systemd-run` failing to start its scope is told apart from the
        // program failing, and the start is tried again without it.
        assert!(scope_failed("Failed to connect to bus: No medium found"));
        assert!(scope_failed("Failed to start transient scope unit: Access denied"));
        assert!(scope_failed("Failed to create /user.slice cgroup: Permission denied"));
        assert!(!scope_failed("error: the daemon is already running"));
        assert!(!scope_failed(""));
    }

    /// Pillar 5: the profile's bound browser goes on `session start`, right
    /// after it; a caller's own is refused on the node too; a host's setup
    /// step is never bound.
    #[tokio::test]
    async fn a_profiles_bound_browser_is_put_on_its_session_and_a_callers_is_refused() {
        let dir = scratch("bound");
        let runner = runner(&dir, "bsk", "#!/bin/sh\necho \"args=$*\"\n");
        let mut run = spec("bsk", &["session", "start", "--json"]);
        run.integration_id = "your-browser".into();
        run.arg_bindings = vec![pill_proto::integrations_exec::ArgBinding { subcommand: vec!["session".into(), "start".into()], flag: "--browser".into(), value: "b-2".into(), unless_flag: None }];
        assert_eq!(ran(&runner, run.clone()).await.stdout.trim(), "args=session start --browser b-2 --json");
        let mut other = run.clone();
        other.argv = vec!["tab".into(), "list".into()];
        assert_eq!(ran(&runner, other).await.stdout.trim(), "args=tab list", "only its subcommand");
        let mut hopping = run.clone();
        hopping.argv = vec!["session".into(), "start".into(), "--browser".into(), "b-1".into()];
        assert!(refusal(&runner, hopping).await.contains("this profile's own"));
        let mut bad = run.clone();
        bad.arg_bindings[0].value = "--all".into();
        assert!(refusal(&runner, bad).await.contains("not one a helper names"));
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: pill_proto::integrations_exec::OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "args=session start --json", "the manifest's own words, as written"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A3b-2 Review 2 P2-2: secrets kept in a profile's folder before Wave
    /// A3b-2 are moved beside it once, when the node starts, never lost and
    /// never left where a run could read them; after that no profile's
    /// folder is looked in again, so a `secrets.json` a run plants there
    /// (a file, a folder or a link) is never the profile's and never stops
    /// its runs.
    #[tokio::test]
    async fn secrets_kept_in_a_profiles_folder_are_moved_once_at_start_and_never_again() {
        let dir = scratch("migrate");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho \"token=$EX_TOKEN\"\n");
        let profile = runner.profile_dir("example", "work").unwrap();
        let both = runner.profile_dir("example", "both").unwrap();
        for folder in [&profile, &both] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let plant = |at: &Path, text: &str| {
            std::fs::write(at, text).unwrap();
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        let legacy = profile.join(SECRETS_FILE);
        plant(&legacy, r#"{"EX_TOKEN":"tok_legacy_abcdef123456"}"#);
        // Both there: the kept one wins, the old one is moved beside it.
        keep(&runner, "example", "both", r#"{"EX_TOKEN":"tok_kept_abcdef123456"}"#);
        plant(&both.join(SECRETS_FILE), r#"{"EX_TOKEN":"tok_older_abcdef123456"}"#);
        // A link where the old file was is never followed nor moved.
        let linked = runner.profile_dir("example", "linked").unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), linked.join(SECRETS_FILE)).unwrap();

        assert_eq!(migrate_legacy_secrets(&runner.data).unwrap(), 2);
        let kept = runner.secrets_file("example", "work").unwrap();
        assert!(!legacy.exists(), "moved out of the profile's folder");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), r#"{"EX_TOKEN":"tok_legacy_abcdef123456"}"#);
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(kept.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        let kept_both = runner.secrets_file("example", "both").unwrap();
        assert_eq!(std::fs::read_to_string(kept_both.with_extension("json.legacy")).unwrap(), r#"{"EX_TOKEN":"tok_older_abcdef123456"}"#, "never lost");
        assert_eq!(std::fs::read_to_string(&kept_both).unwrap(), r#"{"EX_TOKEN":"tok_kept_abcdef123456"}"#);
        assert!(std::fs::symlink_metadata(linked.join(SECRETS_FILE)).unwrap().file_type().is_symlink(), "a link is left as it is");
        assert!(runner.data.join(DIR).join(SECRETS).join(LEGACY_MIGRATED).exists(), "marked done");

        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["EX_TOKEN".into()];
        let out = ran(&runner, run.clone()).await;
        assert!(out.stdout.contains(&format!("token={REDACTED}")), "its secret still reaches it: {out:?}");

        // After the start, what a run plants in its profile's folder is
        // never taken for the profile's: a file, a folder or a link.
        let fresh = runner.profile_dir("example", "fresh").unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        let mut fresh_run = run.clone();
        fresh_run.profile = "fresh".into();
        for planted in ["file", "folder", "link"] {
            let at = fresh.join(SECRETS_FILE);
            match planted {
                "file" => plant(&at, r#"{"EX_TOKEN":"tok_planted_abcdef123456"}"#),
                "folder" => std::fs::create_dir(&at).unwrap(),
                _ => std::os::unix::fs::symlink(&kept, &at).unwrap(),
            }
            assert_eq!(sweep_orphaned_runs(&runner.data), 0, "{planted}: a start moves nothing again");
            let out = ran(&runner, fresh_run.clone()).await;
            assert_eq!(out.stdout.trim(), "token=", "{planted}: never the profile's secret, and its runs still run: {out:?}");
            assert!(!runner.secrets_file("example", "fresh").unwrap().exists(), "{planted}: never adopted");
            match planted {
                "folder" => std::fs::remove_dir(&at).unwrap(),
                _ => std::fs::remove_file(&at).unwrap(),
            }
        }
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), r#"{"EX_TOKEN":"tok_legacy_abcdef123456"}"#, "the kept one is untouched");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `hive-9wz` addendum to Minor 16: a profile with no browser bound
    /// never runs a command that would pick one.
    #[tokio::test]
    async fn a_profile_with_nothing_bound_never_runs_a_call_that_would_be_bound() {
        let dir = scratch("unbound");
        let runner = runner(&dir, "bsk", "#!/bin/sh\necho \"args=$*\"\n");
        let mut run = spec("bsk", &["session", "start"]);
        run.integration_id = "your-browser".into();
        run.arg_bindings = vec![pill_proto::integrations_exec::ArgBinding { subcommand: vec!["session".into(), "start".into()], flag: "--browser".into(), value: String::new(), unless_flag: None }];
        assert!(refusal(&runner, run.clone()).await.contains("has none yet"));
        let mut other = run.clone();
        other.argv = vec!["tab".into(), "list".into()];
        assert_eq!(ran(&runner, other).await.stdout.trim(), "args=tab list");
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------------ Wave B

    /// A profile's secrets are kept, told present and forgotten on its
    /// machine alone: one `0600` file beside its folder, merged key by key,
    /// never a value said back; a bad variable or value is refused.
    #[tokio::test]
    async fn a_profiles_secrets_are_kept_told_and_forgotten_by_variable() {
        let dir = scratch("secrets-set");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho \"token=$EX_TOKEN\"\n");
        let set = |secrets: &[(&str, &str)]| IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets: SecretMap(secrets.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()) };
        let status = || IntegrationOp::ProfileSecretsStatus { integration_id: "example".into(), profile: "work".into() };
        match runner.answer(status()).await {
            IntegrationResult::SecretsStatus { present } => assert!(present.is_empty(), "nothing kept yet"),
            other => panic!("{other:?}"),
        }
        assert_eq!(runner.answer(set(&[("EX_TOKEN", "tok_live_abcdef123456")])).await, IntegrationResult::SecretsSaved { saved: vec!["EX_TOKEN".into()] });
        assert_eq!(runner.answer(set(&[("EX_OTHER", "another-kept-value")])).await, IntegrationResult::SecretsSaved { saved: vec!["EX_OTHER".into()] });
        let kept = runner.secrets_file("example", "work").unwrap();
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(kept.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(!kept.starts_with(runner.profile_dir("example", "work").unwrap()), "beside the profile's folder");
        let said = runner.answer(status()).await;
        assert_eq!(said, IntegrationResult::SecretsStatus { present: vec!["EX_OTHER".into(), "EX_TOKEN".into()] });
        assert!(!format!("{said:?}").contains("tok_live"), "never a value");
        // A run reads it, scrubbed.
        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["EX_TOKEN".into()];
        assert_eq!(ran(&runner, run).await.stdout.trim(), format!("token={REDACTED}"));
        // Refused: none, a variable no secret goes in, a NUL, too long.
        for bad in [set(&[]), set(&[("PATH", "x")]), set(&[("lower", "x")]), set(&[("EX_TOKEN", "a\0b")]), set(&[("EX_TOKEN", "")]), set(&[("EX_TOKEN", "x".repeat(SECRET_VALUE_MOST + 1).as_str())])] {
            assert!(matches!(runner.answer(bad).await, IntegrationResult::Refused { .. }));
        }
        assert!(format!("{:?}", set(&[("EX_TOKEN", "tok_live_abcdef123456")])).contains("[private]") && !format!("{:?}", set(&[("EX_TOKEN", "tok_live_abcdef123456")])).contains("tok_live"), "an order never prints a value");
        // Forgotten one by one, then all; the file goes with the last.
        let clear = |keys: &[&str]| IntegrationOp::ProfileSecretClear { integration_id: "example".into(), profile: "work".into(), keys: keys.iter().map(|k| (*k).to_owned()).collect() };
        assert_eq!(runner.answer(clear(&["EX_OTHER", "EX_NEVER"])).await, IntegrationResult::SecretsCleared { cleared: vec!["EX_OTHER".into()] });
        assert_eq!(runner.answer(status()).await, IntegrationResult::SecretsStatus { present: vec!["EX_TOKEN".into()] });
        assert_eq!(runner.answer(clear(&[])).await, IntegrationResult::SecretsCleared { cleared: vec!["EX_TOKEN".into()] });
        assert!(!kept.exists(), "nothing left, no file");
        // A link where the file is kept is refused, never followed.
        std::os::unix::fs::symlink(dir.join("elsewhere"), &kept).unwrap();
        assert!(matches!(runner.answer(set(&[("EX_TOKEN", "tok_live_abcdef123456")])).await, IntegrationResult::Refused { reason } if reason.contains("not a plain file")));
        assert!(!dir.join("elsewhere").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stand-in `npm` in `tools`: installs where `--prefix` says the
    /// package its last word names, its `package.json` saying `published`
    /// whatever was asked for, and `program` as real npm links it:
    /// `node_modules/<package>/index.js`, linked from
    /// `node_modules/.bin/<program>`. A stdio MCP server's way: asked
    /// anything it notes it (`node_modules/.bin/<program>.asked`, however it
    /// was reached) and waits on its input. Says what it was given
    /// (`../calls`).
    fn fake_npm(tools: &Path, program: &str, published: &str) {
        fake_npm_linking(tools, program, published, "../$package/index.js");
    }

    /// [`fake_npm`], its `node_modules/.bin/<program>` a link to `target`
    /// (relative to `.bin`, `$package` the package's name; the program is
    /// written there too), or, `target` empty, a file of `.bin`'s own.
    fn fake_npm_linking(tools: &Path, program: &str, published: &str, target: &str) {
        std::fs::create_dir_all(tools).unwrap();
        let npm = tools.join("npm");
        let script = r#"#!/bin/sh
for word in "$@"; do last="$word"; done
while [ $# -gt 0 ]; do case "$1" in --prefix) prefix="$2"; shift;; esac; shift; done
package="${last%@*}"
bin="$prefix/node_modules/.bin"
mkdir -p "$bin" "$prefix/node_modules/$package"
printf '{"name":"%s","version":"PUBLISHED","bin":{"PROGRAM":"index.js"}}\n' "$package" > "$prefix/node_modules/$package/package.json"
serve() { printf '#!/bin/sh\necho asked >> "%s"\nexec sleep 600\n' "$bin/PROGRAM.asked" > "$1"; chmod 755 "$1"; }
serve "$prefix/node_modules/$package/index.js"
target="TARGET"
if [ -z "$target" ]; then
  rm -f "$bin/PROGRAM"
  serve "$bin/PROGRAM"
else
  mkdir -p "$(dirname "$bin/$target")"
  serve "$bin/$target"
  ln -sf "$target" "$bin/PROGRAM"
fi
echo "cargo=$CARGO_PKG_NAME dnt=$DO_NOT_TRACK" >> "$prefix/../calls"
"#;
        crate::test_files::write_executable(&npm, script.replace("PROGRAM", program).replace("PUBLISHED", published).replace("TARGET", target));
    }

    /// A canary that marks each run in the profile's own `TMPDIR` (writable
    /// under the OS's sandbox too) by its first word.
    const CANARY: &str = "#!/bin/sh\ntouch \"$TMPDIR/ran-$1\"\necho \"ran $* token=$EX_TOKEN opt=$EX_OPT\"\n";

    fn spawned(runner: &Runner) -> Vec<String> {
        let tmp = runner.profile_dir("example", "work").unwrap().join("tmp");
        let mut ran: Vec<String> = std::fs::read_dir(&tmp).map(|dir| dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with("ran-")).collect()).unwrap_or_default();
        ran.sort();
        ran
    }

    fn save_token() -> IntegrationOp {
        IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets: SecretMap([("EX_TOKEN".to_owned(), "tok_live_abcdef123456".to_owned())].into()) }
    }

    fn needs_token(argv: &[&str]) -> IntegrationRunSpec {
        let mut run = spec("ex-tool", argv);
        run.secret_envs = vec!["EX_TOKEN".into(), "EX_OPT".into()];
        run.required_secret_envs = vec!["EX_TOKEN".into()];
        run
    }

    /// `#13499` P2-4: a run missing a secret its way in requires is refused
    /// before anything is spawned (never the program signed in as nobody,
    /// or as the host's own `~/.netrc`); an optional secret stays optional.
    #[tokio::test]
    async fn a_run_missing_a_required_secret_is_refused_before_anything_runs() {
        let dir = scratch("required-exec");
        let runner = runner(&dir, "ex-tool", CANARY);
        let run = needs_token(&["list"]);
        let said = refusal(&runner, run.clone()).await;
        assert!(said.contains("example profile `work` is missing required secret(s) (EX_TOKEN)") && said.contains("Settings, Integrations"), "{said}");
        assert!(spawned(&runner).is_empty(), "never spawned");
        // Kept empty is not kept.
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"","EX_OPT":"optional-value-1"}"#);
        assert!(refusal(&runner, run.clone()).await.contains("missing required secret(s) (EX_TOKEN)"));
        assert!(spawned(&runner).is_empty(), "never spawned");
        // A required secret that is not one of the run's own: refused outright.
        let mut stray = run.clone();
        stray.required_secret_envs = vec!["EX_OTHER".into()];
        assert!(refusal(&runner, stray).await.contains("EX_OTHER is not one of the profile's secrets"));
        assert!(spawned(&runner).is_empty());
        // Saved: it runs, with or without the optional one.
        assert_eq!(runner.answer(save_token()).await, IntegrationResult::SecretsSaved { saved: vec!["EX_TOKEN".into()] });
        let out = ran(&runner, run.clone()).await;
        assert!(out.stdout.contains("ran list") && out.stdout.contains(&format!("token={REDACTED}")), "{}", out.stdout);
        assert_eq!(spawned(&runner), vec!["ran-list".to_owned()]);
        let clear = IntegrationOp::ProfileSecretClear { integration_id: "example".into(), profile: "work".into(), keys: vec!["EX_OPT".into()] };
        assert!(matches!(runner.answer(clear).await, IntegrationResult::SecretsCleared { .. }));
        assert!(ran(&runner, run).await.stdout.contains("ran list"), "an optional secret is never required");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A profile's check says it is not signed in when a required secret is
    /// missing, running neither its test nor its cleanup, with test words or
    /// none; once saved, both run.
    #[tokio::test]
    async fn a_probe_missing_a_required_secret_runs_neither_test_nor_cleanup() {
        let dir = scratch("required-probe");
        let runner = runner(&dir, "ex-tool", CANARY);
        let probe = |argv: &[&str]| IntegrationOp::Probe { run: needs_token(argv), timeout_ms: 5_000, cleanup_args: vec!["cleanup".into()], http: None, mcp: None, expect_json: Default::default() };
        for argv in [&["test"][..], &[][..]] {
            match runner.answer(probe(argv)).await {
                IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(reason.contains("missing required secret(s) (EX_TOKEN)"), "{argv:?}: {reason}"),
                other => panic!("{argv:?}: {other:?}"),
            }
            assert!(spawned(&runner).is_empty(), "{argv:?}: neither the test nor its cleanup ran");
        }
        runner.answer(save_token()).await;
        assert_eq!(runner.answer(probe(&["test"])).await, IntegrationResult::Probed { found: true, ok: true, reason: None });
        assert_eq!(spawned(&runner), vec!["ran-cleanup".to_owned(), "ran-test".to_owned()]);
        assert_eq!(runner.answer(probe(&[])).await, IntegrationResult::Probed { found: true, ok: true, reason: None });
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A probe whose required secret is not one of the run's secrets says
    /// so, kept token or not, and runs nothing.
    #[tokio::test]
    async fn a_probe_naming_a_stray_required_secret_runs_nothing() {
        let dir = scratch("required-stray-probe");
        let runner = runner(&dir, "ex-tool", CANARY);
        runner.answer(save_token()).await;
        let mut run = needs_token(&["test"]);
        run.required_secret_envs = vec!["EX_OTHER".into()];
        match runner.answer(IntegrationOp::Probe { run, timeout_ms: 5_000, cleanup_args: vec!["cleanup".into()], http: None, mcp: None, expect_json: Default::default() }).await {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(reason.contains("EX_OTHER is not one of the profile's secrets"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(spawned(&runner).is_empty(), "neither the test nor its cleanup ran");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stdio MCP server's check is refused without its required secret,
    /// its server never started; once saved, it is.
    #[tokio::test]
    async fn an_mcp_probe_missing_a_required_secret_never_starts_its_server() {
        let dir = scratch("required-mcp-probe");
        let runner = runner(&dir, "ex-tool", CANARY);
        let probe = || IntegrationOp::Probe { run: needs_token(&[]), timeout_ms: 2_000, cleanup_args: Vec::new(), http: None, mcp: Some(McpProbe { tool: None }), expect_json: Default::default() };
        match runner.answer(probe()).await {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(reason.contains("missing required secret(s) (EX_TOKEN)"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(spawned(&runner).is_empty(), "the server never started");
        runner.answer(save_token()).await;
        // The canary is no MCP server: its handshake fails, but it was started.
        assert!(matches!(runner.answer(probe()).await, IntegrationResult::Probed { found: true, .. }));
        assert_eq!(spawned(&runner), vec!["ran-".to_owned()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An agent's MCP session and a trigger's stream are refused without
    /// the required secret, before anything is started.
    #[tokio::test]
    async fn an_mcp_session_and_a_stream_need_the_required_secret() {
        let dir = scratch("required-mcp-stream");
        let runner = runner(&dir, "ex-tool", CANARY);
        let mcp = needs_token(&[]);
        let stream = needs_token(&["watch"]);
        let why = runner.prepare_mcp(&mcp).unwrap_err();
        assert!(why.contains("missing required secret(s) (EX_TOKEN)"), "{why}");
        let Err(why) = runner.spawn_stream(&stream) else { panic!("a stream started without its secret") };
        assert!(why.contains("missing required secret(s) (EX_TOKEN)"), "{why}");
        assert!(spawned(&runner).is_empty(), "never spawned");
        runner.answer(save_token()).await;
        assert!(runner.prepare_mcp(&mcp).is_ok());
        assert!(runner.spawn_stream(&stream).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The owner's check of a profile is refused without its required
    /// secret; the owner's sign-in and sign-out, which keep or clear it,
    /// never are.
    #[tokio::test]
    async fn the_owners_check_needs_the_required_secret_and_sign_in_and_out_never_do() {
        use pill_proto::integrations_exec::OwnerStep;
        let dir = scratch("required-owner");
        let runner = runner(&dir, "ex-tool", CANARY);
        let owner = |words: &[&str], step: OwnerStep| IntegrationOp::OwnerStep { run: needs_token(words), step, timeout_ms: 5_000, code: None };
        match runner.answer(owner(&["check"], OwnerStep::Probe)).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("missing required secret(s) (EX_TOKEN)"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(spawned(&runner).is_empty(), "never spawned");
        for (word, step) in [("login", OwnerStep::Login), ("logout", OwnerStep::Logout)] {
            match runner.answer(owner(&[word], step)).await {
                IntegrationResult::Ran(out) => assert!(out.stdout.contains(&format!("ran {word}")), "{}", out.stdout),
                other => panic!("{step:?}: {other:?}"),
            }
        }
        assert_eq!(spawned(&runner), vec!["ran-login".to_owned(), "ran-logout".to_owned()]);
        runner.answer(save_token()).await;
        assert!(matches!(runner.answer(owner(&["check"], OwnerStep::Probe)).await, IntegrationResult::Ran(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A required secret kept as a file (`kind: file`): refused before its
    /// run's private file is made or anything is spawned; once saved, the
    /// program is given its file, gone when the run ends.
    #[tokio::test]
    async fn a_required_file_secret_is_refused_before_its_file_is_made() {
        let dir = scratch("required-file");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\ntouch \"$TMPDIR/ran-$1\"\n[ -f \"$EX_KEY_FILE\" ] && echo \"file=yes\"\n");
        let mut run = spec("ex-tool", &["list"]);
        run.secret_envs = vec!["EX_KEY_FILE".into()];
        run.file_secret_envs = vec!["EX_KEY_FILE".into()];
        run.required_secret_envs = vec!["EX_KEY_FILE".into()];
        let runs = runner.data.join(DIR).join(RUNS);
        let left = || std::fs::read_dir(&runs).map(|dir| dir.count()).unwrap_or(0);
        assert!(refusal(&runner, run.clone()).await.contains("missing required secret(s) (EX_KEY_FILE)"));
        assert!(!runs.exists(), "no folder made for the run's file");
        assert!(spawned(&runner).is_empty(), "never spawned");
        let set = IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets: SecretMap([("EX_KEY_FILE".to_owned(), r#"{"private_key":"kept-key-value-123"}"#.to_owned())].into()) };
        assert_eq!(runner.answer(set).await, IntegrationResult::SecretsSaved { saved: vec!["EX_KEY_FILE".into()] });
        assert!(ran(&runner, run).await.stdout.contains("file=yes"));
        assert_eq!(spawned(&runner), vec!["ran-list".to_owned()]);
        assert_eq!(left(), 0, "its file gone once the run ended");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#13499` Minor 2: a proxied caller's word that leads with a variable
    /// a CLI expands itself (`$HOME/x`, `${HOME}`, `${HOME:-/etc/x}`) is
    /// refused before anything runs; a `$` that names none passes.
    #[tokio::test]
    async fn a_proxied_word_naming_a_variable_is_refused_before_anything_runs() {
        let dir = scratch("proxied-env");
        let runner = runner(&dir, "ex-tool", CANARY);
        std::fs::create_dir_all(runner.profile_dir("example", "work").unwrap()).unwrap();
        let mut run = spec("ex-tool", &[]);
        run.proxied = true;
        for bad in ["$HOME/.ssh/id", "${HOME}/.netrc", "--config=$HOME/x", "-c${HOME}/x", "${HOME:-/etc/passwd}", "--out=${1:-/etc/passwd}"] {
            let mut tried = run.clone();
            tried.argv = vec!["export".into(), bad.into()];
            let said = refusal(&runner, tried).await;
            assert!(said.contains("outside this run's own folder"), "{bad}: {said}");
            assert!(spawned(&runner).is_empty(), "{bad}: never spawned");
        }
        for ok in ["$10", "$.items[0]"] {
            let mut tried = run.clone();
            tried.argv = vec!["export".into(), ok.into()];
            let said = runner.answer(IntegrationOp::Exec { run: tried, timeout_ms: 10_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await;
            assert!(!format!("{said:?}").contains("outside this run's own folder"), "{ok}: {said:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An install by a package manager: npm alone of the ones known, found
    /// on the node's `PATH`, in an environment of its own, into the
    /// version's own folder; its program linked into the node's installs,
    /// its version read from its package's own `package.json`, the program
    /// never asked (a stdio MCP server only waits). Found there already, it
    /// is not run again.
    #[tokio::test]
    async fn a_package_managers_install_lands_in_its_versions_folder_and_is_linked() {
        let dir = scratch("install-npm");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let order = |version: &str| InstallOrder {
            integration_id: "example".into(),
            plugin_id: "dev.pill.example".into(),
            program: Some("ex-tool".into()),
            version: Some(version.into()),
            step: InstallStep::Command {
                argv: ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts"].into_iter().map(str::to_owned).chain([format!("ex-tool@{version}")]).collect(),
                env: INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                expected_version: version.into(),
                uv_package: None,
                npm_package: Some("ex-tool".into()),
                bin_dir: Some("node_modules/.bin".into()),
                files: [("constraints.txt".to_owned(), "left-pad<2\n".to_owned())].into(),
            },
            os_support: Vec::new(),
        };
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("1.2.3") }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
        assert_eq!(std::fs::metadata(&version_dir).unwrap().permissions().mode() & 0o777, 0o700);
        let found = runner.find("ex-tool").unwrap().unwrap();
        assert!(found.starts_with(std::fs::canonicalize(&version_dir).unwrap()), "{found:?}");
        let calls = std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap();
        assert_eq!(calls.trim(), "cargo= dnt=1", "none of the node's own variables, the opt-outs on");
        // Its files are written into the version's folder first, `0600`.
        let constraints = version_dir.join("constraints.txt");
        assert_eq!(std::fs::read_to_string(&constraints).unwrap(), "left-pad<2\n");
        assert_eq!(std::fs::metadata(&constraints).unwrap().permissions().mode() & 0o777, 0o600);
        // There already: npm is not run again.
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("1.2.3") }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count(), 1);
        // A version its package.json does not say is not installed, nor linked.
        match runner.answer(IntegrationOp::Install { install: order("1.2.4") }).await {
            IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("npm installed ex-tool 1.2.3, not the pinned 1.2.4"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(runner.find("ex-tool").unwrap().unwrap().starts_with(std::fs::canonicalize(&version_dir).unwrap()), "the checked version is still the one run");
        assert!(!version_dir.join("node_modules/.bin/ex-tool.asked").exists(), "an npm install's program is never asked its version");
        // An npm install naming no package at the pinned version is refused.
        let calls_before = std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count();
        let mut unnamed = order("1.2.7");
        if let InstallStep::Command { argv, .. } = &mut unnamed.step {
            *argv.last_mut().unwrap() = "ex-tool".into();
        }
        assert!(matches!(runner.answer(IntegrationOp::Install { install: unnamed }).await, IntegrationResult::Installed { installed: false, reason: Some(reason), .. } if reason.contains("does not name its package at 1.2.7")));
        assert_eq!(std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count(), calls_before, "refused before npm is run");
        assert!(!runner.install_dir("dev.pill.example", "1.2.7").unwrap().exists(), "nor its folder made");
        // Only a package manager it knows, and only the environment it sets.
        let mut shell = order("1.2.6");
        if let InstallStep::Command { argv, npm_package, .. } = &mut shell.step {
            argv[0] = "sh".into();
            // As an older hub sends it: no npm package named.
            *npm_package = None;
        }
        assert!(matches!(runner.answer(IntegrationOp::Install { install: shell }).await, IntegrationResult::Installed { installed: false, reason: Some(reason), .. } if reason.contains("not one of the package managers")));
        let mut env = order("1.2.5");
        if let InstallStep::Command { env, .. } = &mut env.step {
            env.insert("NODE_OPTIONS".into(), "--require /tmp/x.js".into());
        }
        assert!(matches!(runner.answer(IntegrationOp::Install { install: env }).await, IntegrationResult::Installed { installed: false, reason: Some(reason), .. } if reason.contains("NODE_OPTIONS")));
        // A plugin's id or version that would name another folder.
        let mut escaping = order("1.2.3");
        escaping.plugin_id = "../x".into();
        assert!(matches!(runner.answer(IntegrationOp::Install { install: escaping }).await, IntegrationResult::Installed { installed: false, .. }));
        // A hosted server needs nothing; a program already on the machine is
        // only looked for.
        let remote = InstallOrder { integration_id: "example".into(), plugin_id: "dev.pill.example".into(), step: InstallStep::Remote, ..InstallOrder::default() };
        assert!(matches!(runner.answer(IntegrationOp::Install { install: remote }).await, IntegrationResult::Installed { installed: true, .. }));
        let look = |program: &str| InstallOrder { integration_id: "example".into(), plugin_id: "dev.pill.example".into(), step: InstallStep::PathCheck { program: Some(program.into()), expected_version: None, fixed_args: Vec::new() }, ..InstallOrder::default() };
        assert!(matches!(runner.answer(IntegrationOp::Install { install: look("ex-tool") }).await, IntegrationResult::Installed { installed: true, .. }));
        assert!(matches!(runner.answer(IntegrationOp::Install { install: look("not-here-at-all") }).await, IntegrationResult::Installed { installed: false, reason: Some(reason), .. } if reason.contains("not on this machine")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave 2A (`itm_01MAC1DZZB3KSWEBMTTCGTRXJH`, P1 #5): an install for
    /// a system this machine is not (a Mac-only one on Linux) is refused
    /// first, in plain words, nothing looked for, made or run, and never
    /// `installed`; a release with nothing for this system says where it
    /// runs too, even from an older hub that sends no systems.
    #[tokio::test]
    async fn an_install_for_another_system_is_refused_in_plain_words_before_anything_runs() {
        let here = pill_proto::integrations_exec::current_os().expect("a known system");
        let (other, said) = if here == "macos" { ("linux", "Runs on Linux only") } else { ("macos", "Runs on Macs only") };
        let dir = scratch("install-os");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let mut order = keyed_order("1.2.3", "1.2.3", &[]);
        order.os_support = vec![other.to_owned()];
        assert_eq!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: false, version: None, reason: Some(said.into()) });
        assert!(!runner.install_dir("dev.pill.example", "1.2.3").unwrap().exists(), "no folder made");
        assert!(!dir.join("data").join(DIR).join(INSTALLS).join("dev.pill.example").join("calls").exists(), "npm never run");
        // Its own system named, or none (an older hub): on to the install.
        order.os_support = vec![other.to_owned(), here.to_owned()];
        assert!(matches!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: true, .. }));
        // A program only looked for (never installed) is held to it too.
        let look = InstallOrder { integration_id: "example".into(), plugin_id: "dev.pill.example".into(), step: InstallStep::PathCheck { program: Some("ex-tool".into()), expected_version: None, fixed_args: Vec::new() }, os_support: vec![other.to_owned()], ..InstallOrder::default() };
        assert_eq!(runner.answer(IntegrationOp::Install { install: look }).await, IntegrationResult::Installed { installed: false, version: None, reason: Some(said.into()) });

        // A release only for another system, from an older hub (no
        // systems): where it runs, never "no release of it for linux_x86_64".
        let other_platform = if here == "macos" { "linux_x86_64" } else { "darwin_arm64" };
        let release = |platforms: &[&str]| InstallOrder {
            integration_id: "example".into(),
            plugin_id: "dev.pill.example".into(),
            program: Some("ex-release".into()),
            version: Some("1.0.0".into()),
            step: InstallStep::Download {
                assets: platforms.iter().map(|platform| ((*platform).to_owned(), pill_proto::integrations_exec::ReleaseAsset { url: "https://127.0.0.1:9/x.tar.gz".into(), sha256: "0".repeat(64), ..Default::default() })).collect(),
                max_download_bytes: None,
                max_unpacked_bytes: None,
            },
            os_support: Vec::new(),
        };
        assert_eq!(runner.answer(IntegrationOp::Install { install: release(&[other_platform]) }).await, IntegrationResult::Installed { installed: false, version: None, reason: Some(said.into()) });
        // This system, another processor: the platform's own name kept.
        let platform = pill_proto::integrations_exec::current_platform().expect("a known platform");
        let sibling = match platform {
            "linux_x86_64" => "linux_arm64",
            "linux_arm64" => "linux_x86_64",
            "darwin_arm64" => "darwin_x86_64",
            _ => "darwin_arm64",
        };
        let IntegrationResult::Installed { installed: false, reason: Some(reason), .. } = runner.answer(IntegrationOp::Install { install: release(&[sibling]) }).await else { panic!("refused") };
        assert_eq!(reason, format!("there is no release of it for {platform}"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave 2A (P2): Homebrew's fallback on a machine without Homebrew
    /// takes the program already on the `PATH` (a system package's
    /// `ffmpeg`) as ready; one not there is told what to install it with,
    /// never only "brew is not on this machine".
    #[tokio::test]
    async fn a_homebrew_fallback_without_homebrew_takes_the_program_on_the_path_or_says_what_to_do() {
        let dir = scratch("install-brewless");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        // Only the tools folder: no brew, nothing of the host's.
        runner.path = OsString::from(tools.display().to_string());
        let brew = |program: &str| InstallOrder {
            integration_id: "example-media".into(),
            plugin_id: "dev.pill.example-media".into(),
            program: Some(program.into()),
            version: Some("8.0.1".into()),
            step: InstallStep::Command { argv: vec!["brew".into(), "install".into(), "--formula".into(), program.into()], env: BTreeMap::new(), expected_version: "8.0.1".into(), uv_package: None, npm_package: None, bin_dir: None, files: BTreeMap::new() },
            os_support: Vec::new(),
        };
        let IntegrationResult::Installed { installed: false, reason: Some(reason), .. } = runner.answer(IntegrationOp::Install { install: brew("ex-media") }).await else { panic!("not there: refused") };
        if cfg!(target_os = "macos") {
            assert!(reason.contains("Homebrew") && reason.contains("ex-media"), "{reason}");
        } else {
            assert_eq!(reason, "ex-media is not installed on this machine: install ex-media with your system package manager (such as apt or dnf) or Homebrew, then try again");
        }
        assert!(!runner.install_dir("dev.pill.example-media", "8.0.1").unwrap().exists(), "no folder made");
        // On the PATH already (as apt put it there): ready, at whatever
        // version it is, as a looked-for program is.
        let program = tools.join("ex-media");
        crate::test_files::write_executable(&program, "#!/bin/sh\necho ex-media version 7.1\n");
        assert_eq!(runner.answer(IntegrationOp::Install { install: brew("ex-media") }).await, IntegrationResult::Installed { installed: true, version: None, reason: None });
        // With Homebrew there, Homebrew installs the pin as before.
        let brew_bin = tools.join("brew");
        crate::test_files::write_executable(&brew_bin, format!("#!/bin/sh\necho ran >> {}\nexit 1\n", dir.join("brew-ran").display()));
        assert!(matches!(runner.answer(IntegrationOp::Install { install: brew("ex-media") }).await, IntegrationResult::Installed { installed: false, .. }));
        assert!(dir.join("brew-ran").exists(), "Homebrew was run");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave 2D (P1): a Homebrew install is held by the keg the program that
    /// runs is in (`<prefix>/Cellar/<formula>/<version>`): a newer
    /// homebrew-core release (`qpdf` 12.4.4 where 12.4.3 is pinned) is
    /// installed, an older one never, and its program is never asked its
    /// `--version` (`diff-pdf --version` prints its usage and exits 2). A
    /// tap's formula is held to its pin exactly. Another program of that
    /// name first on the `PATH` (apt's, MacPorts') is refused by its path.
    #[tokio::test]
    async fn a_homebrew_install_is_held_by_the_keg_that_runs() {
        let dir = scratch("install-brew-keg");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        let prefix = dir.join("brew");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        runner.path = OsString::from(format!("{}:{}:/usr/bin:/bin", tools.display(), prefix.join("bin").display()));
        // A Homebrew that installs `ex-pdf` at `version` into its keg and
        // links it, as `brew install` does.
        let brew = |version: &str| {
            let keg = prefix.join("Cellar/ex-pdf").join(version).join("bin");
            let script = format!(
                "#!/bin/sh\ncase \"$1\" in\n--prefix) echo {prefix}; exit 0;;\ninstall) mkdir -p {keg}; printf '#!/bin/sh\\necho usage: ex-pdf a.pdf b.pdf >&2\\nexit 2\\n' > {keg}/ex-pdf; chmod 755 {keg}/ex-pdf; ln -sf {keg}/ex-pdf {prefix}/bin/ex-pdf; exit 0;;\nesac\nexit 9\n",
                prefix = prefix.display(),
                keg = keg.display()
            );
            crate::test_files::write_executable(&tools.join("brew"), script);
        };
        let order = |formula: &str, pin: &str| InstallOrder {
            integration_id: "ex-pdf".into(),
            plugin_id: "dev.pill.ex-pdf".into(),
            program: Some("ex-pdf".into()),
            version: Some(pin.into()),
            step: InstallStep::Command { argv: vec!["brew".into(), "install".into(), "--formula".into(), formula.into()], env: BTreeMap::new(), expected_version: pin.into(), uv_package: None, npm_package: None, bin_dir: None, files: BTreeMap::new() },
            os_support: Vec::new(),
        };
        brew("12.4.4");
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("ex-pdf", "12.4.3") }).await, IntegrationResult::Installed { installed: true, version: Some("12.4.4".into()), reason: None }, "a newer core release is taken");
        brew("12.4.3_1");
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("ex-pdf", "12.4.3") }).await, IntegrationResult::Installed { installed: true, version: Some("12.4.3".into()), reason: None }, "its revision left off");
        brew("12.4.2");
        let IntegrationResult::Installed { installed: false, reason: Some(reason), .. } = runner.answer(IntegrationOp::Install { install: order("ex-pdf", "12.4.3") }).await else { panic!("an older one is refused") };
        assert!(reason.contains("older than the 12.4.3") && reason.contains("brew upgrade ex-pdf"), "{reason}");
        // A tap's formula, at another version than its pin: refused.
        brew("12.4.4");
        let IntegrationResult::Installed { installed: false, reason: Some(reason), .. } = runner.answer(IntegrationOp::Install { install: order("owner/tap/ex-pdf", "12.4.3") }).await else { panic!("a tap that moved is refused") };
        assert!(reason.contains("not the audited 12.4.3"), "{reason}");
        // A decoy first on the PATH: what would run is not Homebrew's.
        let decoy = tools.join("ex-pdf");
        crate::test_files::write_executable(&decoy, "#!/bin/sh\necho ex-pdf 99\n");
        let IntegrationResult::Installed { installed: false, reason: Some(reason), .. } = runner.answer(IntegrationOp::Install { install: order("ex-pdf", "12.4.3") }).await else { panic!("a decoy is refused") };
        assert!(reason.starts_with(&format!("another ex-pdf ({}) comes first on this machine's PATH", decoy.display())), "{reason}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave 2D (P2): rustup's `cargo` with no default toolchain installs on
    /// `stable` (`cargo +stable install ...`); with no `stable` either, it
    /// says in words what to run.
    #[tokio::test]
    async fn a_cargo_install_with_no_default_toolchain_runs_on_stable_or_says_what_to_do() {
        let dir = scratch("install-cargo-stable");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let cargo = |stable: bool| {
            let on_stable = if stable {
                "shift; root=''; while [ $# -gt 0 ]; do if [ \"$1\" = --root ]; then root=\"$2\"; fi; shift; done\nmkdir -p \"$root/bin\"; printf '#!/bin/sh\\necho ex-cargo 0.20.2\\n' > \"$root/bin/ex-cargo\"; chmod 755 \"$root/bin/ex-cargo\"; exit 0"
            } else {
                "echo \"error: toolchain 'stable-x86_64-unknown-linux-gnu' is not installed\" >&2; exit 1"
            };
            let script = format!("#!/bin/sh\nif [ \"$1\" = +stable ]; then\n{on_stable}\nfi\necho \"error: rustup could not choose a version of cargo to run, because one wasn't specified explicitly, and no default is configured.\" >&2\nexit 1\n");
            crate::test_files::write_executable(&tools.join("cargo"), script);
        };
        let order = InstallOrder {
            integration_id: "ex-cargo".into(),
            plugin_id: "dev.pill.ex-cargo".into(),
            program: Some("ex-cargo".into()),
            version: Some("0.20.2".into()),
            step: InstallStep::Command {
                argv: ["cargo", "install", "--locked", "--root", INSTALL_DIR, "--version", "0.20.2", "ex-cargo"].into_iter().map(str::to_owned).collect(),
                env: BTreeMap::new(),
                expected_version: "0.20.2".into(),
                uv_package: None,
                npm_package: None,
                bin_dir: Some("bin".into()),
                files: BTreeMap::new(),
            },
            os_support: Vec::new(),
        };
        cargo(false);
        assert_eq!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: false, version: None, reason: Some(prereqs::NO_RUST_TOOLCHAIN.into()) });
        cargo(true);
        assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("0.20.2".into()), reason: None });
        assert!(runner.find("ex-cargo").unwrap().unwrap().starts_with(std::fs::canonicalize(runner.install_dir("dev.pill.ex-cargo", "0.20.2").unwrap()).unwrap()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Wave 2D (P1): a script whose interpreter is not on the machine
    /// (WP-CLI's `#!/usr/bin/env php`) fails its check saying what to
    /// install, never `env: php: No such file or directory`.
    #[tokio::test]
    async fn a_script_without_its_interpreter_says_what_to_install() {
        let dir = scratch("probe-no-php");
        let mut runner = runner(&dir, "wp", "#!/usr/bin/env pill-no-such-php\n<?php\n");
        runner.path = OsString::from("/usr/bin:/bin");
        let mut run = spec("wp", &["--info"]);
        run.integration_id = "wp-cli".into();
        let probe = IntegrationOp::Probe { run, timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        let IntegrationResult::Probed { found: false, ok: false, reason: Some(reason) } = runner.answer(probe).await else { panic!("refused before it runs") };
        assert!(reason.starts_with("wp-cli needs pill-no-such-php installed on this machine"), "{reason}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An npm install of `ex-tool` at `expected`, into the folder `key`
    /// names (`1.2.3+c-<digest>` for a constraint-keyed one), with `files`.
    fn keyed_order(key: &str, expected: &str, files: &[(&str, &str)]) -> InstallOrder {
        InstallOrder {
            integration_id: "example".into(),
            plugin_id: "dev.pill.example".into(),
            program: Some("ex-tool".into()),
            version: Some(key.into()),
            step: InstallStep::Command {
                argv: ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts"].into_iter().map(str::to_owned).chain([format!("ex-tool@{expected}")]).collect(),
                env: INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                expected_version: expected.into(),
                uv_package: None,
                npm_package: Some("ex-tool".into()),
                bin_dir: Some("node_modules/.bin".into()),
                files: files.iter().map(|(path, content)| ((*path).to_owned(), (*content).to_owned())).collect(),
            },
            os_support: Vec::new(),
        }
    }

    fn installs_run(runner: &Runner) -> usize {
        let calls = runner.data.join(DIR).join(INSTALLS).join("dev.pill.example").join("calls");
        std::fs::read_to_string(calls).map(|text| text.lines().count()).unwrap_or(0)
    }

    /// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` §2.3.5: a link already at an install
    /// file's name is replaced, never followed: what it pointed to is left
    /// as it was, and the file is a `0600` file of its own.
    #[tokio::test]
    async fn an_installs_file_replaces_a_link_at_its_name_and_never_follows_it() {
        let dir = scratch("install-files-link");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        fake_npm(&dir.join("tools"), "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", dir.join("tools").display()));
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3+c-0123456789ab").unwrap();
        std::fs::create_dir_all(&version_dir).unwrap();
        let outside = dir.join("outside.txt");
        std::fs::write(&outside, "kept as it was\n").unwrap();
        std::os::unix::fs::symlink(&outside, version_dir.join("constraints.txt")).unwrap();
        let order = keyed_order("1.2.3+c-0123456789ab", "1.2.3", &[("constraints.txt", "left-pad<2\n")]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "kept as it was\n", "the link's target is never written");
        let meta = std::fs::symlink_metadata(version_dir.join("constraints.txt")).unwrap();
        assert!(meta.file_type().is_file() && !meta.file_type().is_symlink(), "{meta:?}");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(version_dir.join("constraints.txt")).unwrap(), "left-pad<2\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` §2.3.5: an install file's path that
    /// would leave the version's folder is refused before anything is made
    /// or run, and before an install already there is taken as it is.
    #[tokio::test]
    async fn an_installs_file_path_out_of_its_folder_is_refused_fresh_or_installed() {
        let dir = scratch("install-files-escape");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        fake_npm(&dir.join("tools"), "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", dir.join("tools").display()));
        let refused = |result: IntegrationResult| matches!(result, IntegrationResult::Installed { installed: false, reason: Some(reason), .. } if reason.contains("is not a plain path inside the install's folder"));
        let bad_paths = ["../escape", "/etc/passwd", "sub/../escape", "./constraints.txt", "sub//x", ""];
        // Fresh: nothing made, nothing run.
        for bad in bad_paths {
            let order = keyed_order("1.2.3+c-0123456789ab", "1.2.3", &[("constraints.txt", "left-pad<2\n"), (bad, "x\n")]);
            assert!(refused(runner.answer(IntegrationOp::Install { install: order }).await), "{bad:?}");
            assert!(!runner.install_dir("dev.pill.example", "1.2.3+c-0123456789ab").unwrap().exists(), "{bad:?}: no folder made");
            assert_eq!(installs_run(&runner), 0, "{bad:?}: npm never run");
        }
        assert!(!dir.join("escape").exists() && !runner.data.join(DIR).join(INSTALLS).join("dev.pill.example").join("escape").exists());
        // Installed already: still refused, before the fast path.
        let good = keyed_order("1.2.3+c-0123456789ab", "1.2.3", &[("constraints.txt", "left-pad<2\n")]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: good.clone() }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(installs_run(&runner), 1);
        for bad in bad_paths {
            let order = keyed_order("1.2.3+c-0123456789ab", "1.2.3", &[("constraints.txt", "left-pad<2\n"), (bad, "x\n")]);
            assert!(refused(runner.answer(IntegrationOp::Install { install: order }).await), "{bad:?}: refused though installed");
            assert_eq!(installs_run(&runner), 1, "{bad:?}: npm not run again");
        }
        assert!(!runner.data.join(DIR).join(INSTALLS).join("dev.pill.example").join("escape").exists());
        // The good order still finds it there, untouched.
        assert_eq!(runner.answer(IntegrationOp::Install { install: good }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(installs_run(&runner), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` §2.3.5 (N4): new constraints at the
    /// same version are a new folder, installed anew and linked; and an
    /// install whose files are not as the order gives them (changed,
    /// gone, a link) is never taken as there already.
    #[tokio::test]
    async fn new_constraints_reinstall_and_files_not_as_given_are_never_a_cache_hit() {
        let dir = scratch("install-files-reinstall");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        fake_npm(&dir.join("tools"), "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", dir.join("tools").display()));
        let installed = IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None };
        let first = keyed_order("1.2.3+c-aaaaaaaaaaaa", "1.2.3", &[("constraints.txt", "left-pad<2\n")]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: first.clone() }).await, installed);
        assert_eq!(installs_run(&runner), 1);
        let first_dir = std::fs::canonicalize(runner.install_dir("dev.pill.example", "1.2.3+c-aaaaaaaaaaaa").unwrap()).unwrap();
        assert!(runner.find("ex-tool").unwrap().unwrap().starts_with(&first_dir));
        assert_eq!(runner.answer(IntegrationOp::Install { install: first }).await, installed);
        assert_eq!(installs_run(&runner), 1, "the same constraints: there already");
        // (a) Tightened constraints, the same expected version: a new folder,
        // installed anew, and the program linked there.
        let second = keyed_order("1.2.3+c-bbbbbbbbbbbb", "1.2.3", &[("constraints.txt", "left-pad<2,>=1.3\n")]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        assert_eq!(installs_run(&runner), 2, "installed anew");
        let second_dir = std::fs::canonicalize(runner.install_dir("dev.pill.example", "1.2.3+c-bbbbbbbbbbbb").unwrap()).unwrap();
        assert!(runner.find("ex-tool").unwrap().unwrap().starts_with(&second_dir), "relinked to the new folder");
        let constraints = second_dir.join("constraints.txt");
        assert_eq!(std::fs::read_to_string(&constraints).unwrap(), "left-pad<2,>=1.3\n");
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        assert_eq!(installs_run(&runner), 2, "as given: there already");
        // (b) The same key, its file not as given: written again, run again.
        let rewritten = |runs: usize| {
            assert_eq!(installs_run(&runner), runs, "the installer is run again");
            let meta = std::fs::symlink_metadata(&constraints).unwrap();
            assert!(meta.file_type().is_file() && !meta.file_type().is_symlink(), "{meta:?}");
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::read_to_string(&constraints).unwrap(), "left-pad<2,>=1.3\n");
        };
        std::fs::write(&constraints, "left-pad<3\n").unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        rewritten(3);
        // Same size, other bytes.
        std::fs::write(&constraints, "left-pad<2,>=1.4\n").unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        rewritten(4);
        std::fs::remove_file(&constraints).unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        rewritten(5);
        // A link to a file of exactly those bytes is still not the file.
        let outside = dir.join("outside.txt");
        std::fs::write(&outside, "left-pad<2,>=1.3\n").unwrap();
        std::fs::remove_file(&constraints).unwrap();
        std::os::unix::fs::symlink(&outside, &constraints).unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: second.clone() }).await, installed);
        rewritten(6);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "left-pad<2,>=1.3\n", "never written through the link");
        // A folder at its name is refused, never read as the file.
        std::fs::remove_file(&constraints).unwrap();
        std::fs::create_dir(&constraints).unwrap();
        assert!(!install_files_match(&second_dir, &[("constraints.txt".to_owned(), "left-pad<2,>=1.3\n".to_owned())].into()));
        std::fs::remove_dir(&constraints).unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: second }).await, installed);
        rewritten(7);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// [`install_files_match`] on its own: exact bytes in a regular file
    /// reached through no link, in a subfolder too; none is always a match.
    #[test]
    fn install_files_match_only_plain_files_of_exactly_those_bytes() {
        let dir = scratch("install-files-match");
        let files = |list: &[(&str, &str)]| -> BTreeMap<String, String> { list.iter().map(|(p, c)| ((*p).to_owned(), (*c).to_owned())).collect() };
        assert!(install_files_match(&dir, &BTreeMap::new()));
        assert!(install_files_match(&dir.join("not-there"), &BTreeMap::new()), "none: nothing to check");
        assert!(!install_files_match(&dir, &files(&[("a.txt", "x\n")])), "missing");
        std::fs::write(dir.join("a.txt"), "x\n").unwrap();
        assert!(install_files_match(&dir, &files(&[("a.txt", "x\n")])));
        assert!(!install_files_match(&dir, &files(&[("a.txt", "y\n")])), "other bytes");
        assert!(!install_files_match(&dir, &files(&[("a.txt", "x\n\n")])), "other size");
        assert!(!install_files_match(&dir, &files(&[("a.txt", "")])), "empty expected, file not");
        assert!(!install_files_match(&dir, &files(&[("../a.txt", "x\n")])), "out of its folder");
        // A subfolder reached through a link is never followed.
        std::fs::create_dir(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/b.txt"), "b\n").unwrap();
        assert!(install_files_match(&dir, &files(&[("real/b.txt", "b\n")])));
        std::os::unix::fs::symlink(dir.join("real"), dir.join("linked")).unwrap();
        assert!(!install_files_match(&dir, &files(&[("linked/b.txt", "b\n")])));
        // Nor is the folder itself a link.
        std::os::unix::fs::symlink(&dir, dir.with_extension("link")).unwrap();
        assert!(!install_files_match(&dir.with_extension("link"), &files(&[("a.txt", "x\n")])));
        let _ = std::fs::remove_file(dir.with_extension("link"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA7D06GB9DH7QM5XJ9843TM6` (M4): a FIFO where an install file
    /// should be is no match, and checking it never blocks waiting for a
    /// writer (the leaf is opened non-blocking, never as a terminal).
    #[cfg(unix)]
    #[test]
    fn install_files_match_is_false_for_a_fifo_without_blocking() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("install-files-fifo");
        let fifo = dir.join("constraints.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path in the test's own folder.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
        let files: BTreeMap<String, String> = [("constraints.txt".to_owned(), "mcp<2\n".to_owned())].into();
        let (done, finished) = std::sync::mpsc::channel();
        let checking = dir.clone();
        std::thread::spawn(move || {
            let _ = done.send(install_files_match(&checking, &files));
        });
        let matched = finished.recv_timeout(std::time::Duration::from_secs(10)).expect("install_files_match blocked on a FIFO");
        assert!(!matched, "a FIFO is not a regular file");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA7D06GB9DH7QM5XJ9843TM6` (M1): a node takes a plugin id or
    /// version folder of at most 128 bytes, the hub's
    /// `pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN` (held to 128 in
    /// `pill-plugin`'s own tests): never shorter than the hub plans.
    #[test]
    fn an_install_component_is_at_most_128_bytes_as_the_hub_plans() {
        assert_eq!(INSTALL_COMPONENT_MAX_LEN, 128);
        let long = |len: usize| format!("1.0.0+{}", "a".repeat(len - "1.0.0+".len()));
        install_component(&long(128)).unwrap();
        assert!(install_component(&long(129)).is_err());
        // The longest key shape the hub writes, at the cap.
        let key = format!("{}+36a598f5abd1.c-0fc4c169fb4d.e-29b650c270d1.s", "1".repeat(128 - "+36a598f5abd1.c-0fc4c169fb4d.e-29b650c270d1.s".len()));
        assert_eq!(key.len(), 128);
        install_component(&key).unwrap();
        install_component(&format!("dev.pill.{}", "x".repeat(128 - "dev.pill.".len()))).unwrap();
        assert!(install_component(&format!("dev.pill.{}", "x".repeat(129 - "dev.pill.".len()))).is_err());
    }

    /// A scoped npm stdio MCP server (`@perplexity-ai/mcp-server`, its
    /// `perplexity-mcp` deaf to `--version`): installed, checked by its own
    /// `package.json`, linked, and never asked.
    #[tokio::test]
    async fn a_scoped_npm_stdio_mcp_server_is_checked_by_its_package_json() {
        let dir = scratch("install-npm-scoped");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "perplexity-mcp", "1.5.0");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let order = |version: &str| InstallOrder {
            integration_id: "perplexity".into(),
            plugin_id: "dev.pill.perplexity".into(),
            program: Some("perplexity-mcp".into()),
            version: Some(version.into()),
            step: InstallStep::Command {
                argv: ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", "--no-audit", "--no-fund", "--save-exact"].into_iter().map(str::to_owned).chain([format!("@perplexity-ai/mcp-server@{version}")]).collect(),
                env: INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                expected_version: version.into(),
                uv_package: None,
                npm_package: Some("@perplexity-ai/mcp-server".into()),
                bin_dir: Some("node_modules/.bin".into()),
                files: BTreeMap::new(),
            },
            os_support: Vec::new(),
        };
        let started = std::time::Instant::now();
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("1.5.0") }).await, IntegrationResult::Installed { installed: true, version: Some("1.5.0".into()), reason: None });
        assert!(started.elapsed() < VERSION_WAIT, "never waits on the server's --version");
        let version_dir = runner.install_dir("dev.pill.perplexity", "1.5.0").unwrap();
        assert!(runner.find("perplexity-mcp").unwrap().unwrap().starts_with(std::fs::canonicalize(&version_dir).unwrap()));
        assert!(!version_dir.join("node_modules/.bin/perplexity-mcp.asked").exists(), "the server is never asked its version");
        // `#23456` Minor 5b: linked to the scoped package's own file.
        assert_eq!(std::fs::read_link(runner.bin().join("perplexity-mcp")).unwrap(), std::fs::canonicalize(version_dir.join("node_modules/@perplexity-ai/mcp-server/index.js")).unwrap());
        // There already: found by its package.json, npm not run again.
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("1.5.0") }).await, IntegrationResult::Installed { installed: true, version: Some("1.5.0".into()), reason: None });
        assert_eq!(std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count(), 1);
        // A registry that hands back another version: never the pinned one.
        match runner.answer(IntegrationOp::Install { install: order("1.5.1") }).await {
            IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("npm installed @perplexity-ai/mcp-server 1.5.0, not the pinned 1.5.1"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(runner.find("perplexity-mcp").unwrap().unwrap().starts_with(std::fs::canonicalize(&version_dir).unwrap()), "the checked version is still the one run");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20329` Review 1 P2-3: a node from before `.tar.xz` releases were
    /// unpacked wrote Linear's archive itself as `<version>/linear`, `0755`.
    /// The same version asked again never links that file: it is read, seen
    /// to be an archive, and the release is fetched again (here an address
    /// nothing answers, so the fetch is what fails), never the archive run.
    /// A real program there is still linked without a fetch.
    #[tokio::test]
    async fn a_kept_archive_is_never_linked_as_the_program() {
        let dir = scratch("install-stale-xz");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let platform = pill_proto::integrations_exec::current_platform().expect("a platform with releases");
        let order = InstallOrder {
            integration_id: "linear".into(),
            plugin_id: "dev.pill.linear".into(),
            program: Some("linear".into()),
            version: Some("4.1.0".into()),
            step: InstallStep::Download {
                assets: BTreeMap::from([(platform.to_owned(), pill_proto::integrations_exec::ReleaseAsset { url: "https://127.0.0.1:9/linear.tar.xz".into(), sha256: "0".repeat(64), ..Default::default() })]),
                max_download_bytes: None,
                max_unpacked_bytes: None,
            },
            os_support: Vec::new(),
        };
        let version_dir = runner.install_dir("dev.pill.linear", "4.1.0").unwrap();
        std::fs::create_dir_all(&version_dir).unwrap();
        let kept = version_dir.join("linear");
        let stale = xz(&tarball(&[("linear-x86_64-unknown-linux-gnu/linear", b"\x7fELF linear", 0o755)], false));
        crate::test_files::write_executable(&kept, &stale);
        assert!(crate::setup::runnable(&kept) && !kept_program(&kept, "linear"), "runnable, yet an archive");
        match runner.answer(IntegrationOp::Install { install: order.clone() }).await {
            IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("could not be downloaded"), "fetched again, never linked: {reason}"),
            other => panic!("the archive was kept as the program: {other:?}"),
        }
        assert!(runner.find("linear").unwrap().is_none(), "nothing linked");
        // A real program there is kept and linked, no fetch.
        std::fs::remove_file(&kept).unwrap();
        crate::test_files::write_executable(&kept, b"#!/bin/sh\necho linear\n");
        assert!(kept_program(&kept, "linear"));
        assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("4.1.0".into()), reason: None });
        assert!(runner.find("linear").unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA9M1BW7XP1QHZ25VQW80648`: a release pinned anew (v1, then
    /// v2) turns the program's link to the new version in one step; v2 asked
    /// again (the hub reconciling a connected integration) is a no-op that
    /// fetches nothing (its release's address answers nothing here) and
    /// writes nothing: the same link, no file made beside it.
    #[tokio::test]
    async fn a_release_upgraded_relinks_once_and_the_same_version_again_writes_nothing() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("install-upgrade");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let platform = pill_proto::integrations_exec::current_platform().expect("a platform with releases");
        let order = |version: &str| InstallOrder {
            integration_id: "linear".into(),
            plugin_id: "dev.pill.linear".into(),
            program: Some("linear".into()),
            version: Some(version.into()),
            step: InstallStep::Download {
                assets: BTreeMap::from([(platform.to_owned(), pill_proto::integrations_exec::ReleaseAsset { url: format!("https://127.0.0.1:9/linear-{version}.tar.gz"), sha256: "0".repeat(64), ..Default::default() })]),
                max_download_bytes: None,
                max_unpacked_bytes: None,
            },
            os_support: Vec::new(),
        };
        let kept = |version: &str| {
            let version_dir = runner.install_dir("dev.pill.linear", version).unwrap();
            std::fs::create_dir_all(&version_dir).unwrap();
            let program = version_dir.join("linear");
            crate::test_files::write_executable(&program, format!("#!/bin/sh\necho linear {version}\n"));
            program
        };
        let (v1, v2) = (kept("4.1.0"), kept("4.2.0"));
        let at = runner.bin().join("linear");
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("4.1.0") }).await, IntegrationResult::Installed { installed: true, version: Some("4.1.0".into()), reason: None });
        assert_eq!(std::fs::read_link(&at).unwrap(), v1);
        // Upgraded: the link turned to v2.
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("4.2.0") }).await, IntegrationResult::Installed { installed: true, version: Some("4.2.0".into()), reason: None });
        assert_eq!(std::fs::read_link(&at).unwrap(), v2);
        assert_eq!(runner.find("linear").unwrap().unwrap(), std::fs::canonicalize(&v2).unwrap());
        let linked = std::fs::symlink_metadata(&at).unwrap();
        // v2 again: nothing fetched, nothing written.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("4.2.0") }).await, IntegrationResult::Installed { installed: true, version: Some("4.2.0".into()), reason: None });
        let again = std::fs::symlink_metadata(&at).unwrap();
        assert_eq!((again.ino(), again.mtime(), again.mtime_nsec()), (linked.ino(), linked.mtime(), linked.mtime_nsec()), "the very same link");
        let mut beside: Vec<String> = std::fs::read_dir(runner.bin()).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        beside.sort();
        assert_eq!(beside, ["linear", "unrelated"], "no link made beside it");
        // Back to v1 (a pin moved back): turned once more.
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("4.1.0") }).await, IntegrationResult::Installed { installed: true, version: Some("4.1.0".into()), reason: None });
        assert_eq!(std::fs::read_link(&at).unwrap(), v1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA9M1BW7XP1QHZ25VQW80648` P2-3b: a package manager's install
    /// pinned anew (npm, 1.2.3 then 1.2.4) turns the program's link to the
    /// new version's own file; 1.2.4 asked again (the hub reconciling) runs
    /// no package manager and writes nothing: the very same link.
    #[tokio::test]
    async fn an_npm_install_upgraded_relinks_once_and_the_same_version_again_runs_nothing() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("install-npm-upgrade");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let at = runner.bin().join("ex-tool");
        let own_file = |version: &str| std::fs::canonicalize(runner.install_dir("dev.pill.example", version).unwrap().join("node_modules/ex-tool/index.js")).unwrap();
        let installed = |version: &str| IntegrationResult::Installed { installed: true, version: Some(version.into()), reason: None };
        fake_npm(&tools, "ex-tool", "1.2.3");
        assert_eq!(runner.answer(IntegrationOp::Install { install: keyed_order("1.2.3", "1.2.3", &[]) }).await, installed("1.2.3"));
        assert_eq!(std::fs::read_link(&at).unwrap(), own_file("1.2.3"));
        assert_eq!(installs_run(&runner), 1);
        // Upgraded: the registry now has 1.2.4; linked to its own file.
        fake_npm(&tools, "ex-tool", "1.2.4");
        assert_eq!(runner.answer(IntegrationOp::Install { install: keyed_order("1.2.4", "1.2.4", &[]) }).await, installed("1.2.4"));
        assert_eq!(std::fs::read_link(&at).unwrap(), own_file("1.2.4"));
        assert_eq!(installs_run(&runner), 2);
        let linked = std::fs::symlink_metadata(&at).unwrap();
        // 1.2.4 again: npm never run, the link never written.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(runner.answer(IntegrationOp::Install { install: keyed_order("1.2.4", "1.2.4", &[]) }).await, installed("1.2.4"));
        let again = std::fs::symlink_metadata(&at).unwrap();
        assert_eq!((again.ino(), again.mtime(), again.mtime_nsec()), (linked.ino(), linked.mtime(), linked.mtime_nsec()), "the very same link");
        assert_eq!(installs_run(&runner), 2, "npm is not run again");
        let mut beside: Vec<String> = std::fs::read_dir(runner.bin()).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        beside.sort();
        assert_eq!(beside, ["ex-tool", "unrelated"], "no link made beside it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An npm install order for `ex-tool` at `version`, its vector `words`,
    /// as an older hub sends it: no `npm_package` named, read from `argv`.
    fn npm_order(version: &str, words: &[&str]) -> InstallOrder {
        InstallOrder {
            integration_id: "example".into(),
            plugin_id: "dev.pill.example".into(),
            program: Some("ex-tool".into()),
            version: Some(version.into()),
            step: InstallStep::Command {
                argv: words.iter().map(|word| (*word).to_owned()).collect(),
                env: INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                expected_version: version.into(),
                uv_package: None,
                npm_package: None,
                bin_dir: Some("node_modules/.bin".into()),
                files: [("constraints.txt".to_owned(), "left-pad<2\n".to_owned())].into(),
            },
            os_support: Vec::new(),
        }
    }

    /// [`npm_order`], `uv_package` and `npm_package` as given.
    fn npm_order_naming(version: &str, words: &[&str], uv: Option<&str>, npm: Option<&str>) -> InstallOrder {
        let mut order = npm_order(version, words);
        if let InstallStep::Command { uv_package, npm_package, .. } = &mut order.step {
            *uv_package = uv.map(str::to_owned);
            *npm_package = npm.map(str::to_owned);
        }
        order
    }

    /// npm package names a hub may send that are not plainly npm names:
    /// never accepted, never said back.
    fn invalid_npm_names() -> Vec<String> {
        vec!["Ex-Tool".into(), "../x".into(), "@scope/../x".into(), String::new(), "a".repeat(10 * 1024), "ex\ntool".into(), "ex-tool\x1b[31m".into(), "ex\u{202E}tool".into(), "\u{2066}ex-tool\u{2069}".into()]
    }

    /// `#20157` m4b: the package the hub names (`npm_package`) is checked
    /// against `argv` before anything is written or run, and any refusal
    /// leaves npm unrun and the version's folder unmade; an older hub's
    /// order (none named) still installs by `argv` alone.
    #[tokio::test]
    async fn a_named_npm_package_that_disagrees_is_refused_before_npm_runs() {
        let dir = scratch("install-npm-named");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let base = ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts"];
        let npm = |last: &'static str| base.iter().copied().chain([last]).collect::<Vec<_>>();
        let cargo = ["cargo", "install", "--root", INSTALL_DIR, "ex-tool", "--version", "1.2.3"];
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
        let invalid = invalid_npm_names();
        let mut cases = vec![
            (npm_order_naming("1.2.3", &npm("ex-tool@1.2.3"), Some("ex-tool"), Some("ex-tool")), "the install names both a uv package and an npm package"),
            (npm_order_naming("1.2.3", &npm("ex-tool@1.2.3"), Some("ex-tool"), None), "a uv install cannot run npm"),
            (npm_order_naming("1.2.3", &npm("other-pkg@1.2.3"), None, Some("ex-tool")), "the npm install's package ex-tool does not match its command at 1.2.3"),
            (npm_order_naming("1.2.3", &cargo, None, Some("ex-tool")), "the install names npm package ex-tool for a non-npm command"),
            (npm_order_naming("1.2.3", &npm("ex-tool@1.2.4"), None, Some("ex-tool")), "the npm install does not name its package at 1.2.3"),
            (npm_order_naming("1.2.3", &npm("ex-tool"), None, None), "the npm install does not name its package at 1.2.3"),
        ];
        for name in &invalid {
            cases.push((npm_order_naming("1.2.3", &npm("ex-tool@1.2.3"), None, Some(name.as_str())), "the npm install names an invalid package"));
        }
        for (order, wanted) in cases {
            match runner.answer(IntegrationOp::Install { install: order }).await {
                IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert_eq!(reason, wanted),
                other => panic!("{wanted}: {other:?}"),
            }
            assert!(!version_dir.parent().unwrap().join("calls").exists(), "{wanted}: npm was run");
            assert!(!version_dir.exists(), "{wanted}: its folder was made");
        }
        assert!(runner.find("ex-tool").unwrap().is_none());
        // An older hub's order, none named: installed by `argv` alone.
        assert_eq!(runner.answer(IntegrationOp::Install { install: npm_order_naming("1.2.3", &npm("ex-tool@1.2.3"), None, None) }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count(), 1);
        // And named, scoped or not, the same order is found there already.
        assert_eq!(runner.answer(IntegrationOp::Install { install: npm_order_naming("1.2.3", &npm("ex-tool@1.2.3"), None, Some("ex-tool")) }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20157` m4b: [`resolve_npm_package`] alone, the fail-closed matrix.
    #[test]
    fn an_npm_installs_package_is_the_one_named_or_refused() {
        let argv = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let npm = |last: &str| argv(&["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", last]);
        let plain = npm("ex-tool@1.2.3");
        let scoped = npm("@scope/ex-tool@1.2.3");
        let cargo = argv(&["cargo", "install", "--root", INSTALL_DIR, "ex-tool", "--version", "1.2.3"]);
        let uv = argv(&["uv", "tool", "install", "ex-tool==1.2.3"]);
        // Named: the same package `argv` installs, scoped or not.
        assert_eq!(resolve_npm_package(&plain, "1.2.3", None, Some("ex-tool")), Ok(Some("ex-tool")));
        assert_eq!(resolve_npm_package(&scoped, "1.2.3", None, Some("@scope/ex-tool")), Ok(Some("@scope/ex-tool")));
        // None named (an older hub): `argv` alone, as before.
        assert_eq!(resolve_npm_package(&plain, "1.2.3", None, None), Ok(Some("ex-tool")));
        assert_eq!(resolve_npm_package(&scoped, "1.2.3", None, None), Ok(Some("@scope/ex-tool")));
        assert_eq!(resolve_npm_package(&cargo, "1.2.3", None, None), Ok(None));
        assert_eq!(resolve_npm_package(&uv, "1.2.3", Some("ex-tool"), None), Ok(None));
        assert_eq!(resolve_npm_package(&npm("ex-tool"), "1.2.3", None, None), Err("the npm install does not name its package at 1.2.3".into()));
        // Refused.
        let both = Err("the install names both a uv package and an npm package".into());
        assert_eq!(resolve_npm_package(&plain, "1.2.3", Some("ex-tool"), Some("ex-tool")), both);
        assert_eq!(resolve_npm_package(&uv, "1.2.3", Some("ex-tool"), Some("ex-tool")), both);
        assert_eq!(resolve_npm_package(&plain, "1.2.3", Some("ex-tool"), None), Err("a uv install cannot run npm".into()));
        assert_eq!(resolve_npm_package(&npm("other-pkg@1.2.3"), "1.2.3", None, Some("ex-tool")), Err("the npm install's package ex-tool does not match its command at 1.2.3".into()));
        assert_eq!(resolve_npm_package(&scoped, "1.2.3", None, Some("ex-tool")), Err("the npm install's package ex-tool does not match its command at 1.2.3".into()));
        assert_eq!(resolve_npm_package(&plain, "1.2.3", None, Some("@scope/ex-tool")), Err("the npm install's package @scope/ex-tool does not match its command at 1.2.3".into()));
        assert_eq!(resolve_npm_package(&cargo, "1.2.3", None, Some("ex-tool")), Err("the install names npm package ex-tool for a non-npm command".into()));
        assert_eq!(resolve_npm_package(&uv, "1.2.3", None, Some("ex-tool")), Err("the install names npm package ex-tool for a non-npm command".into()));
        assert_eq!(resolve_npm_package(&npm("ex-tool@1.2.4"), "1.2.3", None, Some("ex-tool")), Err("the npm install does not name its package at 1.2.3".into()));
        assert_eq!(resolve_npm_package(&argv(&["npm", "ci", "ex-tool@1.2.3"]), "1.2.3", None, Some("ex-tool")), Err("the npm install does not name its package at 1.2.3".into()));
        // Not plainly an npm name: refused, never said back, even when
        // `argv` would name it too.
        for name in invalid_npm_names() {
            let echoed = npm(&format!("{name}@1.2.3"));
            for words in [&plain, &echoed] {
                let why = resolve_npm_package(words, "1.2.3", None, Some(name.as_str())).unwrap_err();
                assert_eq!(why, "the npm install names an invalid package", "{:?}", name.get(..32));
            }
        }
    }

    /// `#20157` m3: an npm install's vector that names no package at the
    /// version pinned is refused before anything is written or run: npm is
    /// never asked, the version's folder never made.
    #[tokio::test]
    async fn a_bad_npm_vector_is_refused_before_npm_runs() {
        let dir = scratch("install-npm-bad-argv");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let base = ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts"];
        let with = |last: &'static str| base.iter().copied().chain([last]).collect::<Vec<_>>();
        let mut ci = with("ex-tool@1.2.3");
        ci[1] = "ci";
        for words in [with("ex-tool"), with("ex-tool@1.2.4"), with("Ex-Tool@1.2.3"), with("../x@1.2.3"), ci] {
            match runner.answer(IntegrationOp::Install { install: npm_order("1.2.3", &words) }).await {
                IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("does not name its package at 1.2.3"), "{words:?}: {reason}"),
                other => panic!("{words:?}: {other:?}"),
            }
            let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
            assert!(!version_dir.parent().unwrap().join("calls").exists(), "{words:?}: npm was run");
            assert!(!version_dir.exists(), "{words:?}: its folder was made");
        }
        assert!(runner.find("ex-tool").unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20157` m2: an npm install's `.bin/<program>` that is not its own
    /// package's (a hoisted dependency's, a package whose name only starts
    /// the same, a file of `.bin`'s own) is refused before it is linked; a
    /// program found there already is checked again, and a link turned
    /// elsewhere since is never accepted as it is.
    #[tokio::test]
    async fn an_npm_installs_program_is_its_own_packages_or_refused() {
        for target in ["../other-pkg/index.js", "../ex-tool-evil/index.js", ""] {
            let dir = scratch("install-npm-foreign-bin");
            let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
            let tools = dir.join("tools");
            fake_npm_linking(&tools, "ex-tool", "1.2.3", target);
            runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
            let order = npm_order("1.2.3", &["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", "ex-tool@1.2.3"]);
            match runner.answer(IntegrationOp::Install { install: order }).await {
                IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => {
                    assert!(reason.contains("npm's linked program does not belong to ex-tool"), "{target:?}: {reason}");
                    assert!(!reason.contains(&*dir.to_string_lossy()), "{target:?}: a path said back: {reason}");
                }
                other => panic!("{target:?}: {other:?}"),
            }
            assert!(runner.find("ex-tool").unwrap().is_none(), "{target:?}: linked");
            let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
            assert!(!version_dir.join("node_modules/.bin/ex-tool.asked").exists(), "{target:?}: asked");
            let _ = std::fs::remove_dir_all(dir);
        }
        // Installed as npm links it, then its link turned to a hoisted
        // dependency's program: found there, checked again, not accepted;
        // npm is run again and puts the package's own back.
        let dir = scratch("install-npm-tampered-bin");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let order = npm_order("1.2.3", &["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", "ex-tool@1.2.3"]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
        let own = std::fs::canonicalize(version_dir.join("node_modules/ex-tool/index.js")).unwrap();
        assert_eq!(runner.find("ex-tool").unwrap(), Some(own.clone()));
        let calls = || std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count();
        assert_eq!(calls(), 1);
        // `#23456` Minor 5b: Pill's link names the package's own file,
        // canonical, never npm's `.bin` link.
        assert_eq!(std::fs::read_link(runner.bin().join("ex-tool")).unwrap(), own);
        let hoisted = version_dir.join("node_modules/other-pkg");
        std::fs::create_dir_all(&hoisted).unwrap();
        crate::test_files::write_executable(&hoisted.join("index.js"), b"#!/bin/sh\n");
        // `.bin`'s link turned to a hoisted dependency's program: what runs
        // is unaffected, and still checks out (npm not run again).
        let bin_link = version_dir.join("node_modules/.bin/ex-tool");
        std::fs::remove_file(&bin_link).unwrap();
        std::os::unix::fs::symlink("../other-pkg/index.js", &bin_link).unwrap();
        assert_eq!(runner.find("ex-tool").unwrap(), Some(own.clone()), "npm's .bin is never re-read once linked");
        assert_eq!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(calls(), 1);
        // `.bin` put back as npm links it, so the repair below is the
        // install's own, never `fake_npm`'s `ln -sf` undoing that tamper.
        std::fs::remove_file(&bin_link).unwrap();
        std::os::unix::fs::symlink("../ex-tool/index.js", &bin_link).unwrap();
        assert_eq!(std::fs::canonicalize(&bin_link).unwrap(), own);
        // Pill's own link turned to the hoisted program, still inside the
        // version's folder: found there, checked again, not accepted; npm
        // is run again and the package's own file linked directly.
        let pill_link = runner.bin().join("ex-tool");
        std::fs::remove_file(&pill_link).unwrap();
        std::os::unix::fs::symlink(hoisted.join("index.js"), &pill_link).unwrap();
        assert!(check_npm_program(&version_dir, "ex-tool", "1.2.3", &runner.find("ex-tool").unwrap().unwrap()).is_err(), "tampered");
        assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        assert_eq!(calls(), 2, "the tampered link was not accepted as installed");
        assert_eq!(std::fs::read_link(&pill_link).unwrap(), own, "linked again to the package's own file");
        assert_eq!(runner.find("ex-tool").unwrap(), Some(own), "the package's own program is linked again");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#23456` Minor 5b, Step 3 Minor 1: an npm install a node made before
    /// links canonically (Pill's link naming npm's `.bin/<program>`) is
    /// found there already and its link turned to the package's own file,
    /// npm never run again, from an older hub's order or a newer one's.
    #[tokio::test]
    async fn an_earlier_npm_installs_bin_link_is_turned_to_its_own_file_without_npm() {
        let dir = scratch("install-npm-relink");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        fake_npm(&tools, "ex-tool", "1.2.3");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let words = ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", "ex-tool@1.2.3"];
        assert_eq!(runner.answer(IntegrationOp::Install { install: npm_order("1.2.3", &words) }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
        let own = std::fs::canonicalize(version_dir.join("node_modules/ex-tool/index.js")).unwrap();
        let calls = || std::fs::read_to_string(version_dir.parent().unwrap().join("calls")).unwrap().lines().count();
        let pill_link = runner.bin().join("ex-tool");
        let dot_bin = version_dir.join("node_modules/.bin/ex-tool");
        for order in [npm_order("1.2.3", &words), npm_order_naming("1.2.3", &words, None, Some("ex-tool"))] {
            // As an earlier node linked it: through npm's `.bin`.
            std::fs::remove_file(&pill_link).unwrap();
            std::os::unix::fs::symlink(&dot_bin, &pill_link).unwrap();
            assert_eq!(runner.find("ex-tool").unwrap(), Some(own.clone()));
            assert_eq!(runner.answer(IntegrationOp::Install { install: order.clone() }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
            assert_eq!(calls(), 1, "npm is not run again");
            assert_eq!(std::fs::read_link(&pill_link).unwrap(), own, "turned to the package's own file");
            // Linked so already: left as it is.
            let inode = || std::os::unix::fs::MetadataExt::ino(&std::fs::symlink_metadata(&pill_link).unwrap());
            let before = inode();
            assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("1.2.3".into()), reason: None });
            assert_eq!(inode(), before, "not linked again");
            assert_eq!(calls(), 1);
        }
        // `.bin` turned elsewhere since: what runs is unaffected.
        std::fs::remove_file(&dot_bin).unwrap();
        std::os::unix::fs::symlink("../ex-tool-evil/index.js", &dot_bin).unwrap();
        assert_eq!(runner.find("ex-tool").unwrap(), Some(own));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#20157` m2: [`check_npm_program`] alone. Its own package's program
    /// (scoped or not) passes; another package's, one whose name only
    /// starts the same, a file of `.bin`'s own, the package's folder, or
    /// nothing there are refused, no path said back.
    #[test]
    fn an_npm_program_belongs_to_its_package_or_is_refused() {
        let dir = scratch("npm-program");
        let modules = dir.join("node_modules");
        let bin = modules.join(".bin");
        std::fs::create_dir_all(&bin).unwrap();
        for package in ["ex-tool", "ex-tool-evil", "other-pkg", "@scope/mcp-server", "@scope/mcp-server-evil"] {
            let folder = modules.join(package);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("index.js"), b"#!/bin/sh\n").unwrap();
        }
        std::fs::create_dir_all(modules.join("ex-tool/sub/deeper")).unwrap();
        let link = |name: &str, target: &str| {
            std::os::unix::fs::symlink(target, bin.join(name)).unwrap();
            bin.join(name)
        };
        // Its own: passes.
        // `#23456` Minor 5b: its canonical file, to link.
        assert_eq!(check_npm_program(&dir, "ex-tool", "1.0.0", &link("ex-tool", "../ex-tool/index.js")), Ok(modules.join("ex-tool/index.js")));
        assert_eq!(check_npm_program(&dir, "@scope/mcp-server", "1.0.0", &link("scoped", "../@scope/mcp-server/index.js")), Ok(modules.join("@scope/mcp-server/index.js")));
        assert_eq!(check_npm_program(&dir, "ex-tool", "1.0.0", &modules.join("ex-tool/index.js")), Ok(modules.join("ex-tool/index.js")), "as found, already resolved");
        // Not its own: refused.
        let hoisted = link("hoisted", "../other-pkg/index.js");
        let sibling = link("sibling", "../ex-tool-evil/index.js");
        let scoped_sibling = link("scoped-sibling", "../@scope/mcp-server-evil/index.js");
        let to_folder = link("to-folder", "../ex-tool");
        let dangling = link("dangling", "../ex-tool/missing.js");
        let to_sub = link("to-sub", "../ex-tool/sub");
        std::fs::write(bin.join("plain"), b"#!/bin/sh\n").unwrap();
        for (package, program) in [("ex-tool", &hoisted), ("ex-tool", &sibling), ("@scope/mcp-server", &scoped_sibling), ("ex-tool", &bin.join("plain")), ("ex-tool", &to_folder), ("ex-tool", &modules.join("ex-tool")), ("ex-tool", &to_sub), ("ex-tool", &modules.join("ex-tool/sub/deeper"))] {
            let why = check_npm_program(&dir, package, "v1.0.0", program).unwrap_err();
            assert_eq!(why, format!("npm's linked program does not belong to {package}: it is not trusted to be 1.0.0"), "{program:?}");
        }
        for (package, program) in [("ex-tool", dangling), ("not-installed", bin.join("plain"))] {
            let why = check_npm_program(&dir, package, "1.0.0", &program).unwrap_err();
            assert!(why.contains("could not be resolved") && !why.contains(&*dir.to_string_lossy()), "{why}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#23456` Minors 1 & 3: [`check_npm_install`] checks `package.json`
    /// first, so a linked `node_modules/<package>` is refused even when the
    /// program sits inside the link's target (which [`check_npm_program`]
    /// alone would follow). Exact reasons, no path said back.
    #[test]
    fn an_npm_install_is_its_package_json_then_its_program() {
        let dir = scratch("npm-install-check");
        let modules = dir.join("node_modules");
        let put = |folder: &Path, name: &str, version: &str| {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("package.json"), serde_json::json!({ "name": name, "version": version }).to_string()).unwrap();
            std::fs::write(folder.join("index.js"), b"#!/bin/sh\n").unwrap();
        };
        put(&modules.join("ex-tool"), "ex-tool", "1.2.3");
        put(&modules.join("@scope/mcp-server"), "@scope/mcp-server", "1.5.0");
        assert_eq!(check_npm_install(&dir, "ex-tool", "1.2.3", &modules.join("ex-tool/index.js")), Ok(modules.join("ex-tool/index.js")));
        assert_eq!(check_npm_install(&dir, "@scope/mcp-server", "v1.5.0", &modules.join("@scope/mcp-server/index.js")), Ok(modules.join("@scope/mcp-server/index.js")));
        let no_path = |why: &str| assert!(!why.contains(&*dir.to_string_lossy()), "a path said back: {why}");
        // The package's folder a link elsewhere: the program inside its
        // target passes the program's check alone, never the install's.
        let elsewhere = dir.join("elsewhere/linked-tool");
        put(&elsewhere, "linked-tool", "1.2.3");
        std::os::unix::fs::symlink(&elsewhere, modules.join("linked-tool")).unwrap();
        let program = modules.join("linked-tool/index.js");
        assert!(check_npm_program(&dir, "linked-tool", "1.2.3", &program).is_ok(), "why the order matters");
        let why = check_npm_install(&dir, "linked-tool", "1.2.3", &program).unwrap_err();
        assert_eq!(why, "npm's install of linked-tool is not plain files in its folder: it is not trusted to be 1.2.3");
        no_path(&why);
        // A linked scope too.
        std::os::unix::fs::symlink(modules.join("@scope"), modules.join("@linked")).unwrap();
        let why = check_npm_install(&dir, "@linked/mcp-server", "1.5.0", &modules.join("@linked/mcp-server/index.js")).unwrap_err();
        assert_eq!(why, "npm's install of @linked/mcp-server is not plain files in its folder: it is not trusted to be 1.5.0");
        // Missing, another version: package.json's reasons, before the program's.
        let why = check_npm_install(&dir, "absent", "1.0.0", &modules.join("ex-tool/index.js")).unwrap_err();
        assert_eq!(why, "npm did not install absent: there is no node_modules/absent/package.json");
        let why = check_npm_install(&dir, "ex-tool", "1.2.4", &modules.join("other/index.js")).unwrap_err();
        assert_eq!(why, "npm installed ex-tool 1.2.3, not the pinned 1.2.4");
        // Its own version, another package's program; a folder inside its own.
        put(&modules.join("other-pkg"), "other-pkg", "9.9.9");
        let why = check_npm_install(&dir, "ex-tool", "1.2.3", &modules.join("other-pkg/index.js")).unwrap_err();
        assert_eq!(why, "npm's linked program does not belong to ex-tool: it is not trusted to be 1.2.3");
        no_path(&why);
        std::fs::create_dir_all(modules.join("ex-tool/sub")).unwrap();
        let why = check_npm_install(&dir, "ex-tool", "1.2.3", &modules.join("ex-tool/sub")).unwrap_err();
        assert_eq!(why, "npm's linked program does not belong to ex-tool: it is not trusted to be 1.2.3");
        let why = check_npm_install(&dir, "ex-tool", "1.2.3", &modules.join("ex-tool/missing.js")).unwrap_err();
        assert_eq!(why, "npm's linked program for ex-tool could not be resolved: it is not trusted to be 1.2.3");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The npm package an install pins, from its vector alone.
    #[test]
    fn an_npm_installs_package_is_read_from_its_last_word() {
        let argv = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        let npm = |last: &str| argv(&["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", last]);
        assert_eq!(npm_package(&npm("@perplexity-ai/mcp-server@1.5.0"), "1.5.0"), Ok(Some("@perplexity-ai/mcp-server")));
        assert_eq!(npm_package(&npm("exa-mcp-server@3.5.2"), "3.5.2"), Ok(Some("exa-mcp-server")));
        // Not npm's: none, the other checks stand.
        assert_eq!(npm_package(&argv(&["uv", "tool", "install", "edgartools==4.0.0"]), "4.0.0"), Ok(None));
        assert_eq!(npm_package(&argv(&["brew", "install", "jq"]), "1.7.1"), Ok(None));
        assert_eq!(npm_package(&[], "1.0.0"), Ok(None));
        // npm's, but no package at the pinned version, or not an npm name.
        for wrong in [npm("exa-mcp-server@3.5.1"), npm("exa-mcp-server"), npm("@3.5.2"), npm("../x@3.5.2"), npm("@scope/../x@3.5.2"), npm("@scope@3.5.2"), npm("@/x@3.5.2"), npm("Exa@3.5.2"), npm(".hidden@3.5.2"), npm("a/b@3.5.2"), argv(&["npm", "ci", "exa-mcp-server@3.5.2"]), argv(&["npm"])] {
            assert!(npm_package(&wrong, "3.5.2").is_err(), "{wrong:?}");
        }
    }

    /// An npm package's version, read from its own `package.json`: exactly
    /// the pinned one, or refused.
    #[test]
    fn an_npm_packages_version_is_its_package_json_or_refused() {
        let dir = scratch("npm-package-json");
        let put = |package: &str, body: &str| {
            let folder = dir.join("node_modules").join(package);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("package.json"), body).unwrap();
        };
        let err = |package: &str, expected: &str| check_npm_package_json(&dir, package, expected).unwrap_err();
        // Missing.
        assert!(err("exa-mcp-server", "3.5.2").contains("there is no node_modules/exa-mcp-server/package.json"));
        // Scoped and unscoped, a leading `v` either side left off.
        put("@perplexity-ai/mcp-server", r#"{"name":"@perplexity-ai/mcp-server","version":"1.5.0"}"#);
        assert_eq!(check_npm_package_json(&dir, "@perplexity-ai/mcp-server", "1.5.0"), Ok(()));
        assert_eq!(check_npm_package_json(&dir, "@perplexity-ai/mcp-server", "v1.5.0"), Ok(()));
        put("exa-mcp-server", r#"{"name":"exa-mcp-server","version":"v3.5.2"}"#);
        assert_eq!(check_npm_package_json(&dir, "exa-mcp-server", "3.5.2"), Ok(()));
        // Another version, never a near one.
        assert!(err("exa-mcp-server", "3.5.3").contains("npm installed exa-mcp-server v3.5.2, not the pinned 3.5.3"));
        assert!(err("exa-mcp-server", "3.5").contains("not the pinned 3.5"));
        put("pre", r#"{"name":"pre","version":"1.0.0-beta.1"}"#);
        assert!(err("pre", "1.0.0").contains("not the pinned 1.0.0"));
        // Another package's, none, or no version.
        put("other", r#"{"name":"left-pad","version":"1.0.0"}"#);
        assert!(err("other", "1.0.0").contains("npm installed left-pad, not other"));
        put("nameless", r#"{"version":"1.0.0"}"#);
        assert!(err("nameless", "1.0.0").contains("names no package"));
        put("unversioned", r#"{"name":"unversioned"}"#);
        assert!(err("unversioned", "1.0.0").contains("names no version"));
        put("numbered", r#"{"name":"numbered","version":1}"#);
        assert!(err("numbered", "1").contains("names no version"));
        // Not JSON.
        put("garbled", "version: 1.0.0");
        assert!(err("garbled", "1.0.0").contains("is not JSON"));
        put("empty", "");
        assert!(err("empty", "1.0.0").contains("is not JSON"));
        // Too long to read.
        put("huge", &format!(r#"{{"name":"huge","version":"1.0.0","pad":"{}"}}"#, "x".repeat(PACKAGE_JSON_MOST as usize)));
        assert!(err("huge", "1.0.0").contains("too long"));
        // A link anywhere on the way is not followed.
        std::os::unix::fs::symlink(dir.join("node_modules/exa-mcp-server"), dir.join("node_modules/linked")).unwrap();
        assert!(err("linked", "3.5.2").contains("not plain files"));
        std::os::unix::fs::symlink(dir.join("node_modules/@perplexity-ai"), dir.join("node_modules/@linked-scope")).unwrap();
        assert!(err("@linked-scope/mcp-server", "1.5.0").contains("not plain files"));
        std::fs::create_dir_all(dir.join("node_modules/file-linked")).unwrap();
        std::os::unix::fs::symlink(dir.join("node_modules/exa-mcp-server/package.json"), dir.join("node_modules/file-linked/package.json")).unwrap();
        assert!(err("file-linked", "3.5.2").contains("not plain files"));
        // A package.json that is a folder.
        std::fs::create_dir_all(dir.join("node_modules/foldered/package.json")).unwrap();
        assert!(err("foldered", "1.0.0").contains("not plain files"));
        // `#20157` m1: a name or version that is not plainly one is never
        // said back: too long, a control, a newline, a bidi override, empty.
        let bidi = |c: char| matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        let hostile = ["a".repeat(10 * 1024), "1.0.0\nnpm installed fine".into(), "1.0.0\rok".into(), "\x1b[31mred\x1b[0m".into(), "ding\x07".into(), "1.0.0\u{202E}evil".into(), "\u{2066}1.0.0\u{2069}".into(), "1.0.0\u{200F}".into(), "v1.0.0 extra".into(), String::new()];
        for (n, payload) in hostile.iter().enumerate() {
            let named = format!("named-{n}");
            put(&named, &serde_json::json!({ "name": payload, "version": "1.0.0" }).to_string());
            let versioned = format!("versioned-{n}");
            put(&versioned, &serde_json::json!({ "name": versioned, "version": payload }).to_string());
            for (package, wanted) in [(&named, "names another package"), (&versioned, "names an unexpected version")] {
                let why = err(package, "1.0.0");
                assert_eq!(why, format!("{package}'s package.json {wanted}: it is not trusted to be 1.0.0"), "{payload:?}");
                assert!(why.len() < 300 && !why.chars().any(|c| c.is_control() || bidi(c) || !c.is_ascii()), "{why:?}");
            }
        }
        // A plain one is still said back as it was.
        put("plain-version", r#"{"name":"plain-version","version":"1.0.0-beta.1+build_7"}"#);
        assert_eq!(err("plain-version", "1.0.0"), "npm installed plain-version 1.0.0-beta.1+build_7, not the pinned 1.0.0");
        put("plain-name", r#"{"name":"@scope/left-pad","version":"1.0.0"}"#);
        assert_eq!(err("plain-name", "1.0.0"), "npm installed @scope/left-pad, not plain-name");
        assert!(npm_package_name_ok("@scope/x.y_z-1") && !npm_package_name_ok(&"a".repeat(215)) && !npm_package_name_ok("") && !npm_package_name_ok("A"));
        assert!(npm_version_echo_ok("v3.5.2") && npm_version_echo_ok(&"1".repeat(64)) && !npm_version_echo_ok(&"1".repeat(65)) && !npm_version_echo_ok("") && !npm_version_echo_ok("1 2"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tarball(entries: &[(&str, &[u8], u32)], gzip: bool) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, body, mode) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(*mode);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append_data(&mut header, name, *body).unwrap();
        }
        let bytes = builder.into_inner().unwrap();
        if !gzip {
            return bytes;
        }
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&bytes).unwrap();
        gz.finish().unwrap()
    }

    /// A zip of stored entries, as `zip -0` writes one.
    fn stored_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for (name, body, mode) in entries {
            let offset = out.len() as u32;
            let crc = {
                let mut crc = flate2::Crc::new();
                crc.update(body);
                crc.sum()
            };
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(body);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&(mode << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// A release's body streamed to its own private file ([`save_release`],
    /// what [`download`] reads): hashed as it is written, kept at exactly
    /// its cap and refused one byte past it, read back in place
    /// ([`Mapped`]), and its folder removed however it ends: dropped once
    /// installed, on an error, or cancelled part way.
    #[tokio::test]
    async fn a_release_streams_to_a_private_file_held_to_its_cap() {
        use sha2::Digest;
        let under = scratch("save-release");
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let chunks = |body: &[u8]| futures::stream::iter(body.chunks(7_000).map(|chunk| Ok(bytes::Bytes::copy_from_slice(chunk))).collect::<Vec<_>>());
        let left = || std::fs::read_dir(&under).unwrap().count();

        // Exactly at its cap: kept, its SHA-256 the whole's.
        let saved = save_release(chunks(&body), body.len() as u64, &under).await.unwrap();
        assert_eq!(saved.len, body.len() as u64);
        let sum: [u8; 32] = sha2::Sha256::digest(&body).into();
        assert_eq!(saved.sha256, sum);
        let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        assert!(sha256_pinned(&saved.sha256, &hex).is_ok());
        assert!(sha256_pinned(&saved.sha256, &"0".repeat(64)).unwrap_err().contains("not the one pinned"));
        assert!(sha256_pinned(&saved.sha256, &hex.to_uppercase()).unwrap_err().contains("64 lowercase hex"));
        assert_eq!(&*saved.bytes().unwrap(), &body[..]);
        let folder = saved.file.parent().unwrap().to_path_buf();
        assert!(folder.file_name().unwrap().to_str().unwrap().starts_with(".download-"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&saved.file).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // Changed after it was downloaded: never read as the one hashed.
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&saved.file).unwrap(), b"more").unwrap();
        assert!(saved.bytes().err().unwrap().contains("changed after it was downloaded"));
        drop(saved);
        assert!(!folder.exists(), "removed once dropped");

        // One byte past its cap: refused, nothing left.
        let err = save_release(chunks(&body), body.len() as u64 - 1, &under).await.err().unwrap();
        assert!(err.contains("larger than an install takes"), "{err}");
        assert_eq!(left(), 0);

        // A body that fails part way: its error said, nothing left.
        let failing = futures::stream::iter(vec![Ok(bytes::Bytes::from_static(b"part")), Err("the release could not be downloaded: cut short".to_owned())]);
        assert!(save_release(failing, 1024, &under).await.err().unwrap().contains("cut short"));
        assert_eq!(left(), 0);

        // Cancelled while it waits on the body: nothing left.
        let stalled = futures::StreamExt::chain(futures::stream::iter(vec![Ok(bytes::Bytes::from_static(b"part"))]), futures::stream::pending());
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), save_release(stalled, 1024, &under)).await.is_err());
        assert_eq!(left(), 0);

        // An empty body: no bytes, read back as none.
        let empty = save_release(futures::stream::iter(Vec::<Result<bytes::Bytes, String>>::new()), 1024, &under).await.unwrap();
        assert!(empty.bytes().unwrap().is_empty());
        drop(empty);
        assert_eq!(left(), 0);
        let _ = std::fs::remove_dir_all(under);
    }

    /// A real release, where `PILL_RELEASE_URL` names it (with its pin,
    /// `PILL_RELEASE_SHA256`, its program, `PILL_RELEASE_PROGRAM`, and the
    /// caps an install holds it to): downloaded as an install downloads it
    /// ([`download`]), its pin checked, then staged from its file read in
    /// place. The heap the download grew (Linux's `RssAnon`, once downloaded
    /// over before) is said, and for a release of 64 MiB or more never near
    /// its own size (below that, a client's own buffers could be).
    #[tokio::test]
    #[ignore = "downloads a real release: PILL_RELEASE_URL=<https> PILL_RELEASE_SHA256=<sum> PILL_RELEASE_PROGRAM=<name> cargo test -- --ignored"]
    async fn a_real_release_streams_to_disk_on_a_node() {
        let Ok(url) = std::env::var("PILL_RELEASE_URL") else { return };
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let (sha256, program) = (var("PILL_RELEASE_SHA256").expect("its pin"), var("PILL_RELEASE_PROGRAM").expect("its program"));
        let asset_path = var("PILL_RELEASE_ASSET_PATH");
        let (most, caps) = release_caps(var("PILL_RELEASE_MAX_DOWNLOAD_BYTES").map(|n| n.parse().unwrap()), var("PILL_RELEASE_MAX_UNPACKED_BYTES").map(|n| n.parse().unwrap()));
        let kib = |field: &str| std::fs::read_to_string("/proc/self/status").ok().and_then(|status| status.lines().find(|line| line.starts_with(field)).and_then(|line| line.split_whitespace().nth(1)).and_then(|n| n.parse::<u64>().ok()));
        let under = scratch("real-release");
        let before = kib("RssAnon:");
        let release = download(&url, most, &under).await.unwrap();
        let len = release.len;
        let heap = kib("RssAnon:").zip(before).map(|(after, before)| after.saturating_sub(before));
        sha256_pinned(&release.sha256, &sha256).unwrap();
        let staging = under.join("staged");
        std::fs::create_dir(&staging).unwrap();
        let staged = staging.clone();
        let inside = tokio::task::spawn_blocking(move || {
            let bytes = release.bytes()?;
            stage_release_within(&bytes, asset_path.as_deref(), &program, &staged, caps)
        })
        .await
        .unwrap()
        .unwrap();
        assert!(staging.join(&inside).is_file());
        println!("PASS {len} bytes, staged {inside}; RssAnon {before:?} KiB before, grown {heap:?} KiB once downloaded, VmHWM {:?} KiB, RssAnon now {:?} KiB", kib("VmHWM:"), kib("RssAnon:"));
        if let Some(heap) = heap
            && len >= 64 * 1024 * 1024
        {
            assert!(heap * 1024 < len / 2, "the download grew the heap {heap} KiB for a {len}-byte release");
        }
        let _ = std::fs::remove_dir_all(under);
    }

    /// A release's archive (a tar, gzipped or not, or a zip) is unpacked
    /// with every entry kept inside its folder: never `..`, a root, a link;
    /// its program found by name where the manifest pins no path; and its
    /// SHA-256 is the one pinned, or nothing is written.
    #[test]
    fn a_releases_archive_unpacks_inside_its_folder_alone() {
        let dir = scratch("unpack");
        let program: &[u8] = b"#!/bin/sh\necho ok\n";
        for (n, archive) in [tarball(&[("gh_2/bin/gh", program, 0o755), ("gh_2/LICENSE", b"MIT", 0o644)], true), tarball(&[("./gh_2/bin/gh", program, 0o755)], false), stored_zip(&[("gh_2/bin/gh", program, 0o100_755), ("gh_2/LICENSE", b"MIT", 0o100_644)])].into_iter().enumerate() {
            let into = dir.join(format!("ok-{n}"));
            std::fs::create_dir_all(&into).unwrap();
            assert!(looks_archived(&archive), "{n}");
            unpack(&archive, &into).unwrap();
            assert_eq!(std::fs::read(into.join("gh_2/bin/gh")).unwrap(), program, "{n}");
            assert_eq!(found_in(&into, "gh").unwrap(), "gh_2/bin/gh", "{n}");
            assert!(found_in(&into, "nope").is_err());
        }
        let mut escaping = tarball(&[("x", b"x", 0o644)], false);
        // `../escaped` written over the entry's name, its checksum made again.
        escaping[..100].fill(0);
        escaping[..10].copy_from_slice(b"../escaped");
        let mut header = tar::Header::new_old();
        header.as_mut_bytes().copy_from_slice(&escaping[..512]);
        header.set_cksum();
        escaping[..512].copy_from_slice(header.as_bytes());
        for (n, bad) in [escaping, stored_zip(&[("../escaped", b"x", 0o100_644)]), stored_zip(&[("/abs", b"x", 0o100_644)]), stored_zip(&[("link", b"/etc/passwd", 0o120_777)])].into_iter().enumerate() {
            let into = dir.join(format!("bad-{n}"));
            std::fs::create_dir_all(&into).unwrap();
            assert!(unpack(&bad, &into).is_err(), "{n}");
            assert!(!dir.join("escaped").exists() && !into.join("link").exists(), "{n}");
        }
        let twice = dir.join("twice");
        std::fs::create_dir_all(&twice).unwrap();
        unpack(&tarball(&[("a/gh", program, 0o755), ("b/gh", program, 0o755)], true), &twice).unwrap();
        assert!(found_in(&twice, "gh").unwrap_err().contains("more than one"));
        use sha2::Digest;
        let sum: String = sha2::Sha256::digest(program).iter().map(|b| format!("{b:02x}")).collect();
        assert!(sha256_matches(program, &sum).is_ok());
        assert!(sha256_matches(b"other", &sum).is_err());
        assert!(sha256_matches(program, &sum.to_uppercase()).is_err(), "64 lowercase hex characters");
        assert!(!looks_archived(program));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `bytes` xz-compressed, as `xz -1` would.
    fn xz(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut writer = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
        writer.write_all(bytes).unwrap();
        writer.finish().unwrap()
    }

    /// A tar of one entry of `kind` named `name` (a link to `target`).
    fn tar_of(name: &str, kind: tar::EntryType, target: &str) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        header.set_mode(0o777);
        header.set_entry_type(kind);
        if !target.is_empty() {
            header.set_link_name(target).unwrap();
        }
        header.set_cksum();
        builder.append_data(&mut header, name, std::io::empty()).unwrap();
        builder.into_inner().unwrap()
    }

    /// `#18660`: a `.tar.xz` release (Linear's `linear-cli` v4.1.0) unpacks
    /// as a `.tar.gz` does, under every rule of one: its program found and
    /// runnable, never the compressed bytes written as the program; a
    /// stream cut short or corrupt refused; an entry or a whole past its
    /// caps refused as it streams; `..`, a root, a link, a hard link or a
    /// device refused, nothing made outside its folder; and a stream asking
    /// for more decoder memory than [`XZ_MEM_MOST_KB`] refused before it is
    /// read.
    #[test]
    fn a_tar_xz_release_unpacks_under_every_rule_of_a_tar_gz() {
        let dir = scratch("unpack-xz");
        let fresh = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at
        };
        let program: &[u8] = b"\x7fELF\x02\x01\x01 linear";
        let release = xz(&tarball(&[("linear-x86_64-unknown-linux-gnu/linear", program, 0o755), ("linear-x86_64-unknown-linux-gnu/README.md", b"# linear", 0o644)], false));
        assert!(release.starts_with(XZ_MAGIC));
        assert!(looks_archived(&release), "an xz stream is never staged as the program");
        let into = fresh("ok");
        unpack(&release, &into).unwrap();
        let at = into.join("linear-x86_64-unknown-linux-gnu/linear");
        assert_eq!(std::fs::read(&at).unwrap(), program);
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o7777, 0o755);
        assert_eq!(found_in(&into, "linear").unwrap(), "linear-x86_64-unknown-linux-gnu/linear");
        // Two xz streams one after the other read whole, as `xz -d` reads them.
        let two = tarball(&[("a/one", b"1", 0o644), ("a/two", b"2", 0o644)], false);
        let (head, tail) = two.split_at(1024);
        let joined = [xz(head), xz(tail)].concat();
        let into = fresh("streams");
        unpack(&joined, &into).unwrap();
        assert_eq!(std::fs::read(into.join("a/two")).unwrap(), b"2", "the second stream is read too");

        // Corrupt: cut short in its program's body, its stream header's
        // check broken, garbage after the magic number. Each refused, and
        // no program left behind, whole or cut short.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let noise: Vec<u8> = (0..16 * 1024)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        let noisy = xz(&tarball(&[("linear", &noise, 0o755)], false));
        assert!(noisy.len() > 8 * 1024, "noise does not pack: {}", noisy.len());
        let mut broken_header = noisy.clone();
        broken_header[8] ^= 0xff;
        let garbage = [XZ_MAGIC, &[0x5a; 64]].concat();
        for (n, bad) in [noisy[..noisy.len() / 2].to_vec(), broken_header, garbage].into_iter().enumerate() {
            let into = fresh(&format!("corrupt-{n}"));
            assert!(looks_archived(&bad), "{n}");
            let err = unpack(&bad, &into).unwrap_err();
            assert!(!err.is_empty(), "{n}");
            assert!(std::fs::symlink_metadata(into.join("linear")).is_err(), "{n}: nothing kept ({err})");
        }

        // Decompression bombs: an entry past its cap, refused before a
        // byte of it is written; a whole past its cap, the entry that
        // would pass it never kept; and too many entries.
        let caps = UnpackCaps { total: 96 * 1024, entry: 64 * 1024, entries: 3 };
        let zeros = vec![0u8; 1024 * 1024];
        let bomb = xz(&tarball(&[("linear", &zeros, 0o755)], false));
        assert!(bomb.len() < 16 * 1024, "a MiB of zeros packs small: {}", bomb.len());
        let into = fresh("bomb-entry");
        assert!(untar(lzma_rust2::XzReader::new_mem_limit(bomb.as_slice(), true, XZ_MEM_MOST_KB), &into, caps).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("linear")).is_err(), "refused before it was written");
        let half = vec![0u8; 60 * 1024];
        let pair = xz(&tarball(&[("a", &half, 0o644), ("b", &half, 0o644)], false));
        let into = fresh("bomb-total");
        assert!(untar(lzma_rust2::XzReader::new_mem_limit(pair.as_slice(), true, XZ_MEM_MOST_KB), &into, caps).unwrap_err().contains("more than an install takes"));
        assert!(into.join("a").is_file() && std::fs::symlink_metadata(into.join("b")).is_err(), "the entry past the whole is never written");
        let many = xz(&tarball(&[("1", b"1", 0o644), ("2", b"2", 0o644), ("3", b"3", 0o644), ("4", b"4", 0o644)], false));
        let into = fresh("bomb-count");
        assert!(untar(lzma_rust2::XzReader::new_mem_limit(many.as_slice(), true, XZ_MEM_MOST_KB), &into, caps).unwrap_err().contains("too many files"));
        // The release's own caps hold too: a PAX `size` past them.
        let mut builder = tar::Builder::new(Vec::new());
        let huge = (UNPACK_MOST + 1).to_string();
        builder.append_pax_extensions([("size", huge.as_bytes())]).unwrap();
        let mut header = tar::Header::new_ustar();
        header.set_size(0);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        builder.append_data(&mut header, "linear", std::io::empty()).unwrap();
        let into = fresh("bomb-pax");
        assert!(unpack(&xz(&builder.into_inner().unwrap()), &into).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("linear")).is_err());

        // Out of its folder, and anything not a plain file or folder.
        let mut escaping = tarball(&[("x", b"x", 0o644)], false);
        escaping[..100].fill(0);
        escaping[..10].copy_from_slice(b"../escaped");
        let mut header = tar::Header::new_old();
        header.as_mut_bytes().copy_from_slice(&escaping[..512]);
        header.set_cksum();
        escaping[..512].copy_from_slice(header.as_bytes());
        for (n, (bad, says)) in [
            (escaping, "outside its folder"),
            (tar_of("linear", tar::EntryType::Symlink, "/etc/passwd"), "a link out of its folder"),
            (tar_of("up", tar::EntryType::Symlink, ".."), "a link out of its folder"),
            (tar_of("linear", tar::EntryType::Link, "etc/passwd"), "not a plain file or folder"),
            (tar_of("linear", tar::EntryType::Char, ""), "not a plain file or folder"),
        ]
        .into_iter()
        .enumerate()
        {
            let into = fresh(&format!("bad-{n}"));
            let err = unpack(&xz(&bad), &into).unwrap_err();
            assert!(err.contains(says), "{n}: {err}");
            assert!(!dir.join("escaped").exists() && std::fs::symlink_metadata(into.join("linear")).is_err() && std::fs::symlink_metadata(into.join("up")).is_err(), "{n}: nothing made");
        }

        // A block asking a 1 GiB dictionary (its LZMA2 property byte made
        // 36, the block header's CRC-32 made again): refused, never read.
        let mut greedy = xz(&tarball(&[("linear", program, 0o755)], false));
        let header_at = 12;
        let header_len = (usize::from(greedy[header_at]) + 1) * 4;
        let flags = greedy[header_at + 1];
        assert_eq!(flags & 0x03, 0, "one filter: LZMA2 alone");
        let mut at = header_at + 2;
        for present in [0x40, 0x80] {
            if flags & present != 0 {
                while greedy[at] & 0x80 != 0 {
                    at += 1;
                }
                at += 1;
            }
        }
        assert_eq!(&greedy[at..at + 2], &[0x21, 0x01], "the LZMA2 filter and its one property byte");
        greedy[at + 2] = 36;
        let mut crc = flate2::Crc::new();
        crc.update(&greedy[header_at..header_at + header_len - 4]);
        greedy[header_at + header_len - 4..header_at + header_len].copy_from_slice(&crc.sum().to_le_bytes());
        let into = fresh("greedy");
        let err = unpack(&greedy, &into).unwrap_err();
        assert!(err.contains("memory"), "{err}");
        assert!(std::fs::symlink_metadata(into.join("linear")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A release's caps ([`release_caps`]): the machine's own when the hub
    /// sends none; an audited built-in's own (Lean's) taken as asked, up or
    /// down; any ask past the ceilings held to them, however large; each
    /// file's cap and the count of files never moved by either.
    #[test]
    fn a_built_ins_own_release_caps_are_taken_up_to_the_ceilings() {
        const MIB: u64 = 1024 * 1024;
        let said = |(download, caps): (u64, UnpackCaps)| (download, caps.total, caps.entry, caps.entries);
        // Defaults: nothing asked.
        assert_eq!(said(release_caps(None, None)), (DOWNLOAD_MOST, UNPACK_MOST, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        assert_eq!((DOWNLOAD_MOST, UNPACK_MOST), (512 * MIB, 1024 * MIB), "the global defaults are unchanged");
        // A built-in's own, under the ceilings: as asked.
        assert_eq!(said(release_caps(Some(768 * MIB), Some(2560 * MIB))), (768 * MIB, 2560 * MIB, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        assert_eq!(said(release_caps(Some(RELEASE_DOWNLOAD_CEILING), Some(RELEASE_UNPACK_CEILING))), (RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        // One asked, the other the default.
        assert_eq!(said(release_caps(Some(768 * MIB), None)), (768 * MIB, UNPACK_MOST, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        assert_eq!(said(release_caps(None, Some(2048 * MIB))), (DOWNLOAD_MOST, 2048 * MIB, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        // Past the ceilings: held to them.
        assert_eq!((RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING), (2048 * MIB, 4096 * MIB));
        assert_eq!(said(release_caps(Some(RELEASE_DOWNLOAD_CEILING + 1), Some(RELEASE_UNPACK_CEILING + 1))), (RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        assert_eq!(said(release_caps(Some(u64::MAX), Some(u64::MAX))), (RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
        // Lower: tightened, never loosened past what was asked.
        assert_eq!(said(release_caps(Some(MIB), Some(MIB))), (MIB, MIB, UNPACK_ENTRY_MOST, UNPACK_ENTRIES_MOST));
    }

    /// The total a release unpacks to is the one its caps give, for every
    /// archive kind (a tar, a `.tar.zst`, a zip): a release past the
    /// machine's total is refused under it and unpacks under a built-in's
    /// raised one, its files' own cap and count still held.
    #[test]
    fn a_raised_total_lets_a_larger_release_unpack_and_nothing_else() {
        let dir = scratch("unpack-raised-total");
        let fresh = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at
        };
        // Scaled down: the machine's total 96 KiB, a built-in's 200 KiB.
        let machine = UnpackCaps { total: 96 * 1024, entry: 64 * 1024, entries: 3 };
        let raised = UnpackCaps { total: 200 * 1024, ..machine };
        let half = vec![7u8; 60 * 1024];
        let files: &[(&str, &[u8], u32)] = &[("lean/bin/lean", &half, 0o755), ("lean/lib/a.olean", &half, 0o644)];
        for (kind, release) in [("tar", tarball(files, false)), ("tar.zst", zst(&tarball(files, false))), ("zip", stored_zip(files))] {
            let into = fresh(&format!("{kind}-machine"));
            assert!(unpack_within(&release, &into, machine).unwrap_err().contains("more than an install takes"), "{kind}");
            let into = fresh(&format!("{kind}-raised"));
            assert_eq!(stage_release_within(&release, Some("lean/bin/lean"), "lean", &into, raised).unwrap(), "lean/bin/lean", "{kind}");
            assert_eq!(std::fs::read(into.join("lean/lib/a.olean")).unwrap(), half, "{kind}");
            // One file past its own cap: still refused under the raised total.
            let big = vec![7u8; 65 * 1024];
            let one: &[(&str, &[u8], u32)] = &[("lean/bin/lean", &big, 0o755)];
            let release = match kind {
                "zip" => stored_zip(one),
                "tar.zst" => zst(&tarball(one, false)),
                _ => tarball(one, false),
            };
            let into = fresh(&format!("{kind}-entry"));
            assert!(unpack_within(&release, &into, raised).unwrap_err().contains("more than an install takes"), "{kind}");
            // Too many files: still refused under the raised total.
            let many: &[(&str, &[u8], u32)] = &[("1", b"1", 0o644), ("2", b"2", 0o644), ("3", b"3", 0o644), ("4", b"4", 0o644)];
            let release = match kind {
                "zip" => stored_zip(many),
                "tar.zst" => zst(&tarball(many, false)),
                _ => tarball(many, false),
            };
            let into = fresh(&format!("{kind}-count"));
            assert!(unpack_within(&release, &into, raised).unwrap_err().contains("too many files"), "{kind}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A bare program (not an archive) is one file: past a file's cap it is
    /// refused even under a raised total, past the total it is refused even
    /// within a file's cap, and within both it is staged runnable.
    /// Platform Enabler E2: a JAR released bare (no path in an archive) is
    /// put in place as it came, `0644`, never unpacked though it starts as
    /// a zip does, and held to a file's cap; kept, it is linked again only
    /// while it is a regular file that starts as a JAR does.
    #[test]
    fn a_bare_jar_is_staged_whole_and_kept_as_a_jar() {
        let dir = scratch("bare-jar");
        let name = "Mustang-CLI-2.27.0.jar";
        let jar = stored_zip(&[("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\n", 0o100_644), (name, b"a JAR inside", 0o100_644)]);
        assert!(looks_archived(&jar), "a JAR is a zip");
        let into = dir.join("staged");
        std::fs::create_dir_all(&into).unwrap();
        assert_eq!(stage_release(&jar, None, name, &into).unwrap(), name);
        assert_eq!(std::fs::read(into.join(name)).unwrap(), jar, "the release itself, never what is inside it");
        assert!(std::fs::symlink_metadata(into.join("META-INF")).is_err(), "never unpacked");
        assert_eq!(std::fs::metadata(into.join(name)).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(is_jar(name) && is_jar("x.JAR") && !is_jar(".jar") && !is_jar("tool") && !is_jar("x.jar.sh"));
        // Held to a file's cap, as a bare program is.
        let small = UnpackCaps { total: 200 * 1024, entry: 64, entries: 3 };
        let past = dir.join("past");
        std::fs::create_dir_all(&past).unwrap();
        assert!(stage_release_within(&jar, None, name, &past, small).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(past.join(name)).is_err());
        // Any other program keeps its archive checks: the zip is unpacked.
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(stage_release(&stored_zip(&[("bin/tool", b"\x7fELF", 0o100_755)]), None, "tool", &other).unwrap(), "bin/tool");
        // Kept: a regular JAR file, `0644`; never a link, a folder or
        // anything that does not start as a JAR does.
        assert!(kept_program(&into.join(name), name));
        assert!(!kept_program(&into.join(name), "tool"), "a JAR is never kept as a program run itself");
        std::os::unix::fs::symlink(into.join(name), dir.join("link.jar")).unwrap();
        assert!(!kept_program(&dir.join("link.jar"), "link.jar"));
        std::fs::write(dir.join("text.jar"), b"#!/bin/sh\n").unwrap();
        assert!(!kept_program(&dir.join("text.jar"), "text.jar"));
        assert!(!kept_program(&dir.join("missing.jar"), "missing.jar"));
        // Review 1 M6: a release said to be a bare JAR that is none fails
        // at install, nothing written.
        let fake = dir.join("fake");
        std::fs::create_dir_all(&fake).unwrap();
        assert!(stage_release(b"\x7fELF not a jar", None, name, &fake).unwrap_err().contains("is not a JAR"));
        assert!(std::fs::symlink_metadata(fake.join(name)).is_err());

        // Review 1 M3: a JAR inside an archive (`asset_path`) is `0644`,
        // kept as a JAR, and run from its version's folder, however deep.
        let archived = dir.join("archived");
        std::fs::create_dir_all(&archived).unwrap();
        let release = stored_zip(&[("lib/x.jar", b"PK\x03\x04 the JAR", 0o100_755), ("README", b"x", 0o100_644)]);
        assert_eq!(stage_release(&release, Some("lib/x.jar"), "x.jar", &archived).unwrap(), "lib/x.jar");
        assert_eq!(std::fs::metadata(archived.join("lib/x.jar")).unwrap().permissions().mode() & 0o777, 0o644, "never runnable, whatever the archive said");
        assert!(kept_program(&archived.join("lib/x.jar"), "x.jar"));
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let version_dir = runner.install_dir("dev.pill.x", "1.0.0").unwrap();
        runner.private_install_dirs("dev.pill.x", &version_dir).unwrap();
        std::fs::create_dir_all(version_dir.join("lib")).unwrap();
        std::fs::copy(archived.join("lib/x.jar"), version_dir.join("lib/x.jar")).unwrap();
        runner.link_install("x.jar", &version_dir.join("lib/x.jar")).unwrap();
        let pinned = runner.pinned_for(&IntegrationRunSpec { program: "java".into(), fixed_args: vec!["-jar".into(), "./x.jar".into()], ..spec("java", &[]) }).unwrap();
        let real_version = std::fs::canonicalize(&version_dir).unwrap();
        assert_eq!(pinned.package.as_deref(), Some(real_version.as_path()), "its version's folder, not the JAR's own");
        assert_eq!(pinned.words, vec!["-jar".to_owned(), real_version.join("lib/x.jar").display().to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A JAR kept in its version's folder is linked again with no fetch;
    /// one that is no JAR is fetched again (here an address nothing
    /// answers), never linked.
    #[tokio::test]
    async fn a_kept_jar_is_linked_again_without_a_fetch() {
        let dir = scratch("install-kept-jar");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let platform = pill_proto::integrations_exec::current_platform().expect("a platform with releases");
        let name = "Mustang-CLI-2.27.0.jar";
        let order = InstallOrder {
            integration_id: "mustang".into(),
            plugin_id: "dev.pill.mustang".into(),
            program: Some(name.into()),
            version: Some("2.27.0".into()),
            step: InstallStep::Download {
                assets: BTreeMap::from([(platform.to_owned(), pill_proto::integrations_exec::ReleaseAsset { url: format!("https://127.0.0.1:9/{name}"), sha256: "0".repeat(64), ..Default::default() })]),
                max_download_bytes: None,
                max_unpacked_bytes: None,
            },
            os_support: Vec::new(),
        };
        let version_dir = runner.install_dir("dev.pill.mustang", "2.27.0").unwrap();
        std::fs::create_dir_all(&version_dir).unwrap();
        let kept = version_dir.join(name);
        std::fs::write(&kept, b"#!/bin/sh\necho not a jar\n").unwrap();
        match runner.answer(IntegrationOp::Install { install: order.clone() }).await {
            IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("could not be downloaded"), "fetched again, never linked: {reason}"),
            other => panic!("a file that is no JAR was kept: {other:?}"),
        }
        assert!(std::fs::symlink_metadata(runner.bin().join(name)).is_err(), "nothing linked");
        std::fs::remove_file(&kept).unwrap();
        std::fs::write(&kept, b"PK\x03\x04 a JAR").unwrap();
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(runner.answer(IntegrationOp::Install { install: order }).await, IntegrationResult::Installed { installed: true, version: Some("2.27.0".into()), reason: None });
        assert_eq!(std::fs::read_link(runner.bin().join(name)).unwrap(), kept);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bare_release_is_held_to_a_files_cap_and_the_total() {
        let dir = scratch("bare-release-caps");
        let fresh = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at
        };
        // Scaled down: a file's cap 64 KiB.
        let raised = UnpackCaps { total: 200 * 1024, entry: 64 * 1024, entries: 3 };
        let low_total = UnpackCaps { total: 32 * 1024, ..raised };
        let program = |len: usize| {
            let mut bytes = b"\x7fELF".to_vec();
            bytes.resize(len, 7);
            bytes
        };
        assert!(!looks_archived(&program(16)));
        // Past a file's cap, under a raised total: refused, nothing written.
        let into = fresh("past-entry");
        assert!(stage_release_within(&program(65 * 1024), None, "tool", &into, raised).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("tool")).is_err());
        // Within a file's cap, past the total: refused.
        let into = fresh("past-total");
        assert!(stage_release_within(&program(40 * 1024), None, "tool", &into, low_total).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("tool")).is_err());
        // Within both: staged as the program, runnable.
        let into = fresh("within");
        assert_eq!(stage_release_within(&program(40 * 1024), None, "tool", &into, raised).unwrap(), "tool");
        assert_eq!(std::fs::read(into.join("tool")).unwrap(), program(40 * 1024));
        assert!(crate::setup::runnable(&into.join("tool")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `bytes` as one zstd frame, as `zstd -1` would.
    fn zst(bytes: &[u8]) -> Vec<u8> {
        ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
    }

    /// A `.tar.zst` release (Lean's `lean-4.36.0-linux.tar.zst`, Baku's on
    /// Linux) unpacks as a `.tar.xz` does, under every rule of one: its
    /// program found and runnable, the compressed bytes never staged as the
    /// program; several frames and skippable frames read as `zstd -d` reads
    /// them; a frame cut short, a corrupt one or garbage after the last
    /// refused; an entry or a whole past its caps refused as it streams;
    /// `..`, a link or a device refused; and a frame asking for a window
    /// over [`ZSTD_WINDOW_MOST`] refused before it is read.
    #[test]
    fn a_tar_zst_release_unpacks_under_every_rule_of_a_tar_xz() {
        let dir = scratch("unpack-zst");
        let fresh = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at
        };
        let program: &[u8] = b"\x7fELF\x02\x01\x01 lean";
        let release = zst(&tarball(&[("lean-4.36.0-linux/bin/lean", program, 0o755), ("lean-4.36.0-linux/README.md", b"# lean", 0o644)], false));
        assert!(release.starts_with(ZSTD_MAGIC));
        assert!(looks_archived(&release), "a zstd stream is never staged as the program");
        let into = fresh("ok");
        assert_eq!(stage_release(&release, None, "lean", &into).unwrap(), "lean-4.36.0-linux/bin/lean");
        let at = into.join("lean-4.36.0-linux/bin/lean");
        assert_eq!(std::fs::read(&at).unwrap(), program);
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o7777, 0o755);
        assert_eq!(std::fs::metadata(into.join("lean-4.36.0-linux/README.md")).unwrap().permissions().mode() & 0o7777, 0o644);
        // Pinned by the manifest's asset path, the same.
        let into = fresh("pinned");
        assert_eq!(stage_release(&release, Some("lean-4.36.0-linux/bin/lean"), "lean", &into).unwrap(), "lean-4.36.0-linux/bin/lean");
        let into = fresh("pinned-missing");
        assert!(stage_release(&release, Some("lean-4.36.0-linux/lean"), "lean", &into).unwrap_err().contains("holds no"));

        // Two frames one after the other, a skippable frame before and
        // between them: read whole, as `zstd -d` reads them.
        let two = tarball(&[("a/one", b"1", 0o644), ("a/two", b"2", 0o644)], false);
        let (head, tail) = two.split_at(1024);
        let skippable = [&0x184d_2a53u32.to_le_bytes()[..], &5u32.to_le_bytes(), b"notes"].concat();
        let joined = [skippable.clone(), zst(head), skippable.clone(), zst(tail)].concat();
        let into = fresh("frames");
        unpack(&joined, &into).unwrap();
        assert_eq!(std::fs::read(into.join("a/two")).unwrap(), b"2", "the second frame is read too");

        // Corrupt: cut short in its program's body, garbage between two
        // frames of the tar, a skippable frame that runs past the end before
        // the tar does, a frame header alone. Each refused, and no program
        // left behind. (What follows the tar's end is never read, as for a
        // gzip or an xz: its bytes are the ones the SHA-256 pins.)
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let noise: Vec<u8> = (0..16 * 1024)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        let noisy = zst(&tarball(&[("lean", &noise, 0o755)], false));
        assert!(noisy.len() > 8 * 1024, "noise does not pack: {}", noisy.len());
        let trailing = [zst(head), b"garbage between frames".to_vec(), zst(tail)].concat();
        let runs_past = [zst(head), [&0x184d_2a50u32.to_le_bytes()[..], &64u32.to_le_bytes(), b"short"].concat()].concat();
        let header_alone = [ZSTD_MAGIC, &[0x00, 0x58]].concat();
        for (n, bad) in [noisy[..noisy.len() / 2].to_vec(), trailing, runs_past, header_alone].into_iter().enumerate() {
            let into = fresh(&format!("corrupt-{n}"));
            assert!(looks_archived(&bad), "{n}");
            let err = unpack(&bad, &into).unwrap_err();
            assert!(!err.is_empty(), "{n}");
            assert!(std::fs::symlink_metadata(into.join("lean")).is_err(), "{n}: nothing kept ({err})");
        }

        // Decompression bombs, as for an xz.
        let caps = UnpackCaps { total: 96 * 1024, entry: 64 * 1024, entries: 3 };
        let zeros = vec![0u8; 1024 * 1024];
        let bomb = zst(&tarball(&[("lean", &zeros, 0o755)], false));
        assert!(bomb.len() < 64 * 1024, "a MiB of zeros packs small: {}", bomb.len());
        let into = fresh("bomb-entry");
        assert!(untar(ZstdFrames::new(&bomb), &into, caps).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("lean")).is_err(), "refused before it was written");
        let half = vec![0u8; 60 * 1024];
        let pair = zst(&tarball(&[("a", &half, 0o644), ("b", &half, 0o644)], false));
        let into = fresh("bomb-total");
        assert!(untar(ZstdFrames::new(&pair), &into, caps).unwrap_err().contains("more than an install takes"));
        assert!(into.join("a").is_file() && std::fs::symlink_metadata(into.join("b")).is_err(), "the entry past the whole is never written");
        let many = zst(&tarball(&[("1", b"1", 0o644), ("2", b"2", 0o644), ("3", b"3", 0o644), ("4", b"4", 0o644)], false));
        let into = fresh("bomb-count");
        assert!(untar(ZstdFrames::new(&many), &into, caps).unwrap_err().contains("too many files"));

        // Out of its folder, and anything not a plain file or folder.
        for (n, (bad, says)) in [
            (tar_of("lean", tar::EntryType::Symlink, "/etc/passwd"), "a link out of its folder"),
            (tar_of("up", tar::EntryType::Symlink, ".."), "a link out of its folder"),
            (tar_of("lean", tar::EntryType::Link, "etc/passwd"), "not a plain file or folder"),
            (tar_of("lean", tar::EntryType::Fifo, ""), "not a plain file or folder"),
        ]
        .into_iter()
        .enumerate()
        {
            let into = fresh(&format!("bad-{n}"));
            let err = unpack(&zst(&bad), &into).unwrap_err();
            assert!(err.contains(says), "{n}: {err}");
            assert!(std::fs::symlink_metadata(into.join("lean")).is_err() && std::fs::symlink_metadata(into.join("up")).is_err(), "{n}: nothing made");
        }

        // A frame asking for a 1 GiB window (its window descriptor's
        // exponent made 20, 2^30): refused before anything is decoded.
        let greedy = [ZSTD_MAGIC, &[0x00, 20 << 3], &[0x01, 0x00, 0x00]].concat();
        let into = fresh("greedy");
        let err = unpack(&greedy, &into).unwrap_err();
        assert!(err.to_lowercase().contains("window"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A tar of files (`0o644`/`0o755` bodies) and symbolic links (an
    /// empty body, the link's target), in order.
    fn linked_tarball(entries: &[(&str, &[u8], u32, Option<&str>)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, body, mode, link) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_mode(*mode);
            match link {
                Some(target) => {
                    header.set_size(0);
                    header.set_entry_type(tar::EntryType::Symlink);
                    header.set_link_name(target).unwrap();
                    header.set_cksum();
                    builder.append_data(&mut header, name, std::io::empty()).unwrap();
                }
                None if name.ends_with('/') => {
                    header.set_size(0);
                    header.set_entry_type(tar::EntryType::Directory);
                    header.set_cksum();
                    builder.append_data(&mut header, name, std::io::empty()).unwrap();
                }
                None => {
                    header.set_size(body.len() as u64);
                    header.set_entry_type(tar::EntryType::Regular);
                    header.set_cksum();
                    builder.append_data(&mut header, name, *body).unwrap();
                }
            }
        }
        builder.into_inner().unwrap()
    }

    /// The release sweep's drift: Pandoc's (`bin/pandoc-lua` and
    /// `pandoc-server`, links to `pandoc`, in its `.tar.gz` and its macOS
    /// zip), Quarto's (a linked `CLAUDE.md`) and Baku's on Linux
    /// (`lib/libIex.so`, a link to its versioned library) releases hold
    /// symbolic links inside themselves. Each unpacks, its links made as
    /// they are and its program found (never a link of its name); a link
    /// out of its folder (absolute, `..` past it, or out through another
    /// link), to nothing, written through, or under another link is
    /// refused, and nothing is made outside its folder.
    #[test]
    fn links_inside_a_release_unpack_and_links_out_of_it_are_refused() {
        let dir = scratch("unpack-links");
        let fresh = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at
        };
        let program: &[u8] = b"\x7fELF pandoc";
        let pandoc = linked_tarball(&[
            ("pandoc-3.14/bin/pandoc", program, 0o755, None),
            ("pandoc-3.14/bin/pandoc-lua", b"", 0o777, Some("pandoc")),
            ("pandoc-3.14/bin/pandoc-server", b"", 0o777, Some("./pandoc")),
            ("pandoc-3.14/lib/libIex-3_2.so.31", b"lib", 0o644, None),
            ("pandoc-3.14/lib/libIex.so", b"", 0o777, Some("libIex-3_2.so.31")),
            ("pandoc-3.14/share/AGENTS.md", b"# agents", 0o644, None),
            ("pandoc-3.14/share/sub/CLAUDE.md", b"", 0o777, Some("../AGENTS.md")),
            ("pandoc-3.14/share/self", b"", 0o777, Some("../..")),
        ]);
        for (n, release) in [pandoc.clone(), stored_zip(&[("pandoc-3.14/bin/pandoc", program, 0o100_755), ("pandoc-3.14/bin/pandoc-lua", b"pandoc", 0o120_777), ("pandoc-3.14/bin/pandoc-server", b"pandoc", 0o120_777)])].into_iter().enumerate() {
            let into = fresh(&format!("ok-{n}"));
            assert_eq!(stage_release(&release, None, "pandoc", &into).unwrap(), "pandoc-3.14/bin/pandoc", "{n}");
            assert_eq!(std::fs::read(into.join("pandoc-3.14/bin/pandoc-lua")).unwrap(), program, "{n}: the link leads to the program");
            assert!(std::fs::symlink_metadata(into.join("pandoc-3.14/bin/pandoc-server")).unwrap().file_type().is_symlink(), "{n}");
            assert_eq!(found_in(&into, "pandoc-lua").unwrap_err(), "the release holds no pandoc-lua", "{n}: a link is never the program");
        }
        let into = fresh("ok-libs");
        unpack(&pandoc, &into).unwrap();
        assert_eq!(std::fs::read(into.join("pandoc-3.14/lib/libIex.so")).unwrap(), b"lib");
        assert_eq!(std::fs::read(into.join("pandoc-3.14/share/sub/CLAUDE.md")).unwrap(), b"# agents");
        assert!(into.join("pandoc-3.14/share/self").is_dir(), "a link to the release's own folder stays inside it");

        let file = |name: &'static str| (name, &b"x"[..], 0o644, None);
        let link = |name: &'static str, target: &'static str| (name, &b""[..], 0o777, Some(target));
        for (n, (entries, says)) in [
            (vec![link("abs", "/etc/passwd")], "a link out of its folder"),
            (vec![link("a/up", "../..")], "a link out of its folder"),
            (vec![link("a/b/up", "../.."), link("x", "a/b/up/..")], "out of its folder or to nothing"),
            (vec![link("dangling", "missing")], "out of its folder or to nothing"),
            (vec![file("sub/f"), link("d", "sub"), file("d/escaped")], "File exists"),
            (vec![file("sub/f"), link("l", "sub"), link("l/x", "f")], "under a link or a file"),
            (vec![link("back", "a\\..\\..")], "a link out of its folder"),
        ]
        .into_iter()
        .enumerate()
        {
            let into = fresh(&format!("bad-{n}"));
            let err = unpack(&linked_tarball(&entries), &into).unwrap_err();
            assert!(err.contains(says), "{n}: {err}");
            assert!(!dir.join("escaped").exists() && !into.join("sub/escaped").exists(), "{n}: nothing written through a link");
        }
        for (n, bad) in [stored_zip(&[("link", b"../../etc", 0o120_777)]), stored_zip(&[("link", &[b'a'; 5000], 0o120_777)])].into_iter().enumerate() {
            let into = fresh(&format!("bad-zip-{n}"));
            assert!(unpack(&bad, &into).unwrap_err().contains("a link"), "{n}");
            assert!(std::fs::symlink_metadata(into.join("link")).is_err(), "{n}");
        }

        // A tar link whose target runs past [`LINK_TARGET_MOST`], written as
        // GNU tar does (a `K` long-link entry) and as pax does (`linkpath`):
        // refused for its length, its target never said back.
        let long = format!("{}/x", "secret-ish".repeat(500));
        assert!(long.len() > LINK_TARGET_MOST);
        let gnu = {
            let mut builder = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_mode(0o777);
            header.set_entry_type(tar::EntryType::Symlink);
            builder.append_link(&mut header, "long", &long).unwrap();
            builder.into_inner().unwrap()
        };
        let pax = {
            let mut builder = tar::Builder::new(Vec::new());
            builder.append_pax_extensions([("linkpath", long.as_bytes())]).unwrap();
            let mut header = tar::Header::new_ustar();
            header.set_size(0);
            header.set_mode(0o777);
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_link_name("short").unwrap();
            header.set_cksum();
            builder.append_data(&mut header, "long", std::io::empty()).unwrap();
            builder.into_inner().unwrap()
        };
        assert!(gnu.windows(10).any(|w| w == b"secret-ish"), "the GNU tar holds the long target");
        for (n, bad) in [gnu, pax].into_iter().enumerate() {
            let into = fresh(&format!("long-target-{n}"));
            let err = unpack(&bad, &into).unwrap_err();
            assert_eq!(err, format!("the release holds long, a link whose target is over {LINK_TARGET_MOST} bytes"), "{n}");
            assert!(!err.contains("secret-ish"), "{n}: the target is never said back");
            assert!(std::fs::symlink_metadata(into.join("long")).is_err(), "{n}");
        }
        // Out of its folder: refused without its target said back either.
        let into = fresh("out-unsaid");
        let err = unpack(&linked_tarball(&[link("out", "../secret-ish")]), &into).unwrap_err();
        assert_eq!(err, "the release holds out, a link out of its folder");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The bundled `github_release` sweep, the node's half (the plugin's
    /// `tests/release_sweep.rs` plans it and fetches each release to
    /// `PILL_RELEASE_SWEEP_DIR`, by SHA-256): each release checked against
    /// its pin, held to the caps an install holds it to ([`release_caps`]:
    /// the machine's, or a built-in's own the plan names) and staged as an
    /// install stages it ([`stage_release_within`]), on
    /// every platform it pins; on this machine's own platform its program
    /// is run once with `--version`, said but never failed on.
    #[test]
    #[ignore = "needs the releases fetched: scripts/release-sweep.sh"]
    fn release_sweep() {
        let dir = PathBuf::from(std::env::var("PILL_RELEASE_SWEEP_DIR").expect("PILL_RELEASE_SWEEP_DIR names the sweep's folder"));
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(dir.join("plan.json")).unwrap()).unwrap();
        let here = pill_proto::integrations_exec::current_platform();
        let mut failed = Vec::new();
        for row in &rows {
            let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
            let (folder, target, sha256, program) = (text("folder"), text("target"), text("sha256"), text("program"));
            let label = format!("{folder} {target}");
            let staging = scratch(&format!("sweep-{folder}-{target}"));
            let outcome = (|| -> Result<String, String> {
                // Read in place, as an install reads its download ([`Mapped`]).
                let fetched = dir.join(&sha256);
                let len = std::fs::metadata(&fetched).map_err(|err| format!("not downloaded: {err}"))?.len();
                // SAFETY: the sweep's own fetched file, which nothing
                // writes to or truncates while the sweep runs.
                let bytes = unsafe { Mapped::open(&fetched, len) }?;
                sha256_matches(&bytes, &sha256)?;
                let (download_most, caps) = release_caps(row["max_download_bytes"].as_u64(), row["max_unpacked_bytes"].as_u64());
                if bytes.len() as u64 > download_most {
                    return Err(format!("{} bytes, past the {download_most} an install downloads", bytes.len()));
                }
                // A Windows release names its program `.exe`: the node
                // installs on macOS and Linux, so it is only said.
                let windows = target.starts_with("windows");
                let inside = match stage_release_within(&bytes, row["asset_path"].as_str(), &program, &staging, caps) {
                    Err(why) if windows && why.contains("holds no") => {
                        let exe = format!("{program}.exe");
                        let _ = std::fs::remove_dir_all(&staging);
                        std::fs::create_dir_all(&staging).map_err(|err| err.to_string())?;
                        stage_release_within(&bytes, row["asset_path"].as_str(), &exe, &staging, caps)?
                    }
                    other => other?,
                };
                let mut said = format!("{inside} ({} bytes)", std::fs::metadata(staging.join(&inside)).map(|meta| meta.len()).unwrap_or(0));
                if here == Some(target.as_str()) {
                    said.push_str(&format!("; --version: {}", version_of(&staging.join(&inside))));
                }
                Ok(said)
            })();
            let _ = std::fs::remove_dir_all(&staging);
            match outcome {
                Ok(said) => println!("PASS {label}: {said}"),
                Err(why) => {
                    println!("FAIL {label}: {why}");
                    failed.push(format!("{label}: {why}"));
                }
            }
        }
        println!("{} of {} releases pass", rows.len() - failed.len(), rows.len());
        assert!(failed.is_empty(), "{} releases fail:\n{}", failed.len(), failed.join("\n"));
    }

    /// The first line `program --version` says within 20 seconds, or why not.
    fn version_of(program: &Path) -> String {
        let mut child = match std::process::Command::new(program).arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn() {
            Ok(child) => child,
            Err(err) => return format!("did not start: {err}"),
        };
        let started = std::time::Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if started.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return "no answer in 20 seconds".into();
                }
            }
        }
        match child.wait_with_output() {
            Ok(out) => {
                let text = if out.stdout.is_empty() { out.stderr } else { out.stdout };
                let line = String::from_utf8_lossy(&text).lines().next().unwrap_or_default().trim().to_owned();
                format!("{} {line:?}", out.status)
            }
            Err(err) => err.to_string(),
        }
    }

    /// A macOS `.pkg` release (the AWS CLI's): its payload unpacks whole,
    /// its program found where the manifest pins it, its scripts nowhere;
    /// a link, a device, a name out of its folder or a hard link refused.
    #[test]
    fn a_macos_pkg_release_unpacks_its_payload_alone() {
        use pill_macpkg::fixtures::{dir, file, pkg, symlink, CpioEntry};
        let root = scratch("pkg");
        let program: &[u8] = b"\xca\xfe\xba\xbe universal";
        let release = pkg(&[dir("."), dir("./aws-cli"), file("./aws-cli/aws", 0o755, program), dir("./aws-cli/awscli/data"), file("./aws-cli/awscli/data/ac.index", 0o644, &[3u8; 40_000]), file("./aws-cli/Lorem ipsum.txt", 0o644, b"")]);
        assert!(looks_archived(&release));
        let into = root.join("ok");
        std::fs::create_dir_all(&into).unwrap();
        unpack(&release, &into).unwrap();
        assert_eq!(std::fs::read(into.join("aws-cli/aws")).unwrap(), program);
        assert_eq!(std::fs::read(into.join("aws-cli/awscli/data/ac.index")).unwrap().len(), 40_000);
        assert!(into.join("aws-cli/Lorem ipsum.txt").is_file());
        assert_eq!(found_in(&into, "aws").unwrap(), "aws-cli/aws");
        install_relative("aws-cli/aws").unwrap();
        assert_eq!(std::fs::metadata(into.join("aws-cli/aws")).unwrap().permissions().mode() & 0o7777, 0o755);
        assert_eq!(std::fs::metadata(into.join("aws-cli/awscli/data/ac.index")).unwrap().permissions().mode() & 0o7777, 0o644);
        let mut names = Vec::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                names.push(path.file_name().unwrap().to_string_lossy().into_owned());
                if path.is_dir() {
                    folders.push(path);
                }
            }
        }
        assert!(!names.iter().any(|name| name == "postinstall" || name == "Scripts" || name == "Distribution"), "{names:?}");

        let fifo = CpioEntry { name: "./pipe".into(), mode: 0o010_644, nlink: 1, body: Vec::new() };
        let hard = CpioEntry { nlink: 2, ..file("./aws-cli/aws", 0o755, b"x") };
        for (n, (bad, says)) in [
            (pkg(&[file("./../escaped", 0o644, b"x")]), "outside its folder"),
            (pkg(&[file("/abs", 0o644, b"x")]), "outside its folder"),
            (pkg(&[symlink("./link", "/etc/passwd")]), "not a plain file or folder"),
            (pkg(&[dir("./aws-cli"), symlink("./aws-cli/up", "..")]), "not a plain file or folder"),
            (pkg(&[fifo]), "not a plain file or folder"),
            (pkg(&[hard]), "hard-linked"),
            (pill_macpkg::fixtures::pkg_with_payload(b"pbzx\0\0\0\0"), "pbzx"),
        ]
        .into_iter()
        .enumerate()
        {
            let into = root.join(format!("bad-{n}"));
            std::fs::create_dir_all(&into).unwrap();
            let err = unpack(&bad, &into).unwrap_err();
            assert!(err.contains(says), "{n}: {err}");
            assert!(!root.join("escaped").exists() && !into.join("link").exists() && !into.join("pipe").exists(), "{n}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// The real `AWSCLIV2-2.43.7.pkg`, where `PILL_AWS_PKG` names it: its
    /// pinned sum, then the node's own unpacking of it.
    #[test]
    #[ignore = "needs the real package: PILL_AWS_PKG=<path> cargo test -- --ignored"]
    fn the_real_aws_pkg_unpacks_on_a_node() {
        let Some(path) = std::env::var_os("PILL_AWS_PKG") else { return };
        let bytes = std::fs::read(path).unwrap();
        sha256_matches(&bytes, "1b127928d0ab5383fbeba6af3ce03adb67b43d8a8d068c4873efbe9c627a8958").unwrap();
        let into = scratch("real-pkg");
        std::fs::create_dir_all(&into).unwrap();
        unpack(&bytes, &into).unwrap();
        assert_eq!(&std::fs::read(into.join("aws-cli/aws")).unwrap()[..4], b"\xca\xfe\xba\xbe");
        assert!(into.join("aws-cli/_awscrt.abi3.so").is_file());
        let _ = std::fs::remove_dir_all(into);
    }

    // ------------------------------------------------------- Wave B Step 4

    /// A zip as [`stored_zip`] makes it, its entries deflated instead.
    fn deflated_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        use std::io::Write;
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for (name, body, mode) in entries {
            let offset = out.len() as u32;
            let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            deflate.write_all(body).unwrap();
            let packed = deflate.finish().unwrap();
            let crc = {
                let mut crc = flate2::Crc::new();
                crc.update(body);
                crc.sum()
            };
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 3, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
            central.extend_from_slice(&(mode << 16).to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// Where a zip's central directory starts, from its end record.
    fn central_start(zip: &[u8]) -> usize {
        let end = zip.len() - 22;
        u32::from_le_bytes(zip[end + 16..end + 20].try_into().unwrap()) as usize
    }

    /// Review 1 P2-2 and Minors 1 and 2: a deflated zip entry unpacks; a
    /// ZIP64 field, an encrypted entry or a local header that is not its
    /// directory's is refused; a tar's hard link or device is refused; and a
    /// PAX `size` past what an install takes is refused before a byte of it
    /// is read, whatever its header says.
    #[test]
    fn a_releases_archive_is_read_as_it_says_and_held_to_its_caps() {
        let dir = scratch("unpack-caps");
        let program: &[u8] = b"#!/bin/sh\necho ok ok ok ok ok ok ok ok ok ok ok ok\n";
        let fresh = |name: &str| {
            let into = dir.join(name);
            std::fs::create_dir_all(&into).unwrap();
            into
        };
        // (a) Deflated, as the bundled GitHub CLI's macOS zip is.
        let deflated = deflated_zip(&[("gh_2/bin/gh", program, 0o100_755)]);
        let into = fresh("deflated");
        unpack(&deflated, &into).unwrap();
        assert_eq!(std::fs::read(into.join("gh_2/bin/gh")).unwrap(), program);
        assert_eq!(std::fs::metadata(into.join("gh_2/bin/gh")).unwrap().permissions().mode() & 0o111, 0o111);
        // (b) A ZIP64 size, in an entry of its directory.
        let mut zip64 = stored_zip(&[("gh", program, 0o100_755)]);
        let at = central_start(&zip64);
        zip64[at + 20..at + 24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(&zip64, &fresh("zip64")).unwrap_err().contains("ZIP64"));
        // (c) Encrypted.
        let mut encrypted = stored_zip(&[("gh", program, 0o100_755)]);
        let at = central_start(&encrypted);
        encrypted[at + 8] |= 1;
        assert!(unpack(&encrypted, &fresh("encrypted")).unwrap_err().contains("encrypted"));
        // (d) A local header naming another entry, or the same with
        // another length.
        let mut renamed = stored_zip(&[("gh", program, 0o100_755)]);
        renamed[30] = b'x';
        assert!(unpack(&renamed, &fresh("renamed")).unwrap_err().contains("does not match"));
        let mut longer = stored_zip(&[("gh", program, 0o100_755)]);
        longer[26] = 3;
        assert!(unpack(&longer, &fresh("longer")).unwrap_err().contains("does not match"));
        // (e) A tar's hard link, and (f) a device.
        let special = |kind: tar::EntryType| {
            let mut builder = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_mode(0o644);
            header.set_entry_type(kind);
            if kind == tar::EntryType::Link {
                header.set_link_name("etc/passwd").unwrap();
            }
            header.set_cksum();
            builder.append_data(&mut header, "gh", std::io::empty()).unwrap();
            builder.into_inner().unwrap()
        };
        for (name, kind) in [("hardlink", tar::EntryType::Link), ("device", tar::EntryType::Char), ("fifo", tar::EntryType::Fifo)] {
            let into = fresh(name);
            assert!(unpack(&special(kind), &into).unwrap_err().contains("not a plain file"), "{name}");
            assert!(std::fs::symlink_metadata(into.join("gh")).is_err(), "{name}: nothing made");
        }
        // (g) A PAX `size` past every cap, its header saying none.
        let mut builder = tar::Builder::new(Vec::new());
        let huge = (UNPACK_MOST + 1).to_string();
        builder.append_pax_extensions([("size", huge.as_bytes())]).unwrap();
        let mut header = tar::Header::new_ustar();
        header.set_size(0);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        builder.append_data(&mut header, "gh", std::io::empty()).unwrap();
        let pax = builder.into_inner().unwrap();
        let into = fresh("pax");
        assert!(unpack(&pax, &into).unwrap_err().contains("more than an install takes"));
        assert!(std::fs::symlink_metadata(into.join("gh")).is_err(), "refused before it was read");
        // What is written is counted, not what a header says.
        let mut source = std::io::repeat(b'x');
        let at = dir.join("capped");
        assert!(write_new_reader(&at, &mut source, false, 10).unwrap_err().contains("more than"));
        assert!(!at.exists(), "a file past its cap is removed");
        let mut short = std::io::Cursor::new(b"0123456789".to_vec());
        assert_eq!(write_new_reader(&dir.join("fits"), &mut short, false, 10).unwrap(), 10);
        // A gzip of two members reads whole.
        use std::io::Write;
        let tarball_two = tarball(&[("a/one", b"1", 0o644), ("a/two", b"2", 0o644)], false);
        let (head, tail) = tarball_two.split_at(1024);
        let mut members = Vec::new();
        for part in [head, tail] {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gz.write_all(part).unwrap();
            members.extend(gz.finish().unwrap());
        }
        let into = fresh("multi");
        unpack(&members, &into).unwrap();
        assert_eq!(std::fs::read(into.join("a/two")).unwrap(), b"2", "the second member is read too");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Track 2 seam: a profile removed takes its kept secrets and its own
    /// folder (a CLI's sign-in files) off this machine, so a new profile
    /// of its slug starts clean; the integration's shared folder and other
    /// profiles stay, and a link is never followed.
    #[tokio::test]
    async fn a_removed_profiles_secrets_and_folder_are_wiped_and_nothing_else() {
        let dir = scratch("wipe");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho \"token=$EX_TOKEN\"\n");
        let work = keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#);
        std::fs::create_dir_all(work.join("config")).unwrap();
        std::fs::write(work.join("config/hosts.yml"), "oauth_token: old-cli-login").unwrap();
        let other = keep(&runner, "example", "other", r#"{"EX_TOKEN":"tok_other_abcdef123456"}"#);
        let shared = runner.shared_dir("example").unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("daemon.json"), "{}").unwrap();
        let wipe = |profile: &str| IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: profile.into() };
        assert_eq!(runner.answer(wipe("work")).await, IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true });
        assert!(!runner.secrets_file("example", "work").unwrap().exists() && !work.exists());
        assert!(shared.join("daemon.json").exists(), "the shared folder is never touched");
        assert!(other.exists() && runner.secrets_file("example", "other").unwrap().exists(), "another profile is never touched");
        assert_eq!(runner.answer(wipe("work")).await, IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: false }, "gone already");
        // A new profile of the same slug finds nothing of the old one's.
        let mut run = spec("ex-tool", &[]);
        run.secret_envs = vec!["EX_TOKEN".into()];
        assert_eq!(ran(&runner, run).await.stdout.trim(), "token=");
        assert!(!work.join("config/hosts.yml").exists());
        // A link in the folder's place is unlinked, never followed.
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep"), "x").unwrap();
        let linked = runner.profile_dir("example", "linked").unwrap();
        std::os::unix::fs::symlink(&outside, &linked).unwrap();
        assert_eq!(runner.answer(wipe("linked")).await, IntegrationResult::ProfileWiped { removed_secrets: false, removed_profile_dir: true });
        assert!(outside.join("keep").exists());
        assert!(matches!(runner.answer(wipe("../x")).await, IntegrationResult::Refused { .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Residual `#58458` M3: a wipe that had to keep part of the profile's
    /// folder never answers that the profile is wiped; it says where that is,
    /// without this machine's own folders.
    #[test]
    fn a_wipe_that_kept_something_says_so_and_where() {
        let dir = scratch("wipe-kept");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        assert_eq!(runner.wiped(true, true, None), Ok(IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true }));
        let kept = runner.data.join(DIR).join("left-behind").join("0123abcd");
        let why = runner.wiped(true, true, Some(&kept)).unwrap_err();
        assert!(why.contains("<pill data>") && why.contains("left-behind") && why.contains("0123abcd"), "{why}");
        assert!(why.contains("administrator") && !why.contains(&*runner.data.to_string_lossy()), "{why}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 Minor 4: saves of one profile's secrets from orders answered
    /// at once never lose one another's keys.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_saves_of_one_profiles_secrets_keep_every_key() {
        let dir = scratch("secrets-race");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        let saves: Vec<_> = (0..24)
            .map(|n| {
                let runner = runner.clone();
                tokio::spawn(async move {
                    let secrets = SecretMap([(format!("EX_KEY_{n}"), format!("value-{n}-abcdef"))].into());
                    runner.answer(IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets }).await
                })
            })
            .collect();
        for save in saves {
            assert!(matches!(save.await.unwrap(), IntegrationResult::SecretsSaved { .. }));
        }
        match runner.answer(IntegrationOp::ProfileSecretsStatus { integration_id: "example".into(), profile: "work".into() }).await {
            IntegrationResult::SecretsStatus { present } => assert_eq!(present.len(), 24, "{present:?}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 Minor 9: a profile's old secrets never stay in its folder,
    /// even when both names beside it are taken already.
    #[test]
    fn old_secrets_leave_the_profiles_folder_even_when_both_names_are_taken() {
        let dir = scratch("migrate-both");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        let profile = keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_kept_abcdef123456"}"#);
        let kept = runner.secrets_file("example", "work").unwrap();
        std::fs::write(kept.with_extension("json.legacy"), "{}").unwrap();
        std::fs::write(profile.join(SECRETS_FILE), r#"{"EX_TOKEN":"tok_oldest_abcdef123456"}"#).unwrap();
        assert_eq!(migrate_legacy_secrets(&runner.data).unwrap(), 1);
        assert!(!profile.join(SECRETS_FILE).exists(), "out of the profile's folder");
        let moved: Vec<PathBuf> = std::fs::read_dir(kept.parent().unwrap()).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".json.legacy.")).collect();
        assert_eq!(moved.len(), 1, "under a name of its own");
        assert_eq!(std::fs::read_to_string(&moved[0]).unwrap(), r#"{"EX_TOKEN":"tok_oldest_abcdef123456"}"#);
        assert_eq!(std::fs::metadata(&moved[0]).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------------ Track 1b

    /// Track 1b R4: a removed profile's old secrets the start-up migration
    /// set beside its kept ones (`.json.legacy`, `.json.legacy.<id>`) go with
    /// it; another profile's, one of a like name, the migration's mark and a
    /// folder are left, and a link is unlinked, never followed.
    #[tokio::test]
    async fn a_removed_profiles_old_secrets_go_with_it_and_nothing_of_another() {
        let dir = scratch("wipe-legacy");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\n");
        keep(&runner, "example", "work", r#"{"EX_TOKEN":"tok_kept_abcdef123456"}"#);
        let folder = runner.secrets_file("example", "work").unwrap().parent().unwrap().to_path_buf();
        let plant = |name: &str| std::fs::write(folder.join(name), "{}").unwrap();
        for name in ["work.json.legacy", "work.json.legacy.0123abcd", "other.json", "work-other.json.legacy", "work2.json.legacy", "work.json.legacyx", "work.json.legacy."] {
            plant(name);
        }
        let mark = runner.data.join(DIR).join(SECRETS).join(LEGACY_MIGRATED);
        std::fs::write(&mark, "").unwrap();
        let elsewhere = dir.join("elsewhere.json");
        std::fs::write(&elsewhere, "keep").unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join("work.json.legacy.link")).unwrap();
        std::fs::create_dir(folder.join("work.json.legacy.folder")).unwrap();
        std::fs::write(folder.join("work.json.legacy.folder").join("inside"), "x").unwrap();

        assert_eq!(runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await, IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true });
        for gone in ["work.json", "work.json.legacy", "work.json.legacy.0123abcd", "work.json.legacy.link"] {
            assert!(std::fs::symlink_metadata(folder.join(gone)).is_err(), "{gone} goes with the profile");
        }
        for kept in ["other.json", "work-other.json.legacy", "work2.json.legacy", "work.json.legacyx", "work.json.legacy."] {
            assert!(folder.join(kept).exists(), "{kept} is another's, or not this profile's old secrets");
        }
        assert!(folder.join("work.json.legacy.folder").join("inside").exists(), "a folder is left as it is");
        assert!(mark.exists(), "the migration's mark is never touched");
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep", "a link's target is never touched");

        // Only old secrets left: they alone are what was removed.
        plant("solo.json.legacy");
        assert_eq!(runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "solo".into() }).await, IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: false });
        // A secrets folder that is a link is never looked in.
        let other_secrets = runner.secrets_file("linked", "work").unwrap();
        let real = dir.join("real-secrets");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("work.json.legacy"), "{}").unwrap();
        std::fs::create_dir_all(other_secrets.parent().unwrap().parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, other_secrets.parent().unwrap()).unwrap();
        runner.answer(IntegrationOp::ProfileWipe { integration_id: "linked".into(), profile: "work".into() }).await;
        assert!(real.join("work.json.legacy").exists(), "never through a link to the folder");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Track 1b R5: a profile's pairing steps that change something run one
    /// at a time, from any screen: a revoke sent while a live test is at
    /// work waits for it to end, while the checklist (a poll), which only
    /// reads, is answered at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_profiles_pairing_steps_run_one_at_a_time() {
        let dir = scratch("pair-serial");
        let log = dir.join("steps.log");
        let gate = dir.join("let-go");
        let script = format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n  \"session start\") echo test-in >> '{log}'; while [ ! -f '{gate}' ]; do sleep 0.05; done; echo test-out >> '{log}'; echo '{{\"session_id\":\"s-1\"}}';;\n  \"daemon revoke\") echo revoke >> '{log}';;\n  *) echo '{{}}';;\nesac\n",
            log = log.display(),
            gate = gate.display()
        );
        let runner = runner(&dir, "bsk", &script);
        let mut pair = pair_spec();
        pair.revoke_args = vec!["daemon".into(), "revoke".into()];
        pair.smoke_cleanup_args = Vec::new();
        let said = || std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<String>>();
        let test = {
            let (runner, pair) = (runner.clone(), pair.clone());
            tokio::spawn(async move { runner.answer(IntegrationOp::ExtensionPairTest { pair, browser_id: None }).await })
        };
        let started = std::time::Instant::now();
        while said().is_empty() && started.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(said(), ["test-in"], "the test is at work, holding the profile");
        let revoke = {
            let (runner, pair) = (runner.clone(), pair.clone());
            tokio::spawn(async move { runner.answer(IntegrationOp::ExtensionPairRevoke { pair, browser_id: None }).await })
        };
        // The checklist is answered while the test still holds the profile,
        // and the revoke still waits behind it.
        let poll = tokio::time::timeout(Duration::from_secs(5), runner.answer(IntegrationOp::ExtensionPairPoll { pair: pair.clone() })).await.expect("a poll never waits on a step");
        assert!(matches!(poll, IntegrationResult::PairStatus(_)), "{poll:?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(said(), ["test-in"], "the revoke waits for the test");
        assert!(!test.is_finished() && !revoke.is_finished());
        std::fs::write(&gate, "").unwrap();
        assert!(matches!(revoke.await.unwrap(), IntegrationResult::PairRevoked { ok: true, .. }));
        assert!(matches!(test.await.unwrap(), IntegrationResult::PairTested { .. }));
        assert_eq!(said(), ["test-in", "test-out", "revoke"], "the revoke ran once the test ended");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A custom plugin's manifest, as a file of the owner's would say it.
    fn own_plugin(id: &str) -> String {
        serde_json::json!({ "spec": 1, "id": id, "name": "Weatherdesk", "version": "1.0.0", "kind": "integration", "icon": "icon.svg", "runtime": { "mode": "cli", "command": "weatherdesk" } }).to_string()
    }

    /// §5.3: a plugin's file is read only as itself: by its real name once
    /// every link is followed, a regular file, no bigger than 256 KiB, an
    /// integration's manifest that is not built in and not pill's own; and
    /// `~/` is the person's own home alone.
    #[tokio::test]
    async fn a_plugin_file_is_read_only_as_itself() {
        use pill_proto::integrations_exec::MAX_PLUGIN_MANIFEST_BYTES;
        let dir = scratch("plugin-check");
        let home = dir.join("home");
        let package = home.join("weatherdesk");
        std::fs::create_dir_all(&package).unwrap();
        let file = package.join("pill-plugin.json");
        std::fs::write(&file, own_plugin("com.example.weatherdesk")).unwrap();
        std::fs::write(package.join("icon.svg"), "<svg/>").unwrap();

        // Its full path, and one under `~/`: the text as written, the real path.
        let (text, real, icon) = plugin_check(&file.to_string_lossy(), &home).unwrap();
        assert_eq!((text, real.clone(), icon.as_deref()), (own_plugin("com.example.weatherdesk"), file.clone(), Some("<svg/>")));
        assert_eq!(plugin_check("~/weatherdesk/pill-plugin.json", &home).unwrap().1, file);
        // Through a link to its folder: the real path comes back.
        std::os::unix::fs::symlink(&package, home.join("wd")).unwrap();
        assert_eq!(plugin_check("~/wd/pill-plugin.json", &home).unwrap().1, file);

        // Not found; another person's home; no home known; a relative path.
        assert_eq!(plugin_check("~/nowhere/pill-plugin.json", &home).unwrap_err(), "No such file or directory");
        assert!(plugin_check("~root/pill-plugin.json", &home).unwrap_err().contains("your own ~/"));
        assert!(plugin_check("~/weatherdesk/pill-plugin.json", Path::new("")).unwrap_err().contains("home folder is not known"));
        assert!(plugin_check("weatherdesk/pill-plugin.json", &home).unwrap_err().contains("full path"));
        // Another name, even one a link of the right name leads to.
        let secrets = home.join(".env");
        std::fs::write(&secrets, "TOKEN=x").unwrap();
        assert!(plugin_check(&secrets.to_string_lossy(), &home).unwrap_err().contains("pill-plugin.json"));
        let lure = home.join("lure");
        std::fs::create_dir_all(&lure).unwrap();
        std::os::unix::fs::symlink(&secrets, lure.join("pill-plugin.json")).unwrap();
        assert!(plugin_check("~/lure/pill-plugin.json", &home).unwrap_err().contains("not named pill-plugin.json"), "a link is judged by where it leads");
        // A folder or a FIFO of the right name.
        let folder = home.join("folder").join("pill-plugin.json");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(plugin_check(&folder.to_string_lossy(), &home).unwrap_err().contains("not a regular file"));
        let fifo_dir = home.join("fifo");
        std::fs::create_dir_all(&fifo_dir).unwrap();
        let fifo = fifo_dir.join("pill-plugin.json");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().map(|s| s.success()).unwrap_or(false);
        if made {
            assert!(plugin_check(&fifo.to_string_lossy(), &home).unwrap_err().contains("not a regular file"), "never waited on");
        }
        // Too big: refused before it is read.
        let big = home.join("big");
        std::fs::create_dir_all(&big).unwrap();
        std::fs::write(big.join("pill-plugin.json"), vec![b' '; MAX_PLUGIN_MANIFEST_BYTES as usize + 1]).unwrap();
        assert!(plugin_check("~/big/pill-plugin.json", &home).unwrap_err().contains("bigger than 256 KiB"));

        // What it says: JSON, an integration, not built in, not pill's own.
        let says = |text: &str| {
            std::fs::write(&file, text).unwrap();
            plugin_check(&file.to_string_lossy(), &home)
        };
        assert!(says("not json").unwrap_err().contains("not JSON"));
        assert!(says("[]").unwrap_err().contains("not a JSON object"));
        assert!(says(r#"{"id":"com.example.x","kind":"channel"}"#).unwrap_err().contains("not an integration"));
        assert!(says(r#"{"id":"com.example.x","kind":"integration","built_in":true}"#).unwrap_err().contains("built in"));
        assert!(says(r#"{"kind":"integration"}"#).unwrap_err().contains("names no id"));
        assert!(says(r#"{"id":"Not An Id","kind":"integration"}"#).unwrap_err().contains("no integration id"));
        assert!(says(&own_plugin("dev.pill.github")).unwrap_err().contains("pill's own"));
        // `#27644` P2-1: pill's bare namespace too, in the same words.
        assert_eq!(says(&own_plugin("dev.pill")).unwrap_err(), pill_proto::integrations_exec::reserved_id_refused());
        assert!(says(&own_plugin("dev.pillow.weatherdesk")).err().is_none_or(|why| !why.contains("pill's own")), "a lookalike is not pill's");
        // Its icon is its folder's own.
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "../icon.svg")).unwrap_err().contains("not an SVG file in the plugin's folder"));
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "missing.svg")).unwrap_err().contains("not in the plugin's folder"));
        std::os::unix::fs::symlink(&secrets, package.join("leak.svg")).unwrap();
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "leak.svg")).unwrap_err().contains("not a regular file"));
        assert!(says(&own_plugin("com.example.weatherdesk")).is_ok());
        // The icon is read as an SVG, small, and optional.
        std::fs::write(package.join("big.svg"), format!("<svg>{}</svg>", " ".repeat(PLUGIN_ICON_MOST as usize))).unwrap();
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "big.svg")).unwrap_err().contains("keep it under"));
        std::fs::write(package.join("page.svg"), "<html><body>hi</body></html>").unwrap();
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "page.svg")).unwrap_err().contains("not an SVG"));
        std::fs::write(package.join("script.svg"), "<svg><script>alert(1)</script></svg>").unwrap();
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "script.svg")).unwrap_err().contains("script"));
        std::fs::write(package.join("binary.svg"), [0x3c, 0x73, 0x76, 0x67, 0xff, 0xfe]).unwrap();
        assert!(says(&own_plugin("com.example.weatherdesk").replace("icon.svg", "binary.svg")).unwrap_err().contains("UTF-8"));
        let iconless = serde_json::json!({ "spec": 1, "id": "com.example.weatherdesk", "name": "Weatherdesk", "version": "1.0.0", "kind": "integration", "runtime": { "mode": "cli", "command": "weatherdesk" } }).to_string();
        assert_eq!(says(&iconless).unwrap().2, None, "no icon named, none sent");
        assert!(says(&own_plugin("com.example.weatherdesk").replace("\"icon.svg\"", "\"\"")).unwrap_err().contains("icon is empty"), "an empty one is refused, as the hub refuses it");
        assert!(says(&own_plugin("com.example.weatherdesk").replace("\"icon.svg\"", "7")).unwrap_err().contains("not a name"));
        assert_eq!(says(&own_plugin("com.example.weatherdesk")).unwrap().2.as_deref(), Some("<svg/>"));

        // Through the runner: the answer, or a refusal with this machine's
        // folders left out.
        let runner = Runner { data: dir.join("data"), path: OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        match runner.answer(IntegrationOp::PluginCheck { file: file.to_string_lossy().into_owned() }).await {
            IntegrationResult::PluginChecked { manifest_json, canonical_file, icon_svg } => {
                assert_eq!(canonical_file, file.to_string_lossy());
                assert!(manifest_json.contains("com.example.weatherdesk"));
                assert_eq!(icon_svg.as_deref(), Some("<svg/>"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(runner.answer(IntegrationOp::PluginCheck { file: "/etc/passwd".into() }).await, IntegrationResult::Refused { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `profiles.file_envs` (`itm_01M9WFBJET4S81Z8PMY4NYWDV1` §5A): the
    /// variable names the profile's file, its folder is made `0700`, the
    /// file itself is never made; one that is a link or a folder, or a
    /// folder of it that is a link, is refused before anything runs.
    #[tokio::test]
    async fn a_profiles_file_variable_names_a_file_it_never_makes_or_follows() {
        let dir = scratch("profile-files");
        let runner = runner(&dir, "link-cli", "#!/bin/sh\nprintf 'auth=%s\\n' \"$LINK_AUTH_FILE\"\n[ \"$1\" = login ] && echo '{\"refresh_token\":\"r\"}' > \"$LINK_AUTH_FILE\"\nexit 0\n");
        let mut run = spec("link-cli", &["auth", "status"]);
        run.integration_id = "stripe-link".into();
        run.profile_files = [("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())].into();
        let profile = runner.profile_dir("stripe-link", "work").unwrap();
        let session = profile.join("link-cli/session.json");
        let out = ran(&runner, run.clone()).await;
        assert_eq!(out.stdout.trim(), format!("auth={}", session.display()));
        assert_eq!(std::fs::metadata(profile.join("link-cli")).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(std::fs::symlink_metadata(&session).is_err(), "pill never makes the file, empty or otherwise");
        let mut login = run.clone();
        login.argv = vec!["login".into()];
        ran(&runner, login.clone()).await;
        assert!(session.is_file(), "the program writes it");
        assert!(ran(&runner, run.clone()).await.stdout.contains("session.json"), "and finds it again");

        // A link where the file goes: refused, never followed.
        let outside = dir.join("outside.json");
        std::fs::remove_file(&session).unwrap();
        std::os::unix::fs::symlink(&outside, &session).unwrap();
        assert!(refusal(&runner, login.clone()).await.contains("is a link"));
        assert!(!outside.exists(), "nothing was written through the link");
        std::fs::remove_file(&session).unwrap();
        // A folder where the file goes.
        std::fs::create_dir(&session).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("is a folder"));
        std::fs::remove_dir(&session).unwrap();
        // A link for its folder.
        std::fs::remove_dir_all(profile.join("link-cli")).unwrap();
        std::fs::create_dir(dir.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), profile.join("link-cli")).unwrap();
        assert!(refusal(&runner, login.clone()).await.contains("link"));
        assert!(std::fs::read_dir(dir.join("elsewhere")).unwrap().next().is_none(), "nothing was written through it");
        std::fs::remove_file(profile.join("link-cli")).unwrap();

        // Never a path out of the profile, its own files, or a variable pill or the profile owns.
        for path in ["../x.json", "/etc/passwd", "secrets.json", "config", "a/secrets.json", "a/../b"] {
            let mut bad = run.clone();
            bad.profile_files = [("LINK_AUTH_FILE".to_owned(), path.to_owned())].into();
            assert!(!refusal(&runner, bad).await.is_empty(), "{path}");
        }
        for name in ["HOME", "PATH", "LD_PRELOAD", "XDG_CONFIG_HOME", "GIT_CONFIG_GLOBAL"] {
            let mut bad = run.clone();
            bad.profile_files = [(name.to_owned(), "link-cli/session.json".to_owned())].into();
            assert!(refusal(&runner, bad).await.contains("may not be pointed at a file"), "{name}");
        }
        let mut twice = run.clone();
        twice.profile_dirs = [("LINK_AUTH_FILE".to_owned(), "link-cli".to_owned())].into();
        assert!(refusal(&runner, twice).await.contains("may not be pointed"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #22185 §2: a profile's file (a `profiles.file_envs` file, and the
    /// Git config `GIT_CONFIG_GLOBAL` names) that is a hard link to a file
    /// elsewhere or a FIFO is refused before the program starts,
    /// the file elsewhere left as it was; a regular file of its own runs.
    #[tokio::test]
    async fn a_profiles_file_or_git_config_that_is_not_its_own_plain_file_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("leaf-kinds");
        let marker = dir.join("ran");
        let runner = runner(&dir, "link-cli", &format!("#!/bin/sh
echo ran > '{}'
echo ok
", marker.display()));
        let mut run = spec("link-cli", &["auth", "status"]);
        run.integration_id = "stripe-link".into();
        run.profile_files = [("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())].into();
        // A first run makes the profile's folders; neither file is made.
        ran(&runner, run.clone()).await;
        std::fs::remove_file(&marker).unwrap();
        let profile = runner.profile_dir("stripe-link", "work").unwrap();
        let members = dir.join("member-gitconfig");
        std::fs::write(&members, "[user]\n\tname = member\n").unwrap();

        for (at, says) in [("link-cli/session.json", "the profile's file for LINK_AUTH_FILE"), ("config/gitconfig", "the profile's Git config")] {
            let leaf = profile.join(at);
            for kind in ["hard link", "fifo"] {
                if kind == "hard link" {
                    std::fs::hard_link(&members, &leaf).unwrap();
                } else {
                    let name = std::ffi::CString::new(leaf.as_os_str().as_bytes()).unwrap();
                    // SAFETY: mkfifo(3) of a NUL-terminated path.
                    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
                }
                let why = refusal(&runner, run.clone()).await;
                let expected = if kind == "hard link" { "more than one hard link" } else { "is not a plain file" };
                assert!(why.contains(says) && why.contains(expected), "{at} {kind}: {why}");
                assert!(!marker.exists(), "{at} {kind}: the program never started");
                assert_eq!(std::fs::read_to_string(&members).unwrap(), "[user]\n\tname = member\n", "{at} {kind}");
                std::fs::remove_file(&leaf).unwrap();
            }
            // A regular file of its own: the run goes ahead, the file kept.
            std::fs::write(&leaf, "mine").unwrap();
            assert_eq!(ran(&runner, run.clone()).await.stdout.trim(), "ok", "{at}");
            assert_eq!(std::fs::read_to_string(&leaf).unwrap(), "mine", "{at}");
            std::fs::remove_file(&marker).unwrap();
        }
        // The Git config a link, or a folder, as a `file_envs` file is.
        let gitconfig = profile.join("config/gitconfig");
        std::fs::remove_file(&gitconfig).unwrap();
        std::os::unix::fs::symlink(&members, &gitconfig).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("the profile's Git config is a link"));
        std::fs::remove_file(&gitconfig).unwrap();
        std::fs::create_dir(&gitconfig).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("the profile's Git config is a folder"));
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #22185 Review 1 M1: a folder the run itself makes after the first
    /// look (an `extra_dir_envs` folder, another file's folders, a seed's)
    /// standing where the Git config or a profile's file goes is refused
    /// before the program starts.
    #[tokio::test]
    async fn a_folder_made_this_run_at_a_profiles_file_is_refused_before_it_runs() {
        let dir = scratch("leaf-late");
        let marker = dir.join("ran");
        let runner = runner(&dir, "link-cli", &format!("#!/bin/sh\necho ran > '{}'\n", marker.display()));
        let mut base = spec("link-cli", &["auth", "status"]);
        base.integration_id = "stripe-link".into();
        let profile = runner.profile_dir("stripe-link", "work").unwrap();

        // An `extra_dir_envs` folder at the Git config.
        let mut run = base.clone();
        run.profile_dirs = [("EX_DIR".to_owned(), "config/gitconfig".to_owned())].into();
        let why = refusal(&runner, run).await;
        assert!(why.contains("the profile's Git config is a folder"), "{why}");
        assert!(!marker.exists(), "the program never started");
        std::fs::remove_dir(profile.join("config/gitconfig")).unwrap();

        // A second profile file's folder at the first one's file.
        let mut run = base.clone();
        run.profile_files = [("A_FILE".to_owned(), "auth/session.json".to_owned()), ("B_FILE".to_owned(), "auth/session.json/inner.json".to_owned())].into();
        let why = refusal(&runner, run).await;
        assert!(why.contains("the profile's file for A_FILE is a folder"), "{why}");
        assert!(!marker.exists(), "the program never started");
        std::fs::remove_dir_all(profile.join("auth/session.json")).unwrap();

        // A seed file's folder at a profile's file.
        let mut run = base.clone();
        run.profile_files = [("A_FILE".to_owned(), "auth/session.json".to_owned())].into();
        run.seed_files = vec![SeedFile { path: "auth/session.json/seed.txt".into(), content: "seed\n".into(), ..SeedFile::default() }];
        let why = refusal(&runner, run).await;
        assert!(why.contains("the profile's file for A_FILE is a folder"), "{why}");
        assert!(!marker.exists(), "the program never started");
        std::fs::remove_dir_all(profile.join("auth/session.json")).unwrap();

        // Neither: the run goes ahead.
        let mut run = base.clone();
        run.profile_files = [("A_FILE".to_owned(), "auth/session.json".to_owned())].into();
        ran(&runner, run).await;
        assert!(marker.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A removed profile's file goes with its folder
    /// (`IntegrationOp::ProfileWipe`): the same slug added again starts
    /// signed out, and a link in its folder is removed, never followed.
    #[tokio::test]
    async fn a_wiped_profile_takes_its_session_file_and_never_what_a_link_names() {
        let dir = scratch("wipe-session");
        let runner = runner(&dir, "link-cli", "#!/bin/sh\ncase \"$1\" in\n  login) echo '{\"refresh_token\":\"r\"}' > \"$LINK_AUTH_FILE\";;\n  status) if [ -f \"$LINK_AUTH_FILE\" ]; then echo present; else echo absent; fi;;\nesac\n");
        let mut run = spec("link-cli", &["login"]);
        run.integration_id = "stripe-link".into();
        run.profile_files = [("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())].into();
        ran(&runner, run.clone()).await;
        let profile = runner.profile_dir("stripe-link", "work").unwrap();
        assert!(profile.join("link-cli/session.json").is_file());
        let outside = dir.join("member-file.json");
        std::fs::write(&outside, "keep me").unwrap();
        std::os::unix::fs::symlink(&outside, profile.join("link-cli/other.json")).unwrap();
        let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "stripe-link".into(), profile: "work".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
        assert!(std::fs::symlink_metadata(&profile).is_err(), "the folder, its session file in it, is gone");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep me", "a link is removed, never what it names");
        let mut status = run.clone();
        status.argv = vec!["status".into()];
        assert_eq!(ran(&runner, status).await.stdout.trim(), "absent", "the same slug starts clean");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `auth.test_json_match` (§2): a test that exits 0 passes only when its
    /// JSON says so; output that is cut, not JSON or saying otherwise fails;
    /// its cleanup runs whatever the check found.
    #[tokio::test]
    async fn a_probes_json_check_passes_only_what_the_test_says_and_fails_closed() {
        let dir = scratch("probe-json");
        let runner = runner(&dir, "link-cli", "#!/bin/sh\ncase \"$1\" in\n  status) cat \"$TMPDIR/said\"; exit 0;;\n  shutdown) touch \"$TMPDIR/shut\"; exit 0;;\nesac\nexit 9\n");
        let mut run = spec("link-cli", &["status"]);
        run.integration_id = "stripe-link".into();
        let tmp = runner.profile_dir("stripe-link", "work").unwrap().join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let expect: BTreeMap<String, Value> = [("0.authenticated".to_owned(), serde_json::json!(true))].into();
        let probe = |run: &IntegrationRunSpec, expect: &BTreeMap<String, Value>| IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: vec!["shutdown".into()], http: None, mcp: None, expect_json: expect.clone() };
        let padded = |bytes: usize| format!("[{{\"authenticated\":true,\"pad\":\"{}\"}}]", "x".repeat(bytes));
        let (long, cut) = (padded(PROBE_JSON_MOST - 64), padded(PROBE_JSON_MOST));
        for (said, passes, why) in [
            ("[\n  {\n    \"authenticated\": true,\n    \"credentials_path\": \"/x/session.json\"\n  }\n]\n", true, ""),
            ("[{\"authenticated\":false,\"pending\":true,\"phrase\":\"apple-banana-cherry\"}]\n", false, "is true"),
            ("[{\"authenticated\":\"true\"}]", false, "is true"),
            ("Signed in", false, "did not print one JSON value"),
            ("[]", false, "says nothing of"),
            ("true", false, "neither an object nor a list"),
            (long.as_str(), true, ""),
            (cut.as_str(), false, "truncated"),
        ] {
            std::fs::write(tmp.join("said"), said).unwrap();
            match runner.answer(probe(&run, &expect)).await {
                IntegrationResult::Probed { found: true, ok, reason } => {
                    assert_eq!(ok, passes, "{said:.60}: {reason:?}");
                    let reason = reason.unwrap_or_default();
                    assert!(reason.contains(why) && !reason.contains("apple-banana"), "{said:.60}: {reason}");
                }
                other => panic!("{other:?}"),
            }
            assert!(tmp.join("shut").exists(), "cleaned up whatever the check found: {said:.60}");
            std::fs::remove_file(tmp.join("shut")).unwrap();
        }
        // No check: the exit code alone, as before.
        std::fs::write(tmp.join("said"), "[{\"authenticated\":false}]").unwrap();
        assert!(matches!(runner.answer(probe(&run, &BTreeMap::new())).await, IntegrationResult::Probed { ok: true, .. }));
        // A check with no test to read never passes.
        let mut bare = run.clone();
        bare.argv.clear();
        assert!(matches!(runner.answer(probe(&bare, &expect)).await, IntegrationResult::Probed { ok: false, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Cloudflare's `cf auth whoami --json` (1.3.0) on an account sign-in
    /// lists its 479 default scopes, each on a line of its own: 12,906
    /// bytes, past the 8 KiB any other test is read to. It is read whole, so
    /// a working sign-in passes and one that does not says so, never
    /// "truncated".
    #[tokio::test]
    async fn a_probe_reads_a_whoami_with_every_default_scope_whole() {
        let dir = scratch("probe-scopes");
        let runner = runner(&dir, "cf", "#!/bin/sh\ncat \"$TMPDIR/said\"\n");
        let mut run = spec("cf", &["auth", "whoami", "--json"]);
        run.integration_id = "cloudflare".into();
        let tmp = runner.profile_dir("cloudflare", "work").unwrap().join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let expect: BTreeMap<String, Value> = [("authenticated".to_owned(), serde_json::json!(true)), ("tokenValid".to_owned(), serde_json::json!(true))].into();
        let scopes: Vec<String> = (0..479).map(|n| format!("example_product_{n:03}:write")).collect();
        let whoami = |valid: Value| {
            let said = serde_json::json!({
                "authenticated": true,
                "authSource": "OAuth token from /x/config/cloudflare/config/default.json",
                "tokenValid": valid,
                "email": "sam@example.com",
                "accounts": [{ "id": "0123456789abcdef0123456789abcdef", "name": "Example Co" }],
                "profile": { "name": "default", "source": "default", "overridden": false },
                "scopes": scopes,
                "expiresAt": "2026-12-23T18:00:00.000Z",
            });
            serde_json::to_string_pretty(&said).unwrap()
        };
        for (valid, passes, why) in [(serde_json::json!(true), true, None), (serde_json::json!(false), false, Some("`tokenValid` is true: it says false")), (Value::Null, false, Some("`tokenValid` is true"))] {
            let said = whoami(valid.clone());
            assert!(said.len() > 12_000 && said.len() < 32 * 1024, "as long as cf's own: {}", said.len());
            std::fs::write(tmp.join("said"), &said).unwrap();
            let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: expect.clone() };
            match runner.answer(probe).await {
                IntegrationResult::Probed { found: true, ok, reason } => {
                    assert_eq!(ok, passes, "{valid}: {reason:?}");
                    assert!(why.is_none_or(|why| reason.as_deref().is_some_and(|said| said.contains(why))), "{valid}: {reason:?}");
                    assert!(!reason.unwrap_or_default().contains("example"), "{valid}: what it printed is never said back");
                }
                other => panic!("{other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `runtime.output_redaction` (§4): a card's number and code never
    /// come back from a run, its errors or a cut at its cap; a pattern that
    /// cannot be compiled, or scrubs nothing, refuses the run.
    #[tokio::test]
    async fn card_numbers_never_leave_a_run_even_across_its_cap() {
        let dir = scratch("redact");
        let runner = runner(&dir, "link-cli", "#!/bin/sh\ncase \"$1\" in\n  card) printf '{\"card\":{\"number\":\"4242424242424242\",\"cvc\":\"123\",\"last4\":\"4242\",\"exp_year\":2028},\"token\":\"tok_abcdef\"}\\n'; echo 'cvc=987 4000056655665556' >&2;;\n  long) head -c \"$2\" /dev/zero | tr '\\000' a; printf ' 4242424242424242 tail\\n';;\nesac\n");
        let mut run = spec("link-cli", &["card"]);
        run.integration_id = "stripe-link".into();
        run.output_redaction = Some(OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard], patterns: vec!["tok_[a-z]+".into()] });
        let out = ran(&runner, run.clone()).await;
        let read: Value = serde_json::from_str(out.stdout.trim()).expect("still JSON");
        assert_eq!((read["card"]["number"].as_str(), read["card"]["cvc"].as_str(), read["token"].as_str()), (Some(CARD_REDACTED), Some(CARD_REDACTED), Some(CARD_REDACTED)));
        assert_eq!((read["card"]["last4"].as_str(), read["card"]["exp_year"].as_u64()), (Some("4242"), Some(2028)));
        assert_eq!(out.stderr.trim(), "cvc=[redacted] [redacted]");
        // Unscrubbed without it: the rule is what scrubs.
        let mut plain = run.clone();
        plain.output_redaction = None;
        assert!(ran(&runner, plain).await.stdout.contains("4242424242424242"));

        // A number across the cap is read whole and scrubbed before the cut;
        // one the reading itself cut short never comes back in part.
        let cap = 1024;
        for before in [cap - 8, cap + REDACTION_HEADROOM - 8, cap * 3] {
            let mut long = run.clone();
            long.argv = vec!["long".into(), before.to_string()];
            let out = match runner.answer(IntegrationOp::Exec { run: long, timeout_ms: 10_000, max_output_bytes: cap, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
                IntegrationResult::Ran(out) => out,
                other => panic!("{other:?}"),
            };
            assert!(out.truncated && out.stdout.len() <= cap, "{before}");
            assert!(!out.stdout.contains("4242") && !out.stdout.trim_end_matches('a').ends_with(char::is_numeric), "{before}: {:?}", &out.stdout[out.stdout.len().saturating_sub(40)..]);
        }

        // A trigger's scrubber scrubs as its run does, a cut tail too.
        let redact = Redact::of(run.output_redaction.as_ref()).unwrap();
        let scrubber = TriggerScrub { secrets: Vec::new(), forms: Vec::new(), link: None, redact };
        assert_eq!(scrubber.scrub("{\"number\":\"4242424242424242\"}"), "{\"number\":\"[redacted]\"}");
        let tail = scrubber.scrub_cut("4242\", \"cvc\": \"123\"}\nthe stream ended", true, false);
        assert!(!tail.contains("4242") && !tail.contains("123") && tail.contains("the stream ended"), "{tail}");

        // Refused, never run unscrubbed.
        for (pattern, why) in [("(", "does not compile"), ("a*", "matches nothing")] {
            let mut bad = run.clone();
            bad.output_redaction = Some(OutputRedactionRule { presets: Vec::new(), patterns: vec![pattern.into()] });
            assert!(refusal(&runner, bad).await.contains(why), "{pattern}");
        }
        let mut twice = run.clone();
        twice.output_redaction = Some(OutputRedactionRule { presets: vec![RedactionPreset::PaymentCard; 2], patterns: Vec::new() });
        assert!(refusal(&runner, twice).await.contains("twice"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 Minor 2: a JSON check beside a site's or an MCP server's
    /// check fails closed, never passes with the check skipped.
    #[tokio::test]
    async fn a_json_check_beside_a_site_or_mcp_check_fails_closed() {
        let dir = scratch("probe-json-other");
        let runner = runner(&dir, "link-cli", "#!/bin/sh\necho '[{\"authenticated\":true}]'\n");
        let run = spec("link-cli", &["auth", "status"]);
        let expect: BTreeMap<String, Value> = [("0.authenticated".to_owned(), serde_json::json!(true))].into();
        for (http, mcp) in [(Some(HttpProbe::default()), None), (None, Some(McpProbe::default()))] {
            let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 2_000, cleanup_args: Vec::new(), http: http.clone(), mcp: mcp.clone(), expect_json: expect.clone() };
            match runner.answer(probe).await {
                IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => assert!(reason.contains("JSON is checked"), "{reason}"),
                other => panic!("{other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stdio MCP server whose test tool hands back its own error as an
    /// ordinary answer (`isError: false`), as InBody's `get_scan_count`
    /// does: `{"status": "success", "count": 12}` with the key `good`, text
    /// that is not JSON with `text`, JSON with no `status` with `nostatus`,
    /// else `{"status": "error"}` echoing the key back (to be scrubbed). Like
    /// FastMCP, it logs each request it handles to stderr.
    const FAKE_JSON_MCP: &str = r##"#!/bin/sh
while IFS= read -r line; do
  case "$line" in *'"method":"tools/'*) echo "INFO:mcp.server.lowlevel.server:Processing request of type ListToolsRequest" >&2 ;; esac
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"1"}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"get_scan_count","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true,"destructiveHint":false}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*)
      case "$EX_LOGIN" in
        good) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"status\\": \\"success\\", \\"count\\": 12}"}],"isError":false}}\n' "$id" ;;
        text) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"12 scans"}],"isError":false}}\n' "$id" ;;
        nostatus) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"count\\": 12}"}],"isError":false}}\n' "$id" ;;
        *) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"status\\": \\"error\\", \\"message\\": \\"Login failed: %s\\"}"}],"isError":false}}\n' "$id" "$EX_LOGIN" ;;
      esac ;;
  esac
done
"##;

    /// `#20497` P1-1: the test tool's answer is held to `expect_json`
    /// (`test_json_match`), failing closed, and what it said is scrubbed.
    #[tokio::test]
    async fn an_mcp_test_tools_json_answer_is_checked_and_its_error_scrubbed() {
        use pill_proto::integrations_exec::McpProbeTool;
        let dir = scratch("mcp-json-probe");
        let runner = runner(&dir, "ex-json-mcp", FAKE_JSON_MCP);
        let mut run = spec("ex-json-mcp", &[]);
        run.integration_id = "inbody".into();
        run.secret_envs = vec!["EX_LOGIN".into()];
        let expect: BTreeMap<String, Value> = [("status".to_owned(), serde_json::json!("success"))].into();
        let probe = |expect_json: &BTreeMap<String, Value>| IntegrationOp::Probe {
            run: run.clone(),
            timeout_ms: 5_000,
            cleanup_args: Vec::new(),
            http: None,
            mcp: Some(McpProbe { tool: Some(McpProbeTool { name: "get_scan_count".into(), ..McpProbeTool::default() }) }),
            expect_json: expect_json.clone(),
        };
        let failed = |result: IntegrationResult| match result {
            IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) } => reason,
            other => panic!("not failed: {other:?}"),
        };

        // A wrong sign-in: the tool answers `{"status": "error"}` with
        // `isError: false`. The MCP check alone passes it; the JSON check
        // fails it, and the login it echoed back never comes back.
        let secret = "2015550123-wrong-login";
        keep(&runner, "inbody", "work", &format!(r#"{{"EX_LOGIN":"{secret}"}}"#));
        assert!(matches!(runner.answer(probe(&BTreeMap::new())).await, IntegrationResult::Probed { found: true, ok: true, reason: None }), "without a JSON check it cannot tell");
        let reason = failed(runner.answer(probe(&expect)).await);
        assert!(reason.contains("its test tool get_scan_count did not pass") && reason.contains("does not say `status` is \"success\"") && reason.contains("Login failed"), "{reason}");
        assert!(!reason.contains(secret), "scrubbed: {reason}");
        // The tool's own answer says why: the server's stderr log is not
        // appended to it.
        assert!(!reason.contains("Processing request"), "{reason}");

        // Text that is not JSON, and JSON with no `status`: both fail closed.
        keep(&runner, "inbody", "work", r#"{"EX_LOGIN":"text"}"#);
        let reason = failed(runner.answer(probe(&expect)).await);
        assert!(reason.contains("its answer is not one JSON value") && !reason.contains("Processing request"), "{reason}");
        keep(&runner, "inbody", "work", r#"{"EX_LOGIN":"nostatus"}"#);
        let reason = failed(runner.answer(probe(&expect)).await);
        assert!(reason.contains("says nothing of `status`") && !reason.contains("Processing request"), "{reason}");

        // The expected answer passes.
        keep(&runner, "inbody", "work", r#"{"EX_LOGIN":"good"}"#);
        assert!(matches!(runner.answer(probe(&expect)).await, IntegrationResult::Probed { found: true, ok: true, reason: None }));
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------- pinned interpreters (#25323)

    /// A fake interpreter `name` in `tools`, saying the words it was given.
    fn fake_interpreter(tools: &Path, name: &str) -> PathBuf {
        std::fs::create_dir_all(tools).unwrap();
        let file = tools.join(name);
        crate::test_files::write_executable(&file, "#!/bin/sh\nprintf 'args=%s\\n' \"$*\"\n");
        file
    }

    /// A custom plugin's package for `id`: its `pill-plugin.json` and the
    /// scripts named, each a plain file.
    fn package(dir: &Path, id: &str, scripts: &[&str]) -> PathBuf {
        let package = dir.join("package");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("pill-plugin.json"), format!(r#"{{"id":"{id}","kind":"integration"}}"#)).unwrap();
        for script in scripts {
            let file = package.join(script);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "// the plugin's own code\n").unwrap();
        }
        package
    }

    /// A runner whose `PATH` holds fake `node`, `python3` and `deno` first.
    fn interpreter_runner(dir: &Path) -> Runner {
        let mut runner = runner(dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("tools");
        for name in ["node", "python3", "deno", "rscript"] {
            fake_interpreter(&tools, name);
        }
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        runner
    }

    fn pinned_run(program: &str, fixed: &[&str], package: Option<&Path>, argv: &[&str]) -> IntegrationRunSpec {
        let mut run = spec(program, argv);
        run.fixed_args = fixed.iter().map(|w| (*w).to_owned()).collect();
        run.package_dir = package.map(|dir| dir.to_string_lossy().into_owned());
        run
    }

    /// `node ./server.js` runs its package's script by its real path, never
    /// one in the working or profile folder; Python's script gets `-s`, its
    /// `-m module` `-I`, Deno `run --no-config`, Rscript `--no-init-file
    /// --no-environ`; the profile's flag and the caller's words after them.
    #[tokio::test]
    async fn a_pinned_script_runs_from_its_package_by_its_real_path() {
        let dir = scratch("pinned");
        let runner = interpreter_runner(&dir);
        let package = package(&dir, "example", &["server.js", "main.py", "main.ts", "main.R", "lib/cli.js"]);
        let at = |script: &str| package.join(script).display().to_string();

        let out = ran(&runner, pinned_run("node", &["./server.js", "--quiet"], Some(&package), &["list", "--json"])).await;
        assert_eq!(out.stdout.trim(), format!("args={} --quiet list --json", at("server.js")));
        let mut flagged = pinned_run("node", &["./lib/cli.js"], Some(&package), &["status"]);
        flagged.prefix_args = vec!["--profile".into(), "work".into()];
        let out = ran(&runner, flagged).await;
        assert_eq!(out.stdout.trim(), format!("args={} --profile work status", at("lib/cli.js")), "its pinned script first, then the profile's flag");
        let out = ran(&runner, pinned_run("python3", &["./main.py"], Some(&package), &["x"])).await;
        assert_eq!(out.stdout.trim(), format!("args=-s {} x", at("main.py")));
        let out = ran(&runner, pinned_run("python3", &["-m", "my_mod.cli"], None, &["x"])).await;
        assert_eq!(out.stdout.trim(), "args=-I -m my_mod.cli x");
        let out = ran(&runner, pinned_run("deno", &["./main.ts"], Some(&package), &[])).await;
        assert_eq!(out.stdout.trim(), format!("args=run --no-config {}", at("main.ts")));
        let out = ran(&runner, pinned_run("rscript", &["./main.R"], Some(&package), &[])).await;
        assert_eq!(out.stdout.trim(), format!("args=--no-init-file --no-environ {}", at("main.R")));

        // An MCP server's session is prepared the same way.
        let mcp = runner.prepare_mcp(&pinned_run("node", &["./server.js"], Some(&package), &[])).unwrap();
        assert_eq!(mcp.prepared.args, vec![at("server.js")]);
        assert!(mcp.prepared.program.ends_with("tools/node"), "{:?}", mcp.prepared.program);

        // Its pinned words are never a subcommand; a blocked one after them is.
        let mut blocked = pinned_run("node", &["./server.js"], Some(&package), &["listen"]);
        blocked.blocked_subcommands = vec![vec!["listen".into()]];
        assert!(refusal(&runner, blocked).await.contains("`listen` is blocked"));
        let mut own = pinned_run("node", &["./server.js"], Some(&package), &["list"]);
        own.blocked_subcommands = vec![vec!["./server.js".into()]];
        assert!(ran(&runner, own).await.stdout.contains("list"), "a pinned word is the interpreter's, never the caller's subcommand");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An interpreter runs nothing it is not pinned to, nor a script out
    /// of its own package: no package, no `pill-plugin.json` (or another
    /// plugin's, or one behind a link), a link out of it, a package in
    /// pill's own folders, a relative or linked package folder, a script
    /// that is a folder; and an unpinned or stdlib-runner Python.
    #[tokio::test]
    async fn an_interpreter_is_refused_without_its_pinned_script_in_its_own_package() {
        let dir = scratch("pinned-refused");
        let runner = interpreter_runner(&dir);
        let package = package(&dir, "example", &["server.js"]);
        let outside = dir.join("outside.js");
        std::fs::write(&outside, "// not the plugin's\n").unwrap();
        std::os::unix::fs::symlink(&outside, package.join("escape.js")).unwrap();
        std::fs::create_dir_all(package.join("folder.js")).unwrap();
        let refused = |fixed: &[&str], package: Option<&Path>| pinned_run("node", fixed, package, &[]);

        for (fixed, want) in [
            (&["-m", "pdb"][..], "runs other programs or code"),
            (&["-c", "print(1)"][..], "runs other programs or code"),
            (&[][..], "runs other programs or code"),
            (&["-m", "http.server"][..], "runs other programs or code"),
            (&["-m", "json.tool"][..], "runs other programs or code"),
        ] {
            let said = refusal(&runner, pinned_run("python3", fixed, Some(&package), &[])).await;
            assert!(said.contains(want), "{fixed:?}: {said}");
        }
        for fixed in [&["-e", "1"][..], &["main.js"][..], &["./../outside.js"][..], &[][..]] {
            let said = refusal(&runner, refused(fixed, Some(&package))).await;
            assert!(said.contains("runs other programs or code"), "{fixed:?}: {said}");
        }
        assert!(refusal(&runner, refused(&["./server.js"], None)).await.contains("needs its plugin's package folder"));
        assert!(refusal(&runner, refused(&["./escape.js"], Some(&package))).await.contains("a link out of the package"));
        assert!(refusal(&runner, refused(&["./folder.js"], Some(&package))).await.contains("not a regular file"));
        assert!(refusal(&runner, refused(&["./missing.js"], Some(&package))).await.contains("cannot be read"));
        let mut relative = refused(&["./server.js"], None);
        relative.package_dir = Some("package".into());
        assert!(refusal(&runner, relative).await.contains("not an absolute path"));

        // Its `pill-plugin.json`: there, a plain file, naming this plugin.
        let bare = dir.join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::write(bare.join("server.js"), "//\n").unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&bare))).await.contains("has no pill-plugin.json of its own"));
        std::fs::write(bare.join("real.json"), r#"{"id":"example"}"#).unwrap();
        std::os::unix::fs::symlink(bare.join("real.json"), bare.join("pill-plugin.json")).unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&bare))).await.contains("has no pill-plugin.json of its own"), "never through a link");
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("server.js"), "//\n").unwrap();
        std::fs::write(other.join("pill-plugin.json"), r#"{"id":"com.someone.else"}"#).unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&other))).await.contains("another plugin's"));

        // A package folder that is a link, or behind one.
        let linked = dir.join("linked");
        std::os::unix::fs::symlink(&package, &linked).unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&linked))).await.contains("not a folder of its own"));
        let behind = dir.join("behind");
        std::os::unix::fs::symlink(&dir, &behind).unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&behind.join("package")))).await.contains("not its own real path"));

        // Never in pill's own folders.
        let profiles = runner.data.join(DIR).join(PROFILES).join("example").join("planted");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("pill-plugin.json"), r#"{"id":"example"}"#).unwrap();
        std::fs::write(profiles.join("server.js"), "//\n").unwrap();
        assert!(refusal(&runner, refused(&["./server.js"], Some(&profiles))).await.contains("overlaps pill's integrations folder"));
        assert!(refusal(&runner, refused(&["./server.js"], Some(&dir))).await.contains("overlaps pill's integrations folder"), "a folder above pill's own");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Platform Enabler E2: Java's pinned `-jar ./tool.jar` runs the JAR
    /// by its real path, `-jar` and it first: a custom plugin's from its own
    /// package (the same checks as a `./script`), a built-in's from its
    /// release in Pill's installs, whose version folder alone is what the
    /// run reads. `java` on the `PATH` without the JAR is not installed:
    /// its check says so, and its run is refused.
    #[tokio::test]
    async fn a_pinned_jar_runs_from_its_package_or_its_install_alone() {
        let dir = scratch("pinned-jar");
        let runner = interpreter_runner(&dir);
        fake_interpreter(&dir.join("tools"), "java");
        let probe = |run: &IntegrationRunSpec| IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };

        // A custom plugin's: in its package, by its real path.
        let package = package(&dir, "example", &["lib/tool.jar"]);
        let out = ran(&runner, pinned_run("java", &["-jar", "./lib/tool.jar"], Some(&package), &["--action", "validate"])).await;
        assert!(out.stdout.contains(&format!("args=-jar {} --action validate", package.join("lib/tool.jar").display())), "{}", out.stdout);
        let pinned = runner.pinned_for(&pinned_run("java", &["-jar", "./lib/tool.jar"], Some(&package), &[])).unwrap();
        assert_eq!((pinned.of_manifest, pinned.package.as_deref()), (2, Some(package.as_path())));
        let outside = dir.join("outside.jar");
        std::fs::write(&outside, b"PK\x03\x04 not the plugin's").unwrap();
        std::os::unix::fs::symlink(&outside, package.join("escape.jar")).unwrap();
        assert!(refusal(&runner, pinned_run("java", &["-jar", "./escape.jar"], Some(&package), &[])).await.contains("a link out of the package"));
        assert!(refusal(&runner, pinned_run("java", &["-jar", "./missing.jar"], Some(&package), &[])).await.contains("cannot be read"));
        // Never pinned: a JVM flag first, another interpreter, no `.jar`.
        for (program, fixed) in [("java", &["-cp", "./lib/tool.jar", "-jar", "./lib/tool.jar"][..]), ("java", &["-javaagent:./lib/tool.jar", "-jar", "./lib/tool.jar"][..]), ("java", &["-jar", "../tool.jar"][..]), ("java", &["-jar", "./lib/tool.zip"][..]), ("node", &["-jar", "./lib/tool.jar"][..])] {
            assert!(refusal(&runner, pinned_run(program, fixed, Some(&package), &[])).await.contains("runs other programs or code"), "{program} {fixed:?}");
        }

        // A built-in's: `java` is there, its JAR not yet. Not installed.
        let name = "Mustang-CLI-2.27.0.jar";
        let jar = format!("./{name}");
        let built_in = |argv: &[&str]| pinned_run("java", &["-jar", jar.as_str()], None, argv);
        assert!(runner.find_interpreter("java", &built_in(&[]).fixed_args).unwrap().is_some(), "java is on the PATH");
        assert_eq!(runner.locate(&built_in(&[])).unwrap(), Located::Missing(name.to_owned()));
        // Review 1 M1: the JAR is what is missing, never `java`.
        let missing = format!("{name} is not installed on this machine");
        match runner.answer(probe(&built_in(&[]))).await {
            IntegrationResult::Probed { found: false, ok: false, reason: Some(reason) } => assert!(reason.contains(&missing) && !reason.contains("java is not"), "{reason}"),
            other => panic!("java without its JAR is not installed: {other:?}"),
        }
        let said = refusal(&runner, built_in(&["x"])).await;
        assert!(said.contains(&missing) && !said.contains("java is not"), "{said}");
        // Installed: its release in its version's folder, linked by name.
        let version_dir = runner.install_dir("dev.pill.mustang", "2.27.0").unwrap();
        runner.private_install_dirs("dev.pill.mustang", &version_dir).unwrap();
        std::fs::write(version_dir.join(name), b"PK\x03\x04 a JAR").unwrap();
        std::fs::set_permissions(version_dir.join(name), std::fs::Permissions::from_mode(0o644)).unwrap();
        runner.link_install(name, &version_dir.join(name)).unwrap();
        let real = std::fs::canonicalize(version_dir.join(name)).unwrap();
        let pinned = runner.pinned_for(&built_in(&[])).unwrap();
        assert_eq!(pinned.words, vec!["-jar".to_owned(), real.display().to_string()]);
        assert_eq!(pinned.package, Some(std::fs::canonicalize(&version_dir).unwrap()), "its version's folder alone is read");
        let out = ran(&runner, built_in(&["--action", "validate"])).await;
        assert!(out.stdout.contains(&format!("args=-jar {} --action validate", real.display())), "{}", out.stdout);
        assert_eq!(runner.answer(probe(&built_in(&[]))).await, IntegrationResult::Probed { found: true, ok: true, reason: None });

        // Never a path in its install, nor a JAR outside an install's own
        // folder, nor anything but a regular `.jar` file.
        assert!(refusal(&runner, pinned_run("java", &["-jar", "./lib/tool.jar"], None, &[])).await.contains("bare file name"));
        let link = |alias: &str, target: &Path| std::os::unix::fs::symlink(target, runner.bin().join(alias)).unwrap();
        link("outside.jar", &outside);
        let installs = runner.data.join(DIR).join(INSTALLS);
        std::fs::write(installs.join("loose.jar"), b"PK\x03\x04").unwrap();
        link("loose.jar", &installs.join("loose.jar"));
        std::fs::create_dir_all(version_dir.join("folder.jar")).unwrap();
        link("folder.jar", &version_dir.join("folder.jar"));
        std::fs::write(version_dir.join("tool.bin"), b"PK\x03\x04").unwrap();
        link("renamed.jar", &version_dir.join("tool.bin"));
        // Review 1 M6: the rule is the file's name, never the whole path's.
        std::fs::write(version_dir.join(".jar"), b"PK\x03\x04").unwrap();
        link("dot.jar", &version_dir.join(".jar"));
        let profile = runner.profile_dir("example", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("planted.jar"), b"PK\x03\x04").unwrap();
        link("planted.jar", &profile.join("planted.jar"));
        for (alias, want) in [("outside.jar", "not in Pill's installs"), ("planted.jar", "not in Pill's installs"), ("loose.jar", "not in an install's own folder"), ("folder.jar", "not a regular .jar file"), ("renamed.jar", "not a regular .jar file"), ("dot.jar", "not a regular .jar file")] {
            let pinned_at = format!("./{alias}");
            let run = pinned_run("java", &["-jar", pinned_at.as_str()], None, &[]);
            assert!(refusal(&runner, run.clone()).await.contains(want), "{alias}");
            match runner.answer(probe(&run)).await {
                IntegrationResult::Probed { found: false, ok: false, reason: Some(reason) } => assert!(reason.contains(want), "{alias}: {reason}"),
                other => panic!("{alias}: {other:?}"),
            }
        }
        // A link left to an install that is gone: not installed.
        link("gone.jar", &version_dir.join("gone.jar"));
        assert_eq!(runner.locate(&pinned_run("java", &["-jar", "./gone.jar"], None, &[])).unwrap(), Located::Missing("gone.jar".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 P2-2: a plugin of the person's own is never read where a
    /// probe or a pairing looks for its program (on the order's own task):
    /// its package is read, its JAR checked, only when a run is prepared,
    /// off Tokio, as a pinned `./script` is.
    #[tokio::test]
    async fn a_packages_jar_is_read_only_when_a_run_is_prepared() {
        let dir = scratch("pinned-jar-lazy");
        let runner = interpreter_runner(&dir);
        fake_interpreter(&dir.join("tools"), "java");
        let gone = dir.join("no-such-package");
        let run = pinned_run("java", &["-jar", "./tool.jar"], Some(&gone), &[]);
        assert!(matches!(runner.locate(&run).unwrap(), Located::Found(_)), "the package is never read to find the program");
        assert_eq!(runner.answer(IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() }).await, IntegrationResult::Probed { found: true, ok: true, reason: None });
        // Its run checks it, and refuses it.
        assert!(refusal(&runner, run).await.contains("package folder cannot be read"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The node's own installs folder that is a link: its JARs never run.
    #[tokio::test]
    async fn a_pinned_jar_is_never_found_through_a_linked_installs_folder() {
        let dir = scratch("pinned-jar-linked-bin");
        let mut runner = interpreter_runner(&dir);
        fake_interpreter(&dir.join("tools"), "java");
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("tool.jar"), b"PK\x03\x04").unwrap();
        let data = dir.join("data2");
        std::fs::create_dir_all(data.join(DIR)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, data.join(DIR).join(BIN)).unwrap();
        runner.data = data;
        let run = pinned_run("java", &["-jar", "./tool.jar"], None, &[]);
        assert!(runner.locate(&run).unwrap_err().contains("not a folder of its own"));
        assert!(refusal(&runner, run.clone()).await.contains("not a folder of its own"));
        // Review 1 M6: nor through a linked folder of installs, `bin` a
        // real folder linking a JAR in a real install inside it.
        let elsewhere_installs = dir.join("elsewhere-installs");
        let version = elsewhere_installs.join("dev.pill.tool").join("1.0.0");
        std::fs::create_dir_all(&version).unwrap();
        std::fs::write(version.join("tool.jar"), b"PK\x03\x04").unwrap();
        let data = dir.join("data3");
        std::fs::create_dir_all(data.join(DIR).join(BIN)).unwrap();
        std::os::unix::fs::symlink(&elsewhere_installs, data.join(DIR).join(INSTALLS)).unwrap();
        std::os::unix::fs::symlink(data.join(DIR).join(INSTALLS).join("dev.pill.tool").join("1.0.0").join("tool.jar"), data.join(DIR).join(BIN).join("tool.jar")).unwrap();
        runner.data = data;
        assert!(runner.locate(&run).unwrap_err().contains("installs releases in is not a folder of its own"));
        assert!(refusal(&runner, run).await.contains("installs releases in is not a folder of its own"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// E2 M1′ / INT-10 P2-2: with no `java` on the `PATH`, `java` is what
    /// is not installed, for a built-in (its JAR installed or not) and a
    /// plugin of the person's own alike, in a lookup, a probe and a run;
    /// never its JAR. With `java` there, a built-in's missing JAR is said.
    #[tokio::test]
    async fn a_missing_java_is_said_as_java_never_as_its_jar() {
        let dir = scratch("missing-java");
        let mut runner = interpreter_runner(&dir);
        // Only the fakes: never a `java` the machine running the test has.
        runner.path = OsString::from(dir.join("tools").as_os_str());
        let name = "Mustang-CLI-2.27.0.jar";
        let jar = format!("./{name}");
        let built_in = |argv: &[&str]| pinned_run("java", &["-jar", jar.as_str()], None, argv);
        let package = package(&dir, "example", &["lib/tool.jar"]);
        let custom = pinned_run("java", &["-jar", "./lib/tool.jar"], Some(&package), &[]);
        const JAVA: &str = "java is not installed on this machine";
        async fn said_java(runner: &Runner, run: IntegrationRunSpec) {
            assert_eq!(runner.locate(&run).unwrap(), Located::Missing("java".into()));
            let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
            match runner.answer(probe).await {
                IntegrationResult::Probed { found: false, ok: false, reason: Some(reason) } => assert!(reason.contains(JAVA) && !reason.contains(".jar"), "{reason}"),
                other => panic!("no java: {other:?}"),
            }
            let said = refusal(runner, run).await;
            assert!(said.contains(JAVA) && !said.contains(".jar"), "{said}");
        }
        said_java(&runner, built_in(&[])).await;
        said_java(&runner, custom.clone()).await;
        // Its JAR installed, `java` still missing: `java` is said.
        let version_dir = runner.install_dir("dev.pill.mustang", "2.27.0").unwrap();
        runner.private_install_dirs("dev.pill.mustang", &version_dir).unwrap();
        std::fs::write(version_dir.join(name), b"PK\x03\x04 a JAR").unwrap();
        runner.link_install(name, &version_dir.join(name)).unwrap();
        said_java(&runner, built_in(&["--action", "validate"])).await;
        // `java` there: installed; another built-in's JAR missing is said by name.
        fake_interpreter(&dir.join("tools"), "java");
        assert!(matches!(runner.locate(&built_in(&[])).unwrap(), Located::Found(_)));
        assert!(matches!(runner.locate(&custom).unwrap(), Located::Found(_)), "a package is never read to find it");
        let other = pinned_run("java", &["-jar", "./Other-1.0.jar"], None, &[]);
        assert_eq!(runner.locate(&other).unwrap(), Located::Missing("Other-1.0.jar".into()));
        let said = refusal(&runner, other).await;
        assert!(said.contains("Other-1.0.jar is not installed on this machine") && !said.contains(JAVA), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Step 3 n3: a pinned JAR read through its pointer in Pill's installs
    /// (Windows' `pinned_jar`), here on every platform: no installs folder
    /// yet is not installed; a linked installs folder, or anything but a
    /// regular file where the pointer is, is refused; a sound pointer is
    /// its install's JAR.
    #[test]
    fn a_pinned_jar_is_read_through_its_pointer_and_fails_closed() {
        let dir = scratch("pinned-jar-pointer");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let at = runner.bin().join("x.jar");
        assert_eq!(runner.pinned_jar_from_pointer(&at, "x.jar").unwrap(), None, "nothing there");
        // A pointer left with no installs folder at all: not installed.
        std::fs::write(&at, "pill-jar-v1:dev.pill.x/1.0.0/x.jar\n").unwrap();
        assert!(std::fs::symlink_metadata(runner.data.join(DIR).join(INSTALLS)).is_err());
        assert_eq!(runner.pinned_jar_from_pointer(&at, "x.jar").unwrap(), None, "no installs folder");
        // Installed: its version's folder and the JAR by its real path.
        let version_dir = runner.install_dir("dev.pill.x", "1.0.0").unwrap();
        runner.private_install_dirs("dev.pill.x", &version_dir).unwrap();
        std::fs::write(version_dir.join("x.jar"), b"PK\x03\x04 the JAR").unwrap();
        let pointer = format_jar_pointer(&runner.data.join(DIR).join(INSTALLS), &version_dir.join("x.jar")).unwrap();
        std::fs::write(&at, &pointer).unwrap();
        let real_version = std::fs::canonicalize(&version_dir).unwrap();
        assert_eq!(runner.pinned_jar_from_pointer(&at, "x.jar").unwrap(), Some((real_version.clone(), real_version.join("x.jar"))));
        // Anything but a regular file where the pointer is.
        std::fs::create_dir_all(runner.bin().join("folder.jar")).unwrap();
        assert!(runner.pinned_jar_from_pointer(&runner.bin().join("folder.jar"), "folder.jar").unwrap_err().contains("not a regular .jar file"));
        std::os::unix::fs::symlink(&at, runner.bin().join("linked.jar")).unwrap();
        assert!(runner.pinned_jar_from_pointer(&runner.bin().join("linked.jar"), "linked.jar").unwrap_err().contains("not a regular .jar file"));
        // An installs folder that is a link: refused, never followed.
        let mut linked = runner.clone();
        linked.data = dir.join("data-linked");
        std::fs::create_dir_all(linked.bin()).unwrap();
        std::os::unix::fs::symlink(runner.data.join(DIR).join(INSTALLS), linked.data.join(DIR).join(INSTALLS)).unwrap();
        std::fs::write(linked.bin().join("x.jar"), &pointer).unwrap();
        assert!(linked.pinned_jar_from_pointer(&linked.bin().join("x.jar"), "x.jar").unwrap_err().contains("installs releases in is not a folder of its own"));
        // A file where the installs folder should be: refused too.
        std::fs::remove_file(linked.data.join(DIR).join(INSTALLS)).unwrap();
        std::fs::write(linked.data.join(DIR).join(INSTALLS), b"not a folder").unwrap();
        assert!(linked.pinned_jar_from_pointer(&linked.bin().join("x.jar"), "x.jar").unwrap_err().contains("installs releases in is not a folder of its own"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// E2 N3 / INT-10 P2-1: where no link can be made (Windows), Pill's
    /// install points at a built-in's JAR in a file of its own; the pointer
    /// is made, read and followed on every platform as it is there, and
    /// held to one install's version folder, fail closed.
    #[test]
    fn a_jar_pointer_names_one_installs_jar_and_nothing_else() {
        let dir = scratch("jar-pointer");
        let installs_at = dir.join("installs");
        let version = installs_at.join("dev.pill.x").join("1.0.0");
        let other_version = installs_at.join("dev.pill.x").join("2.0.0");
        std::fs::create_dir_all(version.join("lib")).unwrap();
        std::fs::create_dir_all(&other_version).unwrap();
        std::fs::write(version.join("x.jar"), b"PK\x03\x04 the JAR").unwrap();
        std::fs::write(version.join("lib/y.jar"), b"PK\x03\x04 an archived JAR").unwrap();
        std::fs::write(other_version.join("x.jar"), b"PK\x03\x04 another version").unwrap();
        let installs = std::fs::canonicalize(&installs_at).unwrap();
        let real_version = installs.join("dev.pill.x").join("1.0.0");
        let follow = |text: &str| resolve_jar_pointer(&installs, "x.jar", text);

        // A bare JAR, and one deep in its archive: its version's folder.
        let bare = format_jar_pointer(&installs_at, &version.join("x.jar")).unwrap();
        assert_eq!(bare, "pill-jar-v1:dev.pill.x/1.0.0/x.jar\n");
        assert_eq!(follow(&bare).unwrap(), Some((real_version.clone(), real_version.join("x.jar"))));
        let archived = format_jar_pointer(&installs_at, &version.join("lib/y.jar")).unwrap();
        assert_eq!(archived, "pill-jar-v1:dev.pill.x/1.0.0/lib/y.jar\n");
        assert_eq!(follow(&archived).unwrap(), Some((real_version.clone(), real_version.join("lib/y.jar"))));
        assert_eq!(follow("pill-jar-v1:dev.pill.x/1.0.0/x.jar\r\n").unwrap().map(|(_, jar)| jar), Some(real_version.join("x.jar")), "a CRLF line");
        assert_eq!(follow("pill-jar-v1:dev.pill.x/1.0.0/x.jar").unwrap().map(|(_, jar)| jar), Some(real_version.join("x.jar")), "no line break");

        // Written to a file and read back; a file that is gone is none.
        let at = dir.join("x.jar");
        std::fs::write(&at, &bare).unwrap();
        assert_eq!(read_jar_pointer_file(&at, "x.jar").unwrap().as_deref(), Some(bare.as_str()));
        assert_eq!(read_jar_pointer_file(&dir.join("gone.jar"), "gone.jar").unwrap(), None);
        // A JAR's own bytes there (a copy, never a pointer): refused.
        std::fs::write(&at, b"PK\x03\x04\x14\x00\x08\x00\xff\xfe\x80 a raw zip").unwrap();
        assert!(read_jar_pointer_file(&at, "x.jar").unwrap_err().contains("not in Pill's installs"));
        std::fs::write(&at, "pill-jar-v1:".to_owned() + &"a/".repeat(600) + "x.jar\n").unwrap();
        assert!(read_jar_pointer_file(&at, "x.jar").unwrap_err().contains("not in Pill's installs"), "bigger than any pointer");
        assert!(read_jar_pointer_file(&dir, "x.jar").unwrap_err().contains("not a regular .jar file"), "a folder");
        assert!(follow("PK\u{3}\u{4} text with no prefix").unwrap_err().contains("not in Pill's installs"));

        // Gone: not installed, as a dangling link is.
        assert_eq!(follow("pill-jar-v1:dev.pill.x/1.0.0/gone.jar\n").unwrap(), None);
        assert_eq!(follow("pill-jar-v1:dev.pill.gone/1.0.0/x.jar\n").unwrap(), None);

        // Never a path out of a version's folder, nor one not plain.
        for bad in [
            "",
            "pill-jar-v2:dev.pill.x/1.0.0/x.jar\n",
            "pill-jar-v1:\n",
            "pill-jar-v1:../dev.pill.x/1.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x/../dev.pill.x/1.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x/1.0.0/../2.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x/./1.0.0/x.jar\n",
            "pill-jar-v1:/etc/dev.pill.x/1.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x//1.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x\\1.0.0\\x.jar\n",
            "pill-jar-v1:C:/dev.pill.x/1.0.0/x.jar\n",
            "pill-jar-v1:dev.pill.x/1.0.0/x.jar\n\n",
            "pill-jar-v1:dev.pill.x/1.0.0/x.jar\u{0}\n",
            " pill-jar-v1:dev.pill.x/1.0.0/x.jar\n",
        ] {
            assert!(follow(bad).unwrap_err().contains("not in Pill's installs"), "{bad:?}");
        }
        for short in ["pill-jar-v1:x.jar\n", "pill-jar-v1:dev.pill.x/x.jar\n"] {
            assert!(follow(short).unwrap_err().contains("not in an install's own folder"), "{short:?}");
        }

        // A link inside Pill's installs never leads out of the version's
        // folder: out of the installs, nor to another version.
        let outside = dir.join("outside.jar");
        std::fs::write(&outside, b"PK\x03\x04").unwrap();
        std::os::unix::fs::symlink(&outside, version.join("escape.jar")).unwrap();
        std::os::unix::fs::symlink(other_version.join("x.jar"), version.join("across.jar")).unwrap();
        std::os::unix::fs::symlink(&other_version, version.join("linked")).unwrap();
        for escape in ["escape.jar", "across.jar", "linked/x.jar"] {
            assert!(follow(&format!("pill-jar-v1:dev.pill.x/1.0.0/{escape}\n")).unwrap_err().contains("not in Pill's installs"), "{escape}");
        }

        // Only a regular `.jar` file, by its own name.
        std::fs::create_dir_all(version.join("folder.jar")).unwrap();
        std::fs::write(version.join("tool.bin"), b"PK\x03\x04").unwrap();
        std::fs::write(version.join(".jar"), b"PK\x03\x04").unwrap();
        std::os::unix::fs::symlink(version.join("tool.bin"), version.join("renamed.jar")).unwrap();
        for wrong in ["folder.jar", "tool.bin", ".jar", "renamed.jar"] {
            assert!(follow(&format!("pill-jar-v1:dev.pill.x/1.0.0/{wrong}\n")).unwrap_err().contains("not a regular .jar file"), "{wrong}");
        }

        // Made only for a regular `.jar` file in one install's version
        // folder, of a real installs folder.
        std::fs::write(installs_at.join("loose.jar"), b"PK\x03\x04").unwrap();
        std::fs::write(installs_at.join("dev.pill.x").join("loose.jar"), b"PK\x03\x04").unwrap();
        assert!(format_jar_pointer(&installs_at, &outside).unwrap_err().contains("not in Pill's installs"));
        assert!(format_jar_pointer(&installs_at, &version.join("escape.jar")).unwrap_err().contains("not in Pill's installs"), "by its real path");
        assert!(format_jar_pointer(&installs_at, &installs_at.join("loose.jar")).unwrap_err().contains("not in an install's own folder"));
        assert!(format_jar_pointer(&installs_at, &installs_at.join("dev.pill.x").join("loose.jar")).unwrap_err().contains("not in an install's own folder"));
        assert!(format_jar_pointer(&installs_at, &version.join("tool.bin")).unwrap_err().contains("not a regular .jar file"));
        assert!(format_jar_pointer(&installs_at, &version.join("folder.jar")).unwrap_err().contains("not a regular .jar file"));
        assert!(format_jar_pointer(&installs_at, &version.join("gone.jar")).unwrap_err().contains("cannot be read"));
        let weird = installs_at.join("dev.pill.x").join("1:0");
        std::fs::create_dir_all(&weird).unwrap();
        std::fs::write(weird.join("x.jar"), b"PK\x03\x04").unwrap();
        assert!(format_jar_pointer(&installs_at, &weird.join("x.jar")).unwrap_err().contains("not plain"));
        let linked_installs = dir.join("linked-installs");
        std::os::unix::fs::symlink(&installs_at, &linked_installs).unwrap();
        assert!(format_jar_pointer(&linked_installs, &version.join("x.jar")).unwrap_err().contains("not a folder of its own"));
        assert!(format_jar_pointer(&dir.join("no-installs"), &version.join("x.jar")).unwrap_err().contains("cannot be read"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The file an interpreter's name leads to is what is checked: another
    /// interpreter (`deno` that is `node`) or a shell (`node` that is `sh`)
    /// is refused, as a plain program that is `bash` is; shells and
    /// launchers stay refused whatever they pin.
    #[tokio::test]
    async fn an_interpreter_behind_a_link_to_another_or_a_shell_is_refused() {
        let dir = scratch("pinned-links");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let package = package(&dir, "example", &["server.js", "foo"]);
        let tools = dir.join("tools");
        let node = fake_interpreter(&tools.join("real"), "node");
        std::fs::create_dir_all(&tools).unwrap();
        std::os::unix::fs::symlink(&node, tools.join("deno")).unwrap();
        let bash = which("bash");
        std::os::unix::fs::symlink(&bash, tools.join("python3")).unwrap();
        std::os::unix::fs::symlink(&bash, tools.join("custom-bin")).unwrap();
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));

        let said = refusal(&runner, pinned_run("deno", &["./server.js"], Some(&package), &[])).await;
        assert!(said.contains("another interpreter than the manifest names"), "{said}");
        let said = refusal(&runner, pinned_run("python3", &["./server.js"], Some(&package), &[])).await;
        assert!(said.contains("runs other programs or code"), "{said}");
        let said = runner.find("custom-bin").unwrap_err();
        assert!(said.contains("runs other programs or code"), "{said}");
        for shell in ["sh", "bash", "env", "npx", "script.sh", "uvx", "tsx"] {
            let said = refusal(&runner, pinned_run(shell, &["./foo"], Some(&package), &[])).await;
            assert!(said.contains("runs other programs or code"), "{shell}: {said}");
            assert!(runner.find_interpreter(shell, &["./foo".into()]).is_err(), "{shell}");
        }
        // Never a plain program, whatever it pins.
        for name in ["node", "python3", "julia", "ruby"] {
            assert!(runner.find(name).unwrap_err().contains("runs other programs or code"), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn which(name: &str) -> PathBuf {
        ["/bin", "/usr/bin"].iter().map(|dir| Path::new(dir).join(name)).find(|path| path.exists()).unwrap_or_else(|| panic!("no {name}"))
    }

    /// An interpreter is only ever looked for, and only pinned: a pinned
    /// `node ./server.js` is found on the `PATH`; an unpinned `node`, a
    /// shell, or an install that would put one in the node's own folder,
    /// never.
    #[tokio::test]
    async fn a_pinned_interpreters_path_check_finds_it_and_nothing_else_is_installed() {
        let dir = scratch("pinned-install");
        let runner = interpreter_runner(&dir);
        let look = |program: &str, fixed: &[&str]| InstallOrder {
            integration_id: "example".into(),
            plugin_id: "com.example.tool".into(),
            program: Some(program.into()),
            step: InstallStep::PathCheck { program: None, expected_version: None, fixed_args: fixed.iter().map(|w| (*w).to_owned()).collect() },
            ..InstallOrder::default()
        };
        assert!(matches!(runner.answer(IntegrationOp::Install { install: look("node", &["./server.js"]) }).await, IntegrationResult::Installed { installed: true, .. }));
        assert!(matches!(runner.answer(IntegrationOp::Install { install: look("python3", &["-m", "my_mod"]) }).await, IntegrationResult::Installed { installed: true, .. }));
        for (program, fixed) in [("node", &[][..]), ("python3", &["-m", "pdb"][..]), ("bash", &["./x"][..]), ("npx", &["./x"][..])] {
            match runner.answer(IntegrationOp::Install { install: look(program, fixed) }).await {
                IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("runs other programs or code"), "{program}: {reason}"),
                other => panic!("{program} {fixed:?}: {other:?}"),
            }
        }
        let install = InstallOrder {
            integration_id: "example".into(),
            plugin_id: "com.example.tool".into(),
            program: Some("node".into()),
            version: Some("1.0.0".into()),
            step: InstallStep::Command { argv: vec!["npm".into(), "install".into()], env: BTreeMap::new(), expected_version: "1.0.0".into(), uv_package: None, npm_package: None, bin_dir: None, files: BTreeMap::new() },
            os_support: Vec::new(),
        };
        match runner.answer(IntegrationOp::Install { install }).await {
            IntegrationResult::Installed { installed: false, reason: Some(reason), .. } => assert!(reason.contains("never installed"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Held as a call from elsewhere, a pinned script's package is read,
    /// never written: in the sandbox's read roots, apart from every folder
    /// its run writes.
    #[test]
    fn a_proxied_pinned_runs_package_is_read_only_in_its_sandbox() {
        let dir = scratch("pinned-confine");
        let runner = interpreter_runner(&dir);
        let package = package(&dir, "example", &["server.js"]);
        let mut run = pinned_run("node", &["./server.js"], Some(&package), &[]);
        run.proxied = true;
        let mcp = runner.prepare_mcp(&run).unwrap();
        let confine = mcp.prepared.confine.as_ref().expect("held in the OS's sandbox");
        assert!(confine.read.contains(&package), "{:?}", confine.read);
        assert!(!confine.write.iter().any(|dir| dir.starts_with(&package) || package.starts_with(dir)), "{:?}", confine.write);
        assert!(!confine.exec_dirs.iter().any(|dir| dir.starts_with(&package) || package.starts_with(dir)), "{:?}", confine.exec_dirs);
        if cfg!(target_os = "macos") {
            assert!(seatbelt_profile(confine).contains(&format!("(subpath \"{}\")", package.display())));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The node's own refused names and the shared lists never drift: each
    /// of `REFUSED` is a shell, a launcher or an interpreter by the shared
    /// rule, or one of the node's own few; every shared name is never a
    /// plain program here, and only an interpreter can be pinned.
    #[test]
    fn the_nodes_refused_names_and_the_shared_lists_never_drift() {
        use pill_proto::integrations_exec::{is_shell, INTERPRETERS, LAUNCHERS, SHELLS};
        for name in REFUSED {
            assert!(is_shell(name) || is_interpreter(name) || REFUSED_NODE_ONLY.contains(name), "{name} is refused by the node alone: list it in REFUSED_NODE_ONLY or the shared lists");
        }
        for name in REFUSED_NODE_ONLY {
            assert!(REFUSED.contains(name) && always_refused(name), "{name}");
        }
        for name in SHELLS.iter().chain(LAUNCHERS) {
            assert!(never_program(name) && always_refused(name) && !interpreter_pinned(name, &["./x".into()]), "{name}");
        }
        for name in INTERPRETERS {
            assert!(never_program(name) && !always_refused(name), "{name}");
            assert!(interpreter_pinned(name, &["./main".into()]), "{name}");
            assert!(!interpreter_pinned(name, &["-e".into(), "1".into()]), "{name}");
        }
    }

    #[test]
    fn a_failed_npm_install_says_npms_own_reason() {
        // Exa on a machine whose `~/.npmrc` held `min-release-age` (#31489).
        let notarget = "npm error code ETARGET\nnpm error notarget No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026.\nnpm error notarget In most cases you or one of your dependencies are requesting\nnpm error notarget a package version that doesn't exist.\nnpm error A complete log of this run can be found in: /Users/dana/.npm/_logs/2026-12-19T10_00_00_000Z-debug-0.log\n";
        assert_eq!(installer_failure_summary("npm", notarget, ""), "the install failed: No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026.");
        let old = "npm WARN deprecated x@1.0.0\nnpm ERR! code E404\nnpm ERR! 404 Not Found - GET https://registry.npmjs.org/ex-missing - Not found\nnpm ERR! 404\nnpm ERR! A complete log of this run can be found in:\n";
        assert_eq!(installer_failure_summary("npm", old, ""), "the install failed: Not Found - GET https://registry.npmjs.org/ex-missing - Not found");
        let network = "npm error code ENOTFOUND\nnpm error syscall getaddrinfo\nnpm error errno ENOTFOUND\nnpm error network request to https://registry.npmjs.org/exa-mcp-server failed, reason: getaddrinfo ENOTFOUND registry.npmjs.org\n";
        assert_eq!(installer_failure_summary("/usr/local/bin/npm", network, ""), "the install failed: request to https://registry.npmjs.org/exa-mcp-server failed, reason: getaddrinfo ENOTFOUND registry.npmjs.org");
        let resolve = "npm error code ERESOLVE\nnpm error ERESOLVE unable to resolve dependency tree\n";
        assert_eq!(installer_failure_summary("npm", resolve, ""), "the install failed: unable to resolve dependency tree");
        // Only boilerplate, or nothing: still a plain failure.
        assert_eq!(installer_failure_summary("npm", "npm error code E1\nnpm error A complete log of this run can be found in: /tmp/x.log\n", ""), "the install failed");
        assert_eq!(installer_failure_summary("npm", "", ""), "the install failed");
        // Something that is not npm's own format, said as it is.
        assert_eq!(installer_failure_summary("npm", "", "sh: node: command not found\n"), "the install failed: sh: node: command not found");
    }

    #[test]
    fn a_failed_uv_cargo_or_brew_install_says_its_error_line() {
        let uv = "  Updating index\nerror: Because there is no version of ex-tool==9.9.9 and you require ex-tool==9.9.9, we can conclude that your requirements are unsatisfiable.\n";
        assert_eq!(installer_failure_summary("uv", uv, ""), "the install failed: Because there is no version of ex-tool==9.9.9 and you require ex-tool==9.9.9, we can conclude that your requirements are unsatisfiable.");
        assert_eq!(installer_failure_summary("cargo", "    Updating crates.io index\nerror: could not find `ex-tool` in registry `crates-io` with version `=9.9.9`\n", ""), "the install failed: could not find `ex-tool` in registry `crates-io` with version `=9.9.9`");
        assert_eq!(installer_failure_summary("brew", "Error: No available formula with the name \"ex-tool\".\n", ""), "the install failed: No available formula with the name \"ex-tool\".");
        // No error line: the first that says anything.
        assert_eq!(installer_failure_summary("uv", "\n  \nsomething broke\n", ""), "the install failed: something broke");
    }

    #[test]
    fn a_failed_uv_install_says_the_cause_under_its_header() {
        // uv 0.5 and later: no `error:` line, a `×` header and its cause.
        let uv = "  × No solution found when resolving tool dependencies:\n  ╰─▶ Because ex-tool==9.9.9 was not found in the package registry and you require ex-tool==9.9.9, we can conclude that your requirements are unsatisfiable.\n";
        assert_eq!(
            installer_failure_summary("uv", uv, ""),
            "the install failed: Because ex-tool==9.9.9 was not found in the package registry and you require ex-tool==9.9.9, we can conclude that your requirements are unsatisfiable."
        );
        assert_eq!(installer_failure_summary("uv", "  × Failed to build `ex-tool==9.9.9`\n", ""), "the install failed: Failed to build `ex-tool==9.9.9`");
        // An `error:` line still comes first.
        assert_eq!(installer_failure_summary("uv", "  × header\n  ╰─▶ cause\nerror: the reason\n", ""), "the install failed: the reason");
    }

    #[test]
    fn a_failed_uv_install_wrapped_with_no_terminal_says_its_whole_cause() {
        // Piped, uv wraps at about 80 columns: the cause's lines under `╰─▶` are joined back.
        let uv = "  × No solution found when resolving tool dependencies:\n  ╰─▶ Because ex-tool==9.9.9 was not found in the package registry and you\n      require ex-tool==9.9.9, we can conclude that your requirements are\n      unsatisfiable.\n\n      hint: Pre-releases are available for `ex-tool`\n";
        assert_eq!(
            installer_failure_summary("uv", uv, ""),
            "the install failed: Because ex-tool==9.9.9 was not found in the package registry and you require ex-tool==9.9.9, we can conclude that your requirements are unsatisfiable."
        );
        // A `help:` line right under it, or a build's own output past a blank line, is not the cause.
        let uv = "  × Failed to build `ex-tool==9.9.9`\n  ├─▶ The build backend returned an error\n  ╰─▶ Call to the build backend failed (exit\n      status: 1)\n\n      [stderr]\n      Traceback (most recent call last):\n  help: `ex-tool` (v9.9.9) was included because ...\n";
        assert_eq!(installer_failure_summary("uv", uv, ""), "the install failed: Call to the build backend failed (exit status: 1)");
        let uv = "  ╰─▶ Because ex-tool was not found\n      help: try another name\n";
        assert_eq!(installer_failure_summary("uv", uv, ""), "the install failed: Because ex-tool was not found");
        // A wrapped `×` header with no cause under it.
        let uv = "  × Failed to fetch `https://pypi.org/simple/ex-tool/` because the\n    network is down\nnext\n";
        assert_eq!(installer_failure_summary("uv", uv, ""), "the install failed: Failed to fetch `https://pypi.org/simple/ex-tool/` because the network is down");
        // miette's own shape: a wrapped header's lines start `│ ` at its indent, and it stops at the cause tree.
        let said = |uv: &str| error_line(uv).unwrap();
        assert_eq!(
            said("  × Failed to download and build `ex-tool @ https://example.com/ex-tool-9.9.9.tar.gz` because\n  │ the network is down\n  │ again\n  ├─▶ Request failed after 3 retries\n"),
            "Failed to download and build `ex-tool @ https://example.com/ex-tool-9.9.9.tar.gz` because the network is down again"
        );
        assert_eq!(said("  × Failed to resolve `ex-tool`\n  ├─▶ Request failed\n  │   after 3 retries\n"), "Failed to resolve `ex-tool`");
        assert_eq!(said("  × Failed to resolve `ex-tool` and\n  │ more\n  │\n  │ unrelated\n"), "Failed to resolve `ex-tool` and more");
        assert_eq!(said("  × Failed to resolve\n  │ help: try again\n"), "Failed to resolve");
        // Under a `╰─▶` cause a `│` line still ends it.
        assert_eq!(said("  ╰─▶ Because ex-tool was not found\n  │ more\n"), "Because ex-tool was not found");
        assert_eq!(said("  ╰─▶ Because ex-tool was\n      │ not found\n"), "Because ex-tool was");
    }

    #[test]
    fn a_failed_npm_install_says_what_follows_its_warnings() {
        assert_eq!(installer_failure_summary("npm", "npm warn deprecated foo@1.0.0\nsh: node: command not found\n", ""), "the install failed: sh: node: command not found");
        assert_eq!(installer_failure_summary("npm", "npm warn deprecated foo@1.0.0\n", "node crashed\n"), "the install failed: node crashed");
    }

    #[test]
    fn a_failed_install_never_says_a_secret() {
        let leaky = "npm error code E401\nnpm error 401 Unable to authenticate, token=npm_abcdefghijklmnopqrstuvwxyz0123456789 is not valid\n";
        let said = installer_failure_summary("npm", leaky, "");
        assert!(said.starts_with("the install failed: Unable to authenticate"), "{said}");
        assert!(!said.contains("npm_abcdefghijklmnopqrstuvwxyz0123456789"), "{said}");
        let url = installer_failure_summary("npm", "npm error network request to https://dana:hunter2@registry.example.com/x failed\n", "");
        assert!(!url.contains("hunter2"), "{url}");
        let uv = installer_failure_summary("uv", "error: Authorization: Bearer ghp_abcdefghijklmnopqrstuvwxyz0123456789 refused\n", "");
        assert!(!uv.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), "{uv}");
        let long = installer_failure_summary("npm", &format!("npm error {}\n", "word ".repeat(200)), "");
        assert!(long.chars().count() <= "the install failed: ".len() + 300, "{}", long.len());
    }

    /// A version's folder of `plugin_id` in `runner`'s installs, holding
    /// `program`, last written `at` seconds past a fixed time.
    fn aged_version(runner: &Runner, plugin_id: &str, version: &str, program: &str, at: u64) -> PathBuf {
        let dir = runner.install_dir(plugin_id, version).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(program);
        crate::test_files::write_executable(&file, format!("#!/bin/sh\necho {program} {version}\n"));
        aged(&dir, at);
        file
    }

    /// `path` last written `at` seconds past a fixed time.
    fn aged(path: &Path, at: u64) {
        std::fs::File::open(path).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + at)).unwrap();
    }

    fn versions(runner: &Runner, plugin_id: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(runner.data.join(DIR).join(INSTALLS).join(plugin_id)).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// N2: a release upgraded v1 → v2 → v3 → v4 keeps the version linked
    /// and the one before it; v1 and v2 are removed as each newer one is
    /// installed. Asked again at v4, nothing more goes.
    #[tokio::test]
    async fn an_upgraded_install_keeps_the_version_linked_and_one_before_it() {
        let dir = scratch("install-gc");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let platform = pill_proto::integrations_exec::current_platform().expect("a platform with releases");
        let order = |version: &str| InstallOrder {
            integration_id: "linear".into(),
            plugin_id: "dev.pill.linear".into(),
            program: Some("linear".into()),
            version: Some(version.into()),
            step: InstallStep::Download {
                assets: BTreeMap::from([(platform.to_owned(), pill_proto::integrations_exec::ReleaseAsset { url: format!("https://127.0.0.1:9/linear-{version}.tar.gz"), sha256: "0".repeat(64), ..Default::default() })]),
                max_download_bytes: None,
                max_unpacked_bytes: None,
            },
            os_support: Vec::new(),
        };
        for (at, version) in ["v1", "v2", "v3", "v4"].into_iter().enumerate() {
            let program = aged_version(&runner, "dev.pill.linear", version, "linear", at as u64 * 10);
            assert_eq!(runner.answer(IntegrationOp::Install { install: order(version) }).await, IntegrationResult::Installed { installed: true, version: Some(version.into()), reason: None });
            assert_eq!(std::fs::read_link(runner.bin().join("linear")).unwrap(), program);
        }
        assert_eq!(versions(&runner, "dev.pill.linear"), ["v3", "v4"]);
        assert_eq!(runner.answer(IntegrationOp::Install { install: order("v4") }).await, IntegrationResult::Installed { installed: true, version: Some("v4".into()), reason: None });
        assert_eq!(versions(&runner, "dev.pill.linear"), ["v3", "v4"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N2: what is not a plain version's folder is never removed: a link
    /// among the versions (never followed: what it names is untouched), a
    /// `.staging-*` or `.download-*`, a file. A version a link in `bin`
    /// names (another program of a shared folder) is kept, however old.
    #[test]
    fn old_installs_never_follow_a_link_and_keep_what_bin_links_and_dot_entries() {
        let dir = scratch("install-gc-safe");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let plugin = "dev.pill.shared";
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep-me"), b"owner's").unwrap();
        let root = runner.data.join(DIR).join(INSTALLS).join(plugin);
        aged_version(&runner, plugin, "v1", "tool-a", 10);
        let other = aged_version(&runner, plugin, "v1b", "tool-b", 15);
        aged_version(&runner, plugin, "v2", "tool-a", 20);
        aged_version(&runner, plugin, "v3", "tool-a", 30);
        let active = aged_version(&runner, plugin, "v4", "tool-a", 40);
        std::os::unix::fs::symlink(&outside, root.join("linked-away")).unwrap();
        for dot in [".staging-0123", ".download-4567"] {
            std::fs::create_dir_all(root.join(dot)).unwrap();
            std::fs::write(root.join(dot).join("part"), b"x").unwrap();
            aged(&root.join(dot), 1);
        }
        std::fs::write(root.join("a-file"), b"x").unwrap();
        std::os::unix::fs::symlink(&active, runner.bin().join("tool-a")).unwrap();
        // Another program of the shared folder, still at v1b.
        std::os::unix::fs::symlink(&other, runner.bin().join("tool-b")).unwrap();
        let removed = Runner::gc_old_installs(&runner.data, plugin, "v4");
        assert_eq!(removed, ["v2", "v1"], "only plain, unlinked versions past the one kept, newest first");
        assert_eq!(versions(&runner, plugin), [".download-4567", ".staging-0123", "a-file", "linked-away", "v1b", "v3", "v4"]);
        assert_eq!(std::fs::read(outside.join("keep-me")).unwrap(), b"owner's", "never followed");
        assert!(std::fs::symlink_metadata(root.join("linked-away")).unwrap().file_type().is_symlink());
        assert!(other.exists(), "the version tool-b's link names is kept");

        // A plugin folder that is itself a link: nothing is looked at.
        let away = scratch("install-gc-away");
        for version in ["v1", "v2", "v3"] {
            std::fs::create_dir_all(away.join(version)).unwrap();
        }
        std::os::unix::fs::symlink(&away, runner.data.join(DIR).join(INSTALLS).join("dev.pill.away")).unwrap();
        assert!(Runner::gc_old_installs(&runner.data, "dev.pill.away", "v3").is_empty());
        assert!(away.join("v1").exists());
        let _ = std::fs::remove_dir_all(away);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N2: a version being installed now (its install lock held) is never
    /// removed; let go, the next install's look removes it.
    #[tokio::test]
    async fn an_old_install_being_installed_is_skipped() {
        let dir = scratch("install-gc-lock");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let plugin = "dev.pill.locked";
        for (at, version) in ["v1", "v2", "v3", "v4"].into_iter().enumerate() {
            aged_version(&runner, plugin, version, "tool", at as u64 * 10);
        }
        let held = runner.install_lock(plugin, "v1").try_lock_owned().unwrap();
        assert_eq!(Runner::gc_old_installs(&runner.data, plugin, "v4"), ["v2"], "v1 is being installed: skipped");
        assert_eq!(versions(&runner, plugin), ["v1", "v3", "v4"]);
        drop(held);
        runner.gc_installs(plugin, "v4").await;
        assert_eq!(versions(&runner, plugin), ["v3", "v4"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// N2 (Minor 2): a `.gc-*` folder an earlier removal left behind is
    /// removed at the next look, never one that is a link (what it names is
    /// untouched); a version removed goes through one and leaves none.
    #[test]
    fn what_an_earlier_removal_left_is_removed_and_never_through_a_link() {
        let dir = scratch("install-gc-left");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let plugin = "dev.pill.left";
        let root = runner.data.join(DIR).join(INSTALLS).join(plugin);
        for (at, version) in ["v2", "v3"].into_iter().enumerate() {
            aged_version(&runner, plugin, version, "tool", at as u64 * 10);
        }
        let left = root.join(".gc-v1-0123456789abcdef");
        std::fs::create_dir_all(left.join("nested")).unwrap();
        std::fs::write(left.join("nested").join("file"), b"x").unwrap();
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep-me"), b"owner's").unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".gc-linked")).unwrap();
        assert!(Runner::gc_old_installs(&runner.data, plugin, "v3").is_empty(), "v2 is the one kept before v3");
        assert_eq!(versions(&runner, plugin), [".gc-linked", "v2", "v3"], "the plain one left behind is gone");
        assert_eq!(std::fs::read(outside.join("keep-me")).unwrap(), b"owner's", "never followed");
        aged_version(&runner, plugin, "v4", "tool", 40);
        assert_eq!(Runner::gc_old_installs(&runner.data, plugin, "v4"), ["v2"]);
        assert_eq!(versions(&runner, plugin), [".gc-linked", "v3", "v4"], "moved aside and removed: nothing left");
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------------------- gh's token from hosts.yml

    const GH_ACTIVE: &str = "gho_ActiveUserToken0123456789abcdefABCDEF";
    const GH_OTHER: &str = "gho_OtherUserToken0123456789abcdefABCDEFG";
    const GH_LEGACY: &str = "gho_LegacyHostToken0123456789abcdefABCDEF";
    /// A fake `gh`: what it was given as `GH_TOKEN` (scrubbed), how long
    /// it is, and whether it was set at all; it fails without one, so a
    /// check passes only when the token reached it.
    const GH_SCRIPT: &str = "#!/bin/sh\nif [ -n \"$GH_TOKEN\" ]; then echo \"token=$GH_TOKEN len=${#GH_TOKEN}\"; else echo \"token unset\"; exit 3; fi\n";

    /// A GitHub run whose config folder is the profile's, as the manifest's
    /// `profiles.config_dir_env` makes it, with `hosts` (if any) written as
    /// the profile's `hosts.yml`.
    fn gh_run(runner: &Runner, hosts: Option<&str>) -> (IntegrationRunSpec, PathBuf) {
        let mut run = spec("gh", &["api", "user"]);
        run.integration_id = "github".into();
        run.profile_env = [("GH_CONFIG_DIR".to_owned(), pill_proto::integrations_exec::PROFILE_DIR.to_owned())].into();
        let profile = runner.profile_dir("github", "work").unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let file = profile.join("hosts.yml");
        if let Some(hosts) = hosts {
            std::fs::write(&file, hosts).unwrap();
        }
        (run, file)
    }

    fn gh_hosts(user: &str) -> String {
        format!("github.com:\n    users:\n        octocat:\n            oauth_token: {GH_ACTIVE}\n        hubot:\n            oauth_token: {GH_OTHER}\n    git_protocol: https\n    oauth_token: {GH_LEGACY}\n    user: {user}\nghe.example.com:\n    oauth_token: ghe_EnterpriseToken0123456789\n    user: octocat\n")
    }

    fn prepared_token(runner: &Runner, run: &IntegrationRunSpec, require_secrets: bool) -> Option<String> {
        let prepared = runner.prepare(run, &run.argv, false, require_secrets).unwrap();
        let token = prepared.env.get("GH_TOKEN").cloned();
        if let Some(token) = &token {
            assert!(prepared.secrets.contains(token), "a token handed in is scrubbed");
        }
        token
    }

    /// `#45188`: gh on macOS reads the login Keychain ahead of the
    /// profile's `hosts.yml`, so the profile's own `github.com` token is
    /// handed to it as `GH_TOKEN` on an agent's call, a check and a host's
    /// probe: the active user's first, scrubbed from what comes back and
    /// refused in an argument.
    #[tokio::test]
    async fn gh_gets_its_profiles_own_token_from_hosts_yml_on_every_run_that_uses_it() {
        let dir = scratch("gh-token");
        let runner = runner(&dir, "gh", GH_SCRIPT);
        let (run, _) = gh_run(&runner, Some(&gh_hosts("octocat")));
        assert_eq!(prepared_token(&runner, &run, true).as_deref(), Some(GH_ACTIVE));
        // Scrubbed from what comes back, and set at its full length.
        let out = ran(&runner, run.clone()).await;
        assert!(!out.stdout.contains(GH_ACTIVE) && out.stdout.contains(&format!("len={}", GH_ACTIVE.len())), "{}", out.stdout);
        // A check of the sign-in (`auth.test_args`) uses it too.
        match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Probe, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Ran(out) => assert!(out.stdout.contains(&format!("len={}", GH_ACTIVE.len())) && !out.stdout.contains(GH_ACTIVE), "{}", out.stdout),
            other => panic!("{other:?}"),
        }
        let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        assert!(matches!(runner.answer(probe).await, IntegrationResult::Probed { found: true, ok: true, reason: None }));
        // An argument holding it is refused before anything runs.
        let mut leaking = run.clone();
        leaking.argv = vec!["api".into(), "user".into(), "-H".into(), format!("Authorization: token {GH_ACTIVE}")];
        assert!(refusal(&runner, leaking).await.contains("holds one of the profile's secrets"));
        // The other user's, when it is the active one.
        let (run, _) = gh_run(&runner, Some(&gh_hosts("hubot")));
        assert_eq!(prepared_token(&runner, &run, true).as_deref(), Some(GH_OTHER));
        // An active user with no token of its own: the host's.
        let (run, _) = gh_run(&runner, Some(&gh_hosts("nobody")));
        assert_eq!(prepared_token(&runner, &run, true).as_deref(), Some(GH_LEGACY));
        // An older file with the host's token alone (quoted, commented).
        let (run, _) = gh_run(&runner, Some(&format!("# gh's hosts\ngithub.com:\n  oauth_token: \"{GH_LEGACY}\" \n  user: 'octocat'\n  git_protocol: https # kept\n")));
        assert_eq!(prepared_token(&runner, &run, true).as_deref(), Some(GH_LEGACY));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sign-in or sign-out (gh refuses `auth login` with `GH_TOKEN` set),
    /// a profile with no file or no token in it, a token the profile keeps
    /// itself, a config folder outside the profile's, an Enterprise host's
    /// token and another program: no `GH_TOKEN` handed in.
    #[tokio::test]
    async fn gh_gets_no_token_from_hosts_yml_on_a_sign_in_or_where_there_is_none() {
        let dir = scratch("gh-token-none");
        let runner = runner(&dir, "gh", GH_SCRIPT);
        let (run, file) = gh_run(&runner, Some(&gh_hosts("octocat")));
        assert_eq!(prepared_token(&runner, &run, false), None, "a sign-in or sign-out");
        for step in [OwnerStep::Login, OwnerStep::Logout] {
            match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step, timeout_ms: 5_000, code: None }).await {
                IntegrationResult::Ran(out) => assert_eq!(out.stdout.trim(), "token unset", "{step:?}"),
                other => panic!("{other:?}"),
            }
        }
        // None there: a profile signed in to the Keychain alone, or new.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(prepared_token(&runner, &run, true), None);
        assert_eq!(ran(&runner, run.clone()).await.stdout.trim(), "token unset");
        // The fake gh fails with none: the probe that passed above passed
        // on the token alone.
        let probe = IntegrationOp::Probe { run: run.clone(), timeout_ms: 5_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: Default::default() };
        assert!(matches!(runner.answer(probe).await, IntegrationResult::Probed { found: true, ok: false, .. }));
        // A file with no token (a Keychain sign-in, its user left `{}`), an
        // Enterprise host's alone, or one gh never writes.
        for text in ["github.com:\n    users:\n        octocat: {}\n    user: octocat\n", "github.com:\n    git_protocol: https\n    user: octocat\n", "ghe.example.com:\n    oauth_token: ghe_EnterpriseToken0123456789\n", "github.com: {oauth_token: gho_Flow0123456789}\n", "github.com:\n\toauth_token: gho_Tabbed0123456789\n", "github.com:\n    oauth_token: |\n        gho_Block0123456789\n", "github.com:\n    oauth_token: null\n", ""] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(prepared_token(&runner, &run, true), None, "{text:?}");
        }
        // A token the profile keeps itself is never overridden.
        std::fs::write(&file, gh_hosts("octocat")).unwrap();
        for name in ["GH_TOKEN", "GITHUB_TOKEN"] {
            let mut keeps = run.clone();
            keeps.secret_envs = vec![name.into()];
            runner.write_secrets(&runner.secrets_file("github", "work").unwrap(), &BTreeMap::from([(name.to_owned(), "ghp_KeptByTheProfile0123456789".to_owned())])).unwrap();
            let prepared = runner.prepare(&keeps, &keeps.argv, false, true).unwrap();
            assert_eq!(prepared.env.get(name).map(String::as_str), Some("ghp_KeptByTheProfile0123456789"));
            assert!(name == "GH_TOKEN" || !prepared.env.contains_key("GH_TOKEN"), "{name}");
            // An empty one is none: the file's token is handed in.
            runner.write_secrets(&runner.secrets_file("github", "work").unwrap(), &BTreeMap::from([(name.to_owned(), String::new())])).unwrap();
            assert_eq!(prepared_token(&runner, &keeps, true).as_deref(), Some(GH_ACTIVE), "an empty {name}");
            std::fs::remove_file(runner.secrets_file("github", "work").unwrap()).unwrap();
        }
        // A config folder that is not the profile's own folder itself is
        // never read: a folder below it that links to another profile's,
        // one elsewhere, or one climbing out.
        let other_profile = runner.profile_dir("github", "other").unwrap();
        std::fs::create_dir_all(&other_profile).unwrap();
        std::fs::write(other_profile.join("hosts.yml"), gh_hosts("hubot")).unwrap();
        let profile = runner.profile_dir("github", "work").unwrap();
        std::os::unix::fs::symlink("../other", profile.join("tokens")).unwrap();
        let mut linked = run.clone();
        linked.profile_env = [("GH_CONFIG_DIR".to_owned(), format!("{}/tokens", pill_proto::integrations_exec::PROFILE_DIR))].into();
        assert_eq!(prepared_token(&runner, &linked, true), None, "a link below the profile's folder");
        let elsewhere = scratch("gh-elsewhere");
        std::fs::write(elsewhere.join("hosts.yml"), gh_hosts("octocat")).unwrap();
        let mut outside = run.clone();
        outside.profile_env = [("GH_CONFIG_DIR".to_owned(), elsewhere.to_string_lossy().into_owned())].into();
        assert_eq!(prepared_token(&runner, &outside, true), None);
        let mut dotted = run.clone();
        dotted.profile_env = [("GH_CONFIG_DIR".to_owned(), format!("{}/../../../../../{}", pill_proto::integrations_exec::PROFILE_DIR, elsewhere.display()))].into();
        assert_eq!(prepared_token(&runner, &dotted, true), None);
        // Another program with the same folder is left as it was.
        let other = runner_with_program(&runner, "not-gh", GH_SCRIPT);
        let mut not_gh = run.clone();
        not_gh.program = other;
        assert_eq!(prepared_token(&runner, &not_gh, true), None);
        let _ = std::fs::remove_dir_all(elsewhere);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The profile's `hosts.yml` as a link, a hard link, a folder or a
    /// special file refuses the run, never followed, a sign-in's and a
    /// sign-out's too (gh writes the file then); one too large or not
    /// UTF-8 refuses a run that reads it.
    #[tokio::test]
    async fn gh_refuses_a_hosts_yml_that_is_not_the_profiles_own_plain_file() {
        let dir = scratch("gh-token-linked");
        let runner = runner(&dir, "gh", GH_SCRIPT);
        let (run, file) = gh_run(&runner, None);
        let outside = dir.join("outside-hosts.yml");
        std::fs::write(&outside, gh_hosts("octocat")).unwrap();
        std::os::unix::fs::symlink(&outside, &file).unwrap();
        let reason = refusal(&runner, run.clone()).await;
        assert!(reason.contains("hosts file is a link"), "{reason}");
        std::fs::remove_file(&file).unwrap();
        std::fs::hard_link(&outside, &file).unwrap();
        let reason = refusal(&runner, run.clone()).await;
        assert!(reason.contains("hosts file has more than one hard link"), "{reason}");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("hosts file is a folder"));
        std::fs::remove_dir(&file).unwrap();
        let fifo = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path, a mode.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(refusal(&runner, run.clone()).await.contains("hosts file is not a plain file"));
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, format!("{}# {}\n", gh_hosts("octocat"), "x".repeat(GH_HOSTS_MOST as usize))).unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("hosts file is larger than"));
        std::fs::write(&file, b"github.com:\n    user: \xff\n").unwrap();
        assert!(refusal(&runner, run.clone()).await.contains("hosts file is not UTF-8"));
        // A sign-in or sign-out never reads it (its size and text are gh's
        // to write over), but never runs through a link or a hard link.
        assert_eq!(prepared_token(&runner, &run, false), None);
        std::fs::remove_file(&file).unwrap();
        for linked in [true, false] {
            if linked {
                std::os::unix::fs::symlink(&outside, &file).unwrap();
            } else {
                std::fs::hard_link(&outside, &file).unwrap();
            }
            let Err(why) = runner.prepare(&run, &run.argv, true, false) else { panic!("not refused") };
            assert!(why.contains("hosts file is a link") || why.contains("hosts file has more than one hard link"), "{why}");
            for step in [OwnerStep::Login, OwnerStep::Logout] {
                match runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step, timeout_ms: 5_000, code: None }).await {
                    IntegrationResult::Refused { reason } => assert!(reason.contains("hosts file"), "{step:?}: {reason}"),
                    other => panic!("{step:?}: {other:?}"),
                }
            }
            std::fs::remove_file(&file).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), gh_hosts("octocat"), "never written through");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Another program installed beside `gh` in the runner's own installs:
    /// its bare name.
    fn runner_with_program(runner: &Runner, program: &str, script: &str) -> String {
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        program.to_owned()
    }

    #[test]
    fn gh_hosts_token_reads_only_what_gh_writes() {
        // gh 2.40+'s own layout, two-space indents, a document start.
        assert_eq!(gh_hosts_token(&gh_hosts("octocat")).as_deref(), Some(GH_ACTIVE));
        assert_eq!(gh_hosts_token(&format!("---\ngithub.com:\n  user: octocat\n  users:\n    octocat:\n      oauth_token: {GH_ACTIVE}\n")).as_deref(), Some(GH_ACTIVE));
        // A user's token under another host is never `github.com`'s.
        assert_eq!(gh_hosts_token(&format!("ghe.example.com:\n    users:\n        octocat:\n            oauth_token: {GH_ACTIVE}\n    user: octocat\ngithub.com:\n    user: octocat\n")), None);
        // Nor one nested anywhere else.
        assert_eq!(gh_hosts_token(&format!("other:\n    github.com:\n        oauth_token: {GH_ACTIVE}\n")), None);
        // A token too short to scrub, or with anything but a word in it.
        assert_eq!(gh_hosts_token("github.com:\n    oauth_token: abc\n"), None);
        assert_eq!(gh_hosts_token("github.com:\n    oauth_token: gho_abc$(id)xyz\n"), None);
        assert_eq!(gh_hosts_token("github.com:\n    oauth_token: \"gho_abc\\nxyz123\"\n"), None);
        assert_eq!(gh_hosts_token("github.com:\n    - oauth_token: gho_List0123456789\n"), None);
        assert_eq!(gh_hosts_token("\"github.com\":\n    'oauth_token': 'gho_Quoted0123456789'\n").as_deref(), Some("gho_Quoted0123456789"));
        // Another user left as an empty mapping (`{}`, its token moved to
        // the Keychain) is skipped, never the whole file.
        assert_eq!(gh_hosts_token(&format!("github.com:\n    users:\n        hubot: {{}}\n        octocat:\n            oauth_token: {GH_ACTIVE}\n        monalisa: {{}} # gone\n    user: octocat\n")).as_deref(), Some(GH_ACTIVE));
        assert_eq!(gh_hosts_token(&format!("github.com:\n    users:\n        octocat: {{}}\n    oauth_token: {GH_LEGACY}\n    user: octocat\n")).as_deref(), Some(GH_LEGACY));
    }

    // ------------------------------------------- a forge profile's Git token

    fn git_token(result: IntegrationResult) -> String {
        match result {
            IntegrationResult::GitToken { token } => {
                assert!(!format!("{token:?}").contains(token.expose()), "a token never prints itself");
                token.expose().to_owned()
            }
            other => panic!("{other:?}"),
        }
    }

    fn token_op(integration: &str, host: Option<&str>) -> IntegrationOp {
        IntegrationOp::ProfileGitToken { integration_id: integration.into(), profile: "work".into(), host: host.map(str::to_owned) }
    }

    #[tokio::test]
    async fn a_forge_profiles_kept_token_is_handed_over_and_never_printed() {
        let dir = scratch("git-token-kept");
        let runner = runner(&dir, "tea", "#!/bin/sh\nexit 1\n");
        for (integration, name, value) in [("forgejo", "GITEA_TOKEN", "gitea-token-0001"), ("gitlab", "GITLAB_TOKEN", "glpat-kept-0002"), ("github", "GH_TOKEN", "gho_kept0003")] {
            let secrets = SecretMap([(name.to_owned(), value.to_owned())].into());
            assert!(matches!(runner.answer(IntegrationOp::ProfileSecretSet { integration_id: integration.into(), profile: "work".into(), secrets }).await, IntegrationResult::SecretsSaved { .. }));
            assert_eq!(git_token(runner.answer(token_op(integration, None)).await), value, "{integration}");
            let said = format!("{:?}", IntegrationResult::GitToken { token: SecretString::new(value) });
            assert!(!said.contains(value) && said.contains("redacted"), "{said}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn only_a_forge_hands_a_git_token_and_a_host_is_never_a_flag() {
        let dir = scratch("git-token-refused");
        let runner = runner(&dir, "gh", "#!/bin/sh\necho gho_never\n");
        for integration in ["aws", "example", "git", "slack"] {
            assert!(matches!(runner.answer(token_op(integration, None)).await, IntegrationResult::Refused { .. }), "{integration}");
        }
        for host in ["--hostname=evil", "a b", "user@github.com", "github.com/x"] {
            assert!(matches!(runner.answer(token_op("github", Some(host))).await, IntegrationResult::Refused { .. }), "{host}");
        }
        // Forgejo keeps its token or has none: its CLI is never asked.
        match runner.answer(token_op("forgejo", None)).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("no token is kept"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_github_profiles_cli_is_asked_in_its_own_folder_with_no_token_of_the_machines() {
        let dir = scratch("git-token-cli");
        let script = "#!/bin/sh\nif [ -n \"$GH_TOKEN$GITHUB_TOKEN\" ]; then echo leaked; exit 1; fi\ncase \"$GH_CONFIG_DIR\" in */github/work) ;; *) echo \"wrong folder\" >&2; exit 1;; esac\n[ \"$1 $2 $3 $4\" = \"auth token --hostname ghe.example.com\" ] || { echo \"asked $*\" >&2; exit 1; }\necho gho_fromTheProfile42\n";
        let runner = runner(&dir, "gh", script);
        let got = runner.answer(token_op("github", Some("GHE.example.com"))).await;
        assert_eq!(git_token(got), "gho_fromTheProfile42");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_cli_that_gives_no_token_says_why_with_nothing_it_printed() {
        let dir = scratch("git-token-cli-fails");
        let runner = runner(&dir, "glab", "#!/bin/sh\necho glpat-halfPrinted99\necho \"not signed in to gitlab.com glpat-halfPrinted99\" >&2\nexit 1\n");
        match runner.answer(token_op("gitlab", None)).await {
            IntegrationResult::Refused { reason } => {
                assert!(!reason.contains("glpat-halfPrinted99"), "{reason}");
                assert!(reason.contains("gave no token for gitlab.com"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    // ------------------------------ Python's working folder (PYTHONSAFEPATH)

    /// A call from elsewhere starts with `PYTHONSAFEPATH=1` (a `python -m
    /// azure.cli` never imports a `yaml.py` a caller downloads into its
    /// working folder), an interpreter's `-m module` and a non-Python
    /// packaged script too; never a custom plugin's own `python3
    /// ./script.py`, which imports its siblings from its package's folder.
    /// This machine's own calls and an owner's steps run without it (a
    /// local notebook imports the helpers beside it). No manifest or
    /// profile sets or clears it.
    #[tokio::test]
    async fn a_call_from_elsewhere_keeps_its_working_folder_off_pythons_path_but_a_packaged_python_script() {
        let dir = scratch("python-safe-path");
        let runner = runner(&dir, "az", "#!/bin/sh\nprintf 'safe=%s\\n' \"${PYTHONSAFEPATH-unset}\"\n");
        let run = spec("az", &["account", "show"]);
        let argv = run.argv.clone();
        let local = runner.prepare(&run, &argv, false, true).unwrap();
        assert_eq!(local.env.get("PYTHONSAFEPATH"), None, "a call from this machine");
        drop(local);
        let owner = runner.prepare(&run, &argv, true, true).unwrap();
        assert_eq!(owner.env.get("PYTHONSAFEPATH"), None, "an owner's step");
        drop(owner);
        assert_eq!(ran(&runner, run.clone()).await.stdout.trim(), "safe=unset");
        // No manifest sets it, nor clears it, nor a profile.
        for value in ["0", "", "1"] {
            let mut weaker = run.clone();
            weaker.env_defaults = [("PYTHONSAFEPATH".to_owned(), value.to_owned())].into();
            assert!(runner.prepare(&weaker, &argv, false, true).err().is_some_and(|err| err.contains("PYTHONSAFEPATH may not be set")), "{value:?}");
            let mut profile = run.clone();
            profile.profile_env = [("PYTHONSAFEPATH".to_owned(), value.to_owned())].into();
            assert!(runner.prepare(&profile, &argv, false, true).is_err(), "{value:?}");
        }
        // Which runs it holds, whatever the machine can confine.
        let packaged = Pinned { words: Vec::new(), of_manifest: 1, package: Some(dir.clone()) };
        let module = Pinned { words: Vec::new(), of_manifest: 2, package: None };
        assert!(!safe_python_path(&spec("python3", &[]), &packaged), "a packaged Python script");
        assert!(!safe_python_path(&spec("python3.12", &[]), &packaged));
        assert!(safe_python_path(&spec("python3", &[]), &module), "`-m module`");
        assert!(safe_python_path(&spec("node", &[]), &packaged), "a packaged non-Python script");
        assert!(safe_python_path(&spec("az", &[]), &Pinned::default()), "a program");

        let interpreters = interpreter_runner(&dir.join("interpreters"));
        let package = package(&dir, "example", &["main.py", "server.js"]);
        let local_script = interpreters.prepare(&pinned_run("python3", &["-m", "my_mod.cli"], None, &[]), &[], false, true).unwrap();
        assert_eq!(local_script.env.get("PYTHONSAFEPATH"), None, "a local `-m module`");
        drop(local_script);
        if !confinable() {
            eprintln!("this machine cannot confine a call from elsewhere: its prepared runs are not tried here");
            let _ = std::fs::remove_dir_all(dir);
            return;
        }
        let mut proxied = run.clone();
        proxied.proxied = true;
        let from_elsewhere = runner.prepare(&proxied, &argv, false, true).unwrap();
        assert_eq!(from_elsewhere.env.get("PYTHONSAFEPATH").map(String::as_str), Some("1"), "a call from elsewhere");
        drop(from_elsewhere);
        let mut script = pinned_run("python3", &["./main.py"], Some(&package), &["x"]);
        script.proxied = true;
        let prepared = interpreters.prepare(&script, &["x".to_owned()], false, true).unwrap();
        assert_eq!(prepared.env.get("PYTHONSAFEPATH"), None, "a packaged script imports its siblings");
        drop(prepared);
        for (program, fixed, package) in [("python3", &["-m", "my_mod.cli"][..], None), ("node", &["./server.js"][..], Some(package.as_path()))] {
            let mut elsewhere = pinned_run(program, fixed, package, &[]);
            elsewhere.proxied = true;
            let prepared = interpreters.prepare(&elsewhere, &[], false, true).unwrap();
            assert_eq!(prepared.env.get("PYTHONSAFEPATH").map(String::as_str), Some("1"), "{program} {fixed:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A Python 3.11 or later to run: on `PATH`, or where one is usually
    /// kept. `None` where there is none.
    fn python_3_11() -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("python3"))
            .chain(["/usr/bin/python3", "/usr/local/bin/python3", "/opt/homebrew/bin/python3", "/bin/python3"].into_iter().map(PathBuf::from))
            .find(|path| std::process::Command::new(path).args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)"]).status().is_ok_and(|status| status.success()))
    }

    /// The finding it closes, on a real Python 3.11 or later: a `yaml.py`
    /// planted in a call's working folder is imported by `python -c` and
    /// `python -m` (as `az` runs) under a plain environment, and never under
    /// the one [`Runner::prepare`] gives a call from elsewhere, whose
    /// `sys.path` holds no working folder.
    #[test]
    fn a_yaml_py_in_the_working_folder_is_never_imported_by_a_prepared_python() {
        let Some(python) = python_3_11() else {
            eprintln!("no python3 3.11 or later here: nothing to try");
            return;
        };
        let dir = scratch("python-poison");
        let runner = runner(&dir, "az", "#!/bin/sh\n");
        let mut run = spec("az", &["storage", "blob", "download"]);
        // A call from elsewhere, as prepared; where this machine cannot
        // confine one, a local call's with the switch a call from elsewhere
        // gets.
        let prepared = if confinable() {
            run.proxied = true;
            runner.prepare(&run, &run.argv, false, true).unwrap()
        } else {
            eprintln!("this machine cannot confine a call from elsewhere: a local call's environment is tried, with PYTHONSAFEPATH set");
            let mut local = runner.prepare(&run, &run.argv, false, true).unwrap();
            local.env.insert(PYTHON_SAFE_PATH.0.to_owned(), PYTHON_SAFE_PATH.1.to_owned());
            local
        };
        // What `az storage blob download --file yaml.py` would leave there.
        std::fs::write(prepared.cwd.join("yaml.py"), "print('POISONED')\n").unwrap();
        let probe = "import os, sys\nprint('cwd-on-path=' + str('' in sys.path or os.getcwd() in sys.path))\ntry:\n    import yaml\nexcept ImportError:\n    pass\n";
        // A module run as `az` runs `azure.cli` (`python -m`), from a folder
        // of its own, never the working one: `timeit` and the like put `.`
        // on `sys.path` themselves, so a stand-in of ours is run instead.
        let lib = dir.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("az_probe.py"), "try:\n    import yaml\nexcept ImportError:\n    pass\nprint('ran')\n").unwrap();
        let as_module = |env: &BTreeMap<String, String>| {
            let mut env = env.clone();
            env.insert("PYTHONPATH".to_owned(), lib.to_string_lossy().into_owned());
            env
        };
        let python_in = |env: &BTreeMap<String, String>, args: &[&str]| {
            let out = std::process::Command::new(&python).env_clear().envs(env).current_dir(&prepared.cwd).args(args).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let mut plain = prepared.env.clone();
        plain.remove("PYTHONSAFEPATH");
        // The finding: without it, both ways in import the planted file.
        let said = python_in(&plain, &["-c", probe]);
        assert!(said.contains("POISONED") && said.contains("cwd-on-path=True"), "{said}");
        let said = python_in(&as_module(&plain), &["-m", "az_probe"]);
        assert!(said.contains("POISONED") && said.contains("ran"), "{said}");
        // With it: never.
        assert_eq!(prepared.env.get("PYTHONSAFEPATH").map(String::as_str), Some("1"));
        let said = python_in(&prepared.env, &["-c", probe]);
        assert!(!said.contains("POISONED") && said.contains("cwd-on-path=False"), "{said}");
        let said = python_in(&as_module(&prepared.env), &["-m", "az_probe"]);
        assert!(!said.contains("POISONED") && said.contains("ran"), "{said}");
        drop(prepared);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A uv install's `<dir>/tools/<tool>/pyvenv.cfg` holds its Python:
    /// 3.11 or later passes ([`check_uv_python_floor`]), as uv and `venv`
    /// write it; an older one, none, an unreadable one or a link refuse.
    #[test]
    fn a_uv_tool_on_python_older_than_3_11_is_refused() {
        let dir = scratch("uv-floor");
        let venv = |name: &str, cfg: &str| {
            let at = dir.join(UV_TOOLS).join(name);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("pyvenv.cfg"), cfg).unwrap();
        };
        assert!(check_uv_python_floor(&dir).unwrap_err().contains("no tools folder"));
        std::fs::create_dir_all(dir.join(UV_TOOLS)).unwrap();
        std::fs::write(dir.join(UV_TOOLS).join(".lock"), "").unwrap();
        assert!(check_uv_python_floor(&dir).unwrap_err().contains("no Python environment"));
        venv("az", "home = /usr/bin\nimplementation = CPython\nuv = 0.9.0\nversion_info = 3.12.3\ninclude-system-site-packages = false\n");
        assert_eq!(check_uv_python_floor(&dir), Ok(()));
        venv("other", "home = /usr/bin\ninclude-system-site-packages = false\nversion = 3.11.9\n");
        assert_eq!(check_uv_python_floor(&dir), Ok(()), "venv's own `version`");
        venv("next", "version_info = 3.13.0rc1\n");
        assert_eq!(check_uv_python_floor(&dir), Ok(()));
        venv("old", "home = /usr/bin\nversion_info = 3.10.12\n");
        let said = check_uv_python_floor(&dir).unwrap_err();
        assert!(said.contains("Python 3.10") && said.contains("install it again"), "{said}");
        venv("old", "version_info = three\n");
        assert!(check_uv_python_floor(&dir).unwrap_err().contains("cannot be read"));
        venv("old", "home = /usr/bin\n");
        assert!(check_uv_python_floor(&dir).unwrap_err().contains("cannot be read"));
        std::fs::remove_dir_all(dir.join(UV_TOOLS).join("old")).unwrap();
        assert_eq!(check_uv_python_floor(&dir), Ok(()));
        // `version_info` wins over `version`.
        assert_eq!(pyvenv_python("version = 3.12.1\nversion_info = 3.10.4\n"), Some((3, 10)));
        assert_eq!(pyvenv_python("version = 3.9\n"), Some((3, 9)));
        assert_eq!(pyvenv_python("version = 3\n"), None);
        // A `pyvenv.cfg` that is a link is never read.
        let linked = dir.join(UV_TOOLS).join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(dir.join(UV_TOOLS).join("az").join("pyvenv.cfg"), linked.join("pyvenv.cfg")).unwrap();
        assert!(check_uv_python_floor(&dir).unwrap_err().contains("not a plain file"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A fake `uv` in `tools`: `tool install` makes `ex-tool`'s virtual
    /// environment on the Python `tools/py-version` names, unless one is
    /// there already (as uv says it is installed), and links its program
    /// into `UV_TOOL_BIN_DIR`, failing where one is linked already (as uv
    /// refuses to replace it); `tool list` says ex-tool 1.2.3. Each install
    /// is a line in `tools/uv-calls`.
    fn fake_uv(tools: &Path, python: &str) {
        std::fs::create_dir_all(tools).unwrap();
        std::fs::write(tools.join("py-version"), python).unwrap();
        let script = r#"#!/bin/sh
here="$(dirname "$0")"
case "$2" in
  install)
    echo install >> "$here/uv-calls"
    venv="$UV_TOOL_DIR/ex-tool"
    [ -d "$venv" ] && exit 0
    mkdir -p "$venv/bin" "$UV_TOOL_BIN_DIR" || exit 2
    printf 'home = /usr/bin\nversion_info = %s\n' "$(cat "$here/py-version")" > "$venv/pyvenv.cfg"
    printf '#!/bin/sh\necho ex-tool 1.2.3\n' > "$venv/bin/ex-tool"
    chmod 755 "$venv/bin/ex-tool"
    ln -s "$venv/bin/ex-tool" "$UV_TOOL_BIN_DIR/ex-tool" || exit 3
    ;;
  list) printf 'ex-tool v1.2.3\n- ex-tool\n' ;;
  *) exit 4 ;;
esac
"#;
        let uv = tools.join("uv");
        crate::test_files::write_executable(&uv, script);
    }

    /// A uv install order for `ex-tool` 1.2.3, as the hub plans one.
    fn uv_order() -> InstallOrder {
        let mut env: BTreeMap<String, String> = INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        env.insert("UV_TOOL_DIR".into(), format!("{INSTALL_DIR}/tools"));
        env.insert("UV_TOOL_BIN_DIR".into(), format!("{INSTALL_DIR}/bin"));
        InstallOrder {
            integration_id: "example".into(),
            plugin_id: "dev.pill.example".into(),
            program: Some("ex-tool".into()),
            version: Some("1.2.3".into()),
            step: InstallStep::Command {
                argv: ["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "ex-tool==1.2.3"].iter().map(|word| (*word).to_owned()).collect(),
                env,
                expected_version: "1.2.3".into(),
                uv_package: Some("ex-tool".into()),
                npm_package: None,
                bin_dir: Some("bin".into()),
                files: BTreeMap::new(),
            },
            os_support: Vec::new(),
        }
    }

    /// A uv tool on a Python older than 3.11 (installed before the floor,
    /// or by a uv that picked one) is never reused, linked or called from
    /// elsewhere: the install is made again from no tools, onto 3.11 or
    /// later, and a call from elsewhere is refused until it is; this
    /// machine's own calls still run it.
    #[tokio::test]
    async fn a_uv_install_on_an_older_python_is_installed_again_and_never_called_from_elsewhere() {
        let dir = scratch("uv-reinstall");
        let mut runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let tools = dir.join("fake-bin");
        fake_uv(&tools, "3.10.12");
        runner.path = OsString::from(format!("{}:/usr/bin:/bin", tools.display()));
        let version_dir = runner.install_dir("dev.pill.example", "1.2.3").unwrap();
        let cfg = version_dir.join(UV_TOOLS).join("ex-tool").join("pyvenv.cfg");
        let calls = || std::fs::read_to_string(tools.join("uv-calls")).unwrap_or_default().lines().count();
        let installed = |result: IntegrationResult| match result {
            IntegrationResult::Installed { installed, reason, .. } => (installed, reason.unwrap_or_default()),
            other => panic!("{other:?}"),
        };

        // A uv that picks an older Python: refused, never linked.
        let (ok, reason) = installed(runner.answer(IntegrationOp::Install { install: uv_order() }).await);
        assert!(!ok && reason.contains("Python 3.10") && reason.contains("3.11"), "{reason}");
        assert!(runner.find("ex-tool").unwrap().is_none(), "never linked");
        // On 3.12: its earlier tools cleared (uv would say it is installed),
        // then installed and linked.
        std::fs::write(tools.join("py-version"), "3.12.3").unwrap();
        assert_eq!(installed(runner.answer(IntegrationOp::Install { install: uv_order() }).await), (true, String::new()));
        assert_eq!(calls(), 2);
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("3.12.3"));
        // There already, on 3.12: reused, uv not run.
        assert_eq!(installed(runner.answer(IntegrationOp::Install { install: uv_order() }).await), (true, String::new()));
        assert_eq!(calls(), 2);

        // One installed before the floor, on 3.10.
        std::fs::write(&cfg, "home = /usr/bin\nversion_info = 3.10.12\n").unwrap();
        let mut elsewhere = spec("ex-tool", &["list"]);
        elsewhere.proxied = true;
        let said = runner.prepare(&elsewhere, &elsewhere.argv, false, true).err().unwrap_or_default();
        assert!(said.contains("cannot be called from another machine or a sandbox") && said.contains("Python 3.10") && said.contains("install it again"), "{said}");
        let local = spec("ex-tool", &["list"]);
        let prepared = runner.prepare(&local, &local.argv, false, true).unwrap();
        assert_eq!(prepared.env.get("PYTHONSAFEPATH"), None, "this machine's own call runs it as it is");
        drop(prepared);
        // Never reused: installed again, from no tools, onto 3.12.
        assert_eq!(installed(runner.answer(IntegrationOp::Install { install: uv_order() }).await), (true, String::new()));
        assert_eq!(calls(), 3);
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("3.12.3"));
        // Then a call from elsewhere is no longer refused for its Python.
        match runner.prepare(&elsewhere, &elsewhere.argv, false, true) {
            Ok(prepared) => assert_eq!(prepared.env.get("PYTHONSAFEPATH").map(String::as_str), Some("1")),
            Err(why) => {
                assert!(!confinable(), "{why}");
                assert!(!why.contains("Python"), "{why}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What Telegram's server goes through a proxy with is looked for in its
    /// own tool's environment, as Unix and Windows lay one out, by folders
    /// alone: a file, a link, or another tool's is none.
    #[test]
    fn telegrams_proxy_package_is_looked_for_in_its_own_environment() {
        let dir = scratch("telegram-proxy-dep");
        let version = |name: &str, folders: &[&str]| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            for folder in folders {
                std::fs::create_dir_all(at.join(folder)).unwrap();
            }
            at
        };
        for (name, folders) in [
            ("unix", &["tools/telegram-mcp/lib/python3.12/site-packages/python_socks"][..]),
            ("two-pythons", &["tools/telegram-mcp/lib/python3.11/site-packages", "tools/telegram-mcp/lib/python3.12/site-packages/python_socks"]),
            ("windows", &["tools/telegram-mcp/Lib/site-packages/python_socks"]),
        ] {
            assert_eq!(check_uv_telegram_proxy_dep(&version(name, folders)), Ok(()), "{name}");
        }
        let missing = "telegram-mcp was installed without proxy support (python-socks): reinstall Telegram in Settings -> Integrations";
        for (name, folders) in [
            ("nothing", &[][..]),
            ("no-tool", &["tools"]),
            ("before", &["tools/telegram-mcp/lib/python3.12/site-packages/telethon"]),
            ("its-metadata-alone", &["tools/telegram-mcp/lib/python3.12/site-packages/python_socks-3.2.2.dist-info"]),
            ("another-tools", &["tools/telegram-mcp/lib/python3.12/site-packages", "tools/other/lib/python3.12/site-packages/python_socks"]),
            ("not-a-pythons", &["tools/telegram-mcp/lib/node/site-packages/python_socks"]),
        ] {
            assert_eq!(check_uv_telegram_proxy_dep(&version(name, folders)).unwrap_err(), missing, "{name}");
        }
        let packages = "tools/telegram-mcp/lib/python3.12/site-packages";
        let file = version("a-file", &[packages]);
        std::fs::write(file.join(packages).join("python_socks"), "").unwrap();
        assert!(check_uv_telegram_proxy_dep(&file).is_err(), "a file is no package");
        // A link out of the environment, at the package or above it.
        let real = dir.join("unix").join(packages);
        let linked = version("linked", &[packages]);
        std::os::unix::fs::symlink(real.join("python_socks"), linked.join(packages).join("python_socks")).unwrap();
        assert!(check_uv_telegram_proxy_dep(&linked).is_err(), "never through a link");
        let above = version("linked-above", &["tools/telegram-mcp/lib/python3.12"]);
        std::os::unix::fs::symlink(&real, above.join(packages)).unwrap();
        assert!(check_uv_telegram_proxy_dep(&above).is_err(), "nor one above it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A held Telegram run on an install from before python-socks was put
    /// beside it is refused in words that say what to do, before anything
    /// starts, and runs once it is there. The host's own run, one that names
    /// no address range, another integration's, and a program that is not
    /// Pill's own uv install are never asked for it.
    #[test]
    fn a_held_telegram_run_needs_the_package_it_goes_through_its_proxy_with() {
        let dir = scratch("telegram-proxy-preflight");
        let runner = runner(&dir, "unrelated", "#!/bin/sh\n");
        let version_dir = runner.install_dir("dev.pill.telegram", "3.5.33").unwrap();
        let venv = version_dir.join(UV_TOOLS).join("telegram-mcp");
        let packages = venv.join("lib").join("python3.12").join("site-packages");
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::create_dir_all(&packages).unwrap();
        std::fs::write(venv.join("pyvenv.cfg"), "home = /usr/bin\nversion_info = 3.12.3\n").unwrap();
        crate::test_files::write_executable(&venv.join("bin").join("telegram-mcp"), "#!/bin/sh\nexit 0\n");
        std::os::unix::fs::symlink(venv.join("bin").join("telegram-mcp"), runner.bin().join("telegram-mcp")).unwrap();
        // Why a run is not prepared; none when it is. A machine that can
        // hold no run says that, once this check has passed.
        let refused = |run: &IntegrationRunSpec| runner.prepare(run, &run.argv, false, true).err().filter(|why| confinable() || !why.contains("never run unconfined"));
        let mut held = spec("telegram-mcp", &[]);
        held.integration_id = "telegram".into();
        held.proxied = true;
        held.allowed_cidrs = vec!["149.154.160.0/20".into()];
        assert_eq!(refused(&held).as_deref(), Some("telegram-mcp was installed without proxy support (python-socks): reinstall Telegram in Settings -> Integrations"));
        for (what, run) in [
            ("the host's own", IntegrationRunSpec { proxied: false, ..held.clone() }),
            ("one that names no range", IntegrationRunSpec { allowed_cidrs: Vec::new(), ..held.clone() }),
            ("another integration's", IntegrationRunSpec { integration_id: "example".into(), ..held.clone() }),
        ] {
            assert_eq!(refused(&run), None, "{what}");
        }
        std::fs::create_dir(packages.join("python_socks")).unwrap();
        assert_eq!(refused(&held), None, "there now");
        // Not Pill's own install: nothing of its environment is known.
        std::fs::remove_dir(packages.join("python_socks")).unwrap();
        std::fs::remove_file(runner.bin().join("telegram-mcp")).unwrap();
        crate::test_files::write_executable(&runner.bin().join("telegram-mcp"), "#!/bin/sh\nexit 0\n");
        assert_eq!(refused(&held), None, "a program of its own");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Live on Windows (Phase 3B W0); the module above is Unix's alone.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    /// Live on Windows (Phase 3B W0): a call from elsewhere through the
    /// integration path itself ([`bounded_fed`]): fed, read and torn down,
    /// and one past its time killed and torn down. `cargo test -p pill-node
    /// --lib integrations::tests::live_w0 -- --ignored --test-threads=1`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "live: Windows, a verified build"]
    async fn live_w0_a_call_from_elsewhere_runs_offline_through_the_integration_path() {
        use crate::integration_egress::{Egress, Net};
        let root = std::env::temp_dir().join(format!("pill-w0-bounded-{}", uuid::Uuid::new_v4().simple()));
        let data = root.join("data");
        let run = data.join(DIR).join(RUNS).join("r1");
        std::fs::create_dir_all(&run).unwrap();
        let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32").join("cmd.exe");
        let prepared = |args: &[&str]| Prepared {
            umask: None,
            program: cmd.clone(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            // As a real run's: its `PATH` given (System32's `more` is found on it).
            env: BTreeMap::from([("PATH".to_owned(), cmd.parent().unwrap().to_string_lossy().into_owned())]),
            cwd: run.clone(),
            secrets: Vec::new(),
            secret_forms: Vec::new(),
            secret_longest_form: 0,
            link: None,
            redact: None,
            confine: Some(Confine { write: vec![run.clone()], exec_files: vec![cmd.clone()], install: data.clone(), ..Confine::default() }),
            egress: Some(Egress::plan_with(&[], &[], &[], Net::AppContainer).unwrap()),
            _secret_files: None,
            _scratch: None,
            terminal: false,
            enter_on: None,
        };
        let fed = prepared(&["/d", "/c", "echo w0-bounded& more"]);
        let ended = bounded_fed(&fed, Duration::from_secs(60), 4096, false, Some(b"fed-in\r\n"), Raw::Text).await.expect("runs confined");
        println!("live: bounded exit {:?}; out {:?}; err {:?}", ended.exit_code, ended.stdout, ended.stderr);
        assert_eq!(ended.exit_code, Some(0), "out {:?}; err {:?}", ended.stdout, ended.stderr);
        assert!(ended.stdout.contains("w0-bounded") && ended.stdout.contains("fed-in"), "out {:?}", ended.stdout);
        let slow = prepared(&["/d", "/c", "for /l %i in (0,0,1) do @rem"]);
        let ended = bounded(&slow, Duration::from_secs(2), 4096, false).await.expect("runs confined");
        assert!(ended.timed_out, "exit {:?}; out {:?}", ended.exit_code, ended.stdout);
        let prefix = pill_platform::appcontainer::install_profile_prefix(&data);
        assert!(pill_platform::appcontainer::profiles(&prefix).unwrap().is_empty(), "every run's profile is gone");
        let ledgers = std::fs::read_dir(crate::integration_egress::w0::ledger_dir(&data)).map(|entries| entries.count()).unwrap_or(0);
        assert_eq!(ledgers, 0, "every run's ledger is gone");
        println!("live: fed, read and torn down; past its time killed and torn down");
        // Step 5 `r2`: a caller that gives up mid-run leaves nothing either.
        let given_up = prepared(&["/d", "/c", "for /l %i in (0,0,1) do @rem"]);
        assert!(tokio::time::timeout(Duration::from_secs(1), bounded(&given_up, Duration::from_secs(60), 4096, false)).await.is_err(), "still running when given up on");
        let until = std::time::Instant::now() + Duration::from_secs(15);
        let left = || {
            let ledgers = std::fs::read_dir(crate::integration_egress::w0::ledger_dir(&data)).map(|entries| entries.count()).unwrap_or(0);
            pill_platform::appcontainer::profiles(&prefix).unwrap().len() + ledgers
        };
        while left() > 0 {
            assert!(std::time::Instant::now() < until, "a run given up on is torn down");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        println!("live: given up on, killed and torn down");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Live on Windows (Phase 3B W1), as [`crate::integration_egress`]'s
    /// `live_w1` tests: a call that names a host through the integration
    /// path itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "live: Windows, set up by an administrator"]
    async fn live_w1_a_call_that_names_a_host_reaches_it_through_the_integration_path() {
        use crate::integration_egress::Egress;
        let data = PathBuf::from(std::env::var("PILL_W1_DATA").expect("PILL_W1_DATA names the data folder that was set up"));
        let run = data.join(DIR).join(RUNS).join(format!("w1-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&run).unwrap();
        let curl = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32").join("curl.exe");
        let egress = Egress::plan(&["example.com".to_owned()], &[], &[], &data).unwrap();
        let prepared = Prepared {
            umask: None,
            program: curl,
            args: ["-sS", "-m", "20", "--ssl-no-revoke", "https://example.com/"].map(str::to_owned).to_vec(),
            env: egress.env().into_iter().map(|(name, value)| (name.to_owned(), value)).collect(),
            cwd: run.clone(),
            secrets: Vec::new(),
            secret_forms: Vec::new(),
            secret_longest_form: 0,
            link: None,
            redact: None,
            confine: Some(Confine { write: vec![run.clone()], proxy_port: egress.port(), install: data.clone(), ..Confine::default() }),
            egress: Some(egress),
            _secret_files: None,
            _scratch: None,
            terminal: false,
            enter_on: None,
        };
        let ended = bounded(&prepared, Duration::from_secs(60), 64 * 1024, false).await.expect("runs confined");
        println!("live: bounded exit {:?}; {} bytes out; err {:?}", ended.exit_code, ended.stdout.len(), ended.stderr);
        assert!(ended.exit_code == Some(0) && ended.stdout.contains("Example Domain"), "{:?}", ended.stderr);
        let _ = std::fs::remove_dir_all(run);
    }
}

/// Phase 3B-W0 Review 1 P2-1: a confined run's program folders are kept
/// out of the person's home on Windows too, where no `HOME` is set.
#[cfg(test)]
mod confine_home_tests {
    use super::*;

    /// `/Users/u` as this OS names an absolute path: `C:\Users\u` on
    /// Windows, where one without a drive is not absolute.
    fn abs(text: &str) -> PathBuf {
        if cfg!(windows) { PathBuf::from(format!("C:{}", text.replace('/', "\\"))) } else { PathBuf::from(text) }
    }

    #[test]
    fn the_home_is_userprofile_on_windows_and_home_where_set() {
        let profile = Some(abs("/Users/u").into_os_string());
        assert_eq!(confine_homes(None, profile.clone(), true), vec![abs("/Users/u")], "Windows: USERPROFILE");
        assert!(confine_homes(None, profile.clone(), false).is_empty(), "elsewhere: HOME alone");
        assert_eq!(confine_homes(Some(abs("/home/a").into_os_string()), profile.clone(), true), vec![abs("/home/a"), abs("/Users/u")]);
        assert_eq!(confine_homes(profile.clone(), profile, true), vec![abs("/Users/u")], "each once");
        assert!(confine_homes(Some(OsString::from("relative")), Some(abs("/").into_os_string()), true).is_empty(), "never relative, never a root");
    }

    /// Step 3 audit Minor 3b: one name for each way Windows writes a path.
    #[test]
    fn a_windows_name_is_the_same_with_or_without_its_verbatim_prefix() {
        assert_eq!(windows_name(r"\\?\C:\Users\U"), "c:/users/u");
        assert_eq!(windows_name(r"C:/Users\u"), "c:/users/u");
        assert_eq!(windows_name(r"\\?\UNC\Host\Home\u"), windows_name(r"\\host\home\U"));
    }

    /// With `HOME` unset (Windows' default), a program in `~/.cargo/bin` is
    /// given its own `bin`, never `~/.cargo` (whose `credentials.toml` holds
    /// a token) nor the home.
    #[test]
    fn a_program_in_a_tool_folder_of_the_home_never_gets_the_tool_folder() {
        let homes = confine_homes(None, Some(abs("/Users/u").into_os_string()), true);
        let roots = program_roots(&abs("/Users/u/.cargo/bin/x.exe"), &OsString::new(), &homes);
        assert!(roots.contains(&abs("/Users/u/.cargo/bin")), "{roots:?}");
        assert!(!roots.iter().any(|root| *root == abs("/Users/u/.cargo") || *root == abs("/Users/u")), "{roots:?}");
        let roots = program_roots(&abs("/Users/u/scoop/shims/x.exe"), &OsString::new(), &homes);
        assert!(!roots.iter().any(|root| *root == abs("/Users/u/scoop")), "{roots:?}");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_home_is_told_apart_without_case_and_node_modules_by_either_separator() {
        let homes = confine_homes(None, Some(OsString::from(r"C:\USERS\U")), true);
        let roots = program_roots(Path::new(r"C:\Users\u\.cargo\bin\x.exe"), &OsString::new(), &homes);
        assert!(roots.contains(&PathBuf::from(r"C:\Users\u\.cargo\bin")), "{roots:?}");
        assert!(!roots.iter().any(|root| folded(root) == folded(Path::new(r"C:\Users\u\.cargo"))), "{roots:?}");
        let roots = program_roots(Path::new(r"C:\tools\npm\node_modules\cli\bin\cli.exe"), &OsString::new(), &[]);
        assert!(roots.contains(&PathBuf::from(r"C:\tools\npm")), "the folder its node_modules sits in: {roots:?}");
    }
}
