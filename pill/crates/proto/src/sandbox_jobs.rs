//! Jobs run in a sandbox provider's sandbox (`job.start` with `sandbox`).
//!
//! A heavy job (a build, a test suite, a dependency install) runs in a
//! sandbox a provider's plugin makes for it, never on the thread's
//! machine. The hub makes the sandbox, sends it the thread's folder, runs
//! the command there, reads what it prints into the job's output and
//! destroys the sandbox when the job ends, unless it is kept. A job names
//! its provider, or the ones it may run on in order (`providers`), or runs
//! on the workspace's provider for heavy jobs (`use_for_heavy_jobs`).
//!
//! Plain data and pure checks: the record checks a job's sandbox when it
//! takes it, the hub runs it (`hub::jobs`, `hub::sandboxes`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::SandboxProviderId;
use crate::places::SandboxProvider;

/// What the thread that asked is told when the job it asked Hive for can
/// no longer start on Hive's yes: Hive may no longer decide it. The record
/// refuses the start in these words, and the hub passes them on as they
/// are (any other refusal it makes plain first).
pub const WORKER_ASKS_AGAIN: &str = "Hive can no longer decide this job; call `job_start` again and the member will be asked";

/// How long a sandbox job may run when it does not say: an hour.
pub const SANDBOX_JOB_DEFAULT_S: u32 = 3_600;
/// The longest a sandbox job may run: six hours.
pub const SANDBOX_JOB_MOST_S: u32 = 6 * 3_600;
/// The most characters of a base image's name.
pub const SANDBOX_IMAGE_MOST: usize = 200;
/// The most vCPUs or GiB of RAM a job may ask for (`vcpu`, `ram_gb`): a
/// bound on the number, never what a provider gives.
pub const SANDBOX_SIZE_MOST: u32 = 4_096;
/// The image a sandbox starts from when a job names none.
pub const SANDBOX_IMAGE_DEFAULT: &str = "default";
/// The most bytes of a folder's archive (gzipped tar) sent to a sandbox,
/// and of the archive a job's `pull` brings back.
pub const SANDBOX_ARCHIVE_MOST: u64 = 384 * 1024 * 1024;
/// The least a sandbox made for a job may be set to live (`ttl_s`): ten
/// minutes, the least a provider is known to keep (boat.dev holds a
/// shorter `--ttl` to it), so what the member is asked is what it gets.
pub const SANDBOX_TTL_LEAST_S: u32 = 600;
/// The most a job's `pull` takes once its command exited, from its pack in
/// the sandbox to its last piece read by the hub: a sandbox set a time to
/// live leaves that much over the job's own time for it.
pub const SANDBOX_PULL_MOST_S: u32 = 900;
/// The most a sandbox made for a job may be set to live (`ttl_s`), and the
/// most a sandbox kept unasked lives: eight hours.
pub const SANDBOX_TTL_MOST_S: u32 = 8 * 3_600;
/// The most paths one `pull` brings back.
pub const PULL_PATHS_MOST: usize = 32;
/// The most characters of one path a `pull` names.
pub const PULL_PATH_MOST: usize = 1_024;
/// The most bytes a pulled archive may unpack to on the thread's machine:
/// past it, nothing of it is written there (a gzip bomb never fills a disk).
pub const PULL_UNPACKED_MOST: u64 = 4 * SANDBOX_ARCHIVE_MOST;
/// The first word of the line a sandbox prints once it packed what a job
/// pulls back: `pill-pull <size> <sha256>`.
pub const PULL_SAID: &str = "pill-pull";
/// The first word of the line a thread's machine prints once it packed a
/// folder: `pill-pack <size> <sha256> <path>`.
pub const PACK_SAID: &str = "pill-pack";
/// The first word of the line a pack prints beside [`PACK_SAID`] where the
/// node's program kept what it packed under a name ([`PackSyncHint::next_id`]):
/// `pill-pack-id <next_id>`. The next pack of that folder may name it as its
/// base. Every line of a synced pack starts with [`PACK_SAID`] and a `-`, so
/// each is read with the space after its first word.
pub const PACK_ID_SAID: &str = "pill-pack-id";
/// ... in [`PACK_SAID`]'s place where nothing in the folder changed since its
/// base ([`PackSyncHint::base_id`]) was packed: `pill-pack-unchanged
/// <base_id>`. No archive is written: the hub has it.
pub const PACK_UNCHANGED_SAID: &str = "pill-pack-unchanged";
/// ... in [`PACK_SAID`]'s place where only what changed since its base was
/// packed: `pill-pack-delta <base_id> <next_id> <size> <sha256> <path>`.
pub const PACK_DELTA_SAID: &str = "pill-pack-delta";
/// ... in [`PACK_SAID`]'s place where the folder is a clean Git tree the hub
/// holds already ([`PackSyncHint::clean_trees`]): `pill-pack-clean-hit <tree>
/// <signature>`. Nothing is packed.
pub const PACK_CLEAN_HIT_SAID: &str = "pill-pack-clean-hit";
/// The first word of the line a synced pack of a clean Git tree prints beside
/// what it says of its archive: `pill-pack-clean <tree> <signature>`
/// ([`PACK_CLEAN_TREE`]), so the hub, once it checked that the archive is
/// that tree, may name it to the next pack.
pub const PACK_CLEAN_SAID: &str = "pill-pack-clean";
/// The variable a synced pack gives the node's program
/// ([`SANDBOX_PACKER_VAR`]) with the folder the manifests of what it packed
/// are kept in. All it is told beside its list is told by variables: a
/// program from before knows none of them and packs the folder whole, where
/// it would refuse one more argument.
pub const PACK_MANIFEST_DIR_VAR: &str = "PILL_PACK_MANIFEST_DIR";
/// ... the real path of the folder it packs.
pub const PACK_FOLDER_REAL_VAR: &str = "PILL_PACK_FOLDER_REAL";
/// ... the pack the hub still has, where it has one.
pub const PACK_BASE_ID_VAR: &str = "PILL_PACK_BASE_ID";
/// ... what this pack is kept under.
pub const PACK_NEXT_ID_VAR: &str = "PILL_PACK_NEXT_ID";
/// ... and the file it says in what it wrote to its standard output: one line,
/// `full <next_id>`, `delta <base_id> <next_id>` or `unchanged <base_id>`. No
/// file: a whole archive that was not kept.
pub const PACK_RESULT_FILE_VAR: &str = "PILL_PACK_RESULT_FILE";
/// The variable a hub that reads zstd too asks the node's program with, set to
/// `1`, to write its archive so ([`PackSyncHint::zstd`]). A program from before
/// does not know it and writes gzip, as `tar` does: the hub tells which it was
/// sent by its first bytes, never by what it asked for.
pub const PACK_ZSTD_VAR: &str = "PILL_PACK_ZSTD";
/// How the name of a pack's manifest begins ([`PACK_MANIFEST_DIR_VAR`]):
/// `pack-manifest-<id>.bin`.
pub const PACK_MANIFEST_PREFIX: &str = "pack-manifest-";
/// How long, in minutes, a manifest is kept past its last use: well past how
/// long the hub keeps the archive it is of.
pub const PACK_MANIFEST_STALE_MINUTES: u64 = 120;
/// The entries of a delta archive that say what it is of, and which files
/// are gone (their names, a NUL after each); and what the name of each file
/// it holds begins with, so none can be taken for those.
pub const PACK_DELTA_INFO: &str = "m/info";
pub const PACK_DELTA_DELETES: &str = "m/deletes";
pub const PACK_DELTA_FILES: &str = "f/";
/// The most characters of an id a synced pack is given.
pub const PACK_SYNC_ID_MOST: usize = 80;
/// The most clean trees one pack is told of.
pub const PACK_CLEAN_TREES_MOST: usize = 32;
/// The first word of the line a pack of a folder in a Git working tree
/// prints just before [`PACK_SAID`]: `pill-git <head> <tree> <dirty>`, its
/// `HEAD` commit, that commit's root tree (each `-` on an unborn `HEAD`)
/// and `1` where the folder packed holds changes Git does not yet keep
/// (`0` where it holds none). No prefix of [`PACK_SAID`], nor it of this.
pub const PACK_GIT_SAID: &str = "pill-git";
/// The first word of each line a pack of a dirty folder in a Git working
/// tree prints last, just after [`PACK_GIT_SAID`] and [`PACK_SAID`]:
/// `pill-git-dirty <entry>`, one `git status --porcelain` line each (`XY
/// <path>`, the path relative to the repository's root and quoted as Git
/// quotes it with `core.quotePath=true`, so it is all ASCII and never
/// breaks a line; a folder Git keeps nothing of yet as one entry, `??
/// dir/`), or `git status failed`, each cut to
/// [`PACK_GIT_DIRTY_ENTRY_MOST`] bytes in the shell, at most
/// [`PACK_GIT_DIRTY_MOST`] and one more to say there are more
/// ([`PackGit::dirty_paths`]). Printed last, so however long they are they
/// never push the pack's own lines past the stdout a node keeps (its
/// first 4 KiB): at most 9 of `15 + 240 + 1` bytes, some 2.3 KB. Neither it
/// nor [`PACK_GIT_SAID`] (always followed by a space) is a prefix of the
/// other as either is read.
pub const PACK_GIT_DIRTY_SAID: &str = "pill-git-dirty";
/// The most [`PACK_GIT_DIRTY_SAID`] entries a pack's [`PackGit`] keeps.
pub const PACK_GIT_DIRTY_MOST: usize = 8;
/// The entry that ends [`PackGit::dirty_paths`] where the folder held more
/// changes than [`PACK_GIT_DIRTY_MOST`]: never a `git status` line, which
/// starts with two status letters and a space.
pub const PACK_GIT_DIRTY_MORE: &str = "…";
/// The most bytes of one [`PackGit::dirty_paths`] entry: a longer one is
/// cut there, in the shell (`LC_ALL=C awk`, by bytes) and again as it is
/// read (on a character boundary).
pub const PACK_GIT_DIRTY_ENTRY_MOST: usize = 240;
/// The variable a job's command is given with the `HEAD` commit of the Git
/// working tree its folder was packed from ([`PackGit::env_vars`]).
pub const JOB_GIT_HEAD_VAR: &str = "PILL_JOB_GIT_HEAD";
/// The variable a job's command is given with the root tree of that
/// `HEAD` commit.
pub const JOB_GIT_TREE_VAR: &str = "PILL_JOB_GIT_TREE";
/// The variable a job's command is given as `1` where the folder packed
/// held changes Git does not yet keep, `0` where it held none.
pub const JOB_GIT_DIRTY_VAR: &str = "PILL_JOB_GIT_DIRTY";

/// Where in Git a job's folder was packed from ([`PACK_GIT_SAID`]): the
/// `HEAD` commit and its root tree (none on an unborn `HEAD`), and whether
/// the folder packed held changes Git does not yet keep (modified, staged,
/// deleted or new files it does not ignore; also where `git status` itself
/// failed). Read-only provenance of a job: never part of what a receipt is
/// matched by. Known limits: changes inside submodules are not counted (a
/// pack never sends submodules: `--ignore-submodules=all`), and files
/// marked `assume-unchanged` or `skip-worktree` are sent as they are on
/// disk without counting as changes, as `git status` does not see them.
/// A dirty folder also says why: [`PackGit::dirty_paths`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackGit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
    pub dirty: bool,
    /// Why a dirty folder reads dirty, so a receipt shows what was sent
    /// beside `tree` ([`PACK_GIT_DIRTY_SAID`]): its `git status --porcelain`
    /// lines as Git prints them (`?? verify-src/`, ` M src/lib.rs`), at
    /// most [`PACK_GIT_DIRTY_MOST`], then [`PACK_GIT_DIRTY_MORE`] where
    /// there were more. Empty where it is clean, and where it reads dirty
    /// only because `HEAD` moved while it was packed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirty_paths: Vec<String>,
}

impl PackGit {
    /// The plain (never secret) variables a job's command is given for it:
    /// [`JOB_GIT_HEAD_VAR`] and [`JOB_GIT_TREE_VAR`] where known,
    /// [`JOB_GIT_DIRTY_VAR`] always (`1` or `0`).
    pub fn env_vars(&self) -> Vec<(String, String)> {
        let mut vars = Vec::with_capacity(3);
        if let Some(head) = &self.head {
            vars.push((JOB_GIT_HEAD_VAR.to_owned(), head.clone()));
        }
        if let Some(tree) = &self.tree {
            vars.push((JOB_GIT_TREE_VAR.to_owned(), tree.clone()));
        }
        vars.push((JOB_GIT_DIRTY_VAR.to_owned(), if self.dirty { "1" } else { "0" }.to_owned()));
        vars
    }
}
/// How a pack that may not send its folder exits: the folder is not there.
pub const PACK_NO_FOLDER: i32 = 3;
/// ... and the folder is a whole machine, home or system folder, a whole
/// volume, or holds keys, logins or pill's own state; or its archive would
/// be past [`SANDBOX_ARCHIVE_MOST`]; or its node gives the thread no folder
/// of its own in its state to write the archive in, outside the folder
/// packed ([`PACK_NO_STATE_SAID`]). A pulled archive's pieces and its
/// unpack, refused there alike, exit it too ([`PULL_NO_STATE_SAID`]). Each
/// says why on stderr, which the hub shows as it is.
pub const PACK_REFUSED: i32 = 4;
/// ... and GNU `tar` exited 1 saying nothing but `file changed as we read
/// it`: a file's times moved between `tar`'s look before it read it and the
/// one after, as when a cloud sandbox just woken restores its files as they
/// are first read (`ascii-lazyfs`), or something writes there. Its archive
/// is removed, as it may hold a file half written; the hub packs the folder
/// again, keeping the job's upload spool slot. Anything else `tar` said or
/// exited with is a plain 1.
pub const PACK_FILE_CHANGED: i32 = 5;
/// How a pack stopped by a signal exits, once it removed its archive: it
/// traps `HUP`, `INT` and `TERM`, exiting 128 and the signal's number
/// ([`pack_line`]).
pub const PACK_SIGNALLED_HUP: i32 = 129;
/// ... by `INT`.
pub const PACK_SIGNALLED_INT: i32 = 130;
/// ... by `TERM`, as a node stops a job's whole group.
pub const PACK_SIGNALLED_TERM: i32 = 143;

/// The traps a pack's line and an unpack's end on a signal by. The `)` on a
/// line of its own is for bash 5.2, which a machine's `sh` may be: a signal
/// that waits as it comes to a `$(...)` has it read the trap up to a `)`,
/// and without one the signal is lost. Most shells exit before they read
/// that line, but zsh, which a machine's `sh` may be too, reads the whole
/// trap as it is set and refuses it: there each is set on one line.
fn signal_traps() -> String {
    [(PACK_SIGNALLED_HUP, "HUP"), (PACK_SIGNALLED_INT, "INT"), (PACK_SIGNALLED_TERM, "TERM")].map(|(code, signal)| format!("trap 'exit {code}\n)' {signal} 2>/dev/null || trap 'exit {code}' {signal}; ")).concat()
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// `{}`: new heavy-job sandbox, sent the folder (in Git, what Git keeps; no
/// `.git` or secrets like `.npmrc`; `PILL_JOB_GIT_HEAD/TREE/DIRTY` set), destroyed after.
///
/// Where a job runs when it runs in a sandbox, and what becomes of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobSandbox {
    /// `sbx_` id or name. Default: heavy-job one.
    ///
    /// The workspace's own, in its order of preference.
    // A name too (`hub::tools::sandbox_provider_named` makes it the id
    // before the record reads it): the schema says a string, never the
    // id's pattern, as `JobStart::node`'s does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub provider: Option<SandboxProviderId>,
    /// Only these ids, in order; not with `provider`/`sandbox`.
    ///
    /// Any of them, taking heavy jobs or not, in place of the workspace's
    /// own: failing over and overflow stay within them. Not a pin: each
    /// one's caps, budget and overflow policy hold as for any heavy job
    /// ([`JobSandbox::allows_provider`], [`job_providers_for`]).
    // Strings in the schema, the id's form said once, by `provider`: it is
    // in every tier's core list, held to its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<String>>")]
    pub providers: Option<Vec<SandboxProviderId>>,
    /// A running sandbox's id; name `provider` unless kept.
    ///
    /// Left out: a new one. One a job kept (`keep`), as the caller may see
    /// it, is found on the provider it was kept on; any other is refused
    /// with no `provider` where several take heavy jobs
    /// ([`job_providers_for`]). A sandbox named here is never destroyed by
    /// the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    /// Sent from the thread's machine (cloud: persistent, not `/tmp`), not a path in
    /// the sandbox. Omits `.git` (`PILL_JOB_GIT_HEAD` set). Never with `upload: false`.
    ///
    /// Absolute or under `~`. Left out: the thread's own.
    ///
    /// From a thread in a cloud sandbox, a folder in `/tmp`, `/var/tmp`,
    /// `/dev/shm`, `/run`, `/var/run` or `/var/cache` is refused
    /// ([`crate::node_files::CLOUD_SANDBOX_EPHEMERAL`]): a sleep and cold
    /// resume, as while it waits for its turn to upload, wipes them. Stage
    /// it in the thread's workspace (`/workspace`).
    ///
    /// It is not where the command runs in the sandbox: it is packed on the
    /// thread's machine, sent, and unpacked into the sandbox's work folder,
    /// where the command then runs. With `upload: false` nothing is sent, so
    /// a job naming both is refused ([`JobSandbox::check`]).
    ///
    /// Under the home folder: `~/work/app`. In a Git repository only what
    /// Git would keep is sent
    /// (tracked files, and new ones it does not ignore), else everything
    /// but `.git`, `target` and `node_modules`.
    ///
    /// Files named as secrets or startup items (`.npmrc`, `.netrc`, anything
    /// in `.ssh` or `Library/LaunchAgents`) are never sent, even ones Git
    /// tracks: stderr counts them, naming up to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// False: nothing sent; leave out `folder`.
    ///
    /// Left out, the folder is sent before the command runs.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub upload: bool,
    /// Base; defaults are minimal, may lack libpq: install packages in `command` (`sudo -n` if not root).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Kept after. Asked unless `ttl_s` bounds it and every provider it may run on destroys on TTL (custom plugins always ask).
    ///
    /// Its id is in the output.
    /// Run in again with `sandbox`; previewed with `sandbox_preview` and
    /// destroyed with `sandbox_destroy`. Left out: it is destroyed. A thread
    /// keeps one unasked only with a time to live of eight hours at most, on
    /// providers known to end it then; else the member is asked first.
    ///
    /// Where its provider sets no time to live, a kept sandbox runs (and
    /// bills) until someone destroys it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub keep: bool,
    /// False: none in background; a stop may erase it.
    ///
    /// For a kept sandbox whose containers a snapshot must never pause.
    /// Only as a sandbox is made: never with a running `sandbox`. Left out:
    /// on for one the job keeps, off for one destroyed with it
    /// ([`JobSandbox::without_snapshots`]). A provider that takes none in
    /// the background has nothing to turn off: `false` never refuses it,
    /// so a job still moves on to any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshots: Option<bool>,
    /// Seconds (default 3600, max 21600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u32>,
    /// False: never move when full.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub overflow: bool,
    /// Warm base to boot a new sandbox (not a kept sandbox id; use `sandbox`).
    ///
    /// By name or id. Passed as `create --from`; refused where the provider
    /// keeps none, and where it is a kept sandbox's id the caller may see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Seconds a new one lives (600-28800): >= `timeout_s` (default 3600) + 900s with `pull`.
    ///
    /// At least `timeout_s`, and the most a pull takes beside it when it
    /// brings files back.
    ///
    /// A sandbox kept with one, on a provider known to end it then, is kept
    /// unasked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_s: Option<u32>,
    /// Brought back on exit 0 (runs before destroy; needs no `keep`; adds 900s to min `ttl_s`). Past 384 MiB compressed: `keep`, split `paths`.
    ///
    /// The job fails if they cannot be: past [`SANDBOX_ARCHIVE_MOST`] packed,
    /// nothing comes back, and a sandbox not kept is destroyed with its
    /// files. Kept, later jobs in it (`sandbox`) each pull some of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<JobPull>,
    /// Named, within job max.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u32>,
    /// Type.
    ///
    /// Refused where the provider it runs on allows none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
    /// False if more than the folder matters.
    ///
    /// Left out, true: reuses the newest run of its tree, command and base
    /// where that passed under a day ago, as `job_start` says of itself.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub reuse_verified: bool,
    /// Rerun.
    ///
    /// Its result is the newest, red or green: a later job reads this run's,
    /// never an older one's.
    #[serde(default, skip_serializing_if = "is_false")]
    pub force: bool,
    /// `high`: Hive or member-directed only.
    ///
    /// For a release, or what the member waits on: it may also take the
    /// slots a provider keeps for such jobs, and is not held to its
    /// thread's share. Asked for by any other thread, the job runs as
    /// `normal` and its stderr says so.
    #[serde(default, skip_serializing_if = "JobPriority::is_normal")]
    pub priority: JobPriority,
    /// macos, windows, android; unset: Linux.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
}

// How soon a sandbox job goes among those waiting ([`JobSandbox::priority`]).
// (No doc comments: its field says what a model reads of it.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobPriority {
    #[default]
    Normal,
    High,
}

impl JobPriority {
    fn is_normal(&self) -> bool {
        *self == JobPriority::Normal
    }
}

/// The `os` a job asks for a macOS sandbox with.
pub const OS_MACOS: &str = "macos";
/// The `os` every job runs on when it names none.
pub const OS_LINUX: &str = "linux";
/// The `os` a job asks for a Windows sandbox with.
pub const OS_WINDOWS: &str = "windows";
/// The `os` a job asks for an Android sandbox with: a Linux one that runs
/// Android in it.
pub const OS_ANDROID: &str = "android";

/// What a cloud sandbox runs: a job's `os`, read. On the wire it stays the
/// word itself ([`JobSandbox::os`], `create --os <word>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxOs {
    #[default]
    Linux,
    Macos,
    Windows,
    Android,
}

impl SandboxOs {
    pub const ALL: [SandboxOs; 4] = [SandboxOs::Linux, SandboxOs::Macos, SandboxOs::Windows, SandboxOs::Android];

    /// The word it goes by in `os` and `create --os`.
    pub fn as_str(self) -> &'static str {
        match self {
            SandboxOs::Linux => OS_LINUX,
            SandboxOs::Macos => OS_MACOS,
            SandboxOs::Windows => OS_WINDOWS,
            SandboxOs::Android => OS_ANDROID,
        }
    }

    /// Its name as a person reads it.
    pub fn name(self) -> &'static str {
        match self {
            SandboxOs::Linux => "Linux",
            SandboxOs::Macos => "macOS",
            SandboxOs::Windows => "Windows",
            SandboxOs::Android => "Android",
        }
    }

    /// The one `word` names, case and spaces aside.
    pub fn parse(word: &str) -> Option<SandboxOs> {
        SandboxOs::ALL.into_iter().find(|os| word.trim().eq_ignore_ascii_case(os.as_str()))
    }

    /// Why a job on it never has a GPU; None on Linux, which may.
    pub fn no_gpu(self) -> Option<String> {
        (self != SandboxOs::Linux).then(|| format!("{} sandboxes do not take GPUs", self.name()))
    }
}
/// Why a macOS job has nowhere to run.
pub const NO_MACOS_PROVIDER: &str = "no heavy-job sandbox provider allows macOS: turn on Allow macOS for one in Settings → Places";
/// The product feature Windows and Android sandboxes, and every sandbox's
/// screen, are offered with ([`crate::features`]). Where a hub does not offer
/// it, a job on either is refused before the record is told.
pub const SANDBOX_SCREENS_FEATURE: &str = "sandbox_screens";
/// Why a Windows job has nowhere to run. It names no switch: Settings has
/// none for Windows until [`SANDBOX_SCREENS_FEATURE`] is shown.
pub const NO_WINDOWS_PROVIDER: &str = "no heavy-job sandbox provider allows Windows";
/// Why an Android job has nowhere to run.
pub const NO_ANDROID_PROVIDER: &str = "no heavy-job sandbox provider has Android sandboxes";

// What a sandbox job brings back from its sandbox's work folder once its
// command exits 0, before the sandbox is destroyed: packed there, read
// back by the hub (size and SHA-256 checked), sent to the thread's
// machine (checked again) and unpacked there. Only regular files come
// back: never a link, a device or anything outside the work folder. (No
// doc comment: its field `pull` says what a model reads of it.)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobPull {
    /// 1-32 in the work folder; past 384 MiB: `keep`, split.
    ///
    /// Never absolute, `~` or `..`. The most is all of one job's together
    /// ([`SANDBOX_ARCHIVE_MOST`]): past it, keep the sandbox and have
    /// later jobs in it pull the rest.
    pub paths: Vec<String>,
    /// Else `folder` or the thread's. Outside own/working folder: asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Why a sandbox job runs on the provider it runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlacementReason {
    /// The job named its provider or its sandbox.
    Pinned,
    /// The first provider for heavy jobs took it.
    Primary,
    /// The providers ahead were full, or out of capacity.
    Overflow,
    /// The providers ahead failed or could not be run.
    Failover,
}

impl PlacementReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PlacementReason::Pinned => "pinned",
            PlacementReason::Primary => "primary",
            PlacementReason::Overflow => "overflow",
            PlacementReason::Failover => "failover",
        }
    }
}

/// Where a sandbox job runs, and why there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobPlacement {
    pub provider: SandboxProviderId,
    pub reason: PlacementReason,
}

/// As `{}` reads: a new sandbox, sent the folder, destroyed once it ends.
impl Default for JobSandbox {
    fn default() -> Self {
        JobSandbox { provider: None, providers: None, sandbox: None, folder: None, upload: true, image: None, keep: false, snapshots: None, timeout_s: None, overflow: true, from: None, ttl_s: None, pull: None, size: None, vcpu: None, ram_gb: None, gpu: None, reuse_verified: true, force: false, priority: JobPriority::Normal, os: None }
    }
}

/// How long a green run's receipt may stand in for running the same
/// command on the same tree again: a day.
pub const RECEIPT_FRESH_MS: i64 = 24 * 60 * 60 * 1000;

/// A job's command as receipts match it: exactly the bytes its sandbox
/// runs. The record keeps (and the hub runs) a job's command trimmed at
/// both ends (`job.start`), so this trims it the same way and touches
/// nothing else: never a line's trailing whitespace, a line ending, an
/// escaped space or a trailing `\` (each may change what `sh` does), so
/// two commands match only when they run alike.
pub fn normalized_command(command: &str) -> String {
    command.trim().to_owned()
}

impl JobSandbox {
    /// How long it may run, in seconds.
    pub fn timeout(&self) -> u32 {
        self.timeout_s.unwrap_or(SANDBOX_JOB_DEFAULT_S)
    }

    /// The seconds a job in a sandbox a job kept needs of what is left of
    /// that sandbox's time to live: its time out, and the time it may take
    /// to bring files back ([`JobSandbox::check`]'s margin).
    pub fn reuse_needs_s(&self) -> u32 {
        let pull = if self.pull.is_some() { SANDBOX_PULL_MOST_S } else { 0 };
        self.timeout().saturating_add(pull)
    }

    /// Why this job, in the sandbox `id` a job kept with `left_ms` of its
    /// time to live left, would outlive it, if it would: the provider ends
    /// the sandbox then, whatever runs in it. The record refuses such a job
    /// when it is started, and the hub again just before it runs (its time
    /// may have run while it waited for its turn).
    pub fn kept_reuse_refusal(&self, id: &str, left_ms: crate::Millis) -> Option<String> {
        let need = self.reuse_needs_s();
        if left_ms <= 0 {
            return Some(format!("the sandbox `{id}` reached the time to live its job kept it for, and its provider ended it: run the job in a new sandbox"));
        }
        if left_ms >= crate::Millis::from(need).saturating_mul(1_000) {
            return None;
        }
        let left = if left_ms < 1_000 { "less than 1s".to_owned() } else { format!("{}s", left_ms / 1_000) };
        let pull = if self.pull.is_some() { format!(" and {SANDBOX_PULL_MOST_S}s to bring files back") } else { String::new() };
        Some(format!("the sandbox `{id}` has {left} of its time to live left, less than this job's {}s (`timeout_s`){pull}: lower `timeout_s`, or run the job in a new sandbox", self.timeout()))
    }

    /// The base a new sandbox starts from; `default`, case aside, is
    /// always the one [`SANDBOX_IMAGE_DEFAULT`].
    pub fn image(&self) -> &str {
        self.image.as_deref().map(str::trim).filter(|i| !i.is_empty() && !i.eq_ignore_ascii_case(SANDBOX_IMAGE_DEFAULT)).unwrap_or(SANDBOX_IMAGE_DEFAULT)
    }

    /// Whether a green run of this job may be kept as a receipt for its
    /// tree and command: it sends its folder (the tree it ran on is known)
    /// to a new sandbox (one already running holds whatever earlier jobs
    /// left there), and it is given no secrets (its environment is not
    /// only its tree, command and base).
    pub fn receipts(&self, has_secrets: bool) -> bool {
        self.upload && self.sandbox.is_none() && !has_secrets
    }

    /// Whether this job takes a fresh green receipt instead of running:
    /// one that may be kept as one ([`JobSandbox::receipts`]), not kept
    /// (a kept sandbox is wanted for itself), bringing no files back
    /// (`pull`: a reuse brings nothing back), not `force`d, and not opted
    /// out (`reuse_verified: false`). A routine's run never reuses either
    /// (the hub checks that: it exists to run again).
    pub fn reuses(&self, has_secrets: bool) -> bool {
        self.receipts(has_secrets) && !self.keep && self.pull.is_none() && self.reuse_verified && !self.force
    }

    /// The environment a receipt is for, beside its tree and command: the
    /// provider it was pinned to, or the ones it was held to (`providers`,
    /// whatever their order; one alone reads as a pin to it), else `auto`
    /// for the workspace's providers for heavy jobs; the base its sandbox
    /// starts from and the warm base it boots from (`from`), by name: a base
    /// whose content changes under one name is the caller's to opt out of
    /// (`reuse_verified: false`).
    /// A size, vCPUs, RAM, GPU or an OS other than Linux asked for is part of
    /// it too: such a run never stands in for a default or Linux one.
    pub fn receipt_env(&self) -> String {
        let provider = match (&self.provider, &self.providers) {
            (Some(named), _) => named.to_string(),
            (None, Some(listed)) => {
                let mut ids: Vec<&str> = listed.iter().map(|id| id.as_str()).collect();
                ids.sort_unstable();
                ids.join(",")
            }
            (None, None) => "auto".into(),
        };
        let named = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
        let mut env = format!("{provider}|{}", self.image());
        if let Some(from) = named(&self.from) {
            env.push_str(&format!("|from={from}"));
        }
        if let Some(size) = named(&self.size) {
            env.push_str(&format!("|size={size}"));
        }
        if let Some(vcpu) = self.vcpu {
            env.push_str(&format!("|vcpu={vcpu}"));
        }
        if let Some(ram) = self.ram_gb {
            env.push_str(&format!("|ram={ram}"));
        }
        if let Some(gpu) = named(&self.gpu) {
            env.push_str(&format!("|gpu={gpu}"));
        }
        match self.target_os() {
            SandboxOs::Linux => {}
            os => env.push_str(&format!("|os={}", os.as_str())),
        }
        env
    }

    /// Whether a provider's own default template
    /// ([`SandboxProvider::default_image`]) is what a new sandbox for it
    /// starts from there: it names no base, warm base or running sandbox,
    /// and asks for a Linux sandbox with no GPU (any other has its own).
    pub fn takes_default_image(&self) -> bool {
        self.sandbox.is_none() && self.from.is_none() && self.gpu.is_none() && self.target_os() == SandboxOs::Linux && self.image() == SANDBOX_IMAGE_DEFAULT
    }

    /// As [`JobSandbox::receipt_env`], on the providers it may run on: with
    /// the default template of each that has one, where the job would start
    /// from it. One set, changed or cleared is another environment, so a
    /// run on one template never stands in for one on another. The same
    /// whatever order the providers are in.
    pub fn receipt_env_on<'a>(&self, candidates: impl IntoIterator<Item = &'a SandboxProvider>) -> String {
        let mut env = self.receipt_env();
        if self.takes_default_image() {
            let mut defaults: Vec<String> = candidates.into_iter().filter_map(|p| Some(format!("|default@{}={}", p.id, p.default_base()?))).collect();
            defaults.sort();
            env.extend(defaults);
        }
        env
    }

    /// What its sandbox runs: its `os`, else Linux. One that names none is
    /// refused by [`JobSandbox::check`] before this is read of it.
    pub fn target_os(&self) -> SandboxOs {
        self.os.as_deref().and_then(SandboxOs::parse).unwrap_or_default()
    }

    /// Whether what it runs on is offered with [`SANDBOX_SCREENS_FEATURE`]:
    /// Windows or Android.
    pub fn needs_screens_feature(&self) -> bool {
        matches!(self.target_os(), SandboxOs::Windows | SandboxOs::Android)
    }

    /// Whether it asks for a macOS sandbox (`os: "macos"`, case and spaces
    /// aside).
    pub fn macos(&self) -> bool {
        self.target_os() == SandboxOs::Macos
    }

    /// Whether the sandbox it runs in is destroyed once it ends: one made
    /// for it, and not kept.
    pub fn destroys(&self) -> bool {
        self.sandbox.is_none() && !self.keep
    }

    /// Whether the sandbox made for it goes without background snapshots:
    /// as `snapshots` says, else only one the job does not keep (one kept
    /// may be stopped and resumed, which needs them).
    pub fn without_snapshots(&self) -> bool {
        !self.snapshots.unwrap_or(self.keep)
    }

    /// Whether the job as asked may run on `provider`: the one it names,
    /// else one of those it lists (`providers`), else any.
    pub fn allows_provider(&self, provider: &SandboxProviderId) -> bool {
        match (&self.provider, &self.providers) {
            (Some(named), _) => named == provider,
            (None, Some(listed)) => listed.contains(provider),
            (None, None) => true,
        }
    }

    /// Why its `providers`, where it lists any, is no list to hold it to:
    /// beside a `provider` or a running `sandbox` (each on one provider
    /// already), empty, too long, or naming one twice.
    fn providers_ok(&self) -> Result<(), String> {
        let Some(listed) = &self.providers else { return Ok(()) };
        if self.provider.is_some() {
            return Err("name `provider` or `providers`, not both".into());
        }
        if self.sandbox.is_some() {
            return Err("a sandbox already running is on one provider: name `provider`, not `providers`".into());
        }
        if listed.is_empty() {
            return Err("name at least one provider in `providers`, or leave it out".into());
        }
        if listed.len() > crate::targets::SANDBOX_CHAIN_MOST {
            return Err(format!("`providers` names at most {} providers", crate::targets::SANDBOX_CHAIN_MOST));
        }
        if let Some((_, twice)) = listed.iter().enumerate().find(|(at, id)| listed[..*at].contains(id)) {
            return Err(format!("`providers` names `{twice}` more than once"));
        }
        Ok(())
    }

    /// What a job's sandbox must be, before anything is made: a sandbox id
    /// a plugin cannot take for an option, a folder a task could name, a
    /// base's name on one line, and a time it may run within the most.
    pub fn check(&self) -> Result<(), String> {
        self.check_for(None)
    }

    /// As [`JobSandbox::check`], for a job of `own_thread`: never a whole
    /// volume ([`crate::node_files::whole_volume`]), which its pack would
    /// refuse; the folder it sends may be inside that thread's own folder
    /// in Pill's state
    /// (`~/.pill/node/threads/<own_thread>`,
    /// [`crate::node_files::own_thread_workspace_path`]), as [`pack_line`]
    /// lets it; never another thread's, nor anything else of Pill's state.
    /// A path refused is told by the argument that named it
    /// (`sandbox.folder`, `sandbox.pull.to`), as it was given: never made
    /// absolute from a base nobody named.
    pub fn check_for(&self, own_thread: Option<&str>) -> Result<(), String> {
        // First: a `folder` with `upload: false` is never sent, so no rule
        // for a folder sent applies; the caller hears the real conflict.
        if !self.upload && self.folder.is_some() {
            return Err(FOLDER_NOT_UPLOADED.into());
        }
        if let Some(id) = &self.sandbox {
            sandbox_id_ok(id)?;
        }
        self.providers_ok()?;
        if let Some(folder) = &self.folder {
            crate::node_files::task_paths_ok_for(std::slice::from_ref(folder), own_thread).map_err(|why| format!("the folder sent to a sandbox: in `sandbox.folder`, {why}"))?;
            // Its pack refuses one by its real path, whoever gave it: never
            // asked, never run.
            if crate::node_files::whole_volume(folder) {
                return Err(format!("the folder sent to a sandbox: `{}` (`sandbox.folder`) {VOLUME_SAID}", crate::node_files::normal_path(folder).unwrap_or_default()));
            }
        }
        if let Some(image) = &self.image {
            let image = image.trim();
            if image.is_empty() {
                return Err("name the sandbox's base (`image`), or leave it out".into());
            }
            if image.chars().count() > SANDBOX_IMAGE_MOST {
                return Err(format!("a sandbox's base is named in at most {SANDBOX_IMAGE_MOST} characters"));
            }
            if image.starts_with('-') || image.chars().any(char::is_control) {
                return Err(format!("`{}` is not a sandbox's base", image.escape_debug()));
            }
        }
        match self.timeout_s {
            Some(0) => return Err("a sandbox job runs for at least a second (`timeout_s`)".into()),
            Some(s) if s > SANDBOX_JOB_MOST_S => return Err(format!("a sandbox job runs for at most {SANDBOX_JOB_MOST_S} seconds (six hours)")),
            _ => {}
        }
        if self.sandbox.is_some() && self.image.is_some() {
            return Err("a sandbox already running has its base: name the sandbox or the base, not both".into());
        }
        if self.sandbox.is_some() && self.keep {
            return Err("a sandbox already running is never destroyed by a job: leave out `keep`".into());
        }
        if self.sandbox.is_some() && self.snapshots.is_some() {
            return Err("a sandbox already running keeps its snapshot setting: leave out `snapshots`".into());
        }
        if let Some(from) = &self.from {
            if self.sandbox.is_some() {
                return Err("a sandbox already running has its base: name the sandbox or a warm base (`from`), not both".into());
            }
            base_name_ok(from, "warm base (`from`)")?;
        }
        if let Some(ttl) = self.ttl_s {
            if self.sandbox.is_some() {
                return Err("a sandbox already running keeps its own time to live: leave out `ttl_s`".into());
            }
            if !(SANDBOX_TTL_LEAST_S..=SANDBOX_TTL_MOST_S).contains(&ttl) {
                return Err(format!("a sandbox lives {SANDBOX_TTL_LEAST_S} to {SANDBOX_TTL_MOST_S} seconds (`ttl_s`, eight hours at most)"));
            }
            let pull = if self.pull.is_some() { SANDBOX_PULL_MOST_S } else { 0 };
            if ttl < self.timeout() + pull {
                let and_pull = if pull > 0 { format!(" and the {pull} s its pull may take") } else { String::new() };
                return Err(format!("a sandbox lives at least as long as its job may run: `ttl_s` {ttl} is under `timeout_s` {} (an hour when left out){and_pull}", self.timeout()));
            }
        }
        for (word, name) in [(&self.size, "size"), (&self.gpu, "gpu")] {
            if let Some(word) = word {
                if self.sandbox.is_some() {
                    return Err(format!("a sandbox already running has its size: leave out `{name}`"));
                }
                base_name_ok(word, &format!("{name} (`{name}`)"))?;
            }
        }
        if self.size.is_some() && (self.vcpu.is_some() || self.ram_gb.is_some()) {
            return Err("ask a named size or numbers, not both: leave out `size`, or `vcpu` and `ram_gb`".into());
        }
        if let Some(os) = &self.os {
            let Some(named) = SandboxOs::parse(os) else {
                return Err(format!("`os` is `{OS_LINUX}`, `{OS_MACOS}`, `{OS_WINDOWS}` or `{OS_ANDROID}`, not `{}`", os.trim().escape_debug()));
            };
            if let Some(why) = named.no_gpu().filter(|_| self.gpu.is_some()) {
                return Err(why);
            }
        }
        for (n, name) in [(self.vcpu, "vcpu"), (self.ram_gb, "ram_gb")] {
            if let Some(n) = n {
                if self.sandbox.is_some() {
                    return Err(format!("a sandbox already running has its size: leave out `{name}`"));
                }
                if !(1..=SANDBOX_SIZE_MOST).contains(&n) {
                    return Err(format!("`{name}` is 1 to {SANDBOX_SIZE_MOST}"));
                }
            }
        }
        if let Some(pull) = &self.pull {
            pull.check(own_thread)?;
            if let Some(to) = self.pull_to() {
                if let Some(why) = pull_dest_refused(to, &pull.paths) {
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    /// Where a job's `pull` lands on the thread's machine: `pull.to`, else
    /// the folder sent, else none (the thread's own folder, where its
    /// machine runs the unpack).
    pub fn pull_to(&self) -> Option<&str> {
        let pull = self.pull.as_ref()?;
        pull.to.as_deref().or(self.folder.as_deref().filter(|_| self.upload))
    }

    /// Whether the job touches the thread's machine: it sends a folder from
    /// there, or brings files back to it.
    pub fn on_machine(&self) -> bool {
        self.upload || self.pull.is_some()
    }
}

impl JobPull {
    /// What a pull must be before anything runs: 1 to [`PULL_PATHS_MOST`]
    /// paths, each relative to the work folder and inside it as written
    /// (no `..` part, none absolute or under `~`, none an option, none
    /// holding a NUL or a line break); and a destination a job may send
    /// from ([`JobSandbox::check_for`]'s rules for `folder`).
    pub fn check(&self, own_thread: Option<&str>) -> Result<(), String> {
        if self.paths.is_empty() || self.paths.len() > PULL_PATHS_MOST {
            return Err(format!("a pull names 1 to {PULL_PATHS_MOST} paths (`pull.paths`)"));
        }
        for path in &self.paths {
            pull_path_ok(path)?;
        }
        if let Some(to) = &self.to {
            crate::node_files::task_paths_ok_for(std::slice::from_ref(to), own_thread).map_err(|why| format!("the folder a pull lands in: in `sandbox.pull.to`, {why}"))?;
            if crate::node_files::whole_volume(to) {
                return Err(format!("the folder a pull lands in: `{}` (`sandbox.pull.to`) {VOLUME_SAID}", crate::node_files::normal_path(to).unwrap_or_default()));
            }
        }
        Ok(())
    }
}

/// Why files a pull brings back may never land in `to`, if they may not:
/// `to` itself, or `to/<path>` for any path it names, is never written for
/// anyone, the member too ([`crate::wire::write_path_refused`]: a folder of
/// keys or logins, a shell's startup file, `.git` and the folders a system
/// or tool runs files from, the system's own folders and those on the
/// `PATH`). Checked as named here; the hub checks each file it hands on,
/// and the thread's machine each by its real path ([`pull_unpack_line`]).
///
/// Each is a folder files land in ([`crate::wire::write_folder_refused`]),
/// so a thread's own folder in Pill's state may be `to` itself, or what
/// `.` lands in; a file landing in it is held to a save's own rules.
pub fn pull_dest_refused(to: &str, paths: &[String]) -> Option<String> {
    let to = to.trim_end_matches('/');
    let refused = |folder: &str| crate::wire::write_folder_refused(folder).or_else(|| crate::wire::write_path_refused(&format!("{folder}/x")));
    if let Some(why) = refused(to) {
        return Some(format!("the folder a pull lands in: `{}` is never written: {why}", to.escape_debug()));
    }
    for path in paths {
        let rel = path.trim().trim_start_matches("./").trim_end_matches('/');
        let at = format!("{to}/{rel}");
        // As itself, and as a folder files land in (`.` lands them in `to`
        // itself, as a folder named lands them below it).
        if let Some(why) = refused(&at) {
            return Some(format!("a pulled path lands where nothing is written: `{}`: {why}", at.escape_debug()));
        }
    }
    None
}

/// The DOS device names Windows keeps in every folder, beside `COM` and
/// `LPT` with a digit: a file of this name, with any extension, is the
/// device there, never a file.
const DOS_DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Why one part of a pulled path is not the name it reads as on Windows, if
/// it is not: a drive or a file's hidden stream (`:`), a character Windows
/// reserves, a trailing dot or space (which it drops, so `.git.` is `.git`),
/// or a DOS device. The rule of pill-platform's `check_windows_name`, which
/// this crate does not depend on; the hub's tests hold the two to the same
/// answers.
fn not_a_windows_name(part: &str) -> Option<&'static str> {
    if part.contains(':') {
        return Some("a `:` names a drive or a file's hidden stream on Windows");
    }
    if part.contains(['\\', '*', '?', '"', '<', '>', '|']) {
        return Some("it holds a character no Windows file name does");
    }
    if part.ends_with(['.', ' ']) {
        return Some("a part of it ends with a dot or a space, which Windows drops");
    }
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ').to_uppercase();
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|rest| {
        let mut rest = rest.chars();
        matches!((rest.next(), rest.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    });
    (numbered || DOS_DEVICES.contains(&stem.as_str())).then_some("a part of it is the name of a device on Windows")
}

/// Whether `path` is one a pull may name: relative to the sandbox's work
/// folder and inside it as written, each part a name every system reads the
/// same ([`not_a_windows_name`]). Held to that on every system: a hub on
/// Linux hands files on to a machine that may run Windows. A leading or
/// lone `.` and a trailing `/` are fine.
pub fn pull_path_ok(path: &str) -> Result<(), String> {
    let said = path.escape_debug();
    if path.trim().is_empty() {
        return Err("a pulled path names something: `pull.paths`".into());
    }
    if path.chars().count() > PULL_PATH_MOST {
        return Err(format!("a pulled path is at most {PULL_PATH_MOST} characters"));
    }
    if path.chars().any(char::is_control) {
        return Err(format!("`{said}` holds a NUL, a line break or another control character: a pulled path never does"));
    }
    if path.starts_with('/') || path.starts_with('~') || path.starts_with('\\') {
        return Err(format!("`{said}` is not relative to the sandbox's work folder: a pulled path never starts with `/` or `~`"));
    }
    if path.starts_with('-') {
        return Err(format!("`{said}` starts with `-`: a pulled path is never read as an option"));
    }
    if path.split(['/', '\\']).any(|part| part == "..") {
        return Err(format!("`{said}` leaves the sandbox's work folder: a pulled path never holds `..`"));
    }
    if path.contains('\\') {
        return Err(format!("`{said}` holds a backslash: a pulled path parts its folders with `/`"));
    }
    if let Some(why) = path.split('/').filter(|part| !part.is_empty() && *part != ".").find_map(not_a_windows_name) {
        return Err(format!("`{said}` is not a name every machine can hold: {why}"));
    }
    Ok(())
}

/// A base's name (`image`, `from`) on one line, never an option.
fn base_name_ok(name: &str, what: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("name the sandbox's {what}, or leave it out"));
    }
    if name.chars().count() > SANDBOX_IMAGE_MOST {
        return Err(format!("a sandbox's {what} is named in at most {SANDBOX_IMAGE_MOST} characters"));
    }
    if name.starts_with('-') || name.chars().any(char::is_control) {
        return Err(format!("`{}` is not a sandbox's {what}", name.escape_debug()));
    }
    Ok(())
}

/// Text quoted for `sh`.
pub fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The folders whose names, anywhere in a path, hold secrets or what runs
/// on its own ([`crate::node_files::SECRET_FOLDERS`]), as an extended regular
/// expression in lower case, over a path lowered as it is matched.
fn secret_names_re() -> String {
    let escape = |part: &str| part.chars().map(|c| if c.is_ascii_alphanumeric() || c == ' ' || c == '_' || c == '-' { c.to_string() } else { format!("\\{c}") }).collect::<String>();
    let mut alternatives: Vec<String> = crate::node_files::SECRET_FOLDERS.iter().map(|parts| format!("(^|/){}(/|$)", parts.iter().map(|p| escape(&p.to_ascii_lowercase())).collect::<Vec<_>>().join("/"))).collect();
    // The archives being made beside the thread's own files.
    alternatives.push("(^|/)\\.pill/sandbox-".into());
    alternatives.join("|")
}

/// Those of [`secret_names_re`] that are Pill's own housekeeping (the
/// archives it makes, and the homes it makes for a thread's harnesses,
/// [`crate::node_files::THREAD_OVERLAYS`]): left out of a pack as the rest
/// are, but never named in what it says it left out, as nobody put them
/// there to be sent.
fn quiet_secret_names_re() -> &'static str {
    "(^|/)\\.pill/sandbox-|(^|/)\\.pill-overlays(/|$)"
}

/// The `awk` program that takes the paths a pack listed (`$p/<name>`, one a
/// line) and prints those it sends, as `./<name>`. One whose lowered path
/// matches `RE` ([`secret_names_re`]) is never printed; unless it matches
/// `QRE` too ([`quiet_secret_names_re`]) it is counted, once however often
/// it is listed (Git lists a file in conflict once a side), and the file
/// `DROP` is written one line saying how many there were and the first five,
/// by their names in the folder: never the folder's own path (`P`), never
/// what they hold. A control character in a name is said as `?`, and a name
/// past 120 bytes is cut, never inside a character. Run with `LC_ALL=C`, it
/// reads bytes; it keeps to what `mawk`, `gawk` and a Mac's `awk` share.
const PACK_NAMES_AWK: &str = concat!(
    r#"BEGIN { p = ENVIRON["P"]; n = length(p); re = ENVIRON["RE"]; quiet = ENVIRON["QRE"]; drop = ENVIRON["DROP"] } "#,
    r#"substr($0, 1, n) != p { next } "#,
    r#"{ rel = substr($0, n + 1); low = tolower($0) } "#,
    r#"low !~ re { print "./" rel; next } "#,
    r#"low ~ quiet || (rel in seen) { next } "#,
    r#"{ seen[rel] = 1; if (++d > 5) next; gsub(/[\001-\037\177]/, "?", rel); "#,
    r#"if (length(rel) > 120) { m = 117; while (m > 1 && substr(rel, m + 1, 1) ~ /[\200-\277]/) m--; rel = substr(rel, 1, m) "..." } "#,
    r#"said = said (d > 1 ? ", " : "") rel } "#,
    r#"END { if (d == 1) print "1 file named as a secret or startup item was not sent: " said > drop; "#,
    r#"else if (d > 1) print d " files named as secrets or startup items were not sent: " said (d > 5 ? " (+" (d - 5) " more)" : "") > drop }"#,
);

/// Why a job naming a `folder` with `upload: false` is refused: `folder`
/// is a folder on the thread's machine to send, never a path in the
/// sandbox to run in, and with `upload` false nothing is sent.
const FOLDER_NOT_UPLOADED: &str = "`folder` is a folder on the thread's machine to upload, not a path in the sandbox, and `upload` is false so nothing is sent: leave out `folder` to run on what the sandbox holds, or leave out `upload` to send it; to work in a folder in the sandbox, `cd` to it in `command`";

/// What a whole volume's pack, and a job sending one, say of it.
const VOLUME_SAID: &str = "is a whole volume: send a folder inside it";

/// The shell function `rp` a pack runs for a folder's real path: the
/// kernel's (`/bin/pwd -P`), not a shell's own `pwd -P`, which in bash
/// keeps a path through a link to `/` as `//…` and a firmlink's spelling
/// (`/System/Volumes/Data/Users/…`) as it is; a leading `//` is put back to
/// `/` where there is no `/bin/pwd`. A line break at the end of the path is
/// printed as part of it, so where one names another folder it is taken as
/// `$(rp && printf x)`, less the `x`: `$(rp)` alone drops it.
fn real_path_fn() -> &'static str {
    "rp() { r=$({ /bin/pwd -P 2>/dev/null || pwd -P; } && printf x) || return 1; r=${r%x}; r=${r%'\n'}; [ -n \"$r\" ] || return 1; \
case \"$r\" in //*) r=\"/${r#\"${r%%[!/]*}\"}\";; esac; printf '%s' \"$r\"; }; "
}

/// The shell function `pe`: says `$1` on stderr, on one line, a control
/// character in it as `?`. A path in what a pack or a pull says is named by
/// whoever writes the folder or the archive, and is read in a terminal;
/// `echo` would send it as it is, and `dash`'s makes one of a `\033` or `\n`
/// spelled out in it too.
const SAY_FN: &str = r#"pe() { printf '%s' "$1" | LC_ALL=C tr '\001-\037\177' '?' >&2; echo >&2; }; "#;

/// The variable a node gives the jobs it runs for a thread: the folder of
/// the thread's own it keeps in its state (`<node data>/threads/<thread>`),
/// which only that thread's reads reach. A pack reads it to tell the
/// thread's own folder, which it may send, from the rest of the node's
/// state, which it never sends. It is not where a pack's archive is
/// written: a thread may work in that very folder, or keep a Git working
/// tree there, so an archive written in it could be packed or taken up by a
/// `git add -A`. Archives go to the thread's own folder for them beside it
/// ([`SANDBOX_PACKS_VAR`]); only a node from before, which gives no such
/// folder, has them written in `.pill` here ([`pack_dir`]).
pub const THREAD_STATE_VAR: &str = "PILL_THREAD_STATE";

/// The variable a node gives the jobs it runs for a thread beside
/// [`THREAD_STATE_VAR`]: the thread's own folder for the archives packed
/// for its sandboxes (`<node data>/sandbox-packs/<thread>`,
/// [`SANDBOX_PACKS_DIR`]). It lies outside the thread's folder in the
/// node's state as well as the folder it works in, so no archive is ever
/// written inside a folder being packed or a Git working tree (a thread
/// whose working folder is its own folder in the node's state, or a
/// worktree kept there), where a `git add -A` could take it up; and the
/// node reads it for that thread alone.
pub const SANDBOX_PACKS_VAR: &str = "PILL_SANDBOX_PACKS";

/// The folder in a node's state that holds each thread's folder of
/// archives packed for its sandboxes ([`SANDBOX_PACKS_VAR`]).
pub const SANDBOX_PACKS_DIR: &str = "sandbox-packs";

/// The variable a node gives the jobs it runs for a thread beside
/// [`SANDBOX_PACKS_VAR`]: its own program, which a pack runs in `tar`'s
/// place ([`SANDBOX_PACKER_ARG`]). `tar` opens each file by its path, so one
/// whose folder is swapped for a link once the names are listed is read from
/// wherever the link leads; the node's program never opens a file through a
/// link. A node from before gives none, and `tar` still packs there.
pub const SANDBOX_PACKER_VAR: &str = "PILL_SANDBOX_PACKER";

/// What a pack gives the node's program ([`SANDBOX_PACKER_VAR`]) before the
/// list of names it is to pack: it writes the gzipped tar of them, from the
/// folder it runs in, to its standard output, and ends as GNU `tar` does
/// (`1`, saying [`TAR_FILE_CHANGED`] of each, where files changed as it read
/// them and nothing else went wrong).
pub const SANDBOX_PACKER_ARG: &str = "sandbox-pack";

/// How old, in minutes, a pack's archive left behind (a pack or a pull
/// that failed or was stopped, its clean-up never reaching the machine)
/// is before the next pack of its thread, or the node's sweep, removes
/// it: well past the most a pack and its pull together take (15 minutes
/// each).
pub const PACK_STALE_MINUTES: u64 = 60;

/// What a pack says, refused, where its node gives the thread no folder
/// of its own in its state ([`THREAD_STATE_VAR`]): a node too old to say
/// where an archive may be written outside the folder it packs.
pub const PACK_NO_STATE_SAID: &str = "this machine runs a Pill node too old to pack a folder for a sandbox: update that machine's Pill node, then start the job again";

/// What a pulled archive's pieces and its unpack say, refused, where the
/// node gives the thread no folder of its own in its state
/// ([`THREAD_STATE_VAR`]): a node too old to say where they may be staged
/// outside the folder they land in ([`pull_piece_line`],
/// [`pull_unpack_line`]).
pub const PULL_NO_STATE_SAID: &str = "this machine runs a Pill node too old to bring a sandbox's files back to it: update that machine's Pill node, then start the job again";

/// What every line run in a thread's folder on its machine starts with (a
/// pack, a pull's pieces, its unpack, their clean-ups: [`pack_dir`]): `PATH`
/// kept to its absolute entries, in their order; the system's own folders
/// where it has none. An empty (`:/usr/bin`) or relative (`.`) entry is taken
/// from the folder a line is in, whose writer could put a `git`, `find` or
/// `tar` there; one after the system's is enough for a program that is not
/// installed (the `git-lfs` Git runs itself). As
/// `pill_git_confine::absolute_only` keeps it, but in the line itself, as the
/// hub sends it to nodes of any version, and by what a shell does without
/// running a program. Never an empty `PATH`, which is the folder again.
const ABSOLUTE_PATH: &str =
    "ap=; pr=\"$PATH:\"; while [ -n \"$pr\" ]; do pd=${pr%%:*}; pr=${pr#*:}; case \"$pd\" in /*) ap=\"${ap:+$ap:}$pd\";; esac; done; PATH=${ap:-/usr/bin:/bin}; export PATH; ";

/// Where a pack writes its archive, as `sh` sets `o`: the thread's own
/// folder for them in the node's state ([`SANDBOX_PACKS_VAR`]) where the
/// node gives one, for the same thread as its folder in the node's state
/// ([`THREAD_STATE_VAR`]); else `.pill` in that folder (a node from before
/// [`SANDBOX_PACKS_VAR`]). Never in the folder it runs in, which may be the
/// folder packed or a Git working tree: where the node gives no folder in
/// its state at all, `otherwise` runs (a pack refuses, its clean-up has
/// nothing to remove). It comes first in each line that uses it, so it
/// starts with [`ABSOLUTE_PATH`], before any program is run.
fn pack_dir(otherwise: &str) -> String {
    format!(
        "{ABSOLUTE_PATH}if [ -n \"${THREAD_STATE_VAR}\" ]; then if [ -n \"${SANDBOX_PACKS_VAR}\" ] && [ \"${{{SANDBOX_PACKS_VAR}##*/}}\" = \"${{{THREAD_STATE_VAR}##*/}}\" ]; then o=\"${SANDBOX_PACKS_VAR}\"; else o=\"${THREAD_STATE_VAR}/.pill\"; fi; else {otherwise}; fi"
    )
}

/// [`pack_dir`] for a line that writes beside the thread's packs (a pack,
/// a pulled archive's pieces, its unpack): refused, saying why (`said`:
/// [`PACK_NO_STATE_SAID`] for a pack, [`PULL_NO_STATE_SAID`] for a pull),
/// where the node gives no folder in its state.
fn pack_dir_or_refuse(said: &str) -> String {
    pack_dir(&format!("echo {} >&2; exit {PACK_REFUSED}", sh_quote(said)))
}

/// How a pack sets `x`, the flags its `tar` is given to leave each file's
/// metadata out: those of `--no-xattrs` (extended attributes),
/// `--no-acls`, bsdtar's `--no-mac-metadata` and `--no-fflags` (a Mac's
/// BSD file flags, `SCHILY.fflags`) that this `tar` knows, each with a
/// space before it; none it does not know. Its loop variable is `w`, as
/// `o` is the pack's output folder ([`pack_dir`]).
const PACK_NO_METADATA: &str =
    "x=; for w in --no-xattrs --no-acls --no-mac-metadata --no-fflags; do tar $w --version > /dev/null 2>&1 && x=\"$x $w\"; done;";

/// The line a thread's machine runs (as a job, in the thread's folder) to
/// pack a folder for a sandbox: the thread's own, or `folder`. It refuses a
/// folder that, once links are followed (the kernel's real path,
/// [`real_path_fn`]: the folder, the home and the node's data alike, so no
/// link or other name of a volume hides one), is a whole machine, home or
/// system folder, a whole volume ([`volume_root_case`]), holds the home
/// folder or the node's data, or holds keys, logins or pill's own state
/// (the rules a task's path follows,
/// [`crate::node_files::task_paths_ok`], and an Isolated VM's share); the
/// thread's own folder inside pill's state is its own to send, and no other
/// thread's is: the one its node names ([`THREAD_STATE_VAR`]), else one
/// named for `thread` under `~/.pill`. In a Git repository only what Git
/// keeps is sent (tracked files and new ones it does not ignore);
/// elsewhere, and in a folder below a repository's root Git keeps nothing of
/// ([`PACK_GIT_IGNORED`]),
/// all but `.git`, `target` and `node_modules`. Either way names
/// are listed NUL-separated and each line starts `./`, so a name holding a
/// line break is left out (never split into a line `tar` could take for an
/// option), and `tar` reads the list as names alone where it can
/// (`--verbatim-files-from`). The node's own program packs them where the
/// node names it ([`SANDBOX_PACKER_VAR`]), never through a link whatever
/// changes as it packs, and `tar` only on a node from before. Files are
/// packed without their extended attributes, ACLs, a Mac's own metadata and
/// its file flags, each where `tar` can leave it out ([`PACK_NO_METADATA`]): a Mac's
/// (`com.apple.provenance` on nearly every file) mean nothing in a Linux
/// sandbox, and its GNU tar warns of each one as it unpacks. Folders
/// that hold secrets are left out wherever they are, matched against each
/// name with the folder's own path before it (`$p/<name>`), so a secret
/// named in several parts whose start is the folder itself
/// (`auth.json` in `~/.codex`) is left out too; and so are links'
/// targets and Git submodules. The files left out for their names, tracked
/// by Git or not, are said on stderr once the folder is packed: how many,
/// and the first few by their names in it ([`PACK_NAMES_AWK`]), then what
/// packed it said (the names it did not send, what `tar` warned of), and last
/// anything `find` or Git said as they listed it (each folder they may not
/// read), as the hub shows only the first 4 KiB; a pack that fails says
/// nothing of the files left out, only why, then what those said. The
/// archive is capped as it is written: one
/// past [`SANDBOX_ARCHIVE_MOST`] stops the pack there and then, refused
/// and removed, never left to grow. The gzipped tar is written to the
/// thread's own folder for archives in the node's state, outside any folder
/// it packs or works in ([`SANDBOX_PACKS_VAR`]; `.pill` in its folder in
/// the node's state from a node that gives none: [`pack_dir`]; a node that
/// gives no folder in its state at all is refused, [`PACK_NO_STATE_SAID`],
/// never written in the folder it runs in), archives from there older than
/// [`PACK_STALE_MINUTES`]
/// are removed, and the line ends by printing `pill-pack <size> <sha256>
/// <path>`: the hub reads the file in pieces, checks it whole, and removes
/// it ([`pack_clean_line`]). A folder in a Git working tree says, just
/// before, where in Git it was packed from (`pill-git <head> <tree>
/// <dirty>`, [`pack_git_said`]; a dirty one says why after it, last of
/// all: [`PACK_GIT_DIRTY_SAID`]), read without writing to the repository
/// (no tree object is made, nor the index refreshed); `HEAD` and whether it
/// is dirty are read again once it is packed, so a commit or change made
/// while it packs says dirty ([`PACK_GIT_DIRTY`]). A Git directory or bare
/// repository (no working tree) sends nothing of itself, as before, and
/// says nothing of Git. Git is run without the repository's own config or
/// hooks, and a repository that leads out of its folder is refused
/// ([`PACK_GIT_CONFINE`]); a name that does is left out
/// ([`PACK_NAMES_WITHIN`]). Every program is looked for in the absolute
/// entries of `PATH` alone ([`ABSOLUTE_PATH`]), never in the folder. A pack
/// that ends any other way (refused,
/// failed, or stopped by a signal: `HUP`, `INT`, `TERM`) removes its
/// archive itself as it exits, with the list it was made from: only one
/// that said where it is leaves it for the hub to read.
pub fn pack_line(folder: Option<&str>, thread: &str, archive: &str) -> String {
    pack_line_within(folder, thread, archive, SANDBOX_ARCHIVE_MOST, None)
}

/// What the hub still has of a folder it asks to be packed, so only what it
/// lacks is packed and read ([`pack_line_with_sync`]). Each id is letters,
/// digits, `_` and `-` alone ([`is_pack_sync_id`]): one that is not is left out,
/// and the folder is packed as if it had not been named.
#[derive(Clone, Copy, Debug, Default)]
pub struct PackSyncHint<'a> {
    /// The pack of this folder the hub has. Only with a `next_id`.
    pub base_id: Option<&'a str>,
    /// What this pack is kept under, for the next to name as its base.
    pub next_id: Option<&'a str>,
    /// The signatures of the clean Git trees the hub has
    /// ([`PACK_CLEAN_TREE`]); at most [`PACK_CLEAN_TREES_MOST`] are told.
    pub clean_trees: &'a [String],
    /// Whether the archive may be zstd's ([`PACK_ZSTD_VAR`]): where the
    /// sandbox it is for unpacks that, it is made in a third of gzip's time.
    pub zstd: bool,
}

/// Whether `id` may be named in a synced pack: 1 to [`PACK_SYNC_ID_MOST`]
/// letters, digits, `_` and `-`, so it is one word to a shell and one name
/// in a folder.
pub fn is_pack_sync_id(id: &str) -> bool {
    (1..=PACK_SYNC_ID_MOST).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// As [`pack_line`], told what the hub still has of the folder (`sync`; none:
/// exactly [`pack_line`]). Every refusal and every filter of a pack comes
/// first, as ever: the folder is found and guarded, Git confined, its state
/// read, and the names listed and filtered. Only then may it end sooner:
///
/// - the folder is a clean Git tree the hub has: [`PACK_CLEAN_HIT_SAID`];
/// - nothing changed since the pack the hub has: [`PACK_UNCHANGED_SAID`];
/// - little did: what changed alone is packed, [`PACK_DELTA_SAID`].
///
/// Else, and always on a node from before or one that packs with `tar`, the
/// folder is packed whole ([`PACK_SAID`]), with [`PACK_ID_SAID`] where the next
/// pack may start from it. Where in Git it was packed from is said in each.
pub fn pack_line_with_sync(folder: Option<&str>, thread: &str, archive: &str, sync: Option<&PackSyncHint<'_>>) -> String {
    pack_line_within(folder, thread, archive, SANDBOX_ARCHIVE_MOST, sync)
}

/// How a synced pack signs a clean Git tree: the shell function `cl` leaves in
/// `cs` the SHA-256 (in hex) of the tree's id and a line for each file the
/// pack would send, or nothing where the folder may not be told by one. A
/// line is its name in the folder, its permissions and its size as they are
/// on the disk (`ls -ldn`; a link's: `l`, and its target's length) and its
/// object's id in Git's index, parted by `\001`. So one signature is one set of
/// files: a file whose bytes on the disk are not Git's (line endings, a
/// filter) differs in size from one that has Git's, and the hub, which
/// reckons the same signature from an archive's own bytes before it is ever
/// named, keeps no archive whose files are not the objects they are said to
/// be. Whoever writes a folder can so mislead its own packs alone.
///
/// None for a folder that is not clean, has no commit, sends nothing, or is
/// sparse, nor where Git was told not to look at some file
/// (`assume-unchanged`, `skip-worktree`) or to go by less than all it knows of
/// each (`core.trustctime` off, `core.checkStat=minimal`), so that it may call
/// clean what is not; nor where anything errs, or a file
/// is not in the index.
const PACK_CLEAN_TREE: &str = r#"cl() { cs=; [ "$ig" = 1 ] && [ "$gd" = 0 ] && [ "$gt" != - ] && [ -s "$t" ] || return 1
[ "$(git config --type=bool --get core.sparsecheckout 2>/dev/null)" != true ] && [ "$(git config --type=bool --get core.trustctime 2>/dev/null)" != false ] || return 1
case "$(git config --get core.checkstat 2>/dev/null)" in [Mm][Ii][Nn]*) return 1;; esac
if { git ls-files -v 2>/dev/null || echo S; } | LC_ALL=C grep -q '^[a-zS]'; then return 1; fi
LC_ALL=C sort "$t" > "$t.look" && git ls-files -s -z 2>/dev/null | LC_ALL=C tr '\n\000' '\001\n' > "$t.tree" && [ -s "$t.tree" ] || return 1
{ printf 'tree %s\n' "$gt"; LC_ALL=C tr '\n' '\000' < "$t.look" | LC_ALL=C xargs -0 -n 500 ls -ldn 2>/dev/null | LC_ALL=C awk '
FNR == 1 { f++ }
f == 1 { i = index($0, "\t"); if (!i || split(substr($0, 1, i - 1), w, " ") != 3 || w[3] != "0") bad = 1; o["./" substr($0, i + 1)] = w[2]; next }
f == 2 { name[++n] = $0; next }
{ k++; c = substr($1, 1, 1); if ((c != "-" && c != "l") || !(name[k] in o)) bad = 1; printf "%s\001%s\001%s\001%s\n", substr(name[k], 3), (c == "l" ? "l" : substr($1, 1, 10)), $5, o[name[k]] }
END { if (bad || !n || k != n) exit 1 }' "$t.tree" "$t.look" -; } > "$t.sum" || return 1
cs=$( { sha256sum 2>/dev/null || shasum -a 256; } < "$t.sum" | cut -c1-64); case "$cs" in ''|*[!0-9a-f]*) cs=;; esac; }
"#;

/// The `case` that refuses a whole volume, over `$l` (the folder's real
/// path, from [`real_path_fn`], lowered): `/volumes/<disk>` or
/// `/system/volumes/<volume>`. Through the kernel's real path the data
/// volume's other names are already gone (`/Volumes/Macintosh HD` is `/`),
/// so a folder inside a volume is sent as any.
fn volume_root_case(refuse: &str) -> String {
    format!("case \"$l\" in /volumes/*/*|/system/volumes/*/*) ;; /volumes/?*|/system/volumes/?*) {refuse};; esac; ")
}

/// Bytes, as the member reads them: in MiB when they are whole MiB.
fn in_mib(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes.is_multiple_of(MIB) { format!("{} MiB", bytes / MIB) } else { format!("{bytes} bytes") }
}

/// A folder on the thread's machine as `sh` names it, as a task names it
/// (`~` is the home folder); none for the folder a line runs in.
fn folder_expr(folder: Option<&str>) -> Option<String> {
    Some(match crate::node_files::normal_path(folder?)? {
        f if f == "~" => "\"$HOME\"".to_owned(),
        f => match f.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME\"/{}", sh_quote(rest)),
            None => sh_quote(&f),
        },
    })
}

/// How a pack finds its folder ([`folder_guard`]): `cd` into it (none: the
/// folder it runs in) and set `p` to its real path.
fn pack_locate(folder: Option<&str>) -> String {
    let cd = folder_expr(folder).map(|at| format!("cd {at} || exit {PACK_NO_FOLDER}; ")).unwrap_or_default();
    format!("{cd}p=$(rp && printf x) || exit {PACK_NO_FOLDER}; p=${{p%x}}; ")
}

/// How a pull's unpack finds the folder it lands in ([`folder_guard`]),
/// making nothing: `p` is set to the real path of the nearest folder of it
/// that is there, with the part not made yet after it (so no link can
/// stand in that part); a name on the way that is there and no folder (a
/// file, or a link to nothing) is refused. The folder is made only once
/// every refusal has passed ([`pull_unpack_line`]). `lx` is the folder as
/// named, to tell a link on the way; for the folder the line runs in
/// (`folder` none), the one a member let it land in (`let_in`), which is
/// never gone to: nothing where he let it in none.
fn pull_locate(folder: Option<&str>, let_in: Option<&str>) -> String {
    let Some(at) = folder_expr(folder) else {
        let let_in = folder_expr(let_in).unwrap_or_default();
        return format!("lx={let_in}; p=$(rp && printf x) || exit {PACK_NO_FOLDER}; p=${{p%x}}; ");
    };
    format!(
        "lx={at}; t=\"$lx\"; x=; while [ ! -d \"$t\" ]; do if [ -e \"$t\" ] || [ -L \"$t\" ]; then pe \"pull: $t is not a folder\"; exit {PULL_REFUSED}; fi; \
x=\"/${{t##*/}}$x\"; t=${{t%/*}}; [ -n \"$t\" ] || t=/; done; \
cd \"$t\" || exit {PACK_NO_FOLDER}; r0=$(rp && printf x) || exit {PACK_NO_FOLDER}; r0=${{r0%x}}; [ \"$r0\" = / ] && r0=; p=\"$r0$x\"; [ -n \"$p\" ] || p=/; "
    )
}

/// The `case` patterns of what is never written on a thread's machine
/// ([`crate::wire::write_path_refused`]), over a lowercased absolute path:
/// a shell's startup file by its name, a folder a system or tool runs
/// files from (and a file by its name: `.git` as a file points Git
/// elsewhere), a folder of keys or logins, the system's own folders and
/// those of programs on the `PATH`.
fn write_never_patterns() -> String {
    let mut all: Vec<String> = Vec::new();
    for name in crate::wire::WRITE_NEVER_NAMES {
        all.push(format!("*/{}", sh_quote(&name.to_ascii_lowercase())));
    }
    for folder in crate::wire::WRITE_NEVER_FOLDERS {
        let q = sh_quote(&folder.join("/").to_ascii_lowercase());
        all.push(format!("*/{q}|*/{q}/*"));
    }
    for parts in crate::node_files::SECRET_FOLDERS {
        let q = sh_quote(&parts.join("/").to_ascii_lowercase());
        all.push(format!("*/{q}|*/{q}/*"));
    }
    // Absolute, as they are named (`/etc/shadow`).
    for file in crate::node_files::SECRET_FILES {
        let q = sh_quote(&file.to_ascii_lowercase());
        all.push(format!("{q}|{q}/*|{q}.d*"));
    }
    for root in crate::wire::WRITE_NEVER_ROOTS {
        all.push(format!("/{}/*", sh_quote(&root.to_ascii_lowercase())));
    }
    all.push("/private/etc/*".into());
    for prefix in crate::wire::WRITE_NEVER_PREFIXES {
        all.push(format!("/{}/*", sh_quote(&prefix.join("/").to_ascii_lowercase())));
    }
    // The home folder's own `bin` (by its real path, `$hl`, from
    // [`folder_guard`]), never a project's `bin` below it.
    // And its toolchains' (`~/.cargo/bin`, ...), and a coding harness's own
    // settings anywhere (`.claude/settings*.json`, ...), as
    // [`crate::wire::write_path_refused`] refuses them.
    for folder in crate::wire::WRITE_NEVER_HOME_PATH_FOLDERS {
        let q = sh_quote(&folder.join("/"));
        all.push(format!("\"$hl\"/{q}/*|/root/{q}/*"));
    }
    all.push("*/.claude/settings*.json|*/.claude.json|*/.codex/config.toml|*/.gemini/settings.json".into());
    all.push("*/.config/opencode/opencode.json|*/.config/opencode/opencode.jsonc|*/.config/opencode/config.json".into());
    all.join("|")
}

/// What a line runs before it reads or writes a folder on the thread's
/// machine (`locate`: [`pack_locate`], [`pull_locate`]), which sets `p` to
/// its real path ([`real_path_fn`])
/// and refuses one that is a whole machine, home or system folder, a whole
/// volume, holds the home folder or the node's data, or holds keys, logins
/// or pill's own state; the thread's own folder inside pill's state is its
/// own. A line break at the end of any of these paths is part of it, so a
/// folder beside the thread's own that is named as it is but for one is not
/// its own. The rules a pack follows ([`pack_line`]), and a pull's unpack
/// ([`pull_unpack_line`]) as well. Defines `rp` and `pe` ([`SAY_FN`]). Uses `p`, `h`, `l`, `hl`, `s`, `d`, `vt`
/// and `vn`.
///
/// Pill's state is also where integrations keep their temporary files, a
/// browser's cookies among them: `pill-<uid>` and `pill-<uid>-<n>` in
/// `/var/tmp` (the node's `integrations::short_dirs`), any user's, there yet
/// or not, and `/var/tmp` itself, which holds them. By its real path too,
/// where it is a link (macOS's `/private/var/tmp`).
///
/// `before_keys` runs just before the folders of keys and logins are
/// refused: a pull refuses where nothing is ever written there, so a
/// folder that is both (`.git/hooks`) is refused as never written, as the
/// node's own check says it ([`crate::wire::write_path_refused`]).
fn folder_guard(locate: &str, thread: &str, before_keys: &str) -> String {
    let broad = crate::node_files::BROAD.iter().filter(|b| b.starts_with('/')).map(|b| sh_quote(b)).collect::<Vec<_>>().join("|");
    let mut secret: Vec<String> = crate::node_files::SECRET_FOLDERS.iter().map(|parts| format!("*/{}/*", sh_quote(&parts.join("/")))).collect();
    for file in crate::node_files::SECRET_FILES {
        secret.push(format!("{q}/|{q}/*|{q}.d*", q = sh_quote(file)));
    }
    let secret = secret.join("|");
    let refuse = |why: &str| format!("{{ pe \"the folder $p {why}\"; exit {PACK_REFUSED}; }}");
    // Its own folder in pill's state, as the lowered path is matched.
    let own = sh_quote(&thread.to_ascii_lowercase());
    format!(
        "{rp}{SAY_FN}{locate}\
h=$(cd \"$HOME\" 2>/dev/null && rp && printf x); h=${{h%x}}; l=$(printf '%sx' \"$p\" | tr 'A-Z' 'a-z'); l=${{l%x}}; hl=$(printf '%sx' \"$h\" | tr 'A-Z' 'a-z'); hl=${{hl%x}}; \
s=; d=; if [ -n \"${THREAD_STATE_VAR}\" ] && mkdir -p \"${THREAD_STATE_VAR}\" && s=$(cd \"${THREAD_STATE_VAR}\" && {{ rp && printf x; }} | tr 'A-Z' 'a-z') && s=${{s%x}} && [ -n \"$s\" ]; then d=${{s%/*}}; d=${{d%/*}}; d=${{d:-/}}; else s=; fi; \
case \"$l\" in {broad}) {whole};; /users/*/*|/home/*/*) ;; /users/*|/home/*) {whole};; esac; \
{volume}\
if [ -n \"$d\" ]; then case \"$d\" in \"$l\"|\"$l\"/*) {state};; esac; case \"$l\" in \"$s\"|\"$s\"/*) ;; \"$d\"/*) {state};; esac; fi; \
if [ -n \"$hl\" ]; then case \"$hl\" in \"$l\"/*) {whole};; esac; \
case \"$l\" in \"$hl\"|\"$hl\"/library) {whole};; esac; \
if [ -n \"$s\" ]; then case \"$l\" in \"$s\"|\"$s\"/*) ;; \"$hl\"/.pill|\"$hl\"/.pill/*) {state};; esac; \
else case \"$l\" in \"$hl\"/.pill/*/threads/{own}|\"$hl\"/.pill/*/threads/{own}/*) ;; \"$hl\"/.pill|\"$hl\"/.pill/*) {state};; esac; fi; fi; \
for vt in \"$(cd /var/tmp 2>/dev/null && rp | tr 'A-Z' 'a-z')\" /var/tmp /private/var/tmp; do [ -n \"$vt\" ] || continue; \
case \"$l\" in \"$vt\") {state};; \"$vt\"/pill-[0-9]*) ;; *) continue;; esac; \
vn=${{l#\"$vt\"/pill-}}; vn=${{vn%%/*}}; case \"$vn\" in *[!0-9-]*|*-|*-*-*) ;; *) {state};; esac; done; \
{before_keys}case \"$l/\" in {secret}) {keys};; esac; ",
        rp = real_path_fn(),
        whole = refuse("is a whole machine, home or system folder, or holds the home folder"),
        state = refuse("holds pill's own state"),
        keys = refuse("holds keys or logins"),
        volume = volume_root_case(&refuse(VOLUME_SAID)),
    )
}

/// How a pack in a Git working tree sets `gd` to `1` where the folder it
/// packs holds changes Git does not keep yet (`git status`, scoped to the
/// folder, new files Git does not ignore counted whatever the user's
/// `status.showUntrackedFiles`): read without refreshing the index
/// (`GIT_OPTIONAL_LOCKS=0`), and failing closed: a `git status` that errs
/// says dirty. Submodules are left out (`--ignore-submodules=all`), as a
/// pack never sends them. Run before the folder is listed and again once it
/// is packed, so a change made while it packs says dirty too.
/// The lines `git status` printed (up to one past [`PACK_GIT_DIRTY_MOST`],
/// quoted as ASCII: `core.quotePath=true`) are kept in `gs`, printed as
/// [`PACK_GIT_DIRTY_SAID`] lines after [`PACK_SAID`]; one that erred says
/// `git status failed`.
const PACK_GIT_DIRTY: &str = concat!(
    "gs=$( { GIT_OPTIONAL_LOCKS=0 git -c core.quotePath=true status --porcelain --untracked-files=normal --ignore-submodules=all -- . 2>/dev/null || echo 'git status failed'; } | head -n 9); ",
    "[ -n \"$gs\" ] && gd=1;"
);

/// How a pack in a Git working tree whose folder Git keeps nothing of
/// (every file in it ignored: the folder itself or one around it in
/// `.gitignore`, `.git/info/exclude` or the user's excludes, `dir/*`, a
/// `.gitignore` of `*` in it, or only ignored files and folders below it)
/// packs it as a folder outside Git: `git ls-files` listed nothing of it,
/// and an empty archive is never what a folder named to be sent means. Run
/// once the Git list is written to `$t` and still empty: the folder is
/// listed again as outside Git, through the same filters (`pn`), and if
/// that finds files it is packed as outside Git and says nothing of Git
/// (`ir=0; ig=0`). Only a working tree (`ig=1`) falls back, never a Git
/// directory or bare repository (`ir=1`, `ig=0`), which sends nothing of
/// itself; nor a repository's root (`git rev-parse --show-prefix` empty, or
/// erring), which no ignore rule names, so a fresh repository holding only
/// ignored files sends nothing of them and still says where in Git it is.
/// A folder Git keeps any file of stays in Git and sends what Git keeps;
/// so does one Git keeps anything of that the list leaves out (a
/// submodule, or a repository nested in it and not yet added, which `pn`
/// drops as folders): its emptiness is read from `git ls-files` itself,
/// failing closed (a `git ls-files` that errs never falls back), so the
/// working tree of a submodule or nested repository, with what it ignores,
/// is never sent as outside Git.
const PACK_GIT_IGNORED: &str = "if [ \"$ig\" = 1 ] && [ ! -s \"$t\" ] && [ -z \"$( { git ls-files -co --exclude-standard 2>/dev/null || echo x; } | head -n 1)\" ] && [ -n \"$(git rev-parse --show-prefix 2>/dev/null)\" ]; then pw | pn; if [ -s \"$t\" ]; then ir=0; ig=0; fi; fi; ";

/// What GNU `tar` ends its line with for a file whose times moved while it
/// read it, in English ([`pack_line_within`] asks it for that), as a pattern;
/// the node's own program says the same ([`SANDBOX_PACKER_ARG`]).
pub const TAR_FILE_CHANGED: &str = ": file changed as we read it$";

/// The shell functions a pack keeps Git to the folder with, in the way of
/// `pill-git-confine` (its crate docs say why): whoever writes the folder (an
/// Isolated VM's guest, an untrusted clone) writes its `.git` too, whose
/// config names programs Git runs by itself, whatever settings are turned
/// off. It is done in the line itself, as the hub sends the line to nodes of
/// any version. `gi`, run once the folder is found (`p`, its real path) and
/// before any Git is, answers:
///
/// - `0`: a working tree. From here on every `git` of the line runs in it by
///   a common folder of our own (`gp`, in the machine's temporary folder,
///   which the pack removes): a config we wrote ([`PACK_GIT_CONFIG`]), and
///   links to what of the repository's is only data. Its own config is never
///   opened by Git, nor are its hooks run.
/// - `1`: in no repository, or one Git would not read either (no Git here, a
///   `.git` file that leads to none): packed as a folder outside Git.
/// - `2`: refused, saying why: its `.git` leads out to a repository that does
///   not name the folder back, a part of it is not in it (a link, a pipe,
///   objects borrowed from any other folder) or cannot be looked through, or
///   what it ignores cannot be told (its config includes a file that is not
///   in it, or one on a condition, or names an excludes file that is not in
///   it). Never packed as outside Git, which would send what Git ignores.
/// - `3`: a Git directory or bare repository, which sends nothing of itself:
///   no Git is run.
///
/// The others: `gm` a small file's text, never through a link, and none with
/// a NUL in it, where Git would read the name as ending; `gr` whether a path
/// leads to a file of the repository's (or in `$2` or `$3`), left in `gy`, each `..`
/// taken where the links before it lead (`cd -P`), as the system takes it,
/// and a line break at a name's end kept; `gc` a Git folder's common one;
/// `gv` whether a folder is a Git folder; `gf` where a folder's repository is
/// (`<git folder>`, `<common folder>`, `<working tree>`, a line each); `gb`
/// whether one led out to names the folder back;
/// `gk` and `ga` whether a repository is whole in itself (`gwhole`: `gk`,
/// looked again up to twice, as a commit or a branch switched meanwhile
/// removes folders under it); `ggit` a Git that is in no repository parsing
/// the config it is given the bytes of, including nothing (`9` where it has no
/// such setting); `gg` one of its config files by it, `1` where it has no
/// such setting, more where it could not be read.
///
/// `gflat` is one config file with what it includes (`include.path`) in the
/// include's place, in the order Git reads them, a line for each setting as
/// [`PACK_GIT_CONFIG`] takes it (what was a `\001` is a `\002`, so that the
/// first `\001` always ends the key). Git opens none of them: each is a
/// regular file of the repository's (`gr`) or its working tree's, of 1 MiB at
/// most, parsed by `gg`. A relative one is beside the file that names it, as
/// that one was named, not where a link led. As Git does, it leaves out:
///
/// - one that is not there, where that much can be told inside the repository
///   (`gnone`: no folder on the way leads out);
/// - in an included file, what Git reads from the repository's own config
///   files alone, as it finds the repository (`extensions.*`, `core.bare`,
///   `core.worktree`).
///
/// What the common config of a linked worktree includes, and what that
/// includes, may be in the main working tree too (`gmain`), as Git takes the
/// usual `include.path = ../.gitconfig` to be: the folder a common folder
/// named `.git` is in, only where the repository's own config files, without
/// what they include, say neither that it is bare nor that its working tree is
/// elsewhere (`gmt`, of `config` and of the main one's `config.worktree`, where
/// Git moves both settings), and our own `gp` is not in it. That
/// `config.worktree` is asked wherever there is one, even where
/// `extensions.worktreeConfig` is off and Git does not read it: one left over
/// that says either, or that `gg` cannot read (a link, a folder), closes the
/// main working tree, and never opens it. Each of the two files has to pass
/// alone, so neither sets right what the other says. Nothing else may be
/// there: not what a worktree's own config includes, nor an excludes file.
///
/// Anything else ends it with a last line `unread` (never a key, which has a
/// dot), `\001` and why (`gno`): a file outside (one in a home folder is, but
/// where the main working tree is that folder or holds it), any named from a
/// home folder (`~`) or from Git's own (`%(prefix)`), a folder, a pipe, a name
/// that is empty or has a control character, any `includeIf`, more than 10
/// deep as Git has it, or more than 32 in all (a character each in `includes`
/// in `gp`, as they are followed in subshells).
/// So does a listing of more than 4 MiB, of one file or of all together (the
/// bytes so far are in `listed` in `gp`, a number alone): Git says a section's
/// whole name again for each key in it, so a config of 1 MiB may list as more
/// than 100 GiB, and the shell holds it. It is cut off as it is read, three
/// bytes past that, as the shell drops the line breaks at its end (two at
/// most): one cut off is always over, and never taken for a whole one.
///
/// `gread` leaves that in `gy`, or says why not: `g3` is then the common
/// config, and `g4` the worktree's own over it, where it has one
/// (`extensions.worktreeConfig`). `gsaid` is what the two say last of one
/// setting, as Git reads a value of its type, left in `gy` (a submodule's
/// sparse checkout moves `core.worktree` to its worktree's), and whether they
/// say anything of it, `g5`: one set to nothing is not one left out; `gurls`
/// where its remotes are, a line each, or that it cannot say (one has a line
/// break in it, which Git still matches); `gshow` a name fit to be said; `gu`
/// a copy of its excludes file (`ge`, where `gj`) in `gp`, which is what Git
/// is given: an empty one where it names none or nothing is there, as Git
/// ignores nothing by it then.
///
/// The repository's config is never written anywhere as it is: a remote's
/// address in it may hold a login, and a pack that is killed (`KILL`) leaves
/// `gp` behind, for a later one to remove once it is [`PACK_STALE_MINUTES`]
/// old. Only the shell's own variables and its pipes hold it. `gn` says why it is refused ([`SAY_FN`]).
///
/// What is checked can still be changed before Git reads it; the config Git
/// is given cannot.
const PACK_GIT_CONFINE: &str = r#"gn() { pe "the folder $p is in a Git repository $1: git is not run there, and nothing is sent"; }
g1=$(printf '\001'); g2=$(printf '\r')
gm() { [ -f "$1" ] && [ ! -L "$1" ] && [ -r "$1" ] && [ "$(wc -c < "$1" | tr -d ' ')" -le 65536 ] && gy=$(head -c 65536 < "$1" | LC_ALL=C tr '\000' '\001') || return 1
case "$gy" in *"$g1"*) return 1;; esac; while :; do case "$gy" in *"$g2"|*'
') gy=${gy%?};; *) break;; esac; done; printf '%s' "$gy"; }
gr() { gy=$1; n=0
while [ -L "$gy" ]; do n=$((n + 1)); [ "$n" -le 20 ] || return 1; gz=$(readlink "$gy" && printf x) || return 1; gz=${gz%x}; gz=${gz%'
'}; [ -n "$gz" ] || return 1; case "$gz" in /*) gy=$gz;; *) gy="${gy%/*}/$gz";; esac; done
[ -f "$gy" ] && gz=$(cd -P "${gy%/*}/" 2>/dev/null && rp && printf x) || return 1; gz=${gz%x}
case "$gz" in *'
'*) return 1;; esac; case "$gz/" in "$gx"/*|"$gq"/*) return 0;; esac; [ -n "$2" ] || return 1; case "$gz/" in "${2%/}"/*) return 0;; esac; [ -n "$3" ] || return 1; case "$gz/" in "${3%/}"/*) return 0;; esac; return 1; }
gc() { if [ -e "$1/commondir" ] || [ -L "$1/commondir" ]; then gy=$(gm "$1/commondir") && [ -n "$gy" ] || return 1; case "$gy" in /*) ;; *) gy="$1/$gy";; esac; (cd -P "$gy" 2>/dev/null && rp); else printf '%s' "$1"; fi; }
gv() { [ -e "$1/HEAD" ] || [ -L "$1/HEAD" ] || return 1; gz=$(gc "$1" && printf x) || return 2; gz=${gz%x}; [ -d "$gz/objects" ] && [ -d "$gz/refs" ]; }
gb() {
if [ -L "$ge/.git" ] || [ ! -f "$ge/.git" ]; then return 1; fi
if [ "${gx%/*}" = "$gq/worktrees" ]; then
gy=$(gm "$gx/gitdir") || return 1; case "$gy" in /*) ;; *) gy="$gx/$gy";; esac
[ "${gy##*/}" = .git ] && [ "$(cd -P "${gy%/*}/" 2>/dev/null && rp && printf x)" = "${at}x" ] || return 1
gy="${ge%/*}/.${ge##*/}.git-common"; if [ -e "$gy" ] || [ -L "$gy" ]; then gy=$(gm "$gy") || return 1; case "$gy" in /*) ;; *) gy="$ge/$gy";; esac; [ "$(cd -P "$gy" 2>/dev/null && rp && printf x)" = "${gq}x" ] || return 1; fi
return 0; fi
[ "$gx" = "$gq" ] || return 1
gy=${ge%/*}; gy=$(gf "${gy:-/}" 2>/dev/null) || return 1
gz=$(printf '%s\n' "$gy" | sed -n 2p); gy=$(printf '%s\n' "$gy" | sed -n 1p)
case "$gx/" in "$gy/modules/"*|"$gz/modules/"*) return 0;; esac; return 1; }
gf() { (at=$1; while :; do ge=${at%/}; gx=
if [ -f "$ge/.git" ]; then gx=$(gm "$ge/.git") || { gn "whose .git is a link, or not a file Git writes"; exit 2; }
case "$gx" in 'gitdir: '*) gx=${gx#gitdir: };; *) exit 1;; esac; case "$gx" in /*) ;; *) gx="$ge/$gx";; esac
gx=$(cd -P "$gx" 2>/dev/null && rp && printf x) || exit 1; gx=${gx%x}; gv "$gx"; case $? in 0) ;; 2) gn "whose commondir is not its own"; exit 2;; *) exit 1;; esac
elif [ -d "$ge/.git" ]; then gv "$ge/.git"; case $? in 0) gx=$(cd -P "$ge/.git" && rp && printf x) || exit 1; gx=${gx%x};; 2) gn "whose commondir is not its own"; exit 2;; esac; fi
if [ -n "$gx" ]; then gq=$(gc "$gx" && printf x) && gq=${gq%x} && [ -n "$gq" ] || { gn "whose commondir is not its own"; exit 2; }
case "$at$gx$gq" in *'
'*) gn "with a line break in its path"; exit 2;; esac
case "$gx/" in "$ge"/*) case "$gq/" in "$ge"/*) gy=1;; *) gy=;; esac;; *) gy=;; esac
[ -n "$gy" ] || gb || { gn "its .git leads to ($gx), which does not name it back (if it is a worktree that was moved, git worktree repair run in it says so there)"; exit 2; }
printf '%s\n%s\n%s\n' "$gx" "$gq" "$at"; exit 0; fi
gv "$at"; [ $? = 1 ] || exit 3
[ "$at" != / ] || exit 1; at=${ge%/*}; at=${at:-/}; done); }
gk() { { (cd -P "$1" && find . \( -path './[hH][oO][oO][kK][sS]' -o -path './[mM][oO][dD][uU][lL][eE][sS]' -type d \) -prune -o ! -type d ! -type f ! -type s -print0) 2>/dev/null || printf '\001\000'; } | LC_ALL=C tr '\n\000' '\001\n' | (while IFS= read -r gy; do
case "$gy" in *"$g1"*|'./'[lL][oO][gG][sS]/*|'./'[wW][oO][rR][kK][tT][rR][eE][eE][sS]/*) exit 1;; esac
gy="$1/${gy#./}"; [ -L "$gy" ] && gr "$gy" '' || exit 1; done; exit 0); }
gwhole() { gk "$1" || gk "$1" || gk "$1"; }
ga() { for n in alternates http-alternates; do gy="$gq/objects/info/$n"; [ -e "$gy" ] || [ -L "$gy" ] || continue
[ -f "$gy" ] && [ ! -L "$gy" ] && [ -r "$gy" ] || return 1
LC_ALL=C tr '\000' '\001' < "$gy" | LC_ALL=C grep -qv -e '^#' -e '^$'; [ $? = 1 ] || return 1; done; }
ggit() { (unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_NAMESPACE GIT_PREFIX; cd "$gp" || exit 3; GIT_CEILING_DIRECTORIES="${gp%/*}" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git config --file - --no-includes "$@" 2>/dev/null; n=$?; [ "$n" != 1 ] || n=9; exit "$n"); }
gg() { gy=$1; shift; [ -e "$gy" ] || [ -L "$gy" ] || return 0; [ -f "$gy" ] && [ ! -L "$gy" ] && [ -r "$gy" ] && [ "$(wc -c < "$gy" | tr -d ' ')" -le 1048576 ] || return 3
ggit "$@" < "$gy"; n=$?; case $n in 1) return 3;; 9) return 1;; *) return "$n";; esac; }
gshow() { printf '%s' "$1" | LC_ALL=C tr '\001-\037\177' '[?*]' | LC_ALL=C cut -c1-200; }
gno() { printf 'unread\001%s\n' "$1"; exit 1; }
gnone() { gy=$1; while :; do case "$gy" in */*) gy=${gy%/*};; *) return 1;; esac; [ -n "$gy" ] || gy=/
[ -d "$gy" ] || { [ ! -L "$gy" ] && { [ ! -e "$gy" ] || [ -f "$gy" ]; } && continue; return 1; }
gz=$(cd -P "$gy/" 2>/dev/null && rp && printf x) || return 1; gz=${gz%x}; case "${gz%/}/" in "$gx"/*|"$gq"/*|"${gw%/}"/*) return 0;; esac; [ -n "$2" ] || return 1; case "${gz%/}/" in "${2%/}"/*) return 0;; esac; return 1; done; }
gflat() ( k=$(cat "$gp/listed") && [ -n "$k" ] || gno "cannot be read"
s=$( { gg "$1" --null --list || printf '\000unread\000' 2>/dev/null; } | head -c "$((4194307 - k))" | LC_ALL=C tr '\001\n\000' '\002\001\n'); i=0
n=$(printf '%s' "$s" | wc -c | tr -d ' '); [ -n "$n" ] && k=$((k + n)) && [ "$k" -le 4194304 ] || gno "comes to more than 4 MiB of settings, with all it includes (each key is counted with its section's whole name)"
printf '%s' "$k" > "$gp/listed" || gno "cannot be read"
while :; do v=$(printf '%s\n' "$s" | LC_ALL=C awk -v i="$i" 'r != "" || NR <= i { next }
$0 == "unread" { r = NR " unread" }
/^includeif[.]/ { r = NR " if" }
$0 == "include.path" { r = NR " bare" }
index($0, "include.path\001") == 1 { r = NR " =" substr($0, 14) }
END { print r }'); j=${v%% *}; v=${v#* }
printf '%s\n' "$s" | LC_ALL=C awk -v i="$i" -v j="${j:-0}" -v d="$3" '/./ && NR > i + 0 && (j + 0 == 0 || NR < j + 0) && !(d > 0 && /^(extensions[.]|core[.](bare|worktree)(\001|$))/)'
case "$v" in '') exit 0;; unread) [ "$3" = 0 ] && gno "cannot be read"; gno "includes another file that cannot be read, or is not one Git can parse (an include.path in it leads to $(gshow "$1"))";;
if) gno "includes another file on a condition (includeIf), which is not followed as a plain include.path to a file in it is";;
bare|=) gno "includes another file without naming it (an include.path that is empty)";; esac
v=${v#=}; w="its include.path is $(gshow "$v")"
[ "$(printf '%s' "$v" | LC_ALL=C tr -d '\001-\037\177')" = "$v" ] && [ "${#v}" -le 4096 ] || gno "includes another file by a name with a control character in it, or too long a one"
printf x >> "$gp/includes" && [ "$(wc -c < "$gp/includes" | tr -d ' ')" -le 32 ] && [ "$3" -lt 10 ] || gno "includes too many other files: more than 32 in all, or more than 10 each in the one before (one may include itself)"
case "$v" in '~'*|'%('*|':('*) gno "includes another file that is not in the repository ($w)";; /*) ;; *) v="$2/$v";; esac
if [ -e "$v" ] || [ -L "$v" ]; then gr "$v" "$gw" "$4" || gno "includes another file that is not in the repository, or is not a regular file ($w)"
gflat "${gz%/}/${gy##*/}" "${v%/*}" "$(($3 + 1))" "$4" || exit 1
else gnone "$v" "$4" || gno "includes another file that is not in the repository ($w)"; fi
i=$j; done; )
gread() { gy=$(gflat "$1" "${1%/*}" 0 "$2") || { gn "whose config $(printf '%s\n' "$gy" | LC_ALL=C sed -n '$s/^unread.//p')"; return 1; }; }
gsaid() { g5=; n=$1; shift; gy=$({ printf '[a]\n'; printf '%s\n' "$g3" "$g4" | LC_ALL=C awk -v k="$n" '$0 != k && index($0, k "\001") != 1 { next }
{ print index($0, "\002") ? "[" : "b" substr($0, length(k) + 1) }' | LC_ALL=C sed -e 's/[\"]/\\&/g' -e "s/^b$g1\(.*\)\$/b = \"\1\"/" -e "s/$g1/\\\\n/g"; } | ggit "$@" --get a.b && printf x); case $? in 0) g5=1;; 9) return 0;; *) return 1;; esac
gy=${gy%x}; gy=${gy%'
'}; }
gurls() { printf '%s\n' "$g3" "$g4" | LC_ALL=C awk '
{ i = index($0, "\001"); k = i ? substr($0, 1, i - 1) : $0; v = i ? substr($0, i + 1) : "" }
k !~ /^remote[.].*[.]url$/ || v == "" { next }
v ~ /[\001\002]/ || ++n > 500 || (size += length(v)) > 65536 { bad = 1 }
!bad { print v }
END { exit bad }'; }
gu() { : > "$gp/excludes"; case "$ge" in ''|/dev/null) return 0;; /*) ;; *) ge="${gw%/}/$ge";; esac
[ -e "$ge" ] || [ -L "$ge" ] || return 0
gr "$ge" "$gw" && [ "$(wc -c < "$gy" | tr -d ' ')" -le 1048576 ] && cat < "$gy" > "$gp/excludes"; }
gmt() { gy=$(gg "$1" --type=bool --get core.bare); case $? in 0) [ "$gy" = false ] || return 1;; 1) ;; *) return 1;; esac
gy=$(gg "$1" --get core.worktree && printf x); case $? in 0) ;; 1) return 0;; *) return 1;; esac; gy=${gy%x}; gy=${gy%'
'}; case "$gy" in '') return 1;; /*) ;; *) gy="$gq/$gy";; esac
[ "$(cd -P "$gy" 2>/dev/null && rp && printf x)" = "${gmain}x" ]; }
gi() { (cd / && git --version) > /dev/null 2>&1 || return 1
gw=$(gf "$p") || return $?
gx=$(printf '%s\n' "$gw" | sed -n 1p); gq=$(printf '%s\n' "$gw" | sed -n 2p); gw=$(printf '%s\n' "$gw" | sed -n 3p)
gwhole "$gq" && { [ "$gx" = "$gq" ] || gwhole "$gx"; } || { gn "a part of which is a link that leads out of it, not a regular file, or cannot be read"; return 2; }
ga || { gn "that borrows objects from another folder"; return 2; }
gp=$(mktemp -d "${TMPDIR:-/tmp}/pill-git-XXXXXXXXXX") && gp=$(cd "$gp" && rp) && [ -n "$gp" ] || { gn "and this machine's temporary folder cannot be written"; return 2; }
case "$gp/" in "${gw%/}"/*|"$gq"/*) gn "that holds this machine's temporary folder"; return 2;; esac
gmain=; if [ "$gx" != "$gq" ] && [ "${gx%/*}" = "$gq/worktrees" ] && [ "${gq##*/}" = .git ] && [ -n "${gq%/.git}" ]; then gmain=${gq%/.git}
case "$gp/" in "${gmain%/}"/*) gmain=;; *) gmt "$gq/config" && if [ -e "$gq/config.worktree" ] || [ -L "$gq/config.worktree" ]; then gmt "$gq/config.worktree"; fi || gmain=;; esac; fi
g3=; g4=; printf 0 > "$gp/listed"; gread "$gq/config" "$gmain" || return 2; g3=$gy
gsaid extensions.worktreeconfig --type=bool || { gn "whose config cannot be read"; return 2; }
if [ "$gy" = true ]; then gread "$gx/config.worktree" "" || return 2; g4=$gy; fi
if [ "$gx" = "$gq" ]; then
gsaid core.bare --type=bool || { gn "whose config cannot be read"; return 2; }; [ "$gy" != true ] || return 3
gsaid core.worktree || { gn "whose config cannot be read"; return 2; }
if [ -z "$g5" ]; then case "$gx/" in "${gw%/}"/*) gy=$gw;; esac; elif [ -n "$gy" ]; then case "$gy" in /*) ;; *) gy="$gx/$gy";; esac; gy=$(cd -P "$gy" 2>/dev/null && rp && printf x); gy=${gy%x}; fi
[ "$gy" = "$gw" ] || { gn "that says its working tree is elsewhere"; return 2; }; fi
gsaid core.excludesfile --type=path || { gn "whose config cannot be read"; return 2; }
ge=$gy; gj=$g5; [ -z "$gj" ] || gu || { gn "whose core.excludesFile ($ge) is not a file in it"; return 2; }
mkdir "$gp/.git" && { printf '%s\n' "$g3"; printf '%s\n' "$g4" | LC_ALL=C grep -E '^(core|index)[.]sparse'; } | "#;

/// The config a pack gives Git in the repository's stead ([`PACK_GIT_CONFINE`]),
/// written by an `awk` given the repository's (a line each: the key, `\001`,
/// the value, a line break in it `\001` too): the
/// settings that say how its files are read (line endings, file modes, the
/// object format), each only as one of the values it may have, as
/// `pill-git-confine` carries them over; then ours, over the member's own.
/// Nothing is ever fetched: what a partial clone lacks is said to be promised
/// by a remote that is nowhere. No list of packs is read (`multiPackIndex`):
/// it names each by a path, which may lead to another repository's.
const PACK_GIT_CONFIG: &str = r#"LC_ALL=C awk '
function flag(v) { return (v == "true" || v == "yes" || v == "on" || v == "1") ? "true" : (v == "" || v == "false" || v == "no" || v == "off" || v == "0") ? "false" : "" }
$0 == "unread" { bad = 1 }
{ i = index($0, "\001"); k = i ? substr($0, 1, i - 1) : $0; v = i ? tolower(substr($0, i + 1)) : "true"; o = "" }
k == "extensions.partialclone" || k ~ /^remote\..*\.promisor$/ { part = 1 }
k ~ /^core\.(filemode|symlinks|ignorecase|precomposeunicode|longpaths|trustctime|autocrlf|safecrlf|sparsecheckout|sparsecheckoutcone)$/ || k == "index.sparse" { o = flag(v) }
(k == "core.autocrlf" && v == "input") || (k == "core.safecrlf" && v == "warn") || (k == "core.checkstat" && (v == "default" || v == "minimal")) || (k == "core.eol" && (v == "lf" || v == "crlf" || v == "native")) || (k == "extensions.objectformat" && (v == "sha1" || v == "sha256")) || (k == "extensions.refstorage" && (v == "files" || v == "reftable")) { o = v }
o != "" { set[k] = o; if (k ~ /^extensions/) ext = 1 }
END { if (bad) exit 1; printf "[core]\n\trepositoryformatversion = %d\n\tbare = false\n", (part || ext) ? 1 : 0
for (k in set) { i = index(k, "."); printf "[%s]\n\t%s = %s\n", substr(k, 1, i - 1), substr(k, i + 1), set[k] }
printf "[core]\n\tfsmonitor = false\n\thooksPath = /dev/null\n\tpager = cat\n\tlogAllRefUpdates = false\n\tmultiPackIndex = false\n[diff]\n\tsubmodule = short\n[submodule]\n\trecurse = false\n[protocol]\n\tallow = never\n"
n = split("file ext fd https http ssh git", w, " "); for (i = 1; i <= n; i++) printf "[protocol \"%s\"]\n\tallow = never\n", w[i]
printf "[lfs]\n\turl = file:///dev/null/none\n\tpushurl = file:///dev/null/none\n\tskipDownloadErrors = true\n[gc]\n\tauto = 0\n[maintenance]\n\tauto = false\n"
if (part) printf "[extensions]\n\tpartialclone = pill-none\n[remote \"pill-none\"]\n\turl = file:///dev/null/none\n\tpromisor = true\n" }' "#;

/// What a pack runs its two long steps with, packing and hashing, in `lp`:
/// after whatever else wants the machine's processors and its disk, on a
/// machine that may have two processors. Where Linux shares the processors
/// out by session first (`sched_autogroup_enabled`), `nice` counts only
/// against what is in the pack's own session, never against a thread's
/// commands in theirs: for those the node lowers the pack's whole session
/// (`pill_node::jobs`), told a pack by [`gives_way`].
/// `nice`, then `ionice` (Linux) within it, each only where it runs a program
/// and says nothing: where it is not there, or may not (a `nice` that is
/// refused says so, and runs the program all the same), what it says would be
/// among what `tar` says ([`TAR_FILE_CHANGED`]). Both run the program in their
/// own place, so how it exits is how they do. Left unquoted, as `$u` is: with
/// neither it is nothing, and the program is run as it is.
///
/// A node knows a pack by this exact text, as its own build has it: edited, a
/// node older than the hub no longer lowers a pack's session, nor a newer one
/// an older hub's, unless [`gives_way`] knows each text ever sent.
const PACK_LOW_PRIORITY: &str = "lp=; if n=$( { nice -n 10 true; } 2>&1) && [ -z \"$n\" ]; then lp='nice -n 10'; fi; \
if n=$( { $lp ionice -c 3 true; } 2>&1) && [ -z \"$n\" ]; then lp=\"$lp ionice -c 3\"; fi; ";

/// Whether `command` is a pack's line ([`pack_line`]), which gives way to a
/// machine's other work: told by what it lowers its own steps with
/// ([`PACK_LOW_PRIORITY`]), so the pack of any hub that sends that is known.
/// One not known runs as any other job does.
pub fn gives_way(command: &str) -> bool {
    command.contains(PACK_LOW_PRIORITY)
}

/// How `gi` ([`PACK_GIT_CONFINE`]) ends: the config is put in the folder of
/// our own, the copy of its excludes file named in it by Git itself, the rest
/// of the repository linked beside it, and every Git from here on told of it.
/// One that cannot read the repository even so is refused. Where the member's
/// own config includes a file by where a repository's remotes are (`includeIf
/// "hasconfig:remote.*.url:…"`), which may name what they have Git ignore, Git
/// is told those addresses, by its environment alone (`GIT_CONFIG_COUNT`),
/// never in a file; nothing is reached at one (`protocol.allow = never`).
/// `GIT_CONFIG`, which has `git config` alone read another file, is unset, and
/// a look for such an include that failed is no answer that there is none.
const PACK_GIT_CONFINED: &str = r#"> "$gp/.git/config" && [ -s "$gp/.git/config" ] || { gn "whose config cannot be kept from git"; return 2; }
[ -z "$gj" ] || (unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_NAMESPACE GIT_PREFIX; cd "$gp" && git config --file "$gp/.git/config" core.excludesFile "$gp/excludes") > /dev/null 2>&1 || { gn "whose core.excludesFile cannot be kept"; return 2; }
for n in objects refs logs info worktrees reftable lfs; do if [ -d "$gq/$n" ] && [ ! -L "$gq/$n" ]; then ln -s "$gq/$n" "$gp/.git/$n" || return 2; fi; done
for n in HEAD packed-refs shallow; do ln -s "$gq/$n" "$gp/.git/$n" || return 2; done
unset GIT_CONFIG GIT_INDEX_FILE GIT_NAMESPACE GIT_PREFIX GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
GIT_DIR=$gx; GIT_COMMON_DIR=$gp/.git; GIT_WORK_TREE=$gw; GIT_NO_LAZY_FETCH=1; GIT_TERMINAL_PROMPT=0; GIT_OPTIONAL_LOCKS=0; GIT_EDITOR=true; GIT_PAGER=cat; GIT_LFS_SKIP_SMUDGE=1
export GIT_DIR GIT_COMMON_DIR GIT_WORK_TREE GIT_NO_LAZY_FETCH GIT_TERMINAL_PROMPT GIT_OPTIONAL_LOCKS GIT_EDITOR GIT_PAGER GIT_LFS_SKIP_SMUDGE
git config --name-only --get-regexp '^includeif[.]hasconfig:' > /dev/null 2>&1; case $? in 1) ;; 0)
gy=$(gurls) || { gn "whose remotes cannot be read, or are too many"; return 2; }
n=${GIT_CONFIG_COUNT:-0}; gz=$IFS; IFS='
'; set -f; for ge in $gy; do export "GIT_CONFIG_KEY_$n=remote.pill-$n.url" "GIT_CONFIG_VALUE_$n=$ge"; n=$((n + 1)); done; set +f; IFS=$gz
GIT_CONFIG_COUNT=$n; export GIT_CONFIG_COUNT;; *) gn "git cannot read"; return 2;; esac
[ "$(git rev-parse --is-inside-work-tree 2>/dev/null)" = true ] || { gn "git cannot read"; return 2; }; }
"#;

/// The shell function `qi` a pack drops the names with that lead out of
/// the folder packed: one with a `..` in it, or below a link (`tar` reads a
/// file through a link to the folder it is in, wherever that is); and those
/// in a `.git`, by any case of it (a Mac's disk opens `.GIT` as `.git`), whose
/// config may hold a login. Git lists the names its index holds as they are,
/// and whoever writes the folder writes the index too. `ql` is the folder
/// last looked at, as names come in order; every name starts `./`, so the
/// climb ends at `.`. A folder swapped for a link after this look is still
/// followed by `tar`; the node's own program ([`SANDBOX_PACKER_VAR`]) never
/// follows one.
const PACK_NAMES_WITHIN: &str = r#"ql=.; qb=0; qi() { case "$1/" in */../*|*/.[gG][iI][tT]/*) return 1;; esac; qd=${1%/*}; if [ "$qd" != "$ql" ]; then ql=$qd; qb=0; while [ "$qd" != . ]; do if [ -L "$qd" ]; then qb=1; break; fi; qd=${qd%/*}; done; fi; [ "$qb" = 0 ]; }; "#;

/// As [`pack_line`], its archive capped at `most` bytes. `tar` speaks
/// English whatever its machine's language (`LC_MESSAGES=C`, with `LC_ALL`
/// and `LANGUAGE`, which win over it, emptied), its file names still read in
/// the machine's own `LC_CTYPE`, so a pack that failed only as files changed
/// under it is told apart ([`PACK_FILE_CHANGED`]). A Mac's `tar` (bsdtar)
/// ends a name in its list at a carriage return too, so that `foo\r/etc`
/// would be sent as `foo` and `/etc`: it is given the list with a NUL after
/// each name (`--null`), and ends one nowhere else. It is packed and hashed
/// after the machine's other work ([`PACK_LOW_PRIORITY`]).
///
/// What `find` and Git say as they list the folder is held in `$t.lerr`,
/// apart from what `tar` says (`$t.err`, which alone tells a pack whose files
/// changed), and said by `le`, last: once packed, after the files left out and
/// what packed it said; where it fails, after why. It may be a line for each
/// of many folders, and the hub shows only the start of what a pack says.
/// A pack whose files changed says those files alone: the hub packs the
/// folder again, which lists it again. That file
/// is made first, as a listing whose errors had nowhere to go would never
/// run, and an empty folder be sent.
///
/// With `sync` ([`pack_line_with_sync`]) it is told what the hub has, and says
/// so in its own lines; with none, not a byte of it differs from what it was.
fn pack_line_within(folder: Option<&str>, thread: &str, archive: &str, most: u64, sync: Option<&PackSyncHint<'_>>) -> String {
    let synced = sync.map(SyncedPack::new).unwrap_or_default();
    format!(
        "{dir}; {guard}\
(umask 077 && mkdir -p \"$o\") || exit 1; a=\"$o\"/{archive}; t=\"$a.list\"; \
k=0; gp=; trap 'rm -f \"$t\" \"$t.nul\" \"$t.err\" \"$t.bad\" \"$t.drop\" \"$t.lerr\"{sync_files}; [ -z \"$gp\" ] || rm -rf \"$gp\"; [ \"$k\" = 1 ] || rm -f \"$a\"' EXIT; {signals}\
find \"$o\" -maxdepth 1 -name 'sandbox-job_*.tgz*' -mmin +{stale} -exec rm -rf {{}} + 2>/dev/null; {sync_sweep}\
{confine}{config}{confined}\
ir=0; ig=0; gi; case $? in 0) ir=1; ig=1;; 1) ;; 3) ir=1;; *) exit {PACK_REFUSED};; esac; \
[ -z \"$gp\" ] || find \"${{gp%/*}}\" -mindepth 1 -maxdepth 1 -type d -name 'pill-git-??????????' -user \"$(id -u)\" -mmin +{stale} -exec rm -rf {{}} + 2>/dev/null; \
gh=-; gt=-; gd=0; gs=; if [ \"$ig\" = 1 ]; then \
gh=$(git rev-parse --verify -q HEAD 2>/dev/null) || gh=; [ -n \"$gh\" ] || gh=-; \
gt=$(git rev-parse --verify -q 'HEAD^{{tree}}' 2>/dev/null) || gt=; [ -n \"$gt\" ] || gt=-; \
{dirty} fi; \
pw() {{ find . \\( -name .git -o -name target -o -name node_modules \\) -prune -o \\( -type f -o -type l \\) -print0 2>> \"$t.lerr\" | LC_ALL=C tr '\\n\\000' '\\001\\n'; }}; \
le() {{ if [ -s \"$t.lerr\" ]; then cat \"$t.lerr\" >&2; fi; }}; : > \"$t.lerr\" || exit 1; \
pl=$(printf '%s/' \"$p\" | LC_ALL=C tr '\\n' '?'); \
{within}pn() {{ rm -f \"$t.drop\"; while IFS= read -r f; do qi \"$f\" || continue; if [ -f \"$f\" ] || [ -L \"$f\" ]; then printf '%s%s\\n' \"$pl\" \"${{f#./}}\"; fi; done \
| LC_ALL=C P=\"$pl\" RE={re} QRE={quiet} DROP=\"$t.drop\" awk {names} > \"$t\"; }}; \
if [ \"$ig\" = 1 ]; then git ls-files -z -co --exclude-standard 2>> \"$t.lerr\" | LC_ALL=C tr '\\n\\000' '\\001\\n' | LC_ALL=C sed 's|^|./|' | pn; elif [ \"$ir\" = 1 ]; then : > \"$t\"; else pw | pn; fi; \
{ignored}{sync_clean}{low}if [ -n \"${SANDBOX_PACKER_VAR}\" ]; then tp() {{ {sync_env}$lp \"${SANDBOX_PACKER_VAR}\" {SANDBOX_PACKER_ARG} \"$t\"; }}; else \
if tar --verbatim-files-from --version > /dev/null 2>&1; then u='--verbatim-files-from --no-unquote'; elif tar --version 2>/dev/null | grep -q 'GNU tar'; then u=--no-unquote; \
elif tar --null --version > /dev/null 2>&1; then u=--null; LC_ALL=C tr '\\n' '\\000' < \"$t\" > \"$t.nul\" && mv -f \"$t.nul\" \"$t\" || {{ le; exit 1; }}; else u=; fi; \
{meta} \
tp() {{ LC_CTYPE=\"${{LC_ALL:-${{LC_CTYPE:-${{LANG:-}}}}}}\" LC_ALL= LC_MESSAGES=C LANGUAGE= COPYFILE_DISABLE=1 $lp tar $u $x -czf - -T \"$t\"; }}; fi; \
{{ tp 2> \"$t.err\" || printf '%s\\n' \"$?\" > \"$t.bad\"; }} | head -c {past} > \"$a\" || {{ le; rm -f \"$a\"; exit 1; }}; \
s=$(wc -c < \"$a\" | tr -d ' '); if [ \"$s\" -gt {most} ]; then rm -f \"$a\"; pe \"the folder $p packs past {most_said}, the most a sandbox is sent: send a smaller folder\"; le; exit {PACK_REFUSED}; fi; \
if [ -e \"$t.bad\" ]; then cat \"$t.err\" >&2; rm -f \"$a\"; \
if [ \"$(cat \"$t.bad\")\" = 1 ] && LC_ALL=C grep -qE '{TAR_FILE_CHANGED}' \"$t.err\" && ! LC_ALL=C grep -qvE '^$|{TAR_FILE_CHANGED}' \"$t.err\"; then exit {PACK_FILE_CHANGED}; fi; le; exit 1; fi; \
if [ -s \"$t.drop\" ]; then cat \"$t.drop\" >&2; fi; cat \"$t.err\" >&2; le; \
d=$( ($lp sha256sum \"$a\" 2>/dev/null || $lp shasum -a 256 \"$a\") | cut -d' ' -f1); \
if [ \"$ig\" = 1 ]; then gh2=$(git rev-parse --verify -q HEAD 2>/dev/null) || gh2=; [ -n \"$gh2\" ] || gh2=-; [ \"$gh2\" = \"$gh\" ] || gd=1; \
if [ \"$gd\" = 0 ]; then {dirty} fi; \
printf '{PACK_GIT_SAID} %s %s %s\\n' \"$gh\" \"$gt\" \"$gd\"; fi; \
{sync_said}printf '{PACK_SAID} %s %s %s\\n' \"$s\" \"$d\" \"$a\" && k=1{sync_said_end} && \
if [ \"$gd\" = 1 ] && [ -n \"$gs\" ]; then printf '%s\\n' \"$gs\" | LC_ALL=C awk '{{ print \"{PACK_GIT_DIRTY_SAID} \" substr($0, 1, {entry_most}) }}' || :; fi",
        dir = pack_dir_or_refuse(PACK_NO_STATE_SAID),
        guard = folder_guard(&pack_locate(folder), thread, ""),
        meta = PACK_NO_METADATA,
        ignored = PACK_GIT_IGNORED,
        low = PACK_LOW_PRIORITY,
        confine = PACK_GIT_CONFINE,
        config = PACK_GIT_CONFIG,
        confined = PACK_GIT_CONFINED,
        within = PACK_NAMES_WITHIN,
        dirty = PACK_GIT_DIRTY,
        entry_most = PACK_GIT_DIRTY_ENTRY_MOST,
        most_said = in_mib(most),
        past = most + 1,
        archive = sh_quote(archive),
        re = sh_quote(&secret_names_re()),
        quiet = sh_quote(quiet_secret_names_re()),
        names = sh_quote(PACK_NAMES_AWK),
        stale = PACK_STALE_MINUTES,
        signals = signal_traps(),
        sync_files = synced.files,
        sync_sweep = synced.sweep,
        sync_clean = synced.clean,
        sync_env = synced.env,
        sync_said = synced.said,
        sync_said_end = synced.said_end,
    )
}

/// What a synced pack's line has over a plain one's ([`pack_line_within`]),
/// each part where it goes in it: nothing, for a plain one.
#[derive(Default)]
struct SyncedPack {
    /// The files of its own it removes as it exits.
    files: &'static str,
    /// Manifests no pack will name again, removed.
    sweep: String,
    /// The clean tree signed, once its names are filtered; and, where the
    /// hub has it, its end. Its Git state is read again first, as a pack's is
    /// once it packed: changed meanwhile, it is packed after all.
    clean: String,
    /// What the node's program is told.
    env: String,
    /// What it says of its archive before, and around, a whole one's line.
    said: String,
    said_end: &'static str,
}

impl SyncedPack {
    fn new(sync: &PackSyncHint<'_>) -> SyncedPack {
        let next = sync.next_id.filter(|id| is_pack_sync_id(id));
        let base = sync.base_id.filter(|id| next.is_some() && is_pack_sync_id(id));
        let trees = sync.clean_trees.iter().map(String::as_str).filter(|id| is_pack_sync_id(id)).take(PACK_CLEAN_TREES_MOST).collect::<Vec<_>>().join(" ");
        let clean = format!(
            "{PACK_CLEAN_TREE}cl || cs=; if [ -n \"$cs\" ]; then case ' {trees} ' in *\" $cs \"*) \
gh2=$(git rev-parse --verify -q HEAD 2>/dev/null) || gh2=; if [ \"$gh2\" = \"$gh\" ]; then {PACK_GIT_DIRTY} if [ \"$gd\" = 0 ]; then \
if [ -s \"$t.drop\" ]; then cat \"$t.drop\" >&2; fi; le; \
printf '{PACK_GIT_SAID} %s %s 0\\n{PACK_CLEAN_HIT_SAID} %s %s\\n' \"$gh\" \"$gt\" \"$gt\" \"$cs\"; exit 0; fi; fi; cs=;; esac; fi; "
        );
        let env = next.map(|next| {
            let base = base.unwrap_or_default();
            format!("{PACK_MANIFEST_DIR_VAR}=\"$o\" {PACK_FOLDER_REAL_VAR}=\"$p\" {PACK_BASE_ID_VAR}='{base}' {PACK_NEXT_ID_VAR}='{next}' {PACK_RESULT_FILE_VAR}=\"$a.mode\" ")
        });
        let zstd = if sync.zstd { format!("{PACK_ZSTD_VAR}=1 ") } else { String::new() };
        // Anything but what it was asked for is no pack: never an archive
        // that is not whole said as one that is.
        let mut kinds = String::new();
        if let Some(next) = next {
            if let Some(base) = base {
                kinds.push_str(&format!("'unchanged {base} ') printf '{PACK_UNCHANGED_SAID} {base}\\n';; "));
                kinds.push_str(&format!("'delta {base} {next}') printf '{PACK_DELTA_SAID} {base} {next} %s %s %s\\n' \"$s\" \"$d\" \"$a\" && k=1;; "));
            }
            kinds.push_str(&format!("'full {next} ') printf '{PACK_ID_SAID} {next}\\n{PACK_SAID} %s %s %s\\n' \"$s\" \"$d\" \"$a\" && k=1;; "));
        }
        SyncedPack {
            files: " \"$t.look\" \"$t.tree\" \"$t.sum\" \"$a.mode\"",
            sweep: format!("find \"$o\" -maxdepth 1 -name '{PACK_MANIFEST_PREFIX}*' -mmin +{PACK_MANIFEST_STALE_MINUTES} -exec rm -f {{}} + 2>/dev/null; rm -f \"$a.mode\"; "),
            clean,
            env: zstd + &env.unwrap_or_default(),
            // What packed it said nothing (a file left out, a warning), and
            // it is clean still: all of the tree is in it.
            said: format!(
                "if [ -n \"$cs\" ] && [ \"$gd\" = 0 ] && [ ! -s \"$t.err\" ]; then printf '{PACK_CLEAN_SAID} %s %s\\n' \"$gt\" \"$cs\"; fi; \
mo=; mb=; mn=; if [ -f \"$a.mode\" ]; then read -r mo mb mn < \"$a.mode\" || mo=unread; fi; \
case \"$mo $mb $mn\" in {kinds}'  ') "
            ),
            said_end: ";; *) exit 1;; esac",
        }
    }
}

/// The most bytes of one piece of a pulled archive the hub sends a
/// thread's machine in one line ([`pull_piece_line`]): its base64 is held
/// well under the 128 KiB a Linux kernel lets one argument be, since the
/// machine runs the line as `sh -c <line>`.
pub const PULL_PIECE: usize = 64 * 1024;

/// The line that writes piece `n` of a pulled archive, `b64` its base64,
/// beside the thread's packs ([`pack_dir`]), as `<archive>.<n>.part`:
/// written whole under a name of its own (`<archive>.<n>.<pid>.part`, which
/// the unpack's and the clean-up's `*.part` remove too) and only then moved
/// there, so a piece sent again is never torn by its first try running
/// late. The pieces are put together, checked and unpacked by [`pull_unpack_line`];
/// any left behind are swept as a pack's are ([`PACK_STALE_MINUTES`]).
/// Where the node gives no folder in its state, it writes nothing and is
/// refused ([`PACK_REFUSED`]), saying why ([`PULL_NO_STATE_SAID`]).
pub fn pull_piece_line(archive: &str, n: u64, b64: &str) -> String {
    format!(
        "{dir}; (umask 077 && mkdir -p \"$o\") || exit 1; \
if printf 'eA==' | base64 -d > /dev/null 2>&1; then b='base64 -d'; else b='base64 -D'; fi; \
t=\"$o\"/{archive}.{n}.$$.part; trap 'rm -f \"$t\"' EXIT; \
printf %s {b64} | $b > \"$t\" && mv -f \"$t\" \"$o\"/{archive}.{n}.part",
        dir = pack_dir_or_refuse(PULL_NO_STATE_SAID),
        archive = sh_quote(archive),
        b64 = sh_quote(b64),
    )
}

/// The first word of the line a thread's machine prints once it unpacked
/// what a job pulled back: `pill-pulled <files> <folder>`.
pub const PULLED_SAID: &str = "pill-pulled";

/// The line a thread's machine runs to unpack what a job pulled back, in
/// the folder `to` (none: the one it runs in, which the node alone knows).
/// Nothing is made or written until every refusal has passed:
///
/// - the folder, by its real path, is inside one of `roots` or the thread's
///   own in the node's state; or is the very folder a member said yes to,
///   reached through no link: `to`, or `let_in` where the line lands in the
///   folder it runs in;
/// - the folder is found by its real path without making it
///   ([`pull_locate`]) and refused as a pack refuses one ([`folder_guard`])
///   or where nothing is ever written ([`write_never_patterns`]); only then
///   made, and its real path checked again once made;
/// - the `parts` pieces [`pull_piece_line`] wrote are put together and must
///   be `size` bytes whose SHA-256 is `sha`;
/// - it is unpacked into a folder of its own beside the packs, never
///   straight into `to`, and must hold files and folders alone (no link,
///   device or pipe); where the node gives no folder in its state to stage
///   it in, it is refused ([`PACK_REFUSED`], [`PULL_NO_STATE_SAID`]);
/// - no file lands where nothing is ever written (by its real path), is
///   written through a link already in `to`, over a folder there, or below
///   a name there that is no folder.
///
/// Only then is each file moved into place. The archive, its pieces, its
/// lists and what was unpacked are removed however it ends (a trap, on
/// `HUP`, `INT` and `TERM` too). Ends by printing `pill-pulled <files>
/// <folder>`.
///
/// What it unpacks is the hub's own archive, made again from what the
/// sandbox sent with regular files alone, each name checked (the hub's
/// `remake_pulled`): these checks hold however it was made.
#[allow(clippy::too_many_arguments)]
pub fn pull_unpack_line(to: Option<&str>, let_in: Option<&str>, thread: &str, archive: &str, parts: u64, size: u64, sha: &str, roots: &[String]) -> String {
    let fail = |why: &str| format!("{{ pe \"pull: {why}\"; exit {PULL_REFUSED}; }}");
    // The folders the thread may write (`roots`, as the hub named them; and
    // its own folder in the node's state): the folder it lands in must be
    // inside one by its real path, or be the very folder named, reached
    // through no link: one the member said yes to, outside them. The line
    // cannot tell that one from any other: the hub weighs the folder named
    // against folder access right before it sends this line
    // (`hub::folder_access`'s `pull_held`). The folder it runs in, where
    // none is named, is held the same: what it is called on the record may
    // be a link, so it is never taken as it is found.
    let mut within: Vec<String> = roots.iter().filter_map(|r| folder_expr(Some(r))).collect();
    within.push(format!("\"${THREAD_STATE_VAR}\""));
    let within = within.join(" ");
    let never_dest = format!("{{ pe \"the folder $p is where nothing is ever written\"; exit {PACK_REFUSED}; }}");
    let never = write_never_patterns();
    format!(
        "{dir}; {guard}\
ok=; [ \"$p\" = \"$lx\" ] && ok=1; \
for r in {within}; do [ -n \"$r\" ] || continue; rr=$(cd \"$r\" 2>/dev/null && rp && printf x) || continue; rr=${{rr%x}}; [ -n \"$rr\" ] || continue; case \"$p\" in \"$rr\"|\"$rr\"/*) ok=1;; esac; done; \
[ -n \"$ok\" ] || {linked_out}; \
mkdir -p -- \"$p\" && cd \"$p\" || exit 1; [ \"$(rp && printf x)\" = \"${{p}}x\" ] || {moved}; \
a=\"$o\"/{archive}; u=; trap 'rm -f \"$a\" \"$a\".*.part \"$a.files\" \"$a.lower\"; [ -n \"$u\" ] && rm -rf \"$u\"' EXIT; {signals}\
(umask 077 && mkdir -p \"$o\") || exit 1; : > \"$a\" || exit 1; i=0; \
while [ $i -lt {parts} ]; do cat \"$a.$i.part\" >> \"$a\" 2>/dev/null || {missing}; rm -f \"$a.$i.part\"; i=$((i+1)); done; \
z=$(wc -c < \"$a\" | tr -d ' '); [ \"$z\" = {size} ] || {size_off}; \
x=$( (sha256sum \"$a\" 2>/dev/null || shasum -a 256 \"$a\") | cut -d' ' -f1); [ \"$x\" = {sha} ] || {sha_off}; \
u=$(mktemp -d \"$o\"/{archive}.unpack.XXXXXX) || exit 1; \
tar -xozf \"$a\" -C \"$u\" || {unpack}; \
if [ -n \"$(find \"$u\" ! -type f ! -type d | head -n 1)\" ]; then {not_file}; fi; \
(cd \"$u\" && find . -type f) | sed 's|^\\./||' > \"$a.files\" || exit 1; tr 'A-Z' 'a-z' < \"$a.files\" > \"$a.lower\" || exit 1; \
while IFS= read -r f; do case \"$l/$f\" in {never}) pe \"pull: $p/$f is never written\"; exit {PULL_REFUSED};; esac; done < \"$a.lower\"; \
while IFS= read -r r; do q=$p; w=$r; while :; do c=${{w%%/*}}; q=\"$q/$c\"; \
if [ -L \"$q\" ]; then pe \"pull: $q is a link, and nothing is written through one\"; exit {PULL_REFUSED}; fi; \
[ \"$c\" = \"$w\" ] && break; \
if [ -e \"$q\" ] && [ ! -d \"$q\" ]; then pe \"pull: $q is no folder, and a file is never written below one\"; exit {PULL_REFUSED}; fi; \
w=${{w#*/}}; done; \
if [ -d \"$p/$r\" ]; then pe \"pull: $p/$r is a folder, and a file is never written over one\"; exit {PULL_REFUSED}; fi; done < \"$a.files\"; \
n=0; while IFS= read -r r; do case \"$r\" in */*) mkdir -p \"$p/${{r%/*}}\" || exit 1;; esac; mv -f \"$u/$r\" \"$p/$r\" || exit 1; n=$((n+1)); done < \"$a.files\"; \
printf '{PULLED_SAID} %s %s\\n' \"$n\" \"$p\"",
        dir = pack_dir_or_refuse(PULL_NO_STATE_SAID),
        guard = folder_guard(&pull_locate(to, let_in), thread, &format!("case \"$l/\" in {never}) {never_dest};; esac; ")),
        moved = fail("the folder $p is not where it was found once made"),
        linked_out = fail(match folder_expr(to) {
            Some(_) => "the folder named leads, through a link, to $p, outside where this thread may write: name the folder itself",
            None => "the folder it runs in is $p, outside where this thread may write: name the folder to land in, and the owner is asked",
        }),
        archive = sh_quote(archive),
        missing = fail("a piece of it never reached this machine"),
        size_off = fail(&format!("it came to $z bytes here, not the {size} the hub sent")),
        sha_off = fail("its SHA-256 here is not the one the hub sent"),
        unpack = fail("it could not be unpacked"),
        not_file = fail("it holds something that is neither a file nor a folder"),
        sha = sh_quote(&sha.to_ascii_lowercase()),
        signals = signal_traps(),
    )
}

/// How an unpack of what a job pulled back exits when it refuses it:
/// pieces missing, its size or SHA-256 not the hub's, a link, a device, or
/// a file that would be written through a link or over a folder.
pub const PULL_REFUSED: i32 = 5;

/// What a pull's unpack said once it was done: how many files it wrote,
/// and the folder's real path.
pub fn pulled_said(stdout: &str) -> Option<(u64, String)> {
    let line = stdout.lines().rev().find(|l| l.starts_with(PULLED_SAID))?;
    let mut parts = line[PULLED_SAID.len()..].trim_start().splitn(2, ' ');
    let files = parts.next()?.parse().ok()?;
    let at = parts.next()?.trim_end_matches(['\r', '\n']).to_owned();
    at.starts_with('/').then_some((files, at))
}

/// How the name of a pulled archive on a thread's machine ends.
const PULL_ARCHIVE_END: &str = ".pull.tgz";

/// The name on a thread's machine of what `job` pulled back, as its `k`th
/// hand-over stages it: `sandbox-<job>.pull.tgz`, then
/// `sandbox-<job>-<k>.pull.tgz`. What tells them apart comes before
/// `.pull.tgz`, never after it: an unpack removes `<archive>.*.part` as it
/// ends, so one stopped late never touches another's pieces.
/// [`pull_clean_line`] of the first removes them all.
pub fn pull_archive(job: &str, k: u32) -> String {
    match k {
        0 | 1 => format!("sandbox-{job}{PULL_ARCHIVE_END}"),
        k => format!("sandbox-{job}-{k}{PULL_ARCHIVE_END}"),
    }
}

/// The line that removes what a pull left beside the thread's packs: its
/// archive, its pieces, its list and any folder it was unpacked into, under
/// `archive` and every later name its job's hand-overs took
/// ([`pull_archive`]; a job's id is of one length, so never another job's).
/// Run as a job of the hub's own, however the pull went.
pub fn pull_clean_line(archive: &str) -> String {
    let mut names = vec![sh_quote(archive)];
    if let Some(stem) = archive.strip_suffix(PULL_ARCHIVE_END) {
        names.push(format!("{}-*{PULL_ARCHIVE_END}", sh_quote(stem)));
    }
    let files: String = names.iter().map(|a| format!(" \"$o\"/{a} \"$o\"/{a}.*.part \"$o\"/{a}.files \"$o\"/{a}.lower")).collect();
    let folders: String = names.iter().map(|a| format!(" \"$o\"/{a}.unpack.*")).collect();
    format!("{}; rm -f --{files}; rm -rf --{folders}", pack_dir("exit 0"))
}

/// The line that removes a pack's archive, and the list it was made from
/// (and what tar said making it), wherever [`pack_line`] wrote them: run
/// as a job of the hub's own, in the thread's folder, however the pack
/// went.
pub fn pack_clean_line(archive: &str) -> String {
    format!("{}; rm -f -- \"$o\"/{a} \"$o\"/{a}.list \"$o\"/{a}.list.nul \"$o\"/{a}.list.err \"$o\"/{a}.list.bad \"$o\"/{a}.list.drop \"$o\"/{a}.list.lerr \"$o\"/{a}.list.look \"$o\"/{a}.list.tree \"$o\"/{a}.list.sum \"$o\"/{a}.mode", pack_dir("exit 0"), a = sh_quote(archive))
}

/// What a pack said once it packed: the archive's size, its SHA-256 (in
/// hex) and where it is on the thread's machine.
pub fn pack_said(stdout: &str) -> Option<(u64, String, String)> {
    archive_said(said_after(stdout, PACK_SAID)?)
}

/// What the last line of `stdout` that starts with the word `said` says after
/// it: the word whole, never one it only begins ([`PACK_SAID`] begins each of
/// a synced pack's).
fn said_after<'a>(stdout: &'a str, said: &str) -> Option<&'a str> {
    stdout.lines().rev().find_map(|l| l.strip_prefix(said)?.strip_prefix(' ')).map(|rest| rest.trim_end_matches(['\r', '\n']))
}

/// `<size> <sha256> <path>`.
fn archive_said(said: &str) -> Option<(u64, String, String)> {
    let mut parts = said.trim_start().splitn(3, ' ');
    let size = parts.next()?.parse().ok()?;
    let sha = parts.next()?.to_ascii_lowercase();
    let path = parts.next()?.to_owned();
    (sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) && path.starts_with('/')).then_some((size, sha, path))
}

/// What a synced pack kept its folder under ([`PACK_ID_SAID`]).
pub fn pack_id_said(stdout: &str) -> Option<String> {
    said_after(stdout, PACK_ID_SAID).filter(|id| is_pack_sync_id(id)).map(str::to_owned)
}

/// The pack a folder has not changed since ([`PACK_UNCHANGED_SAID`]).
pub fn pack_unchanged_said(stdout: &str) -> Option<String> {
    said_after(stdout, PACK_UNCHANGED_SAID).filter(|id| is_pack_sync_id(id)).map(str::to_owned)
}

/// An archive of what changed in a folder since a pack of it
/// ([`PACK_DELTA_SAID`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackDelta {
    pub base: String,
    pub next: String,
    pub size: u64,
    /// In lowercase hex.
    pub sha: String,
    /// Where it is on the thread's machine.
    pub path: String,
}

/// What a pack of what changed alone said ([`PACK_DELTA_SAID`]).
pub fn pack_delta_said(stdout: &str) -> Option<PackDelta> {
    let mut parts = said_after(stdout, PACK_DELTA_SAID)?.splitn(3, ' ');
    let (base, next) = (parts.next()?, parts.next()?);
    if !is_pack_sync_id(base) || !is_pack_sync_id(next) {
        return None;
    }
    let (size, sha, path) = archive_said(parts.next()?)?;
    Some(PackDelta { base: base.to_owned(), next: next.to_owned(), size, sha, path })
}

/// The clean Git tree a folder is, and its signature, where the hub has it
/// and nothing was packed ([`PACK_CLEAN_HIT_SAID`]).
pub fn pack_clean_hit_said(stdout: &str) -> Option<(String, String)> {
    clean_tree_said(said_after(stdout, PACK_CLEAN_HIT_SAID)?)
}

/// The clean Git tree a folder just packed is, and its signature
/// ([`PACK_CLEAN_SAID`]).
pub fn pack_clean_said(stdout: &str) -> Option<(String, String)> {
    clean_tree_said(said_after(stdout, PACK_CLEAN_SAID)?)
}

/// `<tree> <signature>`: 40 or 64 hex digits, and 64.
fn clean_tree_said(said: &str) -> Option<(String, String)> {
    let hex = |word: &str| word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let (tree, signature) = said.split_once(' ')?;
    ((tree.len() == 40 || tree.len() == 64) && signature.len() == 64 && hex(tree) && hex(signature)).then(|| (tree.to_owned(), signature.to_owned()))
}

/// Where in Git a pack's folder was packed from, as its last
/// [`PACK_GIT_SAID`] line says: none from a folder outside Git, a node from
/// before that says nothing of it, or a line not exactly `pill-git <head>
/// <tree> <0|1>` (each of `head` and `tree` `-`, or 40 or 64 hex digits).
/// A dirty one keeps the [`PACK_GIT_DIRTY_SAID`] lines just after that
/// line (and the [`PACK_SAID`] line after it) as [`PackGit::dirty_paths`];
/// a clean one keeps none.
pub fn pack_git_said(stdout: &str) -> Option<PackGit> {
    let lines: Vec<&str> = stdout.lines().collect();
    let at = lines.iter().rposition(|l| l.strip_prefix(PACK_GIT_SAID).is_some_and(|rest| rest.starts_with(' ')))?;
    let line = lines[at];
    let mut parts = line[PACK_GIT_SAID.len()..].split_whitespace();
    let (head, tree, dirty) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let object = |word: &str| -> Option<Option<String>> {
        if word == "-" {
            return Some(None);
        }
        ((word.len() == 40 || word.len() == 64) && word.chars().all(|c| c.is_ascii_hexdigit())).then(|| Some(word.to_ascii_lowercase()))
    };
    let dirty = match dirty {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let dirty_paths = if dirty { dirty_paths_said(&lines[at + 1..]) } else { Vec::new() };
    Some(PackGit { head: object(head)?, tree: object(tree)?, dirty, dirty_paths })
}

/// The [`PACK_GIT_DIRTY_SAID`] entries that start `lines` (the run just
/// after a [`PACK_GIT_SAID`] line, past the [`PACK_SAID`] line there), in
/// order: each as Git printed it (only a line's end trimmed, never its
/// start, where a status letter may be a space), cut to
/// [`PACK_GIT_DIRTY_ENTRY_MOST`] bytes, without control characters; at
/// most [`PACK_GIT_DIRTY_MOST`], then [`PACK_GIT_DIRTY_MORE`] where there
/// were more.
fn dirty_paths_said(lines: &[&str]) -> Vec<String> {
    let entry = |l: &str| l.strip_prefix(PACK_GIT_DIRTY_SAID).and_then(|rest| rest.strip_prefix(' ')).map(|e| e.trim_end_matches(['\r', '\n']).to_owned());
    let run = lines.iter().skip_while(|l| l.starts_with(PACK_SAID)).map_while(|l| entry(l));
    let mut said: Vec<String> = Vec::new();
    for raw in run.filter(|e| !e.trim().is_empty()) {
        if said.len() == PACK_GIT_DIRTY_MOST {
            said.push(PACK_GIT_DIRTY_MORE.to_owned());
            break;
        }
        let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
        let mut end = clean.len().min(PACK_GIT_DIRTY_ENTRY_MOST);
        while !clean.is_char_boundary(end) {
            end -= 1;
        }
        said.push(clean[..end].to_owned());
    }
    said
}

/// A sandbox's id as a plugin is given it (after `--`): never one it could
/// take for an option, nor one that breaks a line, turns it round or hides
/// some of it ([`crate::places::sandbox_id_takes`]). The one rule: a job's
/// ask, the hub and what a plugin answers are held to it.
pub fn sandbox_id_ok(id: &str) -> Result<&str, String> {
    if id.is_empty() {
        return Err("name the sandbox: `sandbox`".into());
    }
    if !id.chars().all(crate::places::sandbox_id_takes) {
        return Err("a sandbox's id holds no line break, control or invisible character".into());
    }
    if id.starts_with('-') {
        return Err(format!("`{id}` is not a sandbox's id: it starts with `-`"));
    }
    Ok(id)
}

/// The provider a sandbox job runs on: the first of [`job_providers`]. For
/// one in a running sandbox that names none, the only one that could hold
/// it, and an error where several could.
pub fn job_provider<'a>(providers: &'a [SandboxProvider], asked: &JobSandbox) -> Result<&'a SandboxProvider, String> {
    job_providers(providers, asked).map(|mut v| v.remove(0))
}

/// The providers a sandbox job may run on, in the order they are tried:
/// the one it names alone (a job pinned to a provider never moves to
/// another); for a job run in a sandbox already running (`sandbox`), the
/// one provider the workspace sends heavy jobs to that could hold it, alone
/// (a sandbox is one provider's, so it never moves either), and with
/// several none: which is never guessed; else those it lists
/// (`providers`), in its order, and no other; else every provider the
/// workspace sends heavy jobs to, in the order the workspace keeps them
/// (`sandbox_provider.reorder`). Never empty when it is `Ok`.
pub fn job_providers<'a>(providers: &'a [SandboxProvider], asked: &JobSandbox) -> Result<Vec<&'a SandboxProvider>, String> {
    job_providers_for(providers, asked, None)
}

/// Why a provider named by its id is refused to work held to a reach: the
/// same words whether no provider has the id or one does and leaves the
/// work out, so a caller that tries ids learns nothing of either.
pub fn provider_not_in_reach(id: &SandboxProviderId) -> String {
    format!("no such sandbox provider `{id}` in reach of this work: name one `places_targets` lists, or have the member set who may use it in Places")
}

/// Why a job in a sandbox kept, named with no provider, is refused when
/// the provider it was kept on no longer reaches its work. Names the
/// sandbox it was asked by alone, never the provider.
pub fn kept_unreached(sandbox: &str) -> String {
    format!("the sandbox `{sandbox}` is on a provider that does not reach this work: run the job in a new sandbox, or set who may use that provider in Places")
}

/// As [`NO_MACOS_PROVIDER`], for work held to a reach: said alike whether
/// or not one out of its reach allows macOS.
pub const NO_MACOS_PROVIDER_IN_REACH: &str = "no heavy-job sandbox provider in reach of this work allows macOS: have the member turn on Allow macOS for one, or set who may use one, in Places";

/// As [`NO_WINDOWS_PROVIDER`], for work held to a reach: said alike whether
/// or not one out of its reach allows Windows.
pub const NO_WINDOWS_PROVIDER_IN_REACH: &str = "no heavy-job sandbox provider in reach of this work allows Windows: have the member set who may use one in Places";

/// As [`NO_ANDROID_PROVIDER`], for work held to a reach: said alike whether
/// or not one out of its reach has them.
pub const NO_ANDROID_PROVIDER_IN_REACH: &str = "no heavy-job sandbox provider in reach of this work has Android sandboxes: have the member set one up, or set who may use one, in Places";

/// Why a job on `os` finds no heavy-job provider that takes it; `held`: its
/// work is held to a reach. Linux is any provider's that has it.
fn no_provider_for(os: SandboxOs, held: bool) -> &'static str {
    match (os, held) {
        (SandboxOs::Linux, _) => "no heavy-job sandbox provider has Linux sandboxes: name the kept sandbox's `provider`",
        (SandboxOs::Macos, false) => NO_MACOS_PROVIDER,
        (SandboxOs::Macos, true) => NO_MACOS_PROVIDER_IN_REACH,
        (SandboxOs::Windows, false) => NO_WINDOWS_PROVIDER,
        (SandboxOs::Windows, true) => NO_WINDOWS_PROVIDER_IN_REACH,
        (SandboxOs::Android, false) => NO_ANDROID_PROVIDER,
        (SandboxOs::Android, true) => NO_ANDROID_PROVIDER_IN_REACH,
    }
}

/// Why a GPU job finds no heavy-job provider that allows GPUs.
pub const NO_GPU_PROVIDER: &str = "no heavy-job sandbox provider allows GPUs: turn on Allow GPUs for one in Settings → Places";

/// As [`NO_GPU_PROVIDER`], for work held to a reach: said alike whether or
/// not one out of its reach allows GPUs.
pub const NO_GPU_PROVIDER_IN_REACH: &str = "no heavy-job sandbox provider in reach of this work allows GPUs: have the member turn on Allow GPUs for one, or set who may use one, in Places";

/// Why a job naming the template `image` finds no heavy-job provider that
/// offers it, when one out of its reach does: that one is never named.
pub fn no_template_in_reach(image: &str) -> String {
    format!("no heavy-job sandbox provider in reach of this work offers the template `{}`: name another `image`, or set who may use one that does in Places first", image.escape_debug())
}

/// Why a job held to its `providers` has nowhere to start the built-in
/// template `image`: none of them offers it.
fn no_template_listed(image: &str) -> String {
    format!("none of `providers` offers the template `{}`: name another `image`, or a provider that offers it", image.escape_debug())
}

/// Why a job of work held to a reach, with no provider named, finds no
/// heavy-job provider: said alike whether none is set up, none takes heavy
/// jobs, or those that do leave the work out.
pub const NO_HEAVY_PROVIDER_REACHES: &str = "no heavy-job sandbox provider reaches this work: have the member set one up, or set who may use one, in Places, or name a provider that does (`provider`)";

/// As [`job_providers`], for work that reaches as `reaching` (none: the
/// whole workspace's, as the member's, which every provider serves): a
/// provider whose reach leaves the work out
/// ([`crate::targets::provider_covers`]) is never one it runs on. Named,
/// it is refused; for heavy jobs, it is passed over, and with none left
/// that covers the work it is refused, never run on one out of reach. Held
/// to its own `providers`, any of them out of reach refuses it alike
/// ([`listed_providers`]). For work held to a reach, no refusal tells what
/// is out of it: an id beyond it reads as one no provider has, and a
/// provider beyond it as none. One thing still turns on what is beyond: a
/// job naming one of pill.dev's own templates, which a built-in provider
/// out of reach offers and none in reach does, is refused
/// ([`no_template_in_reach`]), never started from another base.
pub fn job_providers_for<'a>(providers: &'a [SandboxProvider], asked: &JobSandbox, reaching: Option<&crate::rows::Reaching>) -> Result<Vec<&'a SandboxProvider>, String> {
    let covers = |p: &SandboxProvider| crate::targets::provider_covers(reaching, p);
    if let Some(listed) = &asked.providers {
        asked.providers_ok()?;
        return listed_providers(providers, asked, listed, reaching);
    }
    match &asked.provider {
        Some(id) => {
            let provider = providers.iter().find(|p| &p.id == id && covers(p)).ok_or_else(|| match reaching {
                Some(_) => provider_not_in_reach(id),
                None => "no such sandbox provider: add it in Places first".to_owned(),
            })?;
            provider.check_job_request(asked)?;
            Ok(vec![provider])
        }
        None => {
            // Out of reach: never tried, as if it were not there. What a
            // refusal says turns on who asks and on those in reach alone.
            let (mut heavy, beyond): (Vec<&SandboxProvider>, Vec<&SandboxProvider>) = crate::places::heavy_job_sandboxes(providers).into_iter().partition(|p| covers(p));
            if !heavy.is_empty() {
                let os = asked.target_os();
                let no_os = || no_provider_for(os, reaching.is_some());
                // A template a heavy-job provider offers goes only where it
                // is offered: never to one that would start another base in
                // its place. A base none offers (a Docker image) goes to
                // each in order, as it always did. So does one only a
                // custom provider out of reach offers: its templates' names
                // are its own, and no answer here tells they are there. A
                // built-in provider's are pill.dev's, known to all.
                let image = asked.image();
                let known_beyond = |p: &&SandboxProvider| p.kind == crate::places::SandboxKind::Integrated && p.has_template(image) && crate::places::built_in_template(image);
                let template_asked = os == SandboxOs::Linux && asked.gpu.is_none() && image != SANDBOX_IMAGE_DEFAULT && (heavy.iter().any(|p| p.has_template(image)) || beyond.iter().any(known_beyond));
                if template_asked {
                    heavy.retain(|p| p.has_template(image));
                    if heavy.is_empty() {
                        return Err(no_template_in_reach(image));
                    }
                }
                if asked.sandbox.is_some() {
                    // A Mac kept to run in again (`os: "macos"`, no
                    // provider named) is on the one heavy-job provider that
                    // allows macOS, never the first for heavy jobs (a Linux
                    // one, likely). With several, which one is never
                    // guessed: the job names its `provider`. So for Windows
                    // and Android.
                    if os != SandboxOs::Linux {
                        let able: Vec<&SandboxProvider> = heavy.into_iter().filter(|p| p.allows_os(os)).collect();
                        return match able.as_slice() {
                            [] => Err(no_os().into()),
                            [one] => Ok(vec![*one]),
                            several => Err(format!(
                                "several heavy-job sandbox providers allow {0}: name the kept {0} sandbox's `provider` ({1})",
                                os.name(),
                                several.iter().map(|p| format!("`{}` `{}`", p.name, p.id)).collect::<Vec<_>>().join(", ")
                            )),
                        };
                    }
                    // A Linux sandbox is never one of a provider with none.
                    heavy.retain(|p| p.allows_os(os));
                    // One of a template is on a provider that offers it,
                    // which one of several never guessed either.
                    if template_asked {
                        return match heavy.as_slice() {
                            [] => Err(no_template_in_reach(image)),
                            [one] => Ok(vec![*one]),
                            several => Err(format!("several heavy-job sandbox providers offer the template `{}`: name the kept sandbox's `provider` ({})", image.escape_debug(), named(several))),
                        };
                    }
                    // Nor is any other's: the first for heavy jobs would be
                    // asked for a sandbox that is likely another's.
                    return match heavy.as_slice() {
                        [] => Err(no_os().into()),
                        [one] => Ok(vec![*one]),
                        several => Err(format!("several heavy-job sandbox providers have Linux sandboxes: name the sandbox's `provider` ({})", named(several))),
                    };
                }
                // A GPU job goes only where GPUs are allowed; any job only
                // where its size is within the max job size. One that
                // cannot take it is passed over, never failed on.
                if asked.gpu.is_some() && !heavy.iter().any(|p| p.gpu_jobs()) {
                    return Err(if reaching.is_some() { NO_GPU_PROVIDER_IN_REACH } else { NO_GPU_PROVIDER }.into());
                }
                if os != SandboxOs::Linux && !heavy.iter().any(|p| p.allows_os(os)) {
                    return Err(no_os().into());
                }
                let mut refused = Vec::new();
                heavy.retain(|p| match p.check_job_request(asked) {
                    Ok(_) => true,
                    Err(why) => {
                        refused.push(why);
                        false
                    }
                });
                if heavy.is_empty() {
                    return Err(refused.join("; "));
                }
                return Ok(heavy);
            }
            Err(if reaching.is_some() {
                NO_HEAVY_PROVIDER_REACHES.into()
            } else if providers.is_empty() {
                "no sandbox provider is set up: add one in Places, then turn on its use for heavy jobs".into()
            } else {
                "no sandbox provider takes heavy jobs: turn it on for one in Places, or name the provider (`provider`)".into()
            })
        }
    }
}

/// The providers a job held to `listed` (its `providers`) may run on, in
/// its order: never one it does not list. One not set up, or whose reach
/// leaves the work out, refuses the job by the id asked alone and in the
/// same words, as a `provider` named does; so any of them, taking heavy jobs or not. One
/// that cannot take the job (its size, GPU or OS) is passed over, as for any
/// heavy job; with none left it is refused for each one's reason.
fn listed_providers<'a>(providers: &'a [SandboxProvider], asked: &JobSandbox, listed: &[SandboxProviderId], reaching: Option<&crate::rows::Reaching>) -> Result<Vec<&'a SandboxProvider>, String> {
    let mut found = Vec::with_capacity(listed.len());
    for id in listed {
        let provider = providers.iter().find(|p| &p.id == id && crate::targets::provider_covers(reaching, p)).ok_or_else(|| match reaching {
            Some(_) => provider_not_in_reach(id),
            None => format!("no such sandbox provider `{id}`: add it in Places first"),
        })?;
        found.push(provider);
    }
    // A template goes only where it is offered, never to one that would
    // start another base in its place: one of pill.dev's own that none
    // listed offers is refused. A base none offers (a Docker image) goes to
    // each in order.
    let image = asked.image();
    let own_base = asked.target_os() == SandboxOs::Linux && asked.gpu.is_none() && image != SANDBOX_IMAGE_DEFAULT;
    if own_base && (found.iter().any(|p| p.has_template(image)) || crate::places::built_in_template(image)) {
        found.retain(|p| p.has_template(image));
        if found.is_empty() {
            return Err(no_template_listed(image));
        }
    }
    let mut refused = Vec::new();
    found.retain(|p| p.check_job_request(asked).map_err(|why| refused.push(why)).is_ok());
    if found.is_empty() {
        return Err(refused.join("; "));
    }
    Ok(found)
}

/// The provider a `sandboxes.list` read lists: the one it names, else the
/// workspace's default (taken for a warm list, and for a live one only where
/// the hub does not ask every provider in reach: `board::list_several`). That is its only provider, else the one heavy jobs
/// go to (as `job_provider` picks for a job with none named), else the
/// sandbox provider `target` names: the work's effective target, its
/// thread's, else its role's, else its project's, else the workspace's
/// (`targets::effective_for_role`).
/// With several and none of these, or an id that is not one of them, the
/// answer names each provider so the next ask can.
pub fn list_provider<'a>(providers: &'a [SandboxProvider], asked: Option<&SandboxProviderId>, target: Option<&crate::targets::ExecTarget>) -> Result<&'a SandboxProvider, String> {
    list_provider_for(providers, asked, target, None)
}

/// As [`list_provider`], for work that reaches as `reaching` (none: the
/// member's, which sees every provider): only providers whose reach covers
/// the work ([`crate::targets::provider_covers`]) are listed, named in an
/// answer, or taken as the default. One named out of reach is refused as
/// one that is not set up, naming only those in reach; with none in reach,
/// the work is told that alone, whether or not any is set up.
pub fn list_provider_for<'a>(
    providers: &'a [SandboxProvider],
    asked: Option<&SandboxProviderId>,
    target: Option<&crate::targets::ExecTarget>,
    reaching: Option<&crate::rows::Reaching>,
) -> Result<&'a SandboxProvider, String> {
    let reachable: Vec<&'a SandboxProvider> = providers.iter().filter(|p| crate::targets::provider_covers(reaching, p)).collect();
    let none_reach = reachable.is_empty() && reaching.is_some();
    if let Some(id) = asked {
        return reachable.iter().copied().find(|p| &p.id == id).ok_or_else(|| match reachable.as_slice() {
            [] if none_reach => format!("no such sandbox provider `{id}`: none set up reaches this work; set who may use one in Places"),
            [] => format!("no such sandbox provider `{id}`: none is set up; add one in Places"),
            _ => format!("no such sandbox provider `{id}`: name one of {} (`places_targets` lists them too)", named(&reachable)),
        });
    }
    if let [only] = reachable.as_slice() {
        return Ok(*only);
    }
    if none_reach {
        return Err("no sandbox provider set up reaches this work: set who may use one in Places".into());
    }
    if reachable.is_empty() {
        return Err("no sandbox provider is set up: add one in Places".into());
    }
    if let Some(heavy) = reachable.iter().copied().find(|p| p.use_for_heavy_jobs) {
        return Ok(heavy);
    }
    if let Some(crate::targets::ExecTarget::Sandbox { provider }) = target {
        if let Some(found) = reachable.iter().copied().find(|p| &p.id == provider) {
            return Ok(found);
        }
    }
    Err(format!("{} sandbox providers are set up and none is the default: name one with `provider`: {} (`places_targets` lists them too)", reachable.len(), named(&reachable)))
}

/// Each provider as an answer names it: its name as a rule quotes it (on
/// one line, no backtick), and its id.
fn named(providers: &[&SandboxProvider]) -> String {
    providers.iter().map(|p| format!("{} (`{}`)", crate::places::name_in_rule(&p.name), p.id)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::{RamGb, SandboxAndroidSpec, SandboxFields, SandboxKind, SandboxResources, SandboxSizeSpec, SandboxWindowsSpec};

    /// P0-B: a sandbox job reuses a fresh green receipt by default; `force`,
    /// `reuse_verified: false`, a kept or named sandbox, no folder sent, or
    /// secrets given each run it instead. `{}` still writes as `{}`.
    #[test]
    fn a_job_reuses_a_green_receipt_unless_it_may_not() {
        let plain: JobSandbox = serde_json::from_str("{}").unwrap();
        assert!(plain.reuse_verified && !plain.force && plain.reuses(false));
        assert_eq!(serde_json::to_string(&plain).unwrap(), "{}");
        assert!(!plain.reuses(true) && !plain.receipts(true), "a job given secrets is neither kept as a receipt nor reuses one");
        let forced: JobSandbox = serde_json::from_value(serde_json::json!({ "force": true })).unwrap();
        assert!(!forced.reuses(false) && forced.receipts(false), "a forced run still leaves its receipt");
        let opted: JobSandbox = serde_json::from_value(serde_json::json!({ "reuse_verified": false })).unwrap();
        assert!(!opted.reuses(false) && opted.receipts(false));
        let kept = JobSandbox { keep: true, ..JobSandbox::default() };
        assert!(!kept.reuses(false) && kept.receipts(false));
        let pulls = JobSandbox { pull: Some(JobPull { paths: vec!["dist".into()], to: None }), ..JobSandbox::default() };
        assert!(!pulls.reuses(false) && pulls.receipts(false), "a reuse brings no files back");
        let named = JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() };
        assert!(!named.reuses(false) && !named.receipts(false), "a sandbox already running holds what earlier jobs left");
        let nothing_sent = JobSandbox { upload: false, ..JobSandbox::default() };
        assert!(!nothing_sent.reuses(false) && !nothing_sent.receipts(false));
        assert_eq!(serde_json::to_value(&forced).unwrap(), serde_json::json!({ "force": true }));
        assert_eq!(serde_json::to_value(&opted).unwrap(), serde_json::json!({ "reuse_verified": false }));
    }

    #[test]
    fn a_receipts_environment_is_its_pinned_provider_and_base() {
        const C: &str = "sbx_01JD0000000000000000000003";
        assert_eq!(JobSandbox::default().receipt_env(), "auto|default");
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(C).unwrap()), image: Some(" pill-rust ".into()), ..JobSandbox::default() };
        assert_eq!(pinned.receipt_env(), format!("{C}|pill-rust"));
        let warm = JobSandbox { from: Some("pill-rust-warm".into()), ..JobSandbox::default() };
        assert_eq!(warm.receipt_env(), "auto|default|from=pill-rust-warm", "a warm base is another environment");
    }

    /// SP-0b: a size, vCPUs, RAM or a GPU asked for each make another
    /// environment, so a sized or GPU job never reuses a default or
    /// differently sized run's receipt; blank names are no ask at all.
    #[test]
    fn a_receipts_environment_includes_its_size_and_gpu() {
        let envs = [
            JobSandbox::default(),
            JobSandbox { size: Some(" xlarge ".into()), ..JobSandbox::default() },
            JobSandbox { size: Some("large".into()), ..JobSandbox::default() },
            JobSandbox { vcpu: Some(16), ..JobSandbox::default() },
            JobSandbox { vcpu: Some(8), ..JobSandbox::default() },
            JobSandbox { ram_gb: Some(32), ..JobSandbox::default() },
            JobSandbox { gpu: Some("a100".into()), ..JobSandbox::default() },
            JobSandbox { gpu: Some("h100".into()), ..JobSandbox::default() },
            JobSandbox { os: Some("macos".into()), ..JobSandbox::default() },
        ]
        .map(|s| s.receipt_env());
        assert_eq!(envs[0], "auto|default", "none asked: as it was");
        assert_eq!(envs[1], "auto|default|size=xlarge");
        assert_eq!(envs[3], "auto|default|vcpu=16");
        assert_eq!(envs[5], "auto|default|ram=32");
        assert_eq!(envs[6], "auto|default|gpu=a100");
        assert_eq!(envs[8], "auto|default|os=macos");
        let distinct: std::collections::HashSet<&String> = envs.iter().collect();
        assert_eq!(distinct.len(), envs.len(), "{envs:?}");
        let blank = JobSandbox { size: Some("  ".into()), gpu: Some(String::new()), os: Some("linux".into()), ..JobSandbox::default() };
        assert_eq!(blank.receipt_env(), "auto|default");
        let all = JobSandbox { from: Some("warm".into()), size: Some("xlarge".into()), vcpu: Some(16), ram_gb: Some(32), gpu: Some("a100".into()), ..JobSandbox::default() };
        assert_eq!(all.receipt_env(), "auto|default|from=warm|size=xlarge|vcpu=16|ram=32|gpu=a100");
    }

    /// Commands match only where `sh` runs them alike: line endings and
    /// trailing whitespace go, a run of spaces inside a line stays.
    #[test]
    fn commands_normalize_only_where_they_run_alike() {
        // Trimmed at both ends, as the record keeps (and the hub runs) it.
        assert_eq!(normalized_command("  cargo test --locked \r\n"), "cargo test --locked");
        // Nothing inside is touched: a line's trailing whitespace, a line
        // ending or an escaped space each may change what `sh` runs.
        assert_ne!(normalized_command("set -e  \ncargo test"), normalized_command("set -e\ncargo test"));
        assert_ne!(normalized_command("set -e\r\ncargo test"), normalized_command("set -e\ncargo test"));
        assert_ne!(normalized_command("printf '[%s]' a\\ \nprintf '[%s]' b"), normalized_command("printf '[%s]' a\\\nprintf '[%s]' b"));
        assert_ne!(normalized_command("echo 'a  b'"), normalized_command("echo 'a b'"));
        assert_ne!(normalized_command("cargo test"), normalized_command("cargo  test"));
    }

    fn provider(id: &str, name: &str, heavy: bool) -> SandboxProvider {
        SandboxProvider {
            reach: Default::default(),
            id: SandboxProviderId::parse(id).unwrap(),
            name: name.into(),
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-lab".into(),
            credential: None,
            fields: SandboxFields::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: heavy,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        }
    }

    const A: &str = "sbx_01JD0000000000000000000001";
    const B: &str = "sbx_01JD0000000000000000000002";

    #[test]
    fn an_empty_sandbox_is_a_new_one_on_the_heavy_jobs_provider_sent_the_folder_and_destroyed() {
        let asked: JobSandbox = serde_json::from_str("{}").unwrap();
        assert_eq!(asked, JobSandbox::default(), "`{{}}` and the default are one");
        assert!(asked.upload && !asked.keep && asked.destroys());
        let bare: JobSandbox = serde_json::from_str(r#"{"upload":false}"#).unwrap();
        assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({ "upload": false }));
        assert_eq!((asked.timeout(), asked.image()), (SANDBOX_JOB_DEFAULT_S, "default"));
        // `default`, case and space aside, is the one default base (and its receipt's).
        for said in ["DEFAULT", " Default ", "default\t", "  "] {
            let image = JobSandbox { image: Some(said.into()), ..JobSandbox::default() };
            assert_eq!(image.image(), SANDBOX_IMAGE_DEFAULT, "{said:?}");
            assert_eq!(image.receipt_env(), asked.receipt_env(), "{said:?}");
        }
        assert_eq!(JobSandbox { image: Some(" pill-rust ".into()), ..JobSandbox::default() }.image(), "pill-rust");
        assert_eq!(serde_json::to_value(&asked).unwrap(), serde_json::json!({}));
        let providers = [provider(A, "Lab", false), provider(B, "boat.dev", true)];
        assert_eq!(job_provider(&providers, &asked).unwrap().name, "boat.dev");
        // Named, any provider; one not there is refused.
        let named = JobSandbox { provider: Some(SandboxProviderId::parse(A).unwrap()), ..JobSandbox::default() };
        assert_eq!(job_provider(&providers, &named).unwrap().name, "Lab");
        let gone = JobSandbox { provider: Some(SandboxProviderId::parse("sbx_01JD0000000000000000000009").unwrap()), ..JobSandbox::default() };
        assert!(job_provider(&providers, &gone).unwrap_err().contains("no such sandbox provider"));
        // None takes heavy jobs, or none is set up: said which.
        assert!(job_provider(&providers[..1], &asked).unwrap_err().contains("no sandbox provider takes heavy jobs"));
        assert!(job_provider(&[], &asked).unwrap_err().contains("no sandbox provider is set up"));
    }

    /// `os` is one of four words (case and spaces aside), never with a GPU
    /// for a Mac; a macOS job goes only to heavy-job providers that allow
    /// it, passing over the rest in order, and fails saying so when none does.
    #[test]
    fn a_macos_job_goes_only_where_macos_is_allowed() {
        let os = |os: &str| JobSandbox { os: Some(os.into()), ..JobSandbox::default() };
        for ok in ["linux", "macos", " MacOS ", "LINUX"] {
            assert_eq!(os(ok).check(), Ok(()), "{ok:?}");
        }
        for bad in ["win", "", "darwin", "mac os"] {
            assert!(os(bad).check().unwrap_err().contains("`os` is `linux`, `macos`, `windows` or `android`"), "{bad:?}");
        }
        assert!(os("macos").macos() && os(" MACOS").macos() && !os("linux").macos() && !JobSandbox::default().macos());
        let gpu = JobSandbox { gpu: Some("L4".into()), ..os("macos") };
        assert_eq!(gpu.check().unwrap_err(), "macOS sandboxes do not take GPUs");
        assert_eq!(JobSandbox { gpu: Some("L4".into()), ..os("linux") }.check(), Ok(()));
        assert_eq!(serde_json::to_value(os("macos")).unwrap(), serde_json::json!({ "os": "macos" }));
        // Routing: Linux-only first, macOS-off second, allowed third.
        const C: &str = "sbx_01JD0000000000000000000003";
        let mut off = provider(B, "Off", true);
        off.resources.macos = Some(crate::places::SandboxMacosSpec::default());
        let mut mac = provider(C, "Mac", true);
        mac.resources.macos = Some(crate::places::SandboxMacosSpec::default());
        mac.sizing.allow_macos = true;
        let providers = [provider(A, "Linux", true), off.clone(), mac];
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(job_providers(&providers, &os("macos")).unwrap()), ["Mac"]);
        // Linux: Off and Mac say Macs alone, so a Linux job is never asked of them (R2-M2).
        assert_eq!(names(job_providers(&providers, &os("linux")).unwrap()), ["Linux"], "never a Mac-only plugin");
        let none = [provider(A, "Linux", true), off];
        assert!(job_providers(&none, &os("macos")).unwrap_err().contains("no heavy-job sandbox provider allows macOS"));
        // Pinned to one that does not allow it: refused, never moved.
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(B).unwrap()), ..os("macos") };
        assert!(job_providers(&providers, &pinned).unwrap_err().contains("Allow macOS"));
        // A kept Mac run in again with no provider named: the first that
        // allows macOS, never the first for heavy jobs; a Linux sandbox as before.
        let again = JobSandbox { sandbox: Some("m_1".into()), ..os("macos") };
        assert_eq!(names(job_providers(&providers, &again).unwrap()), ["Mac"]);
        assert_eq!(job_provider(&providers, &again).unwrap().name, "Mac", "the provider its kept-sandbox owner is read on");
        let linux_again = JobSandbox { sandbox: Some("sb_1".into()), ..JobSandbox::default() };
        assert_eq!(names(job_providers(&providers, &linux_again).unwrap()), ["Linux"]);
        assert_eq!(job_providers(&none, &again).unwrap_err(), NO_MACOS_PROVIDER);
        // Named, that one alone, as any job.
        let named = JobSandbox { provider: Some(SandboxProviderId::parse(A).unwrap()), sandbox: Some("sb_1".into()), ..os("linux") };
        assert_eq!(names(job_providers(&providers, &named).unwrap()), ["Linux"]);
    }

    /// Each OS has one word, on the wire, in `create --os` and in a
    /// receipt's environment, where Linux is never said.
    #[test]
    fn a_sandbox_s_os_is_one_word() {
        for (os, word) in [(SandboxOs::Linux, "linux"), (SandboxOs::Macos, "macos"), (SandboxOs::Windows, "windows"), (SandboxOs::Android, "android")] {
            assert_eq!((os.as_str(), serde_json::to_value(os).unwrap()), (word, serde_json::json!(word)));
            assert_eq!(serde_json::from_value::<SandboxOs>(serde_json::json!(word)).unwrap(), os);
            assert_eq!(SandboxOs::parse(&format!(" {} ", word.to_uppercase())), Some(os));
            let asked = JobSandbox { os: Some(word.into()), ..JobSandbox::default() };
            assert_eq!((asked.check(), asked.target_os()), (Ok(()), os));
            assert_eq!(asked.receipt_env(), if os == SandboxOs::Linux { "auto|default".to_owned() } else { format!("auto|default|os={word}") });
            assert_eq!(asked.takes_default_image(), os == SandboxOs::Linux, "{word}: the default template is a Linux one");
            let gpu = JobSandbox { gpu: Some("L4".into()), ..asked };
            assert_eq!(gpu.check().is_ok(), os == SandboxOs::Linux, "{word}: a GPU is Linux's alone");
        }
        assert_eq!((SandboxOs::parse("darwin"), SandboxOs::default(), JobSandbox::default().target_os()), (None, SandboxOs::Linux, SandboxOs::Linux));
    }

    /// A Windows job goes only where the member allows Windows; an Android
    /// one wherever its sandboxes are; each is kept to run in again on the
    /// one provider that has it, and refused saying so where none does.
    #[test]
    fn a_windows_or_android_job_goes_only_where_it_may() {
        let os = |os: &str| JobSandbox { os: Some(os.into()), ..JobSandbox::default() };
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let linux = SandboxResources { sizes: vec![SandboxSizeSpec::new("default", 4, 8)], default_vcpu: Some(4), default_ram_gb: Some(RamGb::gib(8)), ..Default::default() };
        let mut plain = provider(A, "Linux", true);
        plain.resources = linux.clone();
        let mut both = provider(B, "Both", true);
        both.resources = SandboxResources {
            windows: Some(SandboxWindowsSpec { sizes: linux.sizes.clone(), default_vcpu: Some(4), default_ram_gb: Some(8), license_surcharge: true }),
            android: Some(SandboxAndroidSpec::default()),
            ..linux
        };
        let off = [plain.clone(), both.clone()];
        assert_eq!(job_providers(&off, &os("windows")).unwrap_err(), NO_WINDOWS_PROVIDER);
        assert_eq!(names(job_providers(&off, &os("android")).unwrap()), ["Both"], "Android asks no switch");
        both.sizing.allow_windows = true;
        let on = [plain.clone(), both];
        for word in ["windows", "android"] {
            assert_eq!(names(job_providers(&on, &os(word)).unwrap()), ["Both"], "{word}");
            let again = JobSandbox { sandbox: Some("m_1".into()), ..os(word) };
            assert_eq!(names(job_providers(&on, &again).unwrap()), ["Both"], "{word}: never the first for heavy jobs");
        }
        assert_eq!(names(job_providers(&on, &os("linux")).unwrap()), ["Linux", "Both"], "Linux as before");
        // No refusal names a switch no screen shows yet.
        assert!(!NO_WINDOWS_PROVIDER.contains("Allow Windows") && !NO_WINDOWS_PROVIDER.contains("Settings"));
        for (word, needs) in [("windows", true), (" Android ", true), ("linux", false), ("macos", false)] {
            assert_eq!(os(word).needs_screens_feature(), needs, "{word}");
        }
        assert!(!JobSandbox::default().needs_screens_feature() && crate::features::PRODUCT_FEATURES.iter().any(|f| f.id == SANDBOX_SCREENS_FEATURE));
        assert_eq!(job_providers(&[plain], &os("android")).unwrap_err(), NO_ANDROID_PROVIDER);
    }

    /// A job naming a template goes only where one is offered; a base no
    /// provider lists goes everywhere, as before.
    #[test]
    fn a_template_job_goes_only_where_the_template_is_offered() {
        const C: &str = "sbx_01JD0000000000000000000003";
        let offers = |id: &str, name: &str| {
            let mut p = provider(id, name, true);
            p.resources.templates = vec!["t3os".into(), "minimal".into()];
            p
        };
        let on = |image: &str| JobSandbox { image: Some(image.into()), ..JobSandbox::default() };
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let providers = [provider(A, "Linux", true), offers(B, "Insta")];
        for image in ["t3os", " T3OS@v1 "] {
            assert_eq!(names(job_providers(&providers, &on(image)).unwrap()), ["Insta"], "{image}");
        }
        for image in ["pill-rust", "ubuntu:24.04", "default", " Default "] {
            assert_eq!(names(job_providers(&providers, &on(image)).unwrap()), ["Linux", "Insta"], "{image}");
        }
        assert_eq!(names(job_providers(&providers, &JobSandbox::default()).unwrap()), ["Linux", "Insta"]);
        // Pinned: that one alone, as any job.
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(A).unwrap()), ..on("t3os") };
        assert_eq!(names(job_providers(&providers, &pinned).unwrap()), ["Linux"]);
        // One that offers it and takes no heavy jobs narrows nothing.
        let idle = [provider(A, "Linux", true), SandboxProvider { use_for_heavy_jobs: false, ..offers(B, "Insta") }];
        assert_eq!(names(job_providers(&idle, &on("t3os")).unwrap()), ["Linux"]);
        // Reserved names never route, whoever is there.
        for image in ["macos", "gpu-l4", "windows@11"] {
            assert!(job_providers(&providers, &on(image)).unwrap_err().contains("is not a sandbox's base"), "{image}");
        }
        // The only one that offers it out of reach: refused, never named, never another's base.
        let (mine, other) = (work_in(P1, None, false), work_in(P2, None, false));
        let built_in = |p: SandboxProvider| SandboxProvider { kind: crate::places::SandboxKind::Integrated, plugin: "instabox.sh".into(), ..p };
        let secret = [provider(A, "Linux", true), reaching_only(built_in(offers(B, "Secret Lab")), &[P1])];
        assert_eq!(names(job_providers_for(&secret, &on("t3os"), Some(&mine)).unwrap()), ["Secret Lab"]);
        let why = job_providers_for(&secret, &on("t3os"), Some(&other)).unwrap_err();
        assert!(why.contains("in reach of this work offers the template `t3os`") && !why.contains("Secret") && !why.contains(B), "{why}");
        // A custom one's own names are never told: asked of one out of
        // reach, a template is answered as a name nobody offers.
        let mut lab = reaching_only(offers(B, "Secret Lab"), &[P1]);
        lab.resources.templates.push("merger-tools".into());
        let custom = [provider(A, "Linux", true), lab.clone()];
        for image in ["merger-tools", "t3os", "no-such-template"] {
            assert_eq!(names(job_providers_for(&custom, &on(image), Some(&other)).unwrap()), ["Linux"], "{image}");
        }
        assert_eq!(names(job_providers_for(&custom, &on("merger-tools"), Some(&mine)).unwrap()), ["Secret Lab"]);
        // Nor one a built-in provider's plugin says that pill.dev's table does not.
        let said = [provider(A, "Linux", true), built_in(lab)];
        assert_eq!(names(job_providers_for(&said, &on("merger-tools"), Some(&other)).unwrap()), ["Linux"]);
        // A running sandbox of a template: the one that offers it, never a guess of two.
        let again = JobSandbox { sandbox: Some("sb-1".into()), ..on("t3os") };
        assert_eq!(names(job_providers(&providers, &again).unwrap()), ["Insta"]);
        let two = [offers(B, "Insta"), offers(C, "Lab")];
        let why = job_providers(&two, &again).unwrap_err();
        assert!(why.contains("several heavy-job sandbox providers offer the template `t3os`") && why.contains(B) && why.contains(C), "{why}");
        assert_eq!(names(job_providers(&two, &on("t3os")).unwrap()), ["Insta", "Lab"], "a new one may fail over");
    }

    /// A provider's default template is part of what a receipt is for,
    /// wherever a job would start from it.
    #[test]
    fn a_receipt_env_says_each_default_template_the_job_may_start_from() {
        let with = |id: &str, image: Option<&str>| SandboxProvider { default_image: image.map(str::to_owned), ..provider(id, "Lab", true) };
        let plain = JobSandbox::default();
        assert_eq!(plain.receipt_env_on(&[with(A, None), with(B, None)]), plain.receipt_env(), "none set: every receipt kept before still stands");
        let t3os = plain.receipt_env_on(&[with(A, None), with(B, Some("t3os"))]);
        assert_eq!(t3os, format!("auto|default|default@{B}=t3os"));
        assert_ne!(t3os, plain.receipt_env_on(&[with(A, None), with(B, Some("minimal"))]));
        assert_ne!(t3os, plain.receipt_env_on(&[with(A, Some("t3os")), with(B, None)]));
        let both = [with(A, Some("t3os")), with(B, Some("minimal"))];
        assert_eq!(plain.receipt_env_on(&both), plain.receipt_env_on(both.iter().rev()), "whatever their order");
        // Where the job has a base of its own, the default is no part of it.
        for asked in [
            JobSandbox { image: Some("t3os".into()), ..JobSandbox::default() },
            JobSandbox { from: Some("warm".into()), ..JobSandbox::default() },
            JobSandbox { gpu: Some("L4".into()), ..JobSandbox::default() },
            JobSandbox { os: Some("macos".into()), ..JobSandbox::default() },
        ] {
            assert!(!asked.takes_default_image());
            assert_eq!(asked.receipt_env_on(&both), asked.receipt_env(), "{asked:?}");
        }
    }

    /// Two providers allow macOS: a kept Mac run in again with no
    /// `provider` is refused naming both, never a guess; named, it goes
    /// there. A Linux job never lands on a provider with Macs alone, kept
    /// sandbox or not.
    #[test]
    fn a_kept_mac_names_its_provider_when_several_allow_macos_and_linux_skips_mac_only_plugins() {
        const C: &str = "sbx_01JD0000000000000000000003";
        let mac = |id: &str, name: &str| {
            let mut p = provider(id, name, true);
            p.resources.macos = Some(crate::places::SandboxMacosSpec::default());
            p.sizing.allow_macos = true;
            p
        };
        let mut insta = mac(B, "Insta");
        insta.resources.max_vcpu = Some(16);
        let providers = [provider(A, "Linux", true), insta, mac(C, "MacOnly")];
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let again = JobSandbox { sandbox: Some("m_1".into()), os: Some("macos".into()), ..JobSandbox::default() };
        let why = job_providers(&providers, &again).unwrap_err();
        assert!(why.contains("several heavy-job sandbox providers allow macOS") && why.contains(B) && why.contains(C), "{why}");
        // Its `provider` named (as the rule says with several): that one alone.
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(C).unwrap()), ..again.clone() };
        assert_eq!(names(job_providers(&providers, &pinned).unwrap()), ["MacOnly"]);
        // One allows macOS: that one, with no `provider` named.
        let one = [provider(A, "Linux", true), mac(C, "MacOnly")];
        assert_eq!(names(job_providers(&one, &again).unwrap()), ["MacOnly"]);
        // Linux: never the Mac-only plugin, fresh or kept.
        assert_eq!(names(job_providers(&providers, &JobSandbox::default()).unwrap()), ["Linux", "Insta"]);
        let mac_first = [mac(C, "MacOnly"), provider(A, "Linux", true)];
        let kept_linux = JobSandbox { sandbox: Some("sb_1".into()), ..JobSandbox::default() };
        assert_eq!(names(job_providers(&mac_first, &kept_linux).unwrap()), ["Linux"]);
        assert!(job_providers(&mac_first[..1], &kept_linux).unwrap_err().contains("no heavy-job sandbox provider has Linux sandboxes"));
        assert!(job_providers(&mac_first[..1], &JobSandbox::default()).unwrap_err().contains("has macOS sandboxes alone"));
    }

    #[test]
    fn a_jobs_providers_are_the_named_one_alone_else_every_heavy_one_in_order() {
        const C: &str = "sbx_01JD0000000000000000000003";
        let providers = [provider(A, "Lab", true), provider(B, "Spare", false), provider(C, "Fly", true)];
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        // None named: each provider taking heavy jobs, in the kept order.
        assert_eq!(names(job_providers(&providers, &JobSandbox::default()).unwrap()), ["Lab", "Fly"]);
        let flipped = [providers[2].clone(), providers[1].clone(), providers[0].clone()];
        assert_eq!(names(job_providers(&flipped, &JobSandbox::default()).unwrap()), ["Fly", "Lab"]);
        assert_eq!(job_provider(&flipped, &JobSandbox::default()).unwrap().name, "Fly", "the first is the one `job_provider` picks");
        // Named: that one alone, even one not taking heavy jobs; never another.
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(B).unwrap()), ..JobSandbox::default() };
        assert_eq!(names(job_providers(&providers, &pinned).unwrap()), ["Spare"]);
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(C).unwrap()), ..JobSandbox::default() };
        assert_eq!(names(job_providers(&providers, &pinned).unwrap()), ["Fly"]);
        let gone = JobSandbox { provider: Some(SandboxProviderId::parse("sbx_01JD0000000000000000000009").unwrap()), ..JobSandbox::default() };
        assert!(job_providers(&providers, &gone).unwrap_err().contains("no such sandbox provider"));
        // In a sandbox already running: the one named, else the only heavy
        // one; with several, refused naming each, never the first guessed.
        let running = JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() };
        assert_eq!(job_providers(&providers, &running).unwrap_err(), format!("several heavy-job sandbox providers have Linux sandboxes: name the sandbox's `provider` (Lab (`{A}`), Fly (`{C}`))"));
        assert_eq!(names(job_providers(&providers[..2], &running).unwrap()), ["Lab"]);
        let running_on = JobSandbox { provider: Some(SandboxProviderId::parse(C).unwrap()), ..running };
        assert_eq!(names(job_providers(&providers, &running_on).unwrap()), ["Fly"]);
        assert!(job_providers(&providers[1..2], &JobSandbox::default()).unwrap_err().contains("no sandbox provider takes heavy jobs"));
        assert!(job_providers(&[], &JobSandbox::default()).unwrap_err().contains("no sandbox provider is set up"));
    }

    fn held_to(ids: &[&str]) -> JobSandbox {
        JobSandbox { providers: Some(ids.iter().map(|id| SandboxProviderId::parse(id).unwrap()).collect()), ..JobSandbox::default() }
    }

    /// A job's `providers` are one to sixteen, each once, and never beside a
    /// `provider` or a running `sandbox`; the resolver refuses the same,
    /// whoever did not check first.
    #[test]
    fn a_jobs_providers_list_is_checked_before_anything_is_made() {
        let many: Vec<String> = (0..=crate::targets::SANDBOX_CHAIN_MOST).map(|n| format!("sbx_01JD00000000000000000001{n:02}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let most = &many[..crate::targets::SANDBOX_CHAIN_MOST];
        for ok in [&[A][..], &[B, A], most] {
            assert_eq!(held_to(ok).check(), Ok(()), "{ok:?}");
        }
        let id = SandboxProviderId::parse(A).unwrap();
        let everywhere = [provider(A, "Lab", true), provider(B, "Fly", true)];
        for (bad, says) in [
            (JobSandbox { provider: Some(id.clone()), ..held_to(&[A]) }, "name `provider` or `providers`, not both".to_owned()),
            (JobSandbox { sandbox: Some("sb-1".into()), ..held_to(&[A]) }, "a sandbox already running is on one provider: name `provider`, not `providers`".into()),
            (held_to(&[]), "name at least one provider in `providers`, or leave it out".into()),
            (held_to(&many), "`providers` names at most 16 providers".into()),
            (held_to(&[A, B, A]), format!("`providers` names `{A}` more than once")),
        ] {
            assert_eq!(bad.check().unwrap_err(), says);
            assert_eq!(job_providers(&everywhere, &bad).unwrap_err(), says, "the resolver refuses it alike");
        }
        // Left out, nothing is written; given, in the order it was.
        assert_eq!(serde_json::to_value(held_to(&[B, A])).unwrap(), serde_json::json!({ "providers": [B, A] }));
        assert_eq!(serde_json::from_value::<JobSandbox>(serde_json::json!({ "providers": null })).unwrap(), JobSandbox::default());
        assert!(serde_json::from_value::<JobSandbox>(serde_json::json!({ "providers": ["boat.dev"] })).is_err(), "ids, never names");
    }

    /// Held to its `providers`, a job runs on those alone, in its own order
    /// and not the workspace's, taking heavy jobs or not; one not set up is
    /// refused by its id. One that cannot take the job is passed over, and
    /// with none left it is refused for each one's reason.
    #[test]
    fn a_job_held_to_its_providers_runs_on_those_alone_in_its_order() {
        const C: &str = "sbx_01JD0000000000000000000003";
        const GONE: &str = "sbx_01JD0000000000000000000009";
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let providers = [provider(A, "Lab", true), provider(B, "Spare", false), provider(C, "Fly", true)];
        assert_eq!(names(job_providers(&providers, &held_to(&[C, A])).unwrap()), ["Fly", "Lab"]);
        assert_eq!(names(job_providers(&providers, &held_to(&[B, C])).unwrap()), ["Spare", "Fly"], "one taking no heavy jobs too");
        assert_eq!(names(job_providers(&providers, &held_to(&[B])).unwrap()), ["Spare"]);
        assert_eq!(names(job_providers(&providers[1..2], &held_to(&[B])).unwrap()), ["Spare"], "though none takes heavy jobs");
        assert_eq!(job_providers(&providers, &held_to(&[A, GONE])).unwrap_err(), format!("no such sandbox provider `{GONE}`: add it in Places first"));

        // Its size: past one's max job size, that one is passed over; past
        // every one's, refused, though one not listed would take it.
        let sizes = [("small", 2, 4), ("medium", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)].map(|(n, c, r)| SandboxSizeSpec::new(n, c, r)).to_vec();
        let sized = |id: &str, name: &str, most: &str| {
            let mut p = provider(id, name, true);
            p.resources = SandboxResources { sizes: sizes.clone(), default_vcpu: Some(4), default_ram_gb: Some(RamGb::gib(8)), max_vcpu: Some(16), max_ram_gb: Some(32), ..Default::default() };
            p.sizing.max_size = Some(most.into());
            p
        };
        let providers = [sized(A, "Wide", "xlarge"), sized(B, "Narrow", "large"), sized(C, "Slim", "medium")];
        let xlarge = |ids: &[&str]| JobSandbox { size: Some("xlarge".into()), ..held_to(ids) };
        assert_eq!(names(job_providers(&providers, &xlarge(&[B, A])).unwrap()), ["Wide"]);
        let why = job_providers(&providers, &xlarge(&[B, C])).unwrap_err();
        assert!(why.contains("Narrow") && why.contains("; ") && why.contains("Slim") && !why.contains("Wide"), "{why}");
        // Its GPU and OS alike.
        for asked in [JobSandbox { gpu: Some("L4".into()), ..held_to(&[A, B]) }, JobSandbox { os: Some("macos".into()), ..held_to(&[A, B]) }] {
            let why = job_providers(&providers, &asked).unwrap_err();
            assert!(why.contains("Wide") && why.contains("Narrow") && !why.contains("Slim"), "{why}");
        }
        let mut mac = provider(C, "Mac", false);
        mac.resources.macos = Some(crate::places::SandboxMacosSpec::default());
        mac.sizing.allow_macos = true;
        let with_mac = [provider(A, "Linux", true), mac];
        assert_eq!(names(job_providers(&with_mac, &JobSandbox { os: Some("macos".into()), ..held_to(&[A, C]) }).unwrap()), ["Mac"]);
    }

    /// Any of a job's `providers` out of its reach refuses it by the id it
    /// was asked by, never the provider's name, whatever the others are:
    /// never passed over in silence.
    #[test]
    fn a_job_listing_a_provider_out_of_its_reach_is_refused_by_its_id_alone() {
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let (mine, other) = (work_in(P1, None, false), work_in(P2, None, false));
        let providers = [reaching_only(provider(A, "Secret Lab", true), &[P1]), provider(B, "boat.dev", true)];
        for ids in [&[A][..], &[A, B], &[B, A]] {
            let asked = held_to(ids);
            assert_eq!(job_providers_for(&providers, &asked, Some(&other)).unwrap_err(), provider_not_in_reach(&SandboxProviderId::parse(A).unwrap()), "{ids:?}");
            assert_eq!(job_providers_for(&providers, &asked, Some(&mine)).unwrap().len(), ids.len(), "{ids:?}");
            assert_eq!(job_providers_for(&providers, &asked, None).unwrap().len(), ids.len(), "the member: every provider");
        }
        // One no provider has, in the same words.
        const GONE: &str = "sbx_01JD00000000000000000000ZZ";
        assert_eq!(job_providers_for(&providers, &held_to(&[B, GONE]), Some(&other)).unwrap_err(), provider_not_in_reach(&SandboxProviderId::parse(GONE).unwrap()));
        assert_eq!(names(job_providers_for(&providers, &held_to(&[B]), Some(&other)).unwrap()), ["boat.dev"]);
    }

    /// A template goes only to those of a job's `providers` that offer it;
    /// one of pill.dev's own that none of them offers is refused, never
    /// started from another base, though one not listed offers it. A Docker
    /// image goes to each.
    #[test]
    fn a_template_job_held_to_its_providers_goes_only_where_it_is_offered() {
        const C: &str = "sbx_01JD0000000000000000000003";
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let mut insta = provider(B, "Insta", true);
        insta.resources.templates = vec!["t3os".into()];
        let providers = [provider(A, "Linux", true), insta, provider(C, "Fly", true)];
        let on = |image: &str, ids: &[&str]| JobSandbox { image: Some(image.into()), ..held_to(ids) };
        assert_eq!(names(job_providers(&providers, &on("t3os", &[A, B])).unwrap()), ["Insta"]);
        let why = job_providers(&providers, &on("t3os", &[A, C])).unwrap_err();
        assert!(why.contains("none of `providers` offers the template `t3os`") && !why.contains("Insta"), "{why}");
        for image in ["ubuntu:24.04", "pill-rust", "default"] {
            assert_eq!(names(job_providers(&providers, &on(image, &[C, A])).unwrap()), ["Fly", "Linux"], "{image}");
        }
    }

    /// A run held to its `providers` is a receipt for that set alone,
    /// whatever order they were in: never the workspace's (`auto`), nor
    /// another set's. One alone is as a pin to it.
    #[test]
    fn a_receipts_environment_is_the_set_of_its_providers() {
        assert_eq!(held_to(&[B, A]).receipt_env(), format!("{A},{B}|default"));
        assert_eq!(held_to(&[A, B]).receipt_env(), held_to(&[B, A]).receipt_env());
        let pinned = JobSandbox { provider: Some(SandboxProviderId::parse(A).unwrap()), ..JobSandbox::default() };
        assert_eq!(held_to(&[A]).receipt_env(), pinned.receipt_env());
        let envs = [JobSandbox::default(), held_to(&[A]), held_to(&[B]), held_to(&[A, B])].map(|s| s.receipt_env());
        assert_eq!(envs.iter().collect::<std::collections::HashSet<_>>().len(), envs.len(), "{envs:?}");
        let with = |id: &str, image: Option<&str>| SandboxProvider { default_image: image.map(str::to_owned), ..provider(id, "Lab", true) };
        let on = [with(A, None), with(B, Some("t3os"))];
        assert_eq!(held_to(&[B, A]).receipt_env_on(&on), format!("{A},{B}|default|default@{B}=t3os"));
        assert_eq!(held_to(&[B, A]).receipt_env_on(&on), held_to(&[A, B]).receipt_env_on(on.iter().rev()));
    }

    #[test]
    fn a_job_allows_the_provider_it_names_else_those_it_lists_else_any() {
        let id = |s: &str| SandboxProviderId::parse(s).unwrap();
        let pinned = JobSandbox { provider: Some(id(A)), ..JobSandbox::default() };
        assert!(pinned.allows_provider(&id(A)) && !pinned.allows_provider(&id(B)));
        assert!(held_to(&[A]).allows_provider(&id(A)) && !held_to(&[A]).allows_provider(&id(B)));
        assert!(held_to(&[A, B]).allows_provider(&id(B)));
        assert!(JobSandbox::default().allows_provider(&id(A)));
    }

    /// A size asked by either name of the standard one, or by numbers,
    /// leaves every heavy-job provider that has it to overflow to.
    #[test]
    fn a_sized_job_may_overflow_to_a_provider_that_names_its_sizes_otherwise() {
        let sizes = [("small", 2, 4), ("medium", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)].map(|(n, c, r)| SandboxSizeSpec::new(n, c, r)).to_vec();
        let mut own = provider(A, "Custom Heavy", true);
        own.resources = SandboxResources { sizes, default_vcpu: Some(4), default_ram_gb: Some(RamGb::gib(8)), max_vcpu: Some(16), max_ram_gb: Some(32), ..Default::default() };
        own.sizing.max_size = Some("xlarge".into());
        let standard = SandboxProvider { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), ..provider(B, "boat.dev", true) };
        let mut boat = standard.clone();
        boat.sizing.max_size = Some("xlarge".into());
        let takes = |boat: &SandboxProvider, asked: &JobSandbox| job_providers_for(&[own.clone(), boat.clone()], asked, None).unwrap().into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let twelve = JobSandbox { vcpu: Some(12), ram_gb: Some(24), ..JobSandbox::default() };
        for asked in [JobSandbox { size: Some("medium".into()), ..JobSandbox::default() }, JobSandbox { size: Some("default".into()), ..JobSandbox::default() }, twelve.clone()] {
            assert_eq!(takes(&boat, &asked), ["Custom Heavy", "boat.dev"], "{asked:?}");
        }
        // Past boat.dev's ceiling (its standard 4c/8G): passed over.
        assert_eq!(takes(&standard, &twelve), ["Custom Heavy"]);
    }

    #[test]
    fn a_sandboxes_list_with_no_provider_lists_the_workspaces_default() {
        use crate::targets::ExecTarget;
        let id = |s: &str| SandboxProviderId::parse(s).unwrap();
        let c = "sbx_01JD0000000000000000000003";
        // The only one, heavy jobs or not.
        let only = [provider(A, "Lab", false)];
        assert_eq!(list_provider(&only, None, None).unwrap().name, "Lab");
        // Several: the one heavy jobs go to, as `job_start` picks.
        let several = [provider(A, "Lab", false), provider(B, "boat.dev", true)];
        assert_eq!(list_provider(&several, None, None).unwrap().name, "boat.dev");
        // The heavy jobs one comes before a target naming another.
        assert_eq!(list_provider(&several, None, Some(&ExecTarget::Sandbox { provider: id(A) })).unwrap().name, "boat.dev");
        // None takes heavy jobs: the sandbox the work's target names.
        let plain = [provider(A, "Lab", false), provider(B, "boat.dev", false)];
        let target = ExecTarget::Sandbox { provider: id(A) };
        assert_eq!(list_provider(&plain, None, Some(&target)).unwrap().name, "Lab");
        // A target that is no sandbox, or one no longer set up, is no default.
        let gone = ExecTarget::Sandbox { provider: id(c) };
        let node = ExecTarget::Node { node: crate::ids::NodeId::parse("nod_01JD0000000000000000000001").unwrap() };
        for target in [None, Some(&gone), Some(&node)] {
            let why = list_provider(&plain, None, target).unwrap_err();
            assert!(why.contains("2 sandbox providers are set up and none is the default"), "{why}");
            assert!(why.contains(&format!("Lab (`{A}`)")) && why.contains(&format!("boat.dev (`{B}`)")), "{why}");
            assert!(why.contains("`provider`") && why.contains("`places_targets`"), "{why}");
        }
        // None set up.
        assert!(list_provider(&[], None, None).unwrap_err().contains("no sandbox provider is set up"));
        // Named: any of them, heavy jobs or not, over any default.
        assert_eq!(list_provider(&several, Some(&id(A)), Some(&ExecTarget::Sandbox { provider: id(B) })).unwrap().name, "Lab");
        // Named but not there: refused, naming those that are.
        let why = list_provider(&several, Some(&id(c)), None).unwrap_err();
        assert!(why.contains(&format!("no such sandbox provider `{c}`")) && why.contains(&format!("Lab (`{A}`)")) && why.contains("`places_targets`"), "{why}");
        assert!(list_provider(&[], Some(&id(c)), None).unwrap_err().contains("none is set up"));
        // A name that would break the line or the quote is kept to one.
        let odd = [provider(A, "Odd\nname `x`", false), provider(B, "B", false)];
        let why = list_provider(&odd, None, None).unwrap_err();
        assert!(why.contains("Odd name 'x' (`"), "{why}");
    }

    /// Work in project `p`, as a reach sees it: its own thread and root
    /// alike, in compartment `c` (sealed or not).
    fn work_in(p: &str, c: Option<&str>, sealed: bool) -> crate::rows::Reaching {
        crate::rows::Reaching::work(crate::rows::ReachCtx {
            project: Some(crate::ids::ProjectId::parse(p).unwrap()),
            compartment: c.map(|c| crate::ids::CompartmentId::parse(c).unwrap()),
            sealed,
            root: None,
            line: None,
        })
    }

    /// A provider reaching these projects alone (no threads outside them).
    fn reaching_only(mut p: SandboxProvider, projects: &[&str]) -> SandboxProvider {
        p.reach = Some(crate::rows::Reach {
            projects: crate::rows::ProjectReach::Only { projects: projects.iter().map(|id| crate::ids::ProjectId::parse(id).unwrap()).collect() },
            ..crate::rows::Reach::nowhere()
        });
        p
    }

    const P1: &str = "prj_01JD0000000000000000000001";
    const P2: &str = "prj_01JD0000000000000000000002";
    const SEALED: &str = "cmp_01JD0000000000000000000001";

    /// Slice 1 P2-2: a job never runs on a provider whose reach leaves its
    /// work out. Named, it is refused by the id asked (never the provider's
    /// name); for heavy jobs, one out of reach is passed over, and with none
    /// in reach the job is refused, never run on one out of reach. The
    /// member (no reach) and a provider with no reach of its own are as
    /// before, a sealed compartment's work included.
    #[test]
    fn a_job_never_runs_on_a_provider_out_of_its_reach() {
        let names = |v: Vec<&SandboxProvider>| v.into_iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let id = |s: &str| SandboxProviderId::parse(s).unwrap();
        let (mine, other) = (work_in(P1, None, false), work_in(P2, None, false));
        let providers = [reaching_only(provider(A, "Secret Lab", true), &[P1]), provider(B, "boat.dev", true)];
        // Heavy-job default: out of reach, passed over.
        assert_eq!(names(job_providers_for(&providers, &JobSandbox::default(), Some(&mine)).unwrap()), ["Secret Lab", "boat.dev"]);
        assert_eq!(names(job_providers_for(&providers, &JobSandbox::default(), Some(&other)).unwrap()), ["boat.dev"]);
        assert_eq!(names(job_providers_for(&providers, &JobSandbox::default(), None).unwrap()), ["Secret Lab", "boat.dev"], "the member: every provider");
        assert_eq!(names(job_providers(&providers, &JobSandbox::default()).unwrap()), ["Secret Lab", "boat.dev"], "no reach: as before");
        // None in reach: refused, never one out of it.
        let why = job_providers_for(&providers[..1], &JobSandbox::default(), Some(&other)).unwrap_err();
        assert_eq!(why, NO_HEAVY_PROVIDER_REACHES);
        assert!(!why.contains("Secret Lab"), "{why}");
        // Named: in reach runs there; out of reach is refused by the id
        // asked, the provider's name never said.
        let pinned = JobSandbox { provider: Some(id(A)), ..JobSandbox::default() };
        assert_eq!(names(job_providers_for(&providers, &pinned, Some(&mine)).unwrap()), ["Secret Lab"]);
        let why = job_providers_for(&providers, &pinned, Some(&other)).unwrap_err();
        assert_eq!(why, provider_not_in_reach(&id(A)));
        assert!(!why.contains("Secret Lab"), "{why}");
        assert_eq!(job_provider(&providers, &pinned).unwrap().name, "Secret Lab", "no reach: as before");
        // A kept sandbox with no provider named is on the first heavy-job
        // provider in reach alone.
        let again = JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() };
        assert_eq!(names(job_providers_for(&providers, &again, Some(&other)).unwrap()), ["boat.dev"]);
        assert_eq!(job_providers_for(&providers[..1], &again, Some(&other)).unwrap_err(), NO_HEAVY_PROVIDER_REACHES);
        // A reach narrowed to nowhere leaves out every work, its own too.
        let mut closed = provider(A, "Closed", true);
        closed.reach = Some(crate::rows::Reach::nowhere());
        assert_eq!(job_providers_for(std::slice::from_ref(&closed), &JobSandbox::default(), Some(&mine)).unwrap_err(), NO_HEAVY_PROVIDER_REACHES);
        // A sealed compartment's work: a provider reaching every project
        // leaves it out (`ProjectReach::All` stops at a seal); one with no
        // reach of its own serves it.
        let sealed = work_in(P1, Some(SEALED), true);
        let mut all = provider(A, "All open", true);
        all.reach = Some(crate::rows::Reach::everywhere());
        let open = [all, provider(B, "Unset", true)];
        assert_eq!(names(job_providers_for(&open, &JobSandbox::default(), Some(&sealed)).unwrap()), ["Unset"]);
        assert_eq!(names(job_providers_for(&open, &JobSandbox::default(), Some(&mine)).unwrap()), ["All open", "Unset"]);
        // A macOS job whose only Mac is out of reach is refused in the very
        // words of one where there is no Mac at all. A kept macOS sandbox
        // with no provider named is refused alike.
        let mut mac = reaching_only(provider(B, "Secret Mac", true), &[P1]);
        mac.resources.macos = Some(crate::places::SandboxMacosSpec::default());
        mac.sizing.allow_macos = true;
        let with_mac = [provider(A, "Linux", true), mac];
        let macos = JobSandbox { os: Some("macos".into()), ..JobSandbox::default() };
        assert_eq!(names(job_providers_for(&with_mac, &macos, Some(&mine)).unwrap()), ["Secret Mac"]);
        assert_eq!(job_providers_for(&with_mac, &macos, Some(&other)).unwrap_err(), NO_MACOS_PROVIDER_IN_REACH);
        let kept_mac = JobSandbox { sandbox: Some("mac-1".into()), ..macos.clone() };
        assert_eq!(job_providers_for(&with_mac, &kept_mac, Some(&other)).unwrap_err(), NO_MACOS_PROVIDER_IN_REACH);
        assert_eq!(job_providers_for(&with_mac[..1], &macos, Some(&other)).unwrap_err(), NO_MACOS_PROVIDER_IN_REACH, "no Mac at all: the same words");
        assert_eq!(job_providers_for(&with_mac[..1], &macos, None).unwrap_err(), NO_MACOS_PROVIDER, "the member: as before");
        assert!(!NO_MACOS_PROVIDER_IN_REACH.contains("Secret") && !NO_GPU_PROVIDER_IN_REACH.contains("Secret"));
        // A kept sandbox refused by the record names the sandbox alone.
        let why = kept_unreached("sb-9");
        assert!(why.contains("`sb-9`") && why.contains("does not reach this work"), "{why}");
    }

    /// What work held to a reach is refused with never tells what is out of
    /// it: an id beyond it reads as one no provider has, and a workspace
    /// whose providers all leave it out as one with none, whatever they
    /// allow. The member's own refusals still say which.
    #[test]
    fn a_refusal_never_tells_what_is_out_of_the_works_reach() {
        const GONE: &str = "sbx_01JD00000000000000000000ZZ";
        let id = |s: &str| SandboxProviderId::parse(s).unwrap();
        let sealed = work_in(P2, Some(SEALED), true);
        // Behind the wall: one that takes any job, a Mac's and a GPU's too.
        let mut able = reaching_only(provider(A, "Secret Lab", true), &[P1]);
        able.resources.macos = Some(crate::places::SandboxMacosSpec::default());
        able.sizing.allow_macos = true;
        able.resources.gpus = vec!["A100".into()];
        able.sizing.allow_gpu = true;
        assert!(able.allows_macos() && able.gpu_jobs(), "the premise");
        let light = reaching_only(provider(A, "Secret Lab", false), &[P1]);
        let near = provider(B, "boat.dev", true);
        let asks = [
            JobSandbox::default(),
            JobSandbox { os: Some("macos".into()), ..JobSandbox::default() },
            JobSandbox { gpu: Some("A100".into()), ..JobSandbox::default() },
            JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() },
            JobSandbox { sandbox: Some("sb-1".into()), os: Some("macos".into()), ..JobSandbox::default() },
            JobSandbox { os: Some("windows".into()), ..JobSandbox::default() },
            JobSandbox { os: Some("android".into()), ..JobSandbox::default() },
        ];
        let said = |providers: &[SandboxProvider], ask: &JobSandbox| job_providers_for(providers, ask, Some(&sealed)).map(|v| v.len());
        for ask in &asks {
            // None in reach: none set up, one for light work, one for all.
            let none = said(&[], ask);
            assert_eq!(none, Err(NO_HEAVY_PROVIDER_REACHES.to_owned()));
            assert_eq!(said(std::slice::from_ref(&light), ask), none, "{ask:?}");
            assert_eq!(said(std::slice::from_ref(&able), ask), none, "{ask:?}");
            // One in reach: the same with one behind the wall as without.
            assert_eq!(said(&[near.clone(), able.clone()], ask), said(std::slice::from_ref(&near), ask), "{ask:?}");
        }
        // Pinned: an id beyond reach, and one no provider has.
        let pinned = |p: &str, reaching: Option<&crate::rows::Reaching>| job_providers_for(&[near.clone(), able.clone()], &JobSandbox { provider: Some(id(p)), ..JobSandbox::default() }, reaching).unwrap_err();
        assert_eq!(pinned(A, Some(&sealed)).replace(A, GONE), pinned(GONE, Some(&sealed)));
        // A list: alike, by name and by default.
        let list = |providers: &[SandboxProvider], asked: Option<&SandboxProviderId>| list_provider_for(providers, asked, None, Some(&sealed)).map(|p| p.name.clone()).unwrap_err();
        assert_eq!(list(&[], None), list(std::slice::from_ref(&able), None));
        assert_eq!(list(&[], Some(&id(A))), list(std::slice::from_ref(&able), Some(&id(A))));
        assert_eq!(list(std::slice::from_ref(&able), Some(&id(A))).replace(A, GONE), list(std::slice::from_ref(&able), Some(&id(GONE))));
        // The member is told which it is, as before.
        assert!(pinned(GONE, None).contains("no such sandbox provider: add it in Places first"));
        let whole = |providers: &[SandboxProvider], ask: &JobSandbox| job_providers_for(providers, ask, None).map(|v| v.len()).unwrap_err();
        assert!(whole(&[], &asks[0]).contains("no sandbox provider is set up"));
        assert!(whole(std::slice::from_ref(&light), &asks[0]).contains("no sandbox provider takes heavy jobs"));
        assert_eq!(whole(std::slice::from_ref(&near), &asks[1]), NO_MACOS_PROVIDER);
        assert_eq!(whole(std::slice::from_ref(&near), &asks[2]), NO_GPU_PROVIDER);
        assert!(list_provider_for(&[], None, None, None).unwrap_err().contains("no sandbox provider is set up"));
    }

    /// Slice 1 P2-2: `sandboxes.list` lists only a provider whose reach
    /// covers the work: one named out of reach is refused as one not set
    /// up, the answer naming only those in reach; the default is chosen
    /// among those in reach alone.
    #[test]
    fn a_sandboxes_list_never_lists_a_provider_out_of_its_reach() {
        use crate::targets::ExecTarget;
        const C: &str = "sbx_01JD0000000000000000000003";
        let id = |s: &str| SandboxProviderId::parse(s).unwrap();
        let (mine, other) = (work_in(P1, None, false), work_in(P2, None, false));
        let several = [reaching_only(provider(A, "Secret Lab", true), &[P1]), provider(B, "boat.dev", false)];
        // Default: the heavy one when in reach; else the one left in reach.
        assert_eq!(list_provider_for(&several, None, None, Some(&mine)).unwrap().name, "Secret Lab");
        assert_eq!(list_provider_for(&several, None, None, Some(&other)).unwrap().name, "boat.dev");
        assert_eq!(list_provider_for(&several, None, None, None).unwrap().name, "Secret Lab", "the member: as before");
        // Named in reach: listed. Out of reach: refused as not set up,
        // never naming it.
        assert_eq!(list_provider_for(&several, Some(&id(A)), None, Some(&mine)).unwrap().name, "Secret Lab");
        let why = list_provider_for(&several, Some(&id(A)), None, Some(&other)).unwrap_err();
        assert!(why.contains(&format!("no such sandbox provider `{A}`")) && why.contains(&format!("boat.dev (`{B}`)")) && !why.contains("Secret Lab"), "{why}");
        // A target naming one out of reach is no default either.
        let plain = [reaching_only(provider(A, "Secret Lab", false), &[P1]), provider(B, "boat.dev", false), provider(C, "Rack", false)];
        let target = ExecTarget::Sandbox { provider: id(A) };
        assert_eq!(list_provider_for(&plain, None, Some(&target), Some(&mine)).unwrap().name, "Secret Lab");
        let why = list_provider_for(&plain, None, Some(&target), Some(&other)).unwrap_err();
        assert!(why.contains("2 sandbox providers are set up and none is the default") && !why.contains("Secret Lab"), "{why}");
        // None in reach: refused, naming none.
        let why = list_provider_for(&several[..1], None, None, Some(&other)).unwrap_err();
        assert!(why.contains("no sandbox provider set up reaches this work") && !why.contains("Secret Lab"), "{why}");
        let why = list_provider_for(&several[..1], Some(&id(A)), None, Some(&other)).unwrap_err();
        assert!(why.contains("none set up reaches this work") && !why.contains("Secret Lab"), "{why}");
    }

    #[test]
    fn a_sandbox_named_or_kept_is_never_destroyed() {
        let reuse = JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() };
        assert!(!reuse.destroys());
        let kept = JobSandbox { keep: true, ..JobSandbox::default() };
        assert!(!kept.destroys());
    }

    /// Left out, background snapshots follow `keep`, as before the field
    /// was there; said, `snapshots` alone decides.
    #[test]
    fn snapshots_follow_keep_unless_said() {
        for (keep, snapshots, without) in [(false, None, true), (true, None, false), (true, Some(false), true), (false, Some(false), true), (true, Some(true), false), (false, Some(true), false)] {
            let asked = JobSandbox { keep, snapshots, ..JobSandbox::default() };
            assert_eq!(asked.without_snapshots(), without, "keep {keep}, snapshots {snapshots:?}");
            assert_eq!(asked.check(), Ok(()), "keep {keep}, snapshots {snapshots:?}");
            assert_eq!(asked.destroys(), !keep, "never what `snapshots` decides");
            assert_eq!(asked.receipt_env(), JobSandbox::default().receipt_env(), "no part of a receipt's environment");
        }
    }

    /// A job stored before the field reads as it did and is written the
    /// same; one that says it keeps what it said.
    #[test]
    fn snapshots_are_written_only_when_said() {
        let before = serde_json::json!({ "keep": true, "ttl_s": 7200 });
        let kept: JobSandbox = serde_json::from_value(before.clone()).unwrap();
        assert_eq!(kept.snapshots, None);
        assert_eq!(serde_json::to_value(&kept).unwrap(), before);
        for said in [false, true] {
            let sent = serde_json::json!({ "keep": true, "snapshots": said });
            let asked: JobSandbox = serde_json::from_value(sent.clone()).unwrap();
            assert_eq!(asked.snapshots, Some(said));
            assert_eq!(serde_json::to_value(&asked).unwrap(), sent);
        }
        let null: JobSandbox = serde_json::from_value(serde_json::json!({ "snapshots": null })).unwrap();
        assert_eq!(null, JobSandbox::default());
    }

    /// A sandbox already running was made with its snapshots on or off: a
    /// job in it may say neither.
    #[test]
    fn a_running_sandbox_takes_no_snapshots_setting() {
        for said in [false, true] {
            let named = JobSandbox { sandbox: Some("sb-1".into()), snapshots: Some(said), ..JobSandbox::default() };
            assert_eq!(named.check(), Err("a sandbox already running keeps its snapshot setting: leave out `snapshots`".into()), "{said}");
        }
        assert_eq!(JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() }.check(), Ok(()));
    }

    #[test]
    fn a_jobs_sandbox_is_checked_before_anything_is_made() {
        let ok = JobSandbox { folder: Some("~/work/app".into()), image: Some("rust".into()), timeout_s: Some(600), ..JobSandbox::default() };
        assert_eq!(ok.check(), Ok(()));
        for bad in ["-rf", "a\nb", ""] {
            assert!(JobSandbox { sandbox: Some(bad.into()), ..JobSandbox::default() }.check().is_err(), "{bad:?}");
        }
        for bad in ["relative/path", "/", "~", "~/.ssh", "/Users/ana", "/srv/../etc"] {
            let why = JobSandbox { folder: Some(bad.into()), ..JobSandbox::default() }.check().unwrap_err();
            assert!(why.starts_with("the folder sent to a sandbox: "), "{bad}: {why}");
        }
        for bad in ["--privileged", " ", "a\tb"] {
            assert!(JobSandbox { image: Some(bad.into()), ..JobSandbox::default() }.check().is_err(), "{bad:?}");
        }
        assert!(JobSandbox { timeout_s: Some(0), ..JobSandbox::default() }.check().is_err());
        assert!(JobSandbox { timeout_s: Some(SANDBOX_JOB_MOST_S + 1), ..JobSandbox::default() }.check().unwrap_err().contains("six hours"));
        assert!(JobSandbox { sandbox: Some("sb-1".into()), image: Some("rust".into()), ..JobSandbox::default() }.check().unwrap_err().contains("not both"));
        assert!(JobSandbox { sandbox: Some("sb-1".into()), keep: true, ..JobSandbox::default() }.check().unwrap_err().contains("`keep`"));
        assert_eq!(JobSandbox { upload: false, folder: Some("/srv/app".into()), ..JobSandbox::default() }.check(), Err(FOLDER_NOT_UPLOADED.into()));
        // P2-2: a whole volume, however written, is refused before anything
        // is asked, as its pack would refuse it; a folder inside one is not.
        for volume in ["/Volumes/External", "/volumes/external/", "/System/Volumes/Data", "/System/Volumes/VM", "/System/Volumes/Data/Volumes/External", "/Volumes/Macintosh HD/System/Volumes/Data"] {
            let sandbox = JobSandbox { folder: Some(volume.into()), ..JobSandbox::default() };
            let why = sandbox.check_for(Some(SELF)).unwrap_err();
            assert!(why.starts_with("the folder sent to a sandbox: `") && why.ends_with(VOLUME_SAID), "{volume}: {why}");
        }
        assert!(JobSandbox { folder: Some("/System/Volumes".into()), ..JobSandbox::default() }.check().unwrap_err().contains("too broad"));
        for inside in ["/Volumes/External/pill", "/System/Volumes/Data/srv/app", "~/.codex"] {
            assert_eq!(JobSandbox { folder: Some(inside.into()), ..JobSandbox::default() }.check(), Ok(()), "{inside}");
        }
    }

    /// Hill-Climb Wave 24C: a relative path is refused by the name of the
    /// argument that gave it, with the path as given, and never made
    /// absolute; so is any other path the rules refuse, a whole volume too.
    #[test]
    fn a_refused_path_names_the_argument_that_gave_it() {
        let folder = |path: &str| JobSandbox { folder: Some(path.into()), ..JobSandbox::default() };
        let to = |path: &str| JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: Some(path.into()) }), ..JobSandbox::default() };
        for given in ["repo", "./repo", "work/app", "../app", "."] {
            let why = folder(given).check_for(Some(SELF)).unwrap_err();
            assert_eq!(why, format!("the folder sent to a sandbox: in `sandbox.folder`, a task's path is absolute (`/srv/data`) or under the home folder (`~/notes`): `{given}` is not"));
            assert!(!why.contains("pull"), "{why}");
            let why = to(given).check_for(Some(SELF)).unwrap_err();
            assert_eq!(why, format!("the folder a pull lands in: in `sandbox.pull.to`, a task's path is absolute (`/srv/data`) or under the home folder (`~/notes`): `{given}` is not"));
            assert!(!why.contains("sandbox.folder"), "{why}");
        }
        for given in ["~/.ssh", "/", "/srv/../etc", "/Volumes/External"] {
            assert!(folder(given).check_for(Some(SELF)).unwrap_err().contains("`sandbox.folder`"), "{given}");
            assert!(to(given).check_for(Some(SELF)).unwrap_err().contains("`sandbox.pull.to`"), "{given}");
        }
        // Both given, the one that is wrong is named.
        let both = JobSandbox { folder: Some("/srv/app".into()), ..to("out") };
        let why = both.check_for(Some(SELF)).unwrap_err();
        assert!(why.contains("`sandbox.pull.to`") && !why.contains("`sandbox.folder`"), "{why}");
    }

    /// What a model reads of `keep`, `ttl_s` and `pull` (the first paragraph
    /// alone, at most 160 characters) says when a kept sandbox is asked, the
    /// least time to live a job needs, and that a pull needs no `keep`. What
    /// an unasked `keep` needs is said by `keep` alone.
    #[test]
    fn keep_ttl_and_pull_say_what_is_asked_and_the_least_time_to_live() {
        let schema = serde_json::to_value(schemars::schema_for!(JobSandbox)).unwrap();
        let first = |field: &str| {
            let text = schema["properties"][field]["description"].as_str().unwrap_or_else(|| panic!("`{field}` has a description"));
            let para: Vec<&str> = text.trim().lines().take_while(|line| !line.trim().is_empty()).collect();
            para.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let pull_most = format!("{SANDBOX_PULL_MOST_S}s");
        let lives = format!("{SANDBOX_TTL_LEAST_S}-{SANDBOX_TTL_MOST_S}");
        let default = format!("`timeout_s` (default {SANDBOX_JOB_DEFAULT_S})");
        let with_pull = format!("{pull_most} with `pull`");
        let adds = format!("adds {pull_most} to min `ttl_s`");
        for (field, says) in [
            ("keep", vec!["Asked unless `ttl_s` bounds it", "every provider it may run on destroys on TTL", "custom plugins always ask"]),
            ("sandbox", vec!["running sandbox's id", "name `provider` unless kept"]),
            ("ttl_s", vec![lives.as_str(), default.as_str(), with_pull.as_str()]),
            ("pull", vec!["runs before destroy", "needs no `keep`", adds.as_str()]),
        ] {
            let text = first(field);
            assert!(text.chars().count() <= 160 && !text.contains('…'), "{field}: {} chars: {text}", text.chars().count());
            for said in says {
                assert!(text.contains(said), "{field}: {said:?} in {text:?}");
            }
        }
    }

    /// What a model reads of `pull` and of its `paths` (each first paragraph
    /// alone, whole) says the most a pull brings back,
    /// [`SANDBOX_ARCHIVE_MOST`], and what to do past it: `keep` the
    /// sandbox and split `paths`, so a long job's files are not lost with it.
    #[test]
    fn a_pull_says_the_most_it_brings_back_and_what_to_do_past_it() {
        let first = |schema: serde_json::Value, field: &str| {
            let text = schema["properties"][field]["description"].as_str().unwrap_or_else(|| panic!("`{field}` has a description"));
            let para: Vec<&str> = text.trim().lines().take_while(|line| !line.trim().is_empty()).collect();
            para.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let most = format!("{} MiB", SANDBOX_ARCHIVE_MOST / (1024 * 1024));
        let pull = first(serde_json::to_value(schemars::schema_for!(JobSandbox)).unwrap(), "pull");
        let paths = first(serde_json::to_value(schemars::schema_for!(JobPull)).unwrap(), "paths");
        for (field, text) in [("pull", &pull), ("paths", &paths)] {
            assert!(text.chars().count() <= 160 && !text.contains('…'), "{field}: {} chars: {text}", text.chars().count());
            for said in [most.as_str(), "split", "`keep`"] {
                assert!(text.contains(said), "{field}: {said:?} in {text:?}");
            }
        }
        assert!(pull.contains("compressed: `keep`, split `paths`"), "{pull}");
        assert!(paths.contains(&format!("1-{PULL_PATHS_MOST} in the work folder")), "{paths}");
    }

    /// `priority` is normal unless `high` is said: a row or a call from
    /// before it reads as it did, and one that leaves it out says nothing.
    #[test]
    fn priority_is_normal_unless_said() {
        let read = |v: serde_json::Value| serde_json::from_value::<JobSandbox>(v);
        assert_eq!(read(serde_json::json!({})).unwrap().priority, JobPriority::Normal);
        assert_eq!(read(serde_json::json!({ "priority": "normal" })).unwrap(), JobSandbox::default());
        assert!(serde_json::to_value(JobSandbox::default()).unwrap().get("priority").is_none());
        let high = read(serde_json::json!({ "priority": "high" })).unwrap();
        assert_eq!((high.priority, serde_json::to_value(&high).unwrap()["priority"].as_str()), (JobPriority::High, Some("high")));
        assert!(read(serde_json::json!({ "priority": "urgent" })).is_err());
    }

    /// B128: what a model reads of `folder` and `upload` (each field's
    /// first paragraph, held to 160 characters by the hub's tool schemas)
    /// says whole that `folder` is a folder on the thread's machine to
    /// upload, not a path in the sandbox, and that it never goes with
    /// `upload: false`; the refusal says so too, and never reads as asking
    /// for `upload: false`. It says too that a thread in a cloud sandbox
    /// sends one that lasts, never one in `/tmp`.
    #[test]
    fn folder_reads_as_a_local_folder_to_upload_never_with_upload_false() {
        let schema = serde_json::to_value(schemars::schema_for!(JobSandbox)).unwrap();
        let first = |field: &str| {
            let text = schema["properties"][field]["description"].as_str().unwrap_or_else(|| panic!("`{field}` has a description"));
            let para: Vec<&str> = text.trim().lines().take_while(|line| !line.trim().is_empty()).collect();
            para.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let folder = first("folder");
        assert!(folder.chars().count() <= 160 && !folder.contains('…'), "{} chars: {folder}", folder.chars().count());
        for said in ["thread's machine", "upload", "not a path in the sandbox", "Never with `upload: false`"] {
            assert!(folder.contains(said), "{said:?} in {folder:?}");
        }
        // A cloud sandbox thread's `/tmp` is refused, so it says so first.
        assert!(folder.contains("cloud: persistent, not `/tmp`") && crate::node_files::cloud_sandbox_ephemeral_path("/tmp/x"), "{folder}");
        // It is where a caller names a repository, so it says itself that no
        // `.git` goes with it, and what says where the files came from.
        assert!(folder.contains("Omits `.git`") && folder.contains(&format!("`{JOB_GIT_HEAD_VAR}`")), "{folder}");
        let upload = first("upload");
        assert!(upload.chars().count() <= 160, "{} chars: {upload}", upload.chars().count());
        assert!(upload.contains("leave out `folder`"), "{upload}");
        // `image` says a default base is minimal: a job installs what it needs.
        let image = first("image");
        assert!(image.chars().count() <= 160 && image.contains("defaults are minimal") && image.contains("install packages"), "{image}");
        assert!(image.contains("may lack") && image.contains("`sudo -n` if not root"), "{image}");
        // `sandbox` itself, as a model reads it, still says a Git
        // repository sends only what Git keeps.
        let text = schema["description"].as_str().expect("`JobSandbox` has a description");
        let sandbox = text.trim().lines().take_while(|line| !line.trim().is_empty()).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(sandbox.chars().count() <= 160, "{} chars: {sandbox}", sandbox.chars().count());
        assert!(sandbox.contains("in Git, what Git keeps"), "{sandbox}");
        // ... and that no `.git` goes with it (a script's `git` finds no
        // repository there), only three variables saying where it came from,
        // each by its name (`HEAD/TREE/DIRTY` after what they share).
        assert!(sandbox.contains("no `.git`"), "{sandbox}");
        let shared = "PILL_JOB_GIT_";
        let [head, tree, dirty] = [JOB_GIT_HEAD_VAR, JOB_GIT_TREE_VAR, JOB_GIT_DIRTY_VAR].map(|name| name.strip_prefix(shared).unwrap());
        assert!(sandbox.contains(&format!("`{shared}{head}/{tree}/{dirty}` set")), "{sandbox}");
        // ... nor a file named as a secret is, tracked by Git or not.
        assert!(sandbox.contains(".npmrc"), "{sandbox}");

        let why = JobSandbox { upload: false, folder: Some("~/work/app".into()), ..JobSandbox::default() }.check_for(Some(SELF)).unwrap_err();
        assert_eq!(why, FOLDER_NOT_UPLOADED);
        assert!(why.contains("thread's machine") && why.contains("not a path in the sandbox"), "{why}");
        assert!(!why.contains("or `upload: false`") && !why.ends_with("`upload: false`"), "{why}");
        assert!(why.contains("`cd` to it in `command`"), "{why}");
        // A path meant in the sandbox (relative, broad, a whole volume) hears
        // the same conflict first, never a rule for a folder sent.
        for meant in ["pill", "/root", "/home/user", "/Volumes/External"] {
            assert_eq!(JobSandbox { upload: false, folder: Some(meant.into()), ..JobSandbox::default() }.check_for(Some(SELF)), Err(FOLDER_NOT_UPLOADED.into()), "{meant}");
        }
        // Either way out it names is taken.
        assert_eq!(JobSandbox { upload: false, ..JobSandbox::default() }.check(), Ok(()));
        assert_eq!(JobSandbox { folder: Some("~/work/app".into()), ..JobSandbox::default() }.check(), Ok(()));
    }

    const SELF: &str = "thr_01JD0000000000000000000001";
    const OTHER: &str = "thr_01JD0000000000000000000002";

    #[test]
    fn a_jobs_folder_may_be_its_own_threads_folder_in_pills_state_and_no_other() {
        let folder = |f: String| JobSandbox { folder: Some(f), ..JobSandbox::default() };
        for ok in [format!("~/.pill/node/threads/{SELF}"), format!("~/.pill/node/threads/{SELF}/repo"), format!("/Users/ana/.pill/node/threads/{SELF}/repo"), format!("/home/rowan/.pill/node/threads/{SELF}/a/b")] {
            assert_eq!(folder(ok.clone()).check_for(Some(SELF)), Ok(()), "{ok}");
            // Without the thread, Pill's state is never sent.
            assert!(folder(ok.clone()).check().unwrap_err().contains("Pill's own state"), "{ok}");
            assert!(folder(ok.clone()).check_for(Some(OTHER)).is_err(), "{ok}");
        }
        for bad in [
            "~/.pill".to_owned(),
            "~/.pill/hub".into(),
            "~/.pill/node".into(),
            "~/.pill/node/keys".into(),
            "~/.pill/node/homes/claude".into(),
            "~/.pill/node/node.sqlite3".into(),
            "~/.pill/node/threads".into(),
            format!("~/.pill/node/threads/{OTHER}"),
            format!("~/.pill/node/threads/{OTHER}/repo"),
            format!("~/.pill/node/threads/{SELF}/../{OTHER}"),
            format!("~/.pill/node/threads/{SELF}/.ssh"),
            format!("~/.pill/node/threads/{SELF}/repo/.aws"),
            format!("~/.pill/node/threads/{SELF}/.netrc"),
            format!("~/.PILL/Node/Threads/{OTHER}"),
        ] {
            assert!(folder(bad.clone()).check_for(Some(SELF)).unwrap_err().starts_with("the folder sent to a sandbox: "), "{bad}");
        }
    }

    #[test]
    fn a_pack_says_its_size_hash_and_place_on_its_last_line() {
        let sha = "ab".repeat(32);
        let said = format!("noise\npill-pack 1234 {sha} /work/my app/.pill/sandbox-x.tgz\n");
        assert_eq!(pack_said(&said), Some((1234, sha.clone(), "/work/my app/.pill/sandbox-x.tgz".into())));
        assert_eq!(pack_said("pill-pack 12 nothex /x"), None);
        assert_eq!(pack_said(&format!("pill-pack 12 {sha} relative/x")), None);
        assert_eq!(pack_said(""), None);
    }

    /// Each line of a synced pack is read by its whole first word, so none
    /// is taken for a plain pack's, whose word begins them all.
    #[test]
    fn a_synced_packs_lines_are_read_strictly() {
        let (sha, tree) = ("a1".repeat(32), "c3".repeat(20));
        let plain = format!("pill-pack 12 {sha} /o/a b.tgz\n");
        let synced = format!("pill-git {tree} {tree} 1\npill-pack-clean {tree} {sha}\npill-pack-id job_1-2\n{plain}pill-git-dirty ?? x\n");
        assert_eq!(pack_said(&synced), Some((12, sha.clone(), "/o/a b.tgz".into())));
        assert_eq!((pack_id_said(&synced), pack_clean_said(&synced)), (Some("job_1-2".into()), Some((tree.clone(), sha.clone()))));
        assert_eq!(pack_git_said(&synced).unwrap().dirty_paths, ["?? x"], "past every line of the pack's");
        assert_eq!((pack_unchanged_said(&synced), pack_delta_said(&synced), pack_clean_hit_said(&synced)), (None, None, None));

        let delta = format!("pill-pack-delta p1 p2 7 {} /o/a b.tgz\r\n", sha.to_uppercase());
        assert_eq!(pack_delta_said(&delta), Some(PackDelta { base: "p1".into(), next: "p2".into(), size: 7, sha: sha.clone(), path: "/o/a b.tgz".into() }));
        assert_eq!(pack_unchanged_said("pill-pack-unchanged p1\n").as_deref(), Some("p1"));
        assert_eq!(pack_clean_hit_said(&format!("pill-pack-clean-hit {tree} {sha}\n")), Some((tree.clone(), sha.clone())));
        for alone in [&delta, "pill-pack-unchanged p1\n", &format!("pill-pack-clean-hit {tree} {sha}\n"), "pill-pack-id p1\n"] {
            assert_eq!(pack_said(alone), None, "{alone}");
        }
        assert_eq!(pack_clean_said(&format!("pill-pack-clean-hit {tree} {sha}\n")), None);

        for bad in ["pill-pack-unchanged", "pill-pack-unchanged ", "pill-pack-unchanged a b", "pill-pack-unchanged ../a", "pill-pack-unchangedp1"] {
            assert_eq!(pack_unchanged_said(bad), None, "{bad}");
        }
        for bad in [format!("pill-pack-delta p1 7 {sha} /o/a"), format!("pill-pack-delta p1 p/2 7 {sha} /o/a"), format!("pill-pack-delta p1 p2 7 {sha} o/a"), "pill-pack-delta p1 p2 7 beef /o/a".into(), format!("pill-pack-delta p1 p2 -7 {sha} /o/a")] {
            assert_eq!(pack_delta_said(&bad), None, "{bad}");
        }
        for bad in [tree.clone(), format!("{tree} {sha} x"), format!("- {sha}"), format!("{} {sha}", tree.to_uppercase()), format!("{tree} {tree}")] {
            assert_eq!(pack_clean_hit_said(&format!("pill-pack-clean-hit {bad}")), None, "{bad}");
        }
    }

    /// What a pack is told of others is one word each, whoever named it: what
    /// is not is left out, and the pack is a plain or a whole one.
    #[test]
    fn what_a_pack_is_told_of_others_is_one_word_each() {
        for good in ["a", "job_01JD-2", &"x".repeat(PACK_SYNC_ID_MOST)] {
            assert!(is_pack_sync_id(good), "{good}");
        }
        for bad in ["", "a b", "a/b", "..", "a'b", "$(x)", "a\n", "é", &"x".repeat(PACK_SYNC_ID_MOST + 1)] {
            assert!(!is_pack_sync_id(bad), "{bad}");
        }
        let line = |sync: Option<&PackSyncHint<'_>>| pack_line_with_sync(Some("/w"), SELF, "sandbox-job_x.tgz", sync);
        assert_eq!(line(None), pack_line(Some("/w"), SELF, "sandbox-job_x.tgz"));
        assert!(!line(None).contains("PILL_PACK_") && !line(None).contains(PACK_ID_SAID) && !line(None).contains(PACK_MANIFEST_PREFIX));
        let told = line(Some(&PackSyncHint { base_id: Some("p1"), next_id: Some("p2"), clean_trees: &[], zstd: false }));
        assert!(told.contains(&format!("{PACK_MANIFEST_DIR_VAR}=\"$o\" {PACK_FOLDER_REAL_VAR}=\"$p\" {PACK_BASE_ID_VAR}='p1' {PACK_NEXT_ID_VAR}='p2' {PACK_RESULT_FILE_VAR}=\"$a.mode\" $lp \"${SANDBOX_PACKER_VAR}\" {SANDBOX_PACKER_ARG} \"$t\"; }}")), "by variables, its arguments as they were");
        // zstd is asked for by one variable more, kept or not, and never by
        // the pack of a machine's own `tar`.
        for (next, rest) in [(Some("p2"), format!("{PACK_MANIFEST_DIR_VAR}=\"$o\" ")), (None, format!("$lp \"${SANDBOX_PACKER_VAR}\" "))] {
            let asked = line(Some(&PackSyncHint { next_id: next, zstd: true, ..PackSyncHint::default() }));
            assert!(asked.contains(&format!("tp() {{ {PACK_ZSTD_VAR}=1 {rest}")) && asked.matches(PACK_ZSTD_VAR).count() == 1, "{next:?}");
            assert_eq!(asked.replace(&format!("{PACK_ZSTD_VAR}=1 "), ""), line(Some(&PackSyncHint { next_id: next, ..PackSyncHint::default() })));
        }
        // No base without a name of its own for what is packed.
        for (base, next) in [(Some("p1"), None), (Some("p1"), Some("'; id; '")), (None, Some("../p2"))] {
            let line = line(Some(&PackSyncHint { base_id: base, next_id: next, clean_trees: &[], zstd: false }));
            assert!(!line.contains("PILL_PACK_") && !line.contains("; id;") && !line.contains("../p2") && !line.contains(PACK_UNCHANGED_SAID), "{base:?} {next:?}");
        }
        let bad_base = line(Some(&PackSyncHint { base_id: Some("'; id; '"), next_id: Some("p2"), clean_trees: &[], zstd: false }));
        assert!(bad_base.contains(&format!("{PACK_BASE_ID_VAR}='' ")) && !bad_base.contains("; id;"));
        let mut trees = vec!["*".to_owned(), "a' b".to_owned()];
        trees.extend((0..PACK_CLEAN_TREES_MOST + 5).map(|n| format!("t{n}")));
        let all = line(Some(&PackSyncHint { base_id: None, next_id: None, clean_trees: &trees, zstd: false }));
        let last = PACK_CLEAN_TREES_MOST - 1;
        assert!(all.contains("case ' t0 t1 ") && all.contains(&format!(" t{last} ' in *")), "{all}");
        assert!(all.len() < 100 * 1024, "well under what one argument may be: {}", all.len());
    }

    /// A folder packed with each shell here by a stand-in for the node's
    /// program that does `does`, told `sync`.
    #[cfg(unix)]
    fn packed_synced(dir: &Scratch, folder: &std::path::Path, does: &str, sync: &PackSyncHint<'_>) -> Vec<(Option<i32>, String, String)> {
        use std::os::unix::fs::PermissionsExt;
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let packer = dir.write("packer", format!("#!/bin/sh\n[ \"$#\" = 2 ] && [ \"$1\" = {SANDBOX_PACKER_ARG} ] || exit 2\n{does}\n").as_bytes());
        std::fs::set_permissions(&packer, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (state, packs) = node_folders(&node);
        shells()
            .into_iter()
            .map(|shell| {
                let _ = std::fs::remove_dir_all(&packs);
                let line = pack_line_with_sync(Some(&folder.to_string_lossy()), SELF, "sandbox-job_S.tgz", Some(sync));
                // Run by its own shell, so a program just written is never
                // found busy.
                let mut command = pack_command(shell, &line, &dir.0, &home, Some(&state), Some(&packs));
                let out = loop {
                    let out = command.env(SANDBOX_PACKER_VAR, &packer).output().unwrap();
                    if !String::from_utf8_lossy(&out.stderr).contains("Text file busy") {
                        break out;
                    }
                };
                let (said, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
                // Only an archive the hub is told of is left.
                let archive = pack_said(&said).map(|(_, _, path)| path).or(pack_delta_said(&said).map(|delta| delta.path));
                let left: Vec<String> = names_in(&packs).into_iter().filter(|name| !name.starts_with(PACK_MANIFEST_PREFIX)).collect();
                assert_eq!(left, archive.iter().map(|_| "sandbox-job_S.tgz".to_owned()).collect::<Vec<_>>(), "{shell}: {said} {err}");
                (out.status.code(), said, err)
            })
            .collect()
    }

    /// The stand-in packs its list whole, as a node's program from before.
    #[cfg(unix)]
    const PACKS_WHOLE: &str = "tar -czf - --no-recursion -T \"$2\"";

    /// What the node's program says it wrote is what the pack says; one that
    /// says nothing, as one from before, packed the folder whole; and one that
    /// says what it was not asked for packed nothing.
    #[cfg(unix)]
    #[test]
    fn a_synced_pack_says_what_the_nodes_program_wrote() {
        let dir = Scratch::new("synced");
        let work = dir.0.join("work");
        dir.write("work/a.txt", b"a");
        dir.write("work/.npmrc", b"secret");
        let hint = PackSyncHint { base_id: Some("p1"), next_id: Some("p2"), clean_trees: &[], zstd: false };
        let sum = |bytes: &[u8]| bytes.len() as u64;
        let each = |does: &str, check: &dyn Fn(Option<i32>, &str, &str)| {
            for (code, out, err) in packed_synced(&dir, &work, does, &hint) {
                check(code, &out, &err);
            }
        };
        // Told by variables alone, after the names were filtered.
        let told = format!("grep -q npmrc \"$2\" && exit 2; [ \"${PACK_FOLDER_REAL_VAR}\" = '{}' ] && [ -d \"${PACK_MANIFEST_DIR_VAR}\" ] && [ \"${PACK_BASE_ID_VAR} ${PACK_NEXT_ID_VAR}\" = 'p1 p2' ] || exit 2", work.display());
        each(&format!("{told}; echo unchanged p1 > \"${PACK_RESULT_FILE_VAR}\""), &|code, out, err| {
            assert_eq!((code, pack_unchanged_said(out).as_deref(), pack_said(out)), (Some(0), Some("p1"), None), "{out} {err}");
            assert!(err.contains("1 file named as a secret or startup item was not sent: .npmrc"), "{err}");
        });
        each(&format!("printf 'some of it'; echo delta p1 p2 > \"${PACK_RESULT_FILE_VAR}\""), &|code, out, err| {
            let delta = pack_delta_said(out).unwrap_or_else(|| panic!("{code:?} {out} {err}"));
            assert_eq!((delta.base.as_str(), delta.next.as_str(), delta.size), ("p1", "p2", sum(b"some of it")));
        });
        each(&format!("{PACKS_WHOLE}; echo full p2 > \"${PACK_RESULT_FILE_VAR}\""), &|code, out, err| {
            assert_eq!((code, pack_id_said(out).as_deref()), (Some(0), Some("p2")), "{out} {err}");
            assert_eq!(listed(&pack_said(out).unwrap().2), ["a.txt"]);
        });
        // One from before, and one that kept nothing.
        each(PACKS_WHOLE, &|code, out, err| {
            assert_eq!((code, pack_id_said(out), pack_clean_said(out)), (Some(0), None, None), "{out} {err}");
            assert_eq!(listed(&pack_said(out).unwrap().2), ["a.txt"]);
        });
        for wrong in ["unchanged p0", "unchanged", "delta p1 p3", "delta p0 p2", "full p1", "full p2 x", "other", "unchanged p1 p2"] {
            each(&format!("printf x; echo {wrong} > \"${PACK_RESULT_FILE_VAR}\""), &|code, out, _| assert_eq!((code, pack_said(out), pack_unchanged_said(out), pack_delta_said(out)), (Some(1), None, None, None), "{wrong}: {out}"));
        }
        // What fails fails as ever, whatever it says it wrote.
        each(&format!("echo unchanged p1 > \"${PACK_RESULT_FILE_VAR}\"; echo 'pill-node: ./a.txt: file changed as we read it' >&2; exit 1"), &|code, out, _| assert_eq!((code, out), (Some(PACK_FILE_CHANGED), "")));
        each(&format!("echo unchanged p1 > \"${PACK_RESULT_FILE_VAR}\"; exit 2"), &|code, out, _| assert_eq!((code, out), (Some(1), "")));
        // Nor is a folder that is never sent looked at.
        dir.write("home/.ssh/id", b"key");
        for (code, out, err) in packed_synced(&dir, &dir.0.join("home/.ssh"), &format!("echo unchanged p1 > \"${PACK_RESULT_FILE_VAR}\""), &hint) {
            assert_eq!((code, out.as_str()), (Some(PACK_REFUSED), ""), "{err}");
        }
    }

    /// A clean Git tree is signed by its files' names, modes, sizes and
    /// objects; where the hub has one so signed nothing is packed, though all
    /// a pack checks is checked; and any doubt that it is clean leaves it
    /// unsigned.
    #[cfg(unix)]
    #[test]
    fn a_clean_tree_the_hub_has_is_not_packed() {
        use std::os::unix::fs::PermissionsExt;
        if !has_git() {
            return;
        }
        let dir = Scratch::new("clean-tree");
        let repo = dir.0.join("my repo");
        dir.write("my repo/src/lib.rs", b"pub fn a() {}");
        dir.write("my repo/src/two words.rs", b"");
        dir.write("my repo/.npmrc", b"token");
        std::os::unix::fs::symlink("src/lib.rs", repo.join("link")).unwrap();
        // Said by each, as a machine's own Git config may say otherwise.
        for args in [&["init", "-q"][..], &["config", "core.quotepath", "true"], &["config", "core.trustctime", "true"], &["config", "core.checkStat", "default"], &["add", "-A"], &["commit", "-q", "-m", "one"]] {
            git_in(&repo, args);
        }
        let tree = git_in(&repo, &["rev-parse", "HEAD^{tree}"]);
        let signed = |folder: &std::path::Path| {
            let mut seen: Vec<Option<(String, String)>> = packed_synced(&dir, folder, PACKS_WHOLE, &PackSyncHint::default()).into_iter().map(|(code, out, err)| {
                assert!(pack_said(&out).is_some(), "{code:?} {out} {err}");
                pack_clean_said(&out)
            }).collect();
            seen.dedup();
            assert_eq!(seen.len(), 1, "every shell signs it alike: {seen:?}");
            seen.remove(0)
        };
        let (of, signature) = signed(&repo).expect("a clean tree is signed");
        assert_eq!(of, tree);

        // Had by the hub, among others: nothing is packed, and all is said.
        let had = ["f".repeat(64), signature.clone()];
        let hint = PackSyncHint { base_id: Some("p1"), next_id: Some("p2"), clean_trees: &had, zstd: false };
        let hits = |folder: &std::path::Path| {
            packed_synced(&dir, folder, "exit 9", &hint).into_iter().all(|(code, out, err)| {
                if pack_clean_hit_said(&out).is_none() {
                    return false;
                }
                assert_eq!((code, pack_clean_hit_said(&out)), (Some(0), Some((tree.clone(), signature.clone()))));
                assert_eq!(pack_git_said(&out).map(|git| (git.tree, git.dirty)), Some((Some(tree.clone()), false)), "{out}");
                assert!(err.contains("1 file named as a secret or startup item was not sent: .npmrc"), "{err}");
                true
            })
        };
        assert!(hits(&repo));
        // Another checkout of it, elsewhere, is the same one.
        git_in(&dir.0, &["clone", "-q", "-c", "core.trustctime=true", "-c", "core.checkStat=default", &repo.to_string_lossy(), "other"]);
        assert!(hits(&dir.0.join("other")));

        // Not once it is not clean, nor by a file Git would not say changed.
        dir.write("other/new.txt", b"new");
        assert!(!hits(&dir.0.join("other")) && signed(&dir.0.join("other")).is_none());
        std::fs::remove_file(dir.0.join("other/new.txt")).unwrap();
        for (mark, unmark) in [("--assume-unchanged", "--no-assume-unchanged"), ("--skip-worktree", "--no-skip-worktree")] {
            git_in(&dir.0.join("other"), &["update-index", mark, "src/lib.rs"]);
            assert!(!hits(&dir.0.join("other")) && signed(&dir.0.join("other")).is_none(), "{mark}");
            git_in(&dir.0.join("other"), &["update-index", unmark, "src/lib.rs"]);
        }
        git_in(&dir.0.join("other"), &["config", "core.sparseCheckout", "true"]);
        assert!(signed(&dir.0.join("other")).is_none());
        git_in(&dir.0.join("other"), &["config", "core.sparseCheckout", "false"]);
        assert!(hits(&dir.0.join("other")));
        // Nor where Git may call clean what is not.
        for (key, less, more) in [("core.trustctime", "false", "true"), ("core.checkStat", "minimal", "default"), ("core.checkStat", "Minimal", "default")] {
            git_in(&dir.0.join("other"), &["config", key, less]);
            assert!(!hits(&dir.0.join("other")) && signed(&dir.0.join("other")).is_none(), "{key}={less}");
            git_in(&dir.0.join("other"), &["config", key, more]);
            assert!(hits(&dir.0.join("other")), "{key}={more}");
        }
        // Clean to Git, but not the files it was: signed otherwise.
        std::fs::set_permissions(repo.join("src/lib.rs"), std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_ne!(signed(&repo).unwrap().1, signature);
        assert!(!hits(&repo));
        // A folder of it is another set of files.
        assert_ne!(signed(&dir.0.join("other/src")).unwrap().1, signature);
        // What packed it said something, so it may not be all of it.
        for (_, out, _) in packed_synced(&dir, &dir.0.join("other"), &format!("echo left one out >&2; {PACKS_WHOLE}"), &PackSyncHint::default()) {
            assert!(pack_said(&out).is_some() && pack_clean_said(&out).is_none(), "{out}");
        }
        // Outside Git, and with no commit yet: none.
        dir.write("plain/a.txt", b"a");
        assert_eq!(signed(&dir.0.join("plain")), None);
        dir.write("unborn/a.txt", b"a");
        git_in(&dir.0.join("unborn"), &["init", "-q"]);
        assert_eq!(signed(&dir.0.join("unborn")), None);
    }

    /// Manifests no pack names any more are swept with the archives left
    /// behind; a late one is not.
    #[cfg(unix)]
    #[test]
    fn a_synced_pack_sweeps_the_manifests_left_behind() {
        let dir = Scratch::new("sweep-manifests");
        dir.write("work/a.txt", b"a");
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let (_, packs) = node_folders(&node);
        std::fs::create_dir_all(&packs).unwrap();
        for (name, minutes) in [("pack-manifest-old.bin", PACK_MANIFEST_STALE_MINUTES + 5), ("pack-manifest-late.bin", PACK_MANIFEST_STALE_MINUTES - 5)] {
            let file = std::fs::File::create(packs.join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(minutes * 60)).unwrap();
        }
        let line = pack_line_with_sync(Some(&dir.0.join("work").to_string_lossy()), SELF, "sandbox-job_S.tgz", Some(&PackSyncHint { next_id: Some("p1"), ..PackSyncHint::default() }));
        let (code, out, err) = run_pack(&line, &dir.0, &home, &node);
        assert!(code == Some(0) && pack_said(&out).is_some(), "{out} {err}");
        assert_eq!(names_in(&packs), ["pack-manifest-late.bin", "sandbox-job_S.tgz"]);
        let (code, _, err) = run_pack(&pack_clean_line("sandbox-job_S.tgz"), &dir.0, &home, &node);
        assert_eq!((code, names_in(&packs)), (Some(0), vec!["pack-manifest-late.bin".to_owned()]), "{err}");
    }

    #[test]
    fn a_packs_git_line_is_read_strictly() {
        let (h40, t40) = ("Ab".repeat(20), "cd".repeat(20));
        let sha = "ab".repeat(32);
        let said = format!("noise\npill-git {h40} {t40} 1\npill-pack 12 {sha} /work/my app/a.tgz\n");
        assert_eq!(pack_git_said(&said), Some(PackGit { head: Some(h40.to_ascii_lowercase()), tree: Some(t40.clone()), dirty: true, dirty_paths: Vec::new() }));
        assert_eq!(pack_said(&said), Some((12, sha.clone(), "/work/my app/a.tgz".into())), "the pack's own line is read as before");
        let (h64, t64) = ("e".repeat(64), "f".repeat(64));
        assert_eq!(pack_git_said(&format!("pill-git {h64} {t64} 0")), Some(PackGit { head: Some(h64), tree: Some(t64), dirty: false, dirty_paths: Vec::new() }));
        assert_eq!(pack_git_said("pill-git - - 1\r\n"), Some(PackGit { head: None, tree: None, dirty: true, dirty_paths: Vec::new() }), "an unborn HEAD");
        // The last line is the one read.
        assert_eq!(pack_git_said(&format!("pill-git - - 1\npill-git {t40} {t40} 0")).unwrap().head.as_deref(), Some(t40.as_str()));
        // A node from before, or a folder outside Git: none.
        assert_eq!(pack_git_said(&format!("pill-pack 12 {sha} /x\n")), None);
        assert_eq!(pack_git_said(""), None);
        for bad in [
            format!("pill-git {t40} {t40}"),
            format!("pill-git {t40} {t40} 1 extra"),
            format!("pill-git {t40} {t40} 2"),
            format!("pill-git {t40} {t40} yes"),
            format!("pill-git {} {t40} 0", "a".repeat(39)),
            format!("pill-git {} {t40} 0", "a".repeat(41)),
            format!("pill-git {} {t40} 0", "g".repeat(40)),
            format!("pill-git {t40} nothex 0"),
            format!("pill-gitx {t40} {t40} 0"),
            "pill-git".to_owned(),
        ] {
            assert_eq!(pack_git_said(&bad), None, "{bad}");
        }
    }

    /// A dirty pack says why: the `pill-git-dirty` lines just after its
    /// `pill-git` line (past its `pill-pack` line), as Git printed them,
    /// capped; a clean one, none.
    #[test]
    fn a_packs_dirty_paths_are_read_from_the_lines_just_after_its_git_line() {
        let t40 = "cd".repeat(20);
        let sha = "ab".repeat(32);
        let said = format!("noise\npill-git-dirty stale\npill-git {t40} {t40} 1\npill-pack 1 {sha} /a\npill-git-dirty ?? verify-src/\npill-git-dirty  M src/lib.rs\r\npill-git-dirty \nother\npill-git-dirty after\n");
        let git = pack_git_said(&said).unwrap();
        assert_eq!(git.dirty_paths, ["?? verify-src/", " M src/lib.rs"], "only the run just after, a status letter's space kept, blank entries left out");
        assert_eq!(pack_said(&said), Some((1, sha.clone(), "/a".into())), "the pack's own line still read");
        // Right after the `pill-git` line too (no `pill-pack` between).
        assert_eq!(pack_git_said(&format!("pill-git {t40} {t40} 1\npill-git-dirty ?? x")).unwrap().dirty_paths, ["?? x"]);
        // A clean line keeps none, even before dirty lines.
        assert!(pack_git_said(&format!("pill-git {t40} {t40} 0\npill-git-dirty ?? x")).unwrap().dirty_paths.is_empty());
        // `pill-git-dirty` is never read as the `pill-git` line itself.
        assert_eq!(pack_git_said("pill-git-dirty ?? x\n"), None);
        assert!(PACK_GIT_DIRTY_SAID.starts_with(PACK_GIT_SAID) && !PACK_GIT_DIRTY_SAID[PACK_GIT_SAID.len()..].starts_with(' '));
        // The exact boundary: the most is kept whole, one past it says
        // there were more.
        let lines = |n: usize| -> String { (0..n).map(|i| format!("\npill-git-dirty ?? f{i}.txt")).collect() };
        let eight = pack_git_said(&format!("pill-git - - 1{}", lines(PACK_GIT_DIRTY_MOST))).unwrap();
        assert_eq!(eight.dirty_paths.len(), PACK_GIT_DIRTY_MOST);
        assert!(!eight.dirty_paths.iter().any(|p| p == PACK_GIT_DIRTY_MORE), "{eight:?}");
        let nine = pack_git_said(&format!("pill-git - - 1{}", lines(PACK_GIT_DIRTY_MOST + 1))).unwrap();
        assert_eq!(nine.dirty_paths.len(), PACK_GIT_DIRTY_MOST + 1);
        assert_eq!((nine.dirty_paths[0].as_str(), nine.dirty_paths[PACK_GIT_DIRTY_MOST - 1].as_str(), nine.dirty_paths[PACK_GIT_DIRTY_MOST].as_str()), ("?? f0.txt", "?? f7.txt", PACK_GIT_DIRTY_MORE));
        let twelve = pack_git_said(&format!("pill-git - - 1{}", lines(12))).unwrap();
        assert_eq!(twelve.dirty_paths, nine.dirty_paths);
        // A long entry is cut on a character boundary and loses control
        // characters.
        let long = format!("pill-git - - 1\npill-git-dirty ?? \u{7}{}", "é".repeat(400));
        let entry = &pack_git_said(&long).unwrap().dirty_paths[0];
        assert!(entry.len() <= PACK_GIT_DIRTY_ENTRY_MOST && entry.starts_with("?? é") && !entry.contains('\u{7}'), "{entry}");
        // The pack asks Git for one line past the most, quoted as ASCII,
        // and cuts each in the shell where it is read.
        assert!(PACK_GIT_DIRTY.contains(&format!("head -n {}", PACK_GIT_DIRTY_MOST + 1)) && PACK_GIT_DIRTY.contains("git -c core.quotePath=true status"));
        assert!(pack_line(None, SELF, "sandbox-job_x.tgz").contains(&format!("LC_ALL=C awk '{{ print \"{PACK_GIT_DIRTY_SAID} \" substr($0, 1, {PACK_GIT_DIRTY_ENTRY_MOST}) }}'")));
        // Serialised only where there are any.
        let json = serde_json::to_value(PackGit { dirty_paths: vec!["?? a".into()], ..PackGit::default() }).unwrap();
        assert_eq!(json, serde_json::json!({"dirty": false, "dirty_paths": ["?? a"]}));
    }

    #[test]
    fn a_packs_git_provenance_is_given_its_command_as_plain_variables() {
        let git = PackGit { head: Some("a".repeat(40)), tree: Some("b".repeat(40)), dirty: false, dirty_paths: Vec::new() };
        assert_eq!(
            git.env_vars(),
            vec![(JOB_GIT_HEAD_VAR.to_owned(), "a".repeat(40)), (JOB_GIT_TREE_VAR.to_owned(), "b".repeat(40)), (JOB_GIT_DIRTY_VAR.to_owned(), "0".to_owned())]
        );
        let unborn = PackGit { head: None, tree: None, dirty: true, dirty_paths: Vec::new() };
        assert_eq!(unborn.env_vars(), vec![(JOB_GIT_DIRTY_VAR.to_owned(), "1".to_owned())]);
        assert!(!PACK_SAID.starts_with(PACK_GIT_SAID) && !PACK_GIT_SAID.starts_with(PACK_SAID));
        let json = serde_json::to_value(&unborn).unwrap();
        assert_eq!(json, serde_json::json!({"dirty": true}));
        assert_eq!(serde_json::from_value::<PackGit>(json).unwrap(), unborn);
    }

    /// Runs `git` in `at` for a test, quietly, as an author of its own.
    fn git_in(at: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=pill", "-c", "user.email=pill@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
            .args(args)
            .current_dir(at)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Whether `git` is on this machine.
    fn has_git() -> bool {
        std::process::Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success())
    }

    /// Packs `folder` (with every shell here) and returns where in Git it
    /// says it was packed from, asserting every shell says the same and that
    /// the pack itself went well.
    fn packed_git(dir: &Scratch, folder: &std::path::Path, name: &str) -> Option<PackGit> {
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let mut seen: Option<Option<PackGit>> = None;
        for shell in shells() {
            let (code, out, err) = run_pack_on(shell, &pack_line(Some(&folder.to_string_lossy()), SELF, &format!("sandbox-job_{name}.tgz")), &dir.0, &home, &node);
            assert!(pack_said(&out).is_some(), "{shell}: {code:?} {out} {err}");
            let git = pack_git_said(&out);
            if let Some(before) = &seen {
                assert_eq!(&git, before, "{shell}");
            }
            seen = Some(git);
            let (_, packs) = node_folders(&node);
            let _ = std::fs::remove_dir_all(&packs);
        }
        seen.unwrap()
    }

    /// P0-B.1: a pack of a folder in Git says its `HEAD`, that commit's
    /// root tree, and whether the folder packed holds changes Git does not
    /// yet keep; it writes nothing to the repository as it reads it.
    #[test]
    fn a_pack_says_where_in_git_its_folder_was_packed_from() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("git");
        let repo = dir.0.join("my repo");
        dir.write("my repo/src/lib.rs", b"pub fn a() {}");
        dir.write("my repo/docs/readme.md", b"docs");
        dir.write("my repo/.gitignore", b"ignored.log\n");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "one"]);
        let head = git_in(&repo, &["rev-parse", "HEAD"]);
        let tree = git_in(&repo, &["rev-parse", "HEAD^{tree}"]);
        let objects = || names_in(&repo.join(".git/objects"));
        let before = objects();
        let index = std::fs::read(repo.join(".git/index")).unwrap();
        let clean = PackGit { head: Some(head.clone()), tree: Some(tree.clone()), dirty: false, dirty_paths: Vec::new() };
        assert_eq!(packed_git(&dir, &repo, "CLEAN"), Some(clean.clone()), "a clean repository, its path holding a space");
        assert_eq!(objects(), before, "no object is written");
        assert_eq!(std::fs::read(repo.join(".git/index")).unwrap(), index, "the index is left as it was");

        // An ignored file alone: still clean.
        dir.write("my repo/ignored.log", b"noise");
        assert_eq!(packed_git(&dir, &repo, "IGN"), Some(clean.clone()));
        // A user's `status.showUntrackedFiles=no` never hides a new file.
        git_in(&repo, &["config", "status.showUntrackedFiles", "no"]);
        dir.write("my repo/new.txt", b"new");
        let dirty = |why: &[&str]| PackGit { dirty: true, dirty_paths: why.iter().map(|w| (*w).to_owned()).collect(), ..clean.clone() };
        assert_eq!(packed_git(&dir, &repo, "NEW"), Some(dirty(&["?? new.txt"])), "a new file Git does not ignore, and why it is dirty");
        std::fs::remove_file(repo.join("new.txt")).unwrap();
        // A tracked file changed, staged, or removed.
        dir.write("my repo/src/lib.rs", b"pub fn b() {}");
        assert_eq!(packed_git(&dir, &repo, "MOD"), Some(dirty(&[" M src/lib.rs"])), "a tracked file changed");
        git_in(&repo, &["add", "src/lib.rs"]);
        assert_eq!(packed_git(&dir, &repo, "STAGED"), Some(dirty(&["M  src/lib.rs"])), "a change staged");
        git_in(&repo, &["reset", "-q", "--hard"]);
        std::fs::remove_file(repo.join("docs/readme.md")).unwrap();
        assert_eq!(packed_git(&dir, &repo, "DEL"), Some(dirty(&[" D docs/readme.md"])), "a tracked file removed");
        git_in(&repo, &["checkout", "-q", "--", "docs/readme.md"]);
        assert_eq!(packed_git(&dir, &repo, "BACK"), Some(clean.clone()));

        // An export of HEAD left in the folder (`git archive HEAD | tar -x
        // -C verify-src`) reads dirty, and says it is that folder alone.
        dir.write("my repo/verify-src/src/lib.rs", b"pub fn a() {}");
        dir.write("my repo/verify-src/docs/readme.md", b"docs");
        assert_eq!(packed_git(&dir, &repo, "EXPORT"), Some(dirty(&["?? verify-src/"])), "an untracked export folder, as one entry");
        std::fs::remove_dir_all(repo.join("verify-src")).unwrap();
        // More changes than are kept: the first ones, then a mark.
        for i in 0..10 {
            dir.write(&format!("my repo/n{i}.txt"), b"n");
        }
        let many = packed_git(&dir, &repo, "MANY").unwrap();
        assert_eq!(many.dirty_paths.len(), PACK_GIT_DIRTY_MOST + 1, "{many:?}");
        assert_eq!((many.dirty_paths[0].as_str(), many.dirty_paths[PACK_GIT_DIRTY_MOST].as_str()), ("?? n0.txt", PACK_GIT_DIRTY_MORE));
        for i in 0..10 {
            std::fs::remove_file(repo.join(format!("n{i}.txt"))).unwrap();
        }
        assert_eq!(packed_git(&dir, &repo, "CLEANAGAIN"), Some(clean.clone()));

        // A folder below the repository's root: its own changes alone,
        // named from the repository's root as Git names them.
        dir.write("my repo/docs/draft.md", b"sibling change");
        assert_eq!(packed_git(&dir, &repo.join("src"), "SUB"), Some(clean.clone()), "a change beside the folder packed is not its own");
        dir.write("my repo/src/extra.rs", b"// new");
        assert_eq!(packed_git(&dir, &repo.join("src"), "SUBDIRTY"), Some(dirty(&["?? src/extra.rs"])));
    }

    /// R1 P1: why a folder is dirty never pushes the pack's own lines past
    /// what a node keeps of its stdout (the hub's `NODE_SAID_MOST`, its
    /// first 4 KiB): long non-ASCII paths are quoted as ASCII and cut in the
    /// shell, and are printed after `pill-git` and `pill-pack`, so a pack's
    /// stdout cut at 4 KiB still says where its archive is, where in Git it
    /// was packed from, and why it is dirty.
    #[test]
    fn a_dirty_packs_stdout_fits_what_a_node_keeps_of_it() {
        if !has_git() {
            return;
        }
        /// What a node keeps of a pack's stdout: the hub's `NODE_SAID_MOST`.
        const NODE_KEEPS: usize = 4 * 1024;
        let dir = Scratch::new("budget");
        let repo = dir.0.join("repo");
        let deep = "docs/تقارير المشروع الشهرية/الربع الأول/ملاحظات/تقرير الاجتماع الأسبوعي رقم";
        for i in 0..10 {
            dir.write(&format!("repo/{deep} {i}.md"), b"one");
        }
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["config", "core.quotePath", "false"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "one"]);
        for i in 0..10 {
            dir.write(&format!("repo/{deep} {i}.md"), b"two");
        }
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        for shell in shells() {
            let (code, out, err) = run_pack_on(shell, &pack_line(Some(&repo.to_string_lossy()), SELF, "sandbox-job_BUDGET.tgz"), &dir.0, &home, &node);
            assert_eq!(code, Some(0), "{shell}: {out} {err}");
            assert!(out.len() <= NODE_KEEPS - 1024, "{shell}: {} bytes, well inside what a node keeps: {out}", out.len());
            assert!(out.is_ascii(), "{shell}: quoted as ASCII whatever the user's core.quotePath: {out}");
            let kept = &out[..out.len().min(NODE_KEEPS)];
            assert!(pack_said(kept).is_some(), "{shell}: {kept}");
            let git = pack_git_said(kept).unwrap_or_else(|| panic!("{shell}: {kept}"));
            assert!(git.dirty, "{shell}");
            assert_eq!(git.dirty_paths.len(), PACK_GIT_DIRTY_MOST + 1, "{shell}: {git:?}");
            assert_eq!(git.dirty_paths[PACK_GIT_DIRTY_MOST], PACK_GIT_DIRTY_MORE);
            for entry in &git.dirty_paths[..PACK_GIT_DIRTY_MOST] {
                assert!(entry.starts_with(" M \"docs/\\") && entry.len() <= PACK_GIT_DIRTY_ENTRY_MOST, "{shell}: {entry}");
            }
            assert!(git.dirty_paths[0].len() == PACK_GIT_DIRTY_ENTRY_MOST, "{shell}: cut in the shell: {}", git.dirty_paths[0]);
            // Even one stdout as long as it may be, cut where a node cuts
            // it, still says where its archive is and where in Git it was
            // packed from: those lines come first.
            let padded = format!("{out}{}", format!("{PACK_GIT_DIRTY_SAID} {}\n", "x".repeat(PACK_GIT_DIRTY_ENTRY_MOST)).repeat(20));
            let cut = &padded[..NODE_KEEPS];
            assert_eq!(pack_said(cut), pack_said(&out), "{shell}");
            assert_eq!(pack_git_said(cut).map(|g| (g.head, g.tree, g.dirty)), Some((git.head.clone(), git.tree.clone(), true)), "{shell}");
            let (_, packs) = node_folders(&node);
            let _ = std::fs::remove_dir_all(&packs);
        }
    }

    /// An unborn `HEAD` says no commit nor tree, only whether it holds
    /// files; a folder outside Git says nothing of Git at all.
    #[test]
    fn a_pack_of_an_unborn_head_or_outside_git_says_so() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("unborn");
        let repo = dir.0.join("fresh");
        std::fs::create_dir_all(&repo).unwrap();
        git_in(&repo, &["init", "-q"]);
        dir.write("fresh/.git/info/exclude", b"ignored.txt\n");
        dir.write("fresh/ignored.txt", b"ignored");
        assert_eq!(packed_git(&dir, &repo, "EMPTY"), Some(PackGit { head: None, tree: None, dirty: false, dirty_paths: Vec::new() }), "nothing but an ignored file");
        dir.write("fresh/a.txt", b"a");
        assert_eq!(packed_git(&dir, &repo, "FILE"), Some(PackGit { head: None, tree: None, dirty: true, dirty_paths: vec!["?? a.txt".into()] }));
        let plain = dir.0.join("plain");
        dir.write("plain/a.txt", b"a");
        assert_eq!(packed_git(&dir, &plain, "PLAIN"), None);
    }

    /// Packs `folder` with every shell here: what each archive holds (all
    /// alike) and whether any said where in Git it was packed from.
    fn packed_names(dir: &Scratch, folder: &std::path::Path, name: &str) -> (Vec<String>, bool) {
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let mut seen: Option<Vec<String>> = None;
        let mut git = false;
        for shell in shells() {
            let (code, out, err) = run_pack_on(shell, &pack_line(Some(&folder.to_string_lossy()), SELF, &format!("sandbox-job_{name}.tgz")), &dir.0, &home, &node);
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {out} {err}"));
            let names = listed(&archive);
            if let Some(before) = &seen {
                assert_eq!(&names, before, "{shell}");
            }
            seen = Some(names);
            git |= pack_git_said(&out).is_some();
            let (_, packs) = node_folders(&node);
            let _ = std::fs::remove_dir_all(&packs);
        }
        (seen.unwrap(), git)
    }

    /// P0-B.1 R1 P1-1: a Git directory, a bare repository and a folder
    /// whose `.git` file points at a bare one have no working tree: as
    /// before, nothing of them is sent (never their `config`, with the
    /// remote's login in it, nor their objects), and nothing of Git is said.
    #[test]
    fn a_git_directory_or_bare_repository_sends_nothing_of_itself() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("gitdir");
        let work = dir.0.join("work");
        dir.write("work/a.txt", b"a");
        git_in(&work, &["init", "-q"]);
        git_in(&work, &["add", "-A"]);
        git_in(&work, &["commit", "-q", "-m", "a"]);
        let login = "https://user:TOKEN-p0b1@example.invalid/r.git";
        git_in(&work, &["remote", "add", "origin", login]);
        let bare = dir.0.join("bare.git");
        std::fs::create_dir_all(&bare).unwrap();
        git_in(&bare, &["init", "-q", "--bare"]);
        git_in(&bare, &["remote", "add", "origin", login]);
        let container = dir.0.join("container");
        std::fs::create_dir_all(&container).unwrap();
        git_in(&container, &["clone", "-q", "--bare", &work.to_string_lossy(), ".bare"]);
        dir.write("container/.git", b"gitdir: ./.bare\n");
        for (folder, name) in [(work.join(".git"), "DOTGIT"), (bare.clone(), "BARE"), (container.clone(), "CONTAINER")] {
            assert!(std::fs::read_to_string(folder.join("config")).or_else(|_| std::fs::read_to_string(folder.join(".bare/config"))).is_ok(), "{name}");
            let (names, git) = packed_names(&dir, &folder, name);
            assert!(names.is_empty(), "{name}: nothing of it is sent: {names:?}");
            assert!(!git, "{name}: nothing of Git is said");
        }
        // The working tree itself: what Git keeps, and where in Git.
        let (names, git) = packed_names(&dir, &work, "WORK");
        assert_eq!((names, git), (vec!["a.txt".to_owned()], true));
    }

    /// A folder named to be sent that Git ignores (`.git/info/exclude`,
    /// `.gitignore`, or a folder around it ignored) is sent whole, as a
    /// folder outside Git, never as an empty archive; nothing of Git is
    /// said of it. One Git ignores that holds tracked files still sends
    /// what Git keeps, and an ignored folder in it stays out of the repo's.
    #[test]
    fn a_folder_git_ignores_is_sent_whole_not_empty() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("ignored");
        let repo = dir.0.join("repo");
        dir.write("repo/kept.txt", b"k");
        dir.write("repo/verify-base/a.txt", b"a");
        dir.write("repo/verify-base/sub/b.txt", b"b");
        dir.write("repo/verify-base/target/big.bin", b"t");
        dir.write("repo/out/deep/c.txt", b"c");
        dir.write("repo/forced/tracked.txt", b"t");
        dir.write("repo/forced/loose.txt", b"l");
        dir.write("repo/.gitignore", b"out/\nforced/\n");
        git_in(&repo, &["init", "-q"]);
        dir.write("repo/.git/info/exclude", b"verify-base\n");
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["add", "-f", "forced/tracked.txt"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        // Excluded in `.git/info/exclude`: every file, as outside Git.
        let (names, git) = packed_names(&dir, &repo.join("verify-base"), "EXCLUDED");
        assert_eq!((names, git), (vec!["a.txt".to_owned(), "sub/b.txt".to_owned()], false));
        // Inside a folder `.gitignore` names: the same.
        let (names, git) = packed_names(&dir, &repo.join("out/deep"), "IGNORED");
        assert_eq!((names, git), (vec!["c.txt".to_owned()], false));
        // Ignored, but holding a tracked file: what Git keeps, in Git.
        let (names, git) = packed_names(&dir, &repo.join("forced"), "FORCED");
        assert_eq!((names, git), (vec!["tracked.txt".to_owned()], true));
        // The repository itself still leaves its ignored folders out.
        let (names, git) = packed_names(&dir, &repo, "REPO");
        assert_eq!((names, git), (vec![".gitignore".to_owned(), "forced/tracked.txt".to_owned(), "kept.txt".to_owned()], true));
    }

    /// R1 P2-1, M1, M2: a folder below a repository's root that Git keeps
    /// nothing of is sent whole, as outside Git, however Git comes to ignore
    /// all of it: files ignored by their extension alone, only an ignored
    /// folder in it, `dir/*`, or a `.gitignore` of `*` in it. A folder Git
    /// keeps a file of (a whitelist `.gitignore`) stays in Git and sends
    /// that file alone, and the repository's root still leaves all of them
    /// out.
    #[test]
    fn a_folder_git_keeps_nothing_of_is_sent_whole() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("keepsnothing");
        let repo = dir.0.join("repo");
        dir.write("repo/kept.md", b"k");
        dir.write("repo/.gitignore", b"*.txt\nbuild/\ndir/*\ntarget/\n.ssh/\nkeyed/\n");
        dir.write("repo/docs/a.txt", b"a");
        dir.write("repo/docs/sub/b.txt", b"b");
        dir.write("repo/mixed/build/out", b"o");
        dir.write("repo/dir/c.md", b"c");
        dir.write("repo/star/.gitignore", b"*\n");
        dir.write("repo/star/d.md", b"d");
        dir.write("repo/wl/.gitignore", b"*\n!*.rs\n");
        dir.write("repo/wl/x.rs", b"fn x() {}");
        dir.write("repo/wl/x.o", b"obj");
        dir.write("repo/third_party/lib/a.md", b"sub");
        dir.write("repo/third_party/lib/.env", b"SECRET=submodule");
        dir.write("repo/nest/inner/a.md", b"nested");
        dir.write("repo/nest/inner/.gitignore", b".env\n");
        dir.write("repo/nest/inner/.env", b"SECRET=nested");
        dir.write("repo/onlytarget/target/out", b"o");
        dir.write("repo/onlykey/.ssh/id_ed25519", b"KEY");
        dir.write("repo/keyed/ok.txt", b"ok");
        dir.write("repo/keyed/.ssh/id_ed25519", b"KEY");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "kept.md", ".gitignore"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        let head = git_in(&repo, &["rev-parse", "HEAD"]);
        git_in(&repo, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},third_party/lib")]);
        git_in(&repo, &["commit", "-q", "-m", "submodule"]);
        git_in(&repo.join("nest/inner"), &["init", "-q"]);
        // Only files ignored by their extension: every file, as outside Git.
        let (names, git) = packed_names(&dir, &repo.join("docs"), "EXT");
        assert_eq!((names, git), (vec!["a.txt".to_owned(), "sub/b.txt".to_owned()], false));
        // Only an ignored folder in it: the same.
        let (names, git) = packed_names(&dir, &repo.join("mixed"), "SUBDIR");
        assert_eq!((names, git), (vec!["build/out".to_owned()], false));
        // `dir/*`: the folder itself is not ignored, all in it is.
        let (names, git) = packed_names(&dir, &repo.join("dir"), "DIRSTAR");
        assert_eq!((names, git), (vec!["c.md".to_owned()], false));
        // A `.gitignore` of `*` in it: all of it, that file too.
        let (names, git) = packed_names(&dir, &repo.join("star"), "STAR");
        assert_eq!((names, git), (vec![".gitignore".to_owned(), "d.md".to_owned()], false));
        // A whitelist: Git keeps `x.rs`, so it stays in Git and `x.o` stays out.
        let (names, git) = packed_names(&dir, &repo.join("wl"), "WHITELIST");
        assert_eq!((names, git), (vec!["x.rs".to_owned()], true));
        // R2 P2-A: only a submodule, or only a repository nested in it and
        // not yet added: Git keeps something of it, so it stays in Git and
        // nothing of their working trees (nor what they ignore) is sent.
        for (folder, name) in [(repo.join("third_party"), "GITLINK"), (repo.join("nest"), "NESTED")] {
            let (names, git) = packed_names(&dir, &folder, name);
            assert_eq!((names, git), (vec![], true), "{name}");
        }
        // M-A: a fallback that finds nothing past its filters (only a
        // `target`, or only a folder of keys) stays in Git, empty.
        for (folder, name) in [(repo.join("onlytarget"), "ONLYTARGET"), (repo.join("onlykey"), "ONLYKEY")] {
            let (names, git) = packed_names(&dir, &folder, name);
            assert_eq!((names, git), (vec![], true), "{name}");
        }
        // M-A: a fallback leaves a folder of keys out of what it sends.
        let (names, git) = packed_names(&dir, &repo.join("keyed"), "KEYED");
        assert_eq!((names, git), (vec!["ok.txt".to_owned()], false));
        // The repository's root: what Git keeps, in Git.
        let (names, git) = packed_names(&dir, &repo, "ROOT");
        assert_eq!((names, git), (vec![".gitignore".to_owned(), "kept.md".to_owned(), "wl/x.rs".to_owned()], true));
    }

    /// Packs `repo` with `sh`, a `tar` on the `PATH` first running `edit`
    /// in the folder packed as it packs: where in Git it says it was packed
    /// from.
    fn packed_git_while(dir: &Scratch, repo: &std::path::Path, edit: &str, name: &str) -> Option<PackGit> {
        let real = std::process::Command::new("sh").args(["-c", "command -v tar"]).output().unwrap();
        let real = String::from_utf8_lossy(&real.stdout).trim().to_owned();
        let bin = dir.0.join(format!("bin-{name}"));
        std::fs::create_dir_all(&bin).unwrap();
        let wrapper = bin.join("tar");
        std::fs::write(&wrapper, format!("#!/bin/sh\ncase \"$*\" in *-czf*) sh -c \"$EDIT\" >&2;; esac\nexec {} \"$@\"\n", sh_quote(&real))).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let (state, packs) = node_folders(&node);
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let line = pack_line(Some(&repo.to_string_lossy()), SELF, &format!("sandbox-job_{name}.tgz"));
        let out = pack_command("sh", &line, &dir.0, &home, Some(&state), Some(&packs)).env("PATH", &path).env("EDIT", edit).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(pack_said(&said).is_some(), "{said} {}", String::from_utf8_lossy(&out.stderr));
        let _ = std::fs::remove_dir_all(&packs);
        pack_git_said(&said)
    }

    /// R1 P2-1 and P2-2: `git_dirty` fails closed. A `git status` that errs
    /// (a corrupt index) says dirty; so does a tracked file changed, or a
    /// commit made, while the folder is packed; a pack that changes nothing
    /// stays clean.
    #[test]
    fn git_dirty_fails_closed_and_sees_changes_made_while_packing() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("racing");
        let repo = dir.0.join("repo");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        let head = git_in(&repo, &["rev-parse", "HEAD"]);
        assert_eq!(packed_git_while(&dir, &repo, "true", "QUIET"), Some(PackGit { head: Some(head.clone()), tree: Some(git_in(&repo, &["rev-parse", "HEAD^{tree}"])), dirty: false, dirty_paths: Vec::new() }));
        let edited = packed_git_while(&dir, &repo, "echo changed >> a.txt", "EDIT").unwrap();
        assert_eq!((edited.head.as_deref(), edited.dirty), (Some(head.as_str()), true), "a tracked file changed as it packs");
        assert_eq!(edited.dirty_paths, [" M a.txt"], "and says which, read again once packed");
        git_in(&repo, &["checkout", "-q", "--", "a.txt"]);
        let committed = packed_git_while(&dir, &repo, "git -c user.name=pill -c user.email=pill@example.invalid -c commit.gpgsign=false commit -q --allow-empty -m mid", "COMMIT").unwrap();
        assert_eq!((committed.head.as_deref(), committed.dirty), (Some(head.as_str()), true), "HEAD moved as it packs");
        assert!(committed.dirty_paths.is_empty(), "no file changed: nothing to name {committed:?}");
        let moved = git_in(&repo, &["rev-parse", "HEAD"]);
        // A corrupt index: `git status` errs, so dirty.
        std::fs::write(repo.join(".git/index"), b"not an index").unwrap();
        let git = packed_git(&dir, &repo, "CORRUPT");
        assert_eq!(git.as_ref().map(|g| (g.head.as_deref(), g.dirty)), Some((Some(moved.as_str()), true)), "{git:?}");
        assert_eq!(git.unwrap().dirty_paths, ["git status failed"], "and says Git could not tell");
    }

    /// Packs `folder` with `shell`, this machine's temporary folder one of
    /// the test's own: its exit code, the names it sent and what it printed,
    /// and what it said on stderr. Whatever it ends as, no folder of our own
    /// is left there; one that sent nothing leaves no archive either.
    #[cfg(unix)]
    fn pack_confined(shell: &str, dir: &Scratch, folder: &std::path::Path) -> (Option<i32>, Vec<String>, String, String) {
        pack_confined_with(shell, dir, folder, &[])
    }

    /// [`pack_confined`], with `env` set.
    #[cfg(unix)]
    fn pack_confined_with(shell: &str, dir: &Scratch, folder: &std::path::Path, env: &[(&str, &str)]) -> (Option<i32>, Vec<String>, String, String) {
        let (home, node, tmp) = (dir.0.join("home"), dir.0.join("node"), dir.0.join("tmp"));
        for at in [&home, &tmp] {
            std::fs::create_dir_all(at).unwrap();
        }
        let (state, packs) = node_folders(&node);
        let line = pack_line(Some(&folder.to_string_lossy()), SELF, "sandbox-job_GIT.tgz");
        let out = pack_command(shell, &line, &dir.0, &home, Some(&state), Some(&packs)).env("TMPDIR", &tmp).envs(env.iter().copied()).output().unwrap();
        let (said, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
        assert!(names_in(&tmp).is_empty(), "{shell}: left {:?}", names_in(&tmp));
        let names = match pack_said(&said) {
            Some((_, _, archive)) => listed(&archive),
            None => {
                assert!(names_in(&packs).is_empty(), "{shell}: left {:?}", names_in(&packs));
                Vec::new()
            }
        };
        let _ = std::fs::remove_dir_all(&packs);
        (out.status.code(), names, said, err)
    }

    /// Every shell here refuses to pack `folder`, saying `why`.
    #[cfg(unix)]
    fn pack_refused(dir: &Scratch, folder: &std::path::Path, why: &str) {
        for shell in shells() {
            let (code, _, out, err) = pack_confined(shell, dir, folder);
            assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {why}: {out} {err}");
            assert!(err.contains(why), "{shell}: {why}: {err}");
        }
    }

    /// Every shell here packs `folder` as in Git, sending `names`; where in
    /// Git it was.
    #[cfg(unix)]
    fn pack_sent(dir: &Scratch, folder: &std::path::Path, names: &[&str]) -> PackGit {
        let mut git = None;
        for shell in shells() {
            let (code, sent, out, err) = pack_confined(shell, dir, folder);
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert_eq!(sent, names, "{shell}");
            git = pack_git_said(&out);
            assert!(git.is_some(), "{shell}: said nothing of Git: {out}");
        }
        git.unwrap()
    }

    /// A repository whose config, includes and hooks name a program wherever
    /// Git would run one (its file watcher, filters, an `ssh` for an object a
    /// partial clone lacks): a pack runs none of them, and still sends what
    /// Git keeps and says where in Git it was.
    #[cfg(unix)]
    #[test]
    fn a_pack_runs_nothing_the_repository_names() {
        use pill_git_confine::testing::Hostile;
        if !has_git() {
            return;
        }
        for own_hooks in [false, true] {
            let dir = Scratch::new("hostile");
            let made = dir.0.join("made");
            std::fs::create_dir(&made).unwrap();
            let hostile = Hostile::make(&made, own_hooks);
            // What a pack's own commands would have run, unconfined.
            hostile.plain(&["status", "--porcelain", "--ignore-submodules=all"]);
            let ran = hostile.ran();
            assert!(ran.contains("fsmonitor") || ran.contains("included-fsmonitor"), "{ran:?}");
            assert!(ran.contains("clean"), "{ran:?}");
            hostile.forget();
            pack_refused(&dir, &hostile.root, "includes another file");
            assert_eq!(hostile.ran(), Default::default(), "a refused pack ran what the repository names");
            // The same file in the repository is followed, and nothing it
            // names is run either.
            std::fs::copy(made.join("included"), hostile.root.join(".git/more")).unwrap();
            let moved = hostile.plain(&["config", "--replace-all", "include.path", "more"]);
            assert!(moved.status.success(), "{moved:?}");
            hostile.plain(&["status", "--porcelain", "--ignore-submodules=all"]);
            let ran = hostile.ran();
            assert!(ran.iter().any(|ran| ran.starts_with("included-")), "unconfined, Git runs what it includes: {ran:?}");
            hostile.change_process();
            hostile.forget();
            let git = pack_sent(&dir, &hostile.root, &[".gitattributes", ".gitmodules", "a.txt", "b.cmd", "c.proc", "d.inc", "new.txt", "plain.md"]);
            assert_eq!(hostile.ran(), Default::default(), "a pack ran what an included file names");
            assert_eq!(git.head.as_deref(), Some(hostile.commit.as_str()));
            assert_eq!(git.dirty_paths, [" M a.txt", " M b.cmd", " M c.proc", " M d.inc", "?? new.txt"]);
            let unset = hostile.plain(&["config", "--unset-all", "include.path"]);
            assert!(unset.status.success(), "{unset:?}");
            hostile.forget();
            let git = pack_sent(&dir, &hostile.root, &[".gitattributes", ".gitmodules", "a.txt", "b.cmd", "c.proc", "d.inc", "new.txt", "plain.md"]);
            assert_eq!(hostile.ran(), Default::default(), "a pack ran what the repository names");
            assert_eq!(git.head.as_deref(), Some(hostile.commit.as_str()));
            assert_eq!(git.dirty_paths, [" M a.txt", " M b.cmd", " M c.proc", " M d.inc", "?? new.txt"]);
            hostile.lose_head();
            let git = pack_sent(&dir, &hostile.root, &[".gitattributes", ".gitmodules", "a.txt", "b.cmd", "c.proc", "d.inc", "new.txt", "plain.md"]);
            assert_eq!(hostile.ran(), Default::default(), "a pack fetched what the repository lacks");
            assert!(git.dirty, "what it cannot compare is dirty");
        }
    }

    /// Where `shell` is, to start it with a `PATH` of the test's own: by its
    /// bare name it would be looked for there.
    #[cfg(unix)]
    fn whole_path(shell: &str) -> String {
        let found = std::process::Command::new("sh").args(["-c", "command -v \"$1\"", "sh", shell]).output().unwrap();
        String::from_utf8(found.stdout).unwrap().trim().to_owned()
    }

    /// The `PATH` a line runs with: the absolute entries it was given, in
    /// their order, and never an empty one.
    #[cfg(unix)]
    #[test]
    fn a_line_keeps_the_absolute_entries_of_its_path_alone() {
        const SYSTEM: &str = "/usr/bin:/bin";
        // As a program the line starts is given it, not the shell alone.
        let path_of = |program: &str, given: Option<&str>| {
            let mut sh = std::process::Command::new(program);
            sh.args(["-c", &format!("{ABSOLUTE_PATH}/usr/bin/env")]).env_remove("PATH");
            if let Some(given) = given {
                sh.env("PATH", given);
            }
            let out = String::from_utf8(sh.output().unwrap().stdout).unwrap();
            out.lines().find_map(|l| l.strip_prefix("PATH=")).unwrap().to_owned()
        };
        for shell in shells() {
            let program = whole_path(shell);
            for (given, kept) in [
                ("/usr/bin:/bin", SYSTEM),
                ("/opt/a b/bin:/usr/bin:/opt/*:/bin", "/opt/a b/bin:/usr/bin:/opt/*:/bin"),
                (":/usr/bin", "/usr/bin"),
                (".:/usr/bin", "/usr/bin"),
                ("/usr/bin:", "/usr/bin"),
                ("/usr/bin:.", "/usr/bin"),
                ("/usr/bin::/bin", SYSTEM),
                ("bin:./bin:/usr/bin:../bin:~/bin:/bin:node_modules/.bin", SYSTEM),
                ("", SYSTEM),
                (":", SYSTEM),
                (".:bin", SYSTEM),
            ] {
                assert_eq!(path_of(&program, Some(given)), kept, "{shell}: {given:?}");
            }
            // Given none, a shell may take a default of its own (bash does),
            // which is kept as any other is.
            let own = path_of(&program, None);
            assert!(own.split(':').all(|dir| dir.starts_with('/')), "{shell}: {own}");
        }
        // Each line starts with it, before it runs any program.
        for line in [
            pack_line(None, SELF, "a.tgz"),
            pack_clean_line("a.tgz"),
            pull_piece_line("a.tgz", 0, "eA=="),
            pull_unpack_line(None, None, SELF, "a.tgz", 1, 1, "00", &[]),
            pull_clean_line("a.tgz"),
        ] {
            assert!(line.starts_with(ABSOLUTE_PATH), "{line}");
        }
    }

    /// Whoever writes the folder may put programs in it by the names a pack
    /// or Git runs: none is run, wherever in `PATH` an empty or relative
    /// entry is, and the pack is as it would be without them. Without
    /// [`ABSOLUTE_PATH`] each of those `PATH`s runs one.
    #[cfg(unix)]
    #[test]
    fn a_pack_runs_no_program_planted_in_its_folder() {
        if !has_git() {
            return;
        }
        // One Git runs by its bare name and no machine has, as `git-lfs` where
        // it is not installed: an entry after the system's finds it.
        const HELPER: &str = "pill-test-absent-helper";
        const PLANTED: [&str; 17] = ["nice", "ionice", "true", "git", "find", "tar", "tr", "sed", "awk", "wc", "grep", "head", "mktemp", "sha256sum", "shasum", "rm", HELPER];
        let dir = Scratch::new("planted");
        let work = dir.0.join("work");
        let ran = dir.0.join("ran");
        let script = format!("#!/bin/sh\necho \"$0\" >> {}\nexit 1\n", sh_quote(&ran.to_string_lossy()));
        for at in [work.clone(), work.join("bin")] {
            std::fs::create_dir_all(&at).unwrap();
            for name in PLANTED {
                // Written by a process of its own, as `packed_by` does.
                let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", &script]).arg(at.join(name)).status().unwrap();
                assert!(wrote.success());
            }
        }
        dir.write("work/.gitattributes", b"*.dat filter=absent\n");
        dir.write("work/a.dat", b"kept\n");
        git_in(&work, &["init", "-q"]);
        git_in(&work, &["add", "-A"]);
        git_in(&work, &["commit", "-q", "-m", "one"]);
        // The member's own filter, as `git lfs install` sets it; the file is
        // written again, so Git reads it through the filter to compare it.
        dir.write("home/.gitconfig", format!("[filter \"absent\"]\n\tclean = {HELPER}\n").as_bytes());
        std::fs::remove_file(work.join("a.dat")).unwrap();
        dir.write("work/a.dat", b"kept\n");

        let path = std::env::var("PATH").unwrap();
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        let (state, packs) = node_folders(&node);
        let line = pack_line(None, SELF, "sandbox-job_PLANTED.tgz");
        let bare = line.strip_prefix(ABSOLUTE_PATH).unwrap();
        let pack = |shell: &str, line: &str, path: &str| {
            let _ = std::fs::remove_file(&ran);
            let out = pack_command(&whole_path(shell), line, &work, &home, Some(&state), Some(&packs)).env("PATH", path).output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            let names = pack_said(&said).map(|(_, _, archive)| listed(&archive)).unwrap_or_default();
            let _ = std::fs::remove_dir_all(&packs);
            (out.status.code(), names, pack_git_said(&said), std::fs::read_to_string(&ran).unwrap_or_default())
        };
        for shell in shells() {
            let plain = pack(shell, &line, &path);
            assert_eq!((plain.0, plain.3.as_str()), (Some(0), ""), "{shell}");
            assert!(plain.1.contains(&"a.dat".to_owned()) && plain.2.is_some(), "{shell}: {plain:?}");
            for given in [format!(":{path}"), format!(".:{path}"), format!("bin:{path}"), format!("{path}:"), format!("{path}:."), format!("{path}:./bin"), format!("/nowhere::{path}")] {
                assert_ne!(pack(shell, bare, &given).3, "", "{shell}: {given}: nothing planted would run");
                assert_eq!(pack(shell, &line, &given), plain, "{shell}: {given}");
            }
        }
    }

    /// Whoever writes the folder writes its index: a name in it below a link,
    /// or with a `..`, is another folder's file, and never sent.
    #[cfg(unix)]
    #[test]
    fn a_pack_never_sends_a_file_outside_its_folder() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("outside");
        let repo = dir.0.join("work/repo");
        dir.write("private/notes.txt", b"HOST");
        dir.write("private/deep/er/notes.txt", b"HOST");
        dir.write("work/up.txt", b"HOST");
        dir.write("work/repo/a.txt", b"a");
        dir.write("work/repo/sub/b.txt", b"b");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        let blob = git_in(&repo, &["rev-parse", ":a.txt"]);
        for name in ["led/notes.txt", "led/deep/er/notes.txt", "sub/led/notes.txt", "zz/up.txt", "sub/zz/zz/up.txt"] {
            git_in(&repo, &["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{name}")]);
        }
        std::os::unix::fs::symlink(dir.0.join("private"), repo.join("led")).unwrap();
        std::os::unix::fs::symlink("../../../private", repo.join("sub/led")).unwrap();
        // Git itself adds no name with a `..`: written over one it did, and
        // the index's own checksum left out (zeros say it has none).
        let index = repo.join(".git/index");
        let mut bytes = std::fs::read(&index).unwrap();
        for (from, to) in [(&b"sub/zz/zz/up.txt"[..], &b"sub/../../up.txt"[..]), (b"zz/up.txt", b"../up.txt")] {
            let at = bytes.windows(from.len()).position(|w| w == from).unwrap();
            bytes[at..at + to.len()].copy_from_slice(to);
        }
        let end = bytes.len() - 20;
        bytes[end..].fill(0);
        std::fs::write(&index, bytes).unwrap();
        let listed = git_in(&repo, &["ls-files"]);
        assert!(listed.contains("../up.txt") && listed.contains("led/notes.txt"), "Git lists them as they are: {listed}");
        // The links themselves are sent, as links; what they lead to is not.
        pack_sent(&dir, &repo, &["a.txt", "led", "sub/b.txt", "sub/led"]);
    }

    /// Nor by a name with a carriage return in it, where a Mac's `tar` ends
    /// a name in its list: `foo\r/a/file` is one file, never `foo` and
    /// `/a/file`. A Mac's `Icon\r` is sent as any file is. A `tar` stands in
    /// for bsdtar (its flags, and a list split at both unless it is told
    /// `--null`) and for one that knows neither `--null` nor `--version`
    /// (busybox's), as Linux has only GNU's.
    #[cfg(unix)]
    #[test]
    fn a_pack_never_sends_the_path_after_a_carriage_return_in_a_name() {
        let dir = Scratch::new("carriage-return");
        let outside = dir.write("private/notes.txt", b"HOST");
        let outside = outside.parent().unwrap().to_str().unwrap();
        let path = std::env::var("PATH").unwrap();
        let stand_in = |name: &str, knows: &str, splits: &str| {
            let bin = dir.0.join(name);
            std::fs::create_dir(&bin).unwrap();
            stand_in_tar(
                &bin,
                &format!(
                    "#!/bin/sh\nPATH={}\nnull=; list=\nwhile [ $# -gt 0 ]; do case \"$1\" in\n{knows}\n-czf) shift;;\n-T) list=$2; shift;;\n*) echo \"tar: Option $1 is not supported\" >&2; exit 1;;\nesac; shift; done\n\
if [ -n \"$null\" ]; then cat \"$list\"; else tr '{splits}' '\\n' < \"$list\" | tr -s '\\n' '\\000'; fi | exec tar --null -czf - -T -\n",
                    sh_quote(&path)
                ),
            );
            format!("{}:{path}", bin.display())
        };
        let bsd = stand_in("bsd", "--version) echo 'bsdtar 3.7.2'; exit 0;;\n--null) null=1;;\n--no-xattrs|--no-acls|--no-mac-metadata|--no-fflags) ;;", "\\r");
        let minimal = stand_in("minimal", "", "\\n");
        for in_git in [false, true] {
            if in_git && !has_git() {
                continue;
            }
            let work = dir.0.join(format!("work{in_git}"));
            for name in ["Icon\r", "foo", &format!("foo\r{outside}")] {
                dir.write(&format!("work{in_git}/{name}"), b"x");
            }
            if in_git {
                git_in(&work, &["init", "-q"]);
                git_in(&work, &["add", "-A"]);
            }
            for shell in shells() {
                for tar in [&path, &bsd, &minimal] {
                    let (code, sent, _, err) = pack_confined_with(shell, &dir, &work, &[("PATH", tar)]);
                    assert_eq!((code, sent), (Some(0), vec!["Icon\\r".to_owned(), "foo".to_owned(), format!("foo\\r{outside}")]), "{shell}: {in_git}: {tar}: {err}");
                }
            }
        }
    }

    /// A name that is no text in its machine's language is sent like any
    /// other, and hides none that come after it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_pack_sends_names_that_are_no_text() {
        use std::os::unix::ffi::OsStrExt;
        if !has_git() {
            return;
        }
        let dir = Scratch::new("no-text");
        for in_git in [false, true] {
            let work = dir.0.join(format!("work{in_git}"));
            std::fs::create_dir(&work).unwrap();
            for name in [&b"a.txt"[..], b"b\xff.txt", b"c.txt"] {
                std::fs::write(work.join(std::ffi::OsStr::from_bytes(name)), b"x").unwrap();
            }
            if in_git {
                git_in(&work, &["init", "-q"]);
            }
            for shell in shells() {
                let (code, sent, _, err) = pack_confined_with(shell, &dir, &work, &[("LC_ALL", "C.UTF-8")]);
                assert_eq!((code, sent.len()), (Some(0), 3), "{shell}: {in_git}: {sent:?} {err}");
            }
        }
    }

    /// Nor is what is in a `.git`, though the index names it, by any case of
    /// it: a config may hold a login. Files whose names only start like it are
    /// sent.
    #[cfg(unix)]
    #[test]
    fn a_pack_never_sends_what_is_in_a_git_folder() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("in-git");
        let repo = dir.0.join("repo");
        let kept = [".git-notes/a.txt", ".gitattributes", ".gitignore", ".gitmodules", "a.git/a.txt", "a.txt"];
        for name in kept.iter().chain(&[".GIx/config", "sub/.GIx/config"]) {
            dir.write(&format!("repo/{name}"), b"");
        }
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        let blob = git_in(&repo, &["rev-parse", ":a.txt"]);
        for name in [".gix/config", ".gix/logs/HEAD", "sub/.gix/config"] {
            git_in(&repo, &["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{name}")]);
        }
        dir.write("repo/sub/.git/config", b"LOGIN");
        for upper in [".GIT", "sub/.GIT"] {
            // (On a disk that ignores case it is the `.git` there.)
            dir.write(&format!("repo/{upper}/config"), b"[core]\n");
        }
        std::fs::remove_dir_all(repo.join(".GIx")).unwrap();
        std::fs::remove_dir_all(repo.join("sub/.GIx")).unwrap();
        // Git itself adds no such name.
        let index = repo.join(".git/index");
        let mut bytes = std::fs::read(&index).unwrap();
        for at in 0..bytes.len() - 3 {
            if matches!(&bytes[at..at + 4], b".gix" | b".GIx") {
                bytes[at + 3] = if bytes[at + 1] == b'g' { b't' } else { b'T' };
            }
        }
        let end = bytes.len() - 20;
        bytes[end..].fill(0);
        std::fs::write(&index, bytes).unwrap();
        let listed = git_in(&repo, &["ls-files"]);
        for name in [".git/config", ".git/logs/HEAD", "sub/.git/config", ".GIT/config", "sub/.GIT/config"] {
            assert!(listed.lines().any(|line| line == name), "Git lists {name} as it is: {listed}");
        }
        pack_sent(&dir, &repo, &kept);
    }

    /// What a repository's own config has Git ignore is not sent: the file it
    /// names is read where it is in the repository.
    #[cfg(unix)]
    #[test]
    fn a_pack_never_sends_what_the_repositorys_config_ignores() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("excludes");
        let repo = dir.0.join("repo");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        dir.write("repo/secret.key", b"SECRET");
        dir.write("repo/.ignore-local", b"secret.key\n.ignore*\n");
        dir.write("repo/conf/a \"b\" c", b"secret.key\n.ignore*\nconf\n");
        dir.write("repo/.git/info/mine", b"secret.key\n.ignore*\nconf\n");
        std::os::unix::fs::symlink("conf/a \"b\" c", repo.join(".ignore-link")).unwrap();
        let ignores = |file: &str| git_in(&repo, &["config", "core.excludesFile", file]);
        let quoted = "conf/a \"b\" c";
        let all = [".ignore-link", ".ignore-local", "a.txt", quoted, "secret.key"];
        pack_sent(&dir, &repo, &all);
        // By a path from its top, whichever folder of it is packed.
        ignores(".ignore-local");
        pack_sent(&dir, &repo, &["a.txt", quoted]);
        dir.write("repo/sub/secret.key", b"SECRET");
        dir.write("repo/sub/b.txt", b"b");
        pack_sent(&dir, &repo.join("sub"), &["b.txt"]);
        std::fs::remove_dir_all(repo.join("sub")).unwrap();
        for file in [quoted, ".ignore-link", ".git/info/mine", &repo.join(quoted).to_string_lossy()] {
            ignores(file);
            pack_sent(&dir, &repo, &["a.txt"]);
        }
        // Git ignores nothing by one that names none, or is not there.
        for file in ["", "/dev/null", "gone", "/gone/ignore"] {
            ignores(file);
            pack_sent(&dir, &repo, &all);
        }
        // Its worktree's own config is over it.
        ignores("/gone/ignore");
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        dir.write("repo/.git/config.worktree", b"[core]\n\texcludesFile = .git/info/mine\n");
        pack_sent(&dir, &repo, &["a.txt"]);
    }

    /// What the member's own config has Git ignore in the repositories of a
    /// remote (`includeIf "hasconfig:remote.*.url:…"`) is not sent, whichever
    /// of its config files names the remote; in those of another it is.
    #[cfg(unix)]
    #[test]
    fn a_pack_never_sends_what_the_members_config_ignores_by_remote() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("by-remote");
        let repo = dir.0.join("repo");
        dir.write("home/work.ignore", b"secret.key\n");
        dir.write("home/work.inc", format!("[core]\n\texcludesFile = {}\n", dir.0.join("home/work.ignore").display()).as_bytes());
        dir.write("home/.gitconfig", b"[includeIf \"hasconfig:remote.*.url:https://**example.com/work/**\"]\n\tpath = work.inc\n");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        dir.write("repo/secret.key", b"SECRET");
        let (kept, all) = (["a.txt"], ["a.txt", "secret.key"]);
        assert!(pack_sent(&dir, &repo, &all).dirty);
        git_in(&repo, &["remote", "add", "origin", "https://example.com/other/a.git"]);
        pack_sent(&dir, &repo, &all);
        // Among several, and spelled with what a config or a shell would read.
        git_in(&repo, &["remote", "add", "b", "https://me:TOKEN@example.com/work/* a\"b\\c$(x)'.git"]);
        let git = pack_sent(&dir, &repo, &kept);
        assert!(!git.dirty, "{:?}", git.dirty_paths);
        // Beside settings its own environment gives Git.
        for shell in shells() {
            let env = [("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "status.short"), ("GIT_CONFIG_VALUE_0", "true")];
            let (code, names, _, err) = pack_confined_with(shell, &dir, &repo, &env);
            assert_eq!((code, names), (Some(0), kept.map(str::to_owned).to_vec()), "{shell}: {err}");
        }
        git_in(&repo, &["remote", "remove", "b"]);
        pack_sent(&dir, &repo, &all);
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        git_in(&repo, &["config", "--worktree", "remote.b.url", "https://example.com/work/a.git"]);
        pack_sent(&dir, &repo, &kept);
        // `git config` alone reads the file `GIT_CONFIG` names, in which there
        // is no such include; one that fails has not said there is none.
        let path = std::env::var("PATH").unwrap();
        let bin = dir.0.join("bin");
        std::fs::create_dir(&bin).unwrap();
        stand_in(&bin.join("git"), &format!("#!/bin/sh\nPATH={}\ncase \"$*\" in *hasconfig*) exit 128;; esac\nexec git \"$@\"\n", sh_quote(&path)));
        for shell in shells() {
            let (code, names, _, err) = pack_confined_with(shell, &dir, &repo, &[("GIT_CONFIG", "/dev/null")]);
            assert_eq!((code, names), (Some(0), kept.map(str::to_owned).to_vec()), "{shell}: {err}");
            let (code, _, out, err) = pack_confined_with(shell, &dir, &repo, &[("PATH", &format!("{}:{path}", bin.display()))]);
            assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {err}");
            assert!(err.contains("git cannot read"), "{shell}: {err}");
        }
        // One Git matches though it cannot be told it a line each: refused,
        // whichever config names it.
        for odd in ["https://example.com/work/a\nb.git", "https://example.com/work/a\u{1}b.git"] {
            git_in(&repo, &["config", "--worktree", "remote.b.url", odd]);
            assert_eq!(git_in(&repo, &["-c", &format!("include.path={}", dir.0.join("home/.gitconfig").display()), "ls-files", "-o", "--exclude-standard"]), "", "unconfined, Git leaves it out: {odd:?}");
            pack_refused(&dir, &repo, "whose remotes cannot be read");
            git_in(&repo, &["config", "remote.c.url", odd]);
            git_in(&repo, &["config", "--worktree", "remote.b.url", "https://example.com/work/a.git"]);
            pack_refused(&dir, &repo, "whose remotes cannot be read");
            git_in(&repo, &["config", "--unset", "remote.c.url"]);
        }
        pack_sent(&dir, &repo, &kept);
        // More than is told Git: refused, never packed as if there were none.
        let many: String = (0..501).map(|n| format!("[remote \"r{n}\"]\n\turl = https://example.com/{n}\n")).collect();
        dir.write("repo/.git/config.worktree", many.as_bytes());
        pack_refused(&dir, &repo, "whose remotes cannot be read, or are too many");
    }

    /// A pack that is killed can remove nothing, and leaves no login of the
    /// repository's config behind: none is written. What it leaves, a later
    /// pack removes once it is old, and no newer one's.
    #[cfg(unix)]
    #[test]
    fn a_killed_pack_leaves_no_login_and_is_cleared_away() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("killed");
        let (repo, home, tmp) = (dir.0.join("repo"), dir.0.join("home"), dir.0.join("tmp"));
        for at in [&home, &tmp] {
            std::fs::create_dir_all(at).unwrap();
        }
        dir.write("home/.gitconfig", b"[includeIf \"hasconfig:remote.*.url:https://**\"]\n\tpath = none.inc\n");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["remote", "add", "origin", "https://me:TOKEN@example.com/a.git"]);
        dir.write("repo/.git/more", b"[remote \"more\"]\n\turl = https://me:TOKEN@example.com/b.git\n");
        git_in(&repo, &["config", "include.path", "more"]);
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        git_in(&repo, &["config", "--worktree", "http.extraHeader", "TOKEN"]);
        let script = "#!/bin/sh\ncase \"$*\" in *-czf*) ;; *) exit 1;; esac\nprintf partial\nexec sleep 30\n";
        let bin = dir.0.join("bin");
        std::fs::create_dir(&bin).unwrap();
        stand_in_tar(&bin, script);
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let (state, packs) = node_folders(&dir.0.join("node"));
        let line = pack_line(Some(&repo.to_string_lossy()), SELF, "sandbox-job_KILL.tgz");
        for shell in shells() {
            let mut sh = pack_command(shell, &line, &dir.0, &home, Some(&state), Some(&packs));
            sh.env("PATH", &path).env("TMPDIR", &tmp).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            std::os::unix::process::CommandExt::process_group(&mut sh, 0);
            let mut child = sh.spawn().unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !packs.join("sandbox-job_KILL.tgz").exists() {
                assert!(std::time::Instant::now() < until, "{shell}: the pack never began its archive");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let killed = std::process::Command::new("sh").arg("-c").arg(format!("kill -KILL -{}", child.id())).status().unwrap();
            assert!(killed.success(), "{shell}");
            child.wait().unwrap();
            let left = names_in(&tmp);
            assert_eq!(left.len(), 1, "{shell}: {left:?}");
            assert!(left[0].starts_with("pill-git-") && left[0].len() == "pill-git-".len() + 10, "{shell}: {left:?}");
            // Not through its links, which lead to the repository.
            let holds = std::process::Command::new("grep").args(["-r", "TOKEN"]).arg(&left[0]).current_dir(&tmp).output().unwrap();
            assert_eq!((holds.status.code(), &*holds.stdout), (Some(1), &b""[..]), "{shell}: {}", String::from_utf8_lossy(&holds.stdout));
            std::fs::remove_dir_all(&packs).unwrap();
            // Another's is left while it may be in use.
            let pack = || pack_command(shell, &line, &dir.0, &home, Some(&state), Some(&packs)).env("TMPDIR", &tmp).output().unwrap();
            assert!(pack().status.success(), "{shell}");
            assert_eq!(names_in(&tmp), left, "{shell}");
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs((PACK_STALE_MINUTES + 2) * 60);
            std::fs::File::open(tmp.join(&left[0])).unwrap().set_modified(old).unwrap();
            assert!(pack().status.success(), "{shell}");
            assert!(names_in(&tmp).is_empty(), "{shell}: {:?}", names_in(&tmp));
            assert!(repo.join(".git/objects").is_dir(), "{shell}: only its links were removed");
            let _ = std::fs::remove_dir_all(&packs);
        }
    }

    /// Writes `script` at `at` as a program, by a process of its own, as
    /// `packed_by` does.
    #[cfg(unix)]
    fn stand_in(at: &std::path::Path, script: &str) {
        let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", script]).arg(at).status().unwrap();
        assert!(wrote.success());
    }

    /// A folder beside the thread's own in the node's state, or beside the
    /// state, named as it is but for a line break at its end, is another:
    /// never taken for the thread's own, by a pack or a pull, however it is
    /// reached. Nor is one so named beside a folder of keys taken for it.
    #[cfg(unix)]
    #[test]
    fn a_folder_named_as_another_but_for_a_line_break_is_not_taken_for_it() {
        let pull = Pulling::new("guard-break");
        pull.dir.write("src/b.txt", b"b");
        let beside = pull.dir.0.join(format!("node/threads/{SELF}\n"));
        pull.dir.write(&format!("node/threads/{SELF}\n/theirs"), b"SECRET");
        pull.dir.write(&format!("node/threads/{SELF}/own.txt"), b"own");
        std::os::unix::fs::symlink(&beside, pull.dir.0.join("innocent")).unwrap();
        for shell in shells() {
            for to in [format!("{}/", beside.display()), format!("{}/sub", beside.display()), pull.dir.0.join("innocent").display().to_string()] {
                if !to.ends_with("/sub") {
                    let (code, out, err) = run_pack_with(shell, &pack_line(Some(&to), SELF, "sandbox-job_B.tgz"), &pull.dir.0, &pull.home, Some(&pull.state), Some(&pull.packs));
                    assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {to:?}: {err}");
                    assert!(err.contains("holds pill's own state"), "{shell}: {to:?}: {err}");
                }
                let (size, sha) = pull.archive("src", 1);
                let line = pull_unpack_line(Some(&to), None, SELF, "sandbox-job_P.pull.tgz", 1, size, &sha, &[]);
                let (code, _, err) = run_pack_with(shell, &line, &pull.state, &pull.home, Some(&pull.state), Some(&pull.packs));
                assert_eq!(code, Some(PACK_REFUSED), "{shell}: {to:?}: {err}");
                assert!(err.contains("holds pill's own state"), "{shell}: {to:?}: {err}");
                assert_eq!(names_in(&beside), ["theirs"], "{shell}: {to:?}");
                let _ = std::fs::remove_dir_all(&pull.packs);
            }
            // The thread's own is still its own.
            let (code, out, err) = run_pack_with(shell, &pack_line(Some(&pull.state.to_string_lossy()), SELF, "sandbox-job_B.tgz"), &pull.dir.0, &pull.home, Some(&pull.state), Some(&pull.packs));
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert_eq!(listed(&pack_said(&out).unwrap().2), ["own.txt"], "{shell}");
            let _ = std::fs::remove_dir_all(&pull.packs);
            // A node whose own data is so named: what is in it is its state.
            let (state, packs) = node_folders(&pull.dir.0.join("data\n"));
            pull.dir.write("data\n/other/theirs", b"SECRET");
            let (code, out, err) = run_pack_with(shell, &pack_line(Some(&pull.dir.0.join("data\n/other").to_string_lossy()), SELF, "sandbox-job_B.tgz"), &pull.dir.0, &pull.home, Some(&state), Some(&packs));
            assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {err}");
            assert!(err.contains("holds pill's own state"), "{shell}: {err}");
            // No folder of keys, so sent.
            pull.dir.write(".ssh\n/notes.txt", b"notes");
            let (code, out, err) = run_pack_with(shell, &pack_line(Some(&format!("{}/", pull.dir.0.join(".ssh\n").display())), SELF, "sandbox-job_B.tgz"), &pull.dir.0, &pull.home, Some(&pull.state), Some(&pull.packs));
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert_eq!(listed(&pack_said(&out).unwrap().2), ["notes.txt"], "{shell}");
            let _ = std::fs::remove_dir_all(&pull.packs);
        }
    }

    /// What a pull or a pack refuses is said on one line, no control
    /// character of a name in it kept, nor one made of what `echo` would read
    /// as one: the names are those of whoever made the archive or the folder.
    #[cfg(unix)]
    #[test]
    fn a_refusal_says_no_control_character_of_a_name() {
        let pull = Pulling::new("say-plain");
        let (odd, said) = ("a\\033[2m\\nb\u{1b}[2m\rc", "a\\033[2m\\nb?[2m?c");
        let out = pull.dir.0.join("out");
        std::fs::create_dir_all(out.join("folder").join(odd)).unwrap();
        std::fs::create_dir_all(out.join("link")).unwrap();
        std::os::unix::fs::symlink("/nowhere", out.join("link").join(odd)).unwrap();
        pull.dir.write(&format!("out/file/{odd}"), b"");
        std::fs::create_dir_all(pull.home.join(".ssh").join(odd)).unwrap();
        let (ssh, never) = (pull.home.join(".ssh").join(odd), pull.dir.0.join(format!(".git/hooks/{odd}")));
        for shell in shells() {
            let plain = |code: Option<i32>, want: i32, why: &str, err: &str| {
                assert_eq!(code, Some(want), "{shell}: {why}: {err:?}");
                assert!(err.contains(why) && err.contains(said), "{shell}: {why}: {err:?}");
                assert_eq!(err.matches(|c: char| c.is_control()).collect::<Vec<_>>(), ["\n"], "{shell}: {why}: {err:?}");
            };
            for (n, (file, to, want, why)) in [
                (format!("folder/{odd}"), out.clone(), PULL_REFUSED, "is a folder"),
                (format!("link/{odd}"), out.clone(), PULL_REFUSED, "is a link"),
                (format!("file/{odd}/x"), out.clone(), PULL_REFUSED, "is no folder"),
                (format!("{odd}/.git/hooks/pre-commit"), out.clone(), PULL_REFUSED, "is never written"),
                ("x".to_owned(), out.join("file").join(odd), PULL_REFUSED, "is not a folder"),
                ("x".to_owned(), ssh.clone(), PACK_REFUSED, "is where nothing is ever written"),
                ("x".to_owned(), never.clone(), PACK_REFUSED, "is where nothing is ever written"),
            ]
            .into_iter()
            .enumerate()
            {
                let src = format!("src{n}");
                pull.dir.write(&format!("{src}/{file}"), b"x");
                let (size, sha) = pull.archive(&src, 1);
                let line = pull_unpack_line(Some(&to.to_string_lossy()), None, SELF, "sandbox-job_P.pull.tgz", 1, size, &sha, &[]);
                let (code, _, err) = run_pack_with(shell, &line, &pull.state, &pull.home, Some(&pull.state), Some(&pull.packs));
                plain(code, want, why, &err);
                let _ = std::fs::remove_dir_all(&pull.packs);
            }
            let (code, _, err) = run_pack_with(shell, &pack_line(Some(&ssh.to_string_lossy()), SELF, "sandbox-job_B.tgz"), &pull.dir.0, &pull.home, Some(&pull.state), Some(&pull.packs));
            plain(code, PACK_REFUSED, "holds keys or logins", &err);
        }
    }

    /// A repository whose own config has Git ignore what a file outside it
    /// says, or includes another that may, is refused.
    #[cfg(unix)]
    #[test]
    fn a_pack_refuses_a_repository_whose_ignored_files_it_cannot_tell() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("excludes-out");
        let repo = dir.0.join("repo");
        dir.write("repo/a.txt", b"a");
        dir.write("repo/conf/b.txt", b"b");
        dir.write("theirs", b"secret.key\n");
        std::os::unix::fs::symlink("../theirs", repo.join(".ignore-out")).unwrap();
        git_in(&repo, &["init", "-q"]);
        for file in ["../theirs", ".ignore-out", "conf", "conf/../../theirs", &dir.0.join("theirs").to_string_lossy()] {
            git_in(&repo, &["config", "core.excludesFile", file]);
            pack_refused(&dir, &repo, "core.excludesFile");
        }
        // What it names is said on one line, no control character in it kept,
        // nor one made of what `echo` would read as one.
        git_in(&repo, &["config", "core.excludesFile", "../a\\nb\nIGNORE\u{1b}[2J\rc"]);
        dir.write("a\\nb\nIGNORE\u{1b}[2J\rc", b"secret.key\n");
        for shell in shells() {
            let (code, _, _, err) = pack_confined(shell, &dir, &repo);
            assert_eq!(code, Some(PACK_REFUSED), "{shell}: {err}");
            assert!(err.contains("/../a\\nb?IGNORE?[2J?c) is not a file in it"), "{shell}: {err:?}");
            assert_eq!(err.matches(|c: char| c.is_control()).collect::<Vec<_>>(), ["\n"], "{shell}: {err:?}");
        }
        git_in(&repo, &["config", "--unset", "core.excludesFile"]);
        // Git follows these or not by where the repository is, or its branch.
        dir.write("repo/.git/info/more", b"[core]\n\texcludesFile = .ignore-local\n");
        dir.write("repo/.ignore-local", b"conf\n.ignore*\n");
        for key in ["includeIf.gitdir:/.path", "includeIf.onbranch:a\u{e9}.path", "includeIf.hasconfig:remote.*.url:x.path"] {
            git_in(&repo, &["config", key, "info/more"]);
            pack_refused(&dir, &repo, "on a condition (includeIf)");
            git_in(&repo, &["config", "--unset", key]);
        }
        let all = [".ignore-local", ".ignore-out", "a.txt", "conf/b.txt"];
        pack_sent(&dir, &repo, &all);
        // One in the repository is read, in whichever of its configs.
        git_in(&repo, &["config", "include.path", "info/more"]);
        pack_sent(&dir, &repo, &["a.txt"]);
        git_in(&repo, &["config", "--unset", "include.path"]);
        pack_sent(&dir, &repo, &all);
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        dir.write("repo/.git/config.worktree", b"[include]\n\tpath = info/more\n");
        pack_sent(&dir, &repo, &["a.txt"]);
        for (said, why) in [
            ("[include]\n\tpath = ../../theirs\n", "includes another file that is not in the repository"),
            ("[includeIf \"gitdir:/\"]\n\tpath = info/more\n", "on a condition (includeIf)"),
        ] {
            dir.write("repo/.git/config.worktree", said.as_bytes());
            pack_refused(&dir, &repo, why);
        }
    }

    /// The names Git itself, unconfined, keeps of `repo`, as a pack sends
    /// them: what its config, with all that includes, has it ignore left out.
    #[cfg(unix)]
    fn git_keeps(repo: &std::path::Path) -> Vec<String> {
        let said = git_in(repo, &["-c", "core.quotePath=false", "ls-files", "-co", "--exclude-standard"]);
        let mut names: Vec<String> = said.lines().map(str::to_owned).collect();
        names.sort();
        names
    }

    /// A repository whose config includes a file of its own (here its
    /// remotes, kept apart) is packed as any other, and so is a worktree of
    /// it: where in Git it is, and what the member's own config has Git ignore
    /// by a remote that only the included file names.
    #[cfg(unix)]
    #[test]
    fn a_pack_follows_a_config_that_includes_a_file_of_the_repository() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("included");
        let repo = dir.0.join("repo");
        dir.write("home/work.ignore", b"secret.key\n");
        dir.write("home/work.inc", format!("[core]\n\texcludesFile = {}\n", dir.0.join("home/work.ignore").display()).as_bytes());
        dir.write("home/.gitconfig", b"[includeIf \"hasconfig:remote.*.url:https://**example.com/work/**\"]\n\tpath = work.inc\n");
        dir.write("repo/a.txt", b"a");
        dir.write("repo/.gitignore", b"ignored\n");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        let (head, tree) = (git_in(&repo, &["rev-parse", "HEAD"]), git_in(&repo, &["rev-parse", "HEAD^{tree}"]));
        let linked = dir.0.join("linked");
        git_in(&repo, &["worktree", "add", "-q", "--detach", &linked.to_string_lossy()]);
        git_in(&repo, &["config", "include.path", "ovnfs-remotes"]);
        for (remotes, secret_sent) in [("other", true), ("work", false)] {
            dir.write("repo/.git/ovnfs-remotes", format!("[remote \"origin\"]\n\turl = https://me:TOKEN@example.com/{remotes}/a.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n").as_bytes());
            for at in [&repo, &linked] {
                std::fs::write(at.join("ignored"), "SECRET").unwrap();
                let git = pack_sent(&dir, at, &[".gitignore", "a.txt"]);
                assert_eq!((git.head.as_deref(), git.tree.as_deref(), git.dirty), (Some(&*head), Some(&*tree), false), "{at:?}: {:?}", git.dirty_paths);
                std::fs::write(at.join("secret.key"), "SECRET").unwrap();
                let names: &[&str] = if secret_sent { &[".gitignore", "a.txt", "secret.key"] } else { &[".gitignore", "a.txt"] };
                let git = pack_sent(&dir, at, names);
                assert_eq!(git.dirty_paths, if secret_sent { vec!["?? secret.key"] } else { vec![] }, "{at:?}: {remotes}");
                std::fs::remove_file(at.join("secret.key")).unwrap();
            }
        }
        // Its remotes are still counted, wherever they are named.
        let many: String = (0..501).map(|n| format!("[remote \"r{n}\"]\n\turl = https://example.com/{n}\n")).collect();
        dir.write("repo/.git/ovnfs-remotes", many.as_bytes());
        pack_refused(&dir, &linked, "whose remotes cannot be read, or are too many");
    }

    /// What a config includes is read where the include is, from the folder of
    /// the file that names it, as Git reads it: each of these has a pack send
    /// what Git itself keeps.
    #[cfg(unix)]
    #[test]
    fn a_pack_reads_included_files_in_gits_own_order() {
        use std::os::unix::fs::symlink;
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-order");
        let repo = dir.0.join("repo");
        for name in ["a.txt", "one", "two", "three"] {
            dir.write(&format!("repo/{name}"), b"x");
        }
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "a.txt"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        let plain = std::fs::read_to_string(repo.join(".git/config")).unwrap();
        for name in ["one", "two", "three"] {
            dir.write(&format!("repo/.git/info/{name}"), format!("{name}\n").as_bytes());
            dir.write(&format!("repo/.git/inc/{name}"), format!("[core]\n\texcludesFile = .git/info/{name}\n").as_bytes());
        }
        // One file of each name beside it, and beside what it is a link to.
        dir.write("repo/.git/inc/a", b"[include]\n\tpath = one\n\tpath = b\n");
        dir.write("repo/.git/inc/b", b"[include]\n\tpath = ../inc/two\n");
        dir.write("repo/.git/inc/deep/one", b"[core]\n\texcludesFile = .git/info/three\n");
        dir.write("repo/.git/inc/deep/a", b"[include]\n\tpath = one\n");
        symlink("deep/a", repo.join(".git/inc/link")).unwrap();
        // A link to a folder is refused in `.git` itself, not beside it.
        std::fs::create_dir(repo.join("links")).unwrap();
        symlink("../.git/inc", repo.join("links/inner")).unwrap();
        dir.write("repo/.git/info/exclude", b"/links/\n");
        dir.write("repo/.git/inc/none", b"[core]\n\texcludesFile =\n");
        dir.write("repo/.git/inc/odd \"n\\\u{e9}", b"[include]\n\tpath = one\n[a \"b\x01c\"]\n\td = e\\nf\n");
        // Read by Git as it finds the repository, never from what is included.
        dir.write("repo/.git/inc/setup", b"[extensions]\n\tworktreeConfig = true\n\tobjectFormat = sha256\n[core]\n\tbare = true\n\tworktree = /gone\n\texcludesFile = .git/info/one\n");
        dir.write("repo/.git/config.worktree", b"[core]\n\texcludesFile = .git/info/two\n");
        dir.write("repo/.gitconfig", b"[core]\n\texcludesFile = .git/info/two\n");
        let whole = format!("[include]\n\tpath = {}\n", repo.join(".git/inc/three").display());
        let include = |path: &str| format!("[include]\n\tpath = {path}\n");
        let over = |before: &str, after: &str| format!("{before}[core]\n\texcludesFile = .git/info/{after}\n");
        let deepest: Vec<String> = (1..=10).map(|n| format!("repo/.git/chain/{n}")).collect();
        for (n, at) in deepest.iter().enumerate() {
            let said = if n == 9 { "[core]\n\texcludesFile = .git/info/one\n".to_owned() } else { include(&format!("{}", n + 2)) };
            dir.write(at, said.as_bytes());
        }
        for (said, ignored) in [
            (include("inc/one"), "one"),
            (include("../.gitconfig"), "two"),
            (whole, "three"),
            // Nested: each from its own folder, as it was named.
            (include("inc/a"), "two"),
            (include("inc/link"), "one"),
            (include("inc/deep/a"), "three"),
            (include("../links/inner/a"), "two"),
            (include("../links/inner/../inc/three"), "three"),
            (include("\"inc/odd \\\"n\\\\\u{e9}\""), "one"),
            // The last said wins, in the file or what it includes.
            (over(&include("inc/one"), "three"), "three"),
            (include("inc/one") + &include("inc/two"), "two"),
            (over("", "three") + &include("inc/one"), "one"),
            (over("", "three") + &include("inc/none"), ""),
            (include("inc/one") + &include("inc/none"), ""),
            // One that is not there is left out.
            (include("gone") + &include("inc/one"), "one"),
            (include("inc/one") + &include("gone/../../x") + &include("HEAD/x") + &include("../links/inner/gone"), "one"),
            (include("../gone"), ""),
            (include("inc/setup"), "one"),
            // Not an include, as Git has it.
            ("[include \"x\"]\n\tpath = inc/one\n[include]\n\tother = inc/one\n".to_owned(), ""),
            (include("chain/1"), "one"),
        ] {
            std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
            let kept = git_keeps(&repo);
            assert!(!kept.iter().any(|name| name == ignored), "{said}: {kept:?}");
            assert_eq!(kept.len(), if ignored.is_empty() { 5 } else { 4 }, "{said}: {kept:?}");
            pack_sent(&dir, &repo, &kept.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }

    /// A worktree with a config of its own that includes a file: from its
    /// own Git folder, over the common config, and its sparse checkout too.
    #[cfg(unix)]
    #[test]
    fn a_pack_follows_what_a_worktrees_own_config_includes() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-worktree");
        let (repo, linked) = (dir.0.join("repo"), dir.0.join("linked"));
        dir.write("repo/a.txt", b"a");
        dir.write("repo/b.txt", b"b");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        git_in(&repo, &["worktree", "add", "-q", "--detach", &linked.to_string_lossy()]);
        let own = repo.join(".git/worktrees/linked");
        for name in ["one", "two"] {
            std::fs::write(linked.join(name), "SECRET").unwrap();
            dir.write(&format!("repo/.git/info/{name}"), format!("{name}\n").as_bytes());
        }
        let excludes = |name: &str| format!("[core]\n\texcludesFile = {}\n", repo.join(".git/info").join(name).display());
        dir.write("repo/.git/more", excludes("one").as_bytes());
        std::fs::write(own.join("more"), excludes("two")).unwrap();
        git_in(&repo, &["config", "include.path", "more"]);
        std::fs::write(own.join("config.worktree"), "[include]\n\tpath = more\n").unwrap();
        // Not read until the repository says its worktrees have one.
        pack_sent(&dir, &linked, &["a.txt", "b.txt", "two"]);
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        assert_eq!(git_keeps(&linked), ["a.txt", "b.txt", "one"]);
        pack_sent(&dir, &linked, &["a.txt", "b.txt", "one"]);
        std::fs::write(own.join("config.worktree"), format!("[include]\n\tpath = more\n{}", excludes("one"))).unwrap();
        pack_sent(&dir, &linked, &["a.txt", "b.txt", "two"]);
        // A file it leaves out of its checkout is not one that was deleted.
        git_in(&linked, &["sparse-checkout", "set", "--no-cone", "/*", "!/b.txt"]);
        assert!(!linked.join("b.txt").exists(), "Git left it there");
        std::fs::write(own.join("more"), format!("[core]\n\tsparseCheckout = true\n{}", excludes("two"))).unwrap();
        std::fs::write(own.join("config.worktree"), "[include]\n\tpath = more\n").unwrap();
        std::fs::remove_file(linked.join("one")).unwrap();
        let git = pack_sent(&dir, &linked, &["a.txt"]);
        assert!(!git.dirty, "{:?}", git.dirty_paths);
        // Nor is one outside followed from there.
        dir.write("theirs", excludes("one").as_bytes());
        std::os::unix::fs::symlink(dir.0.join("theirs"), linked.join("out")).unwrap();
        for path in [linked.join("out").display().to_string(), "../../../../theirs".to_owned(), dir.0.join("theirs").display().to_string()] {
            std::fs::write(own.join("config.worktree"), format!("[include]\n\tpath = {path}\n")).unwrap();
            pack_refused(&dir, &linked, "includes another file that is not in the repository");
        }
    }

    /// A repository at `<dir>/repo` with one commit of `a.txt`, and a worktree
    /// of it at `<dir>/linked`: both, and its config as Git made it.
    #[cfg(unix)]
    fn repo_with_worktree(dir: &Scratch) -> (std::path::PathBuf, std::path::PathBuf, String) {
        let (repo, linked) = (dir.0.join("repo"), dir.0.join("linked"));
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "a.txt"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        git_in(&repo, &["worktree", "add", "-q", "--detach", &linked.to_string_lossy()]);
        let plain = std::fs::read_to_string(repo.join(".git/config")).unwrap();
        (repo, linked, plain)
    }

    /// The common config of a linked worktree may include a file of the main
    /// working tree (`../.gitconfig`, which a repository commits), and that
    /// another beside it: a pack of the worktree sends what Git itself keeps.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_follows_what_its_repositorys_config_includes_from_the_main_one() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main");
        let (repo, linked, plain) = repo_with_worktree(&dir);
        let config = |said: &str| std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
        let include = |path: &str| format!("[include]\n\tpath = {path}\n");
        for name in ["one", "two", "three"] {
            std::fs::write(linked.join(name), "x").unwrap();
            // Read from the worktree packed, as Git does, not from the main one.
            std::fs::write(linked.join(format!("{name}.ignore")), format!("{name}\n*.ignore\n")).unwrap();
            dir.write(&format!("repo/{name}.ignore"), b"a.txt\n");
        }
        dir.write("repo/.gitconfig", b"[core]\n\texcludesFile = one.ignore\n[include]\n\tpath = .gitconfig.extra\n");
        dir.write("repo/.gitconfig.extra", b"[core]\n\tfileMode = false\n");
        dir.write("repo/conf/deep", b"[include]\n\tpath = ../two.inc\n");
        dir.write("repo/two.inc", b"[core]\n\texcludesFile = two.ignore\n");
        // Of a link, what it names is beside the link, not beside its file.
        dir.write("repo/deep", b"[include]\n\tpath = ../two.inc\n");
        dir.write("repo/links/three.inc", b"[core]\n\texcludesFile = three.ignore\n");
        symlink("../deep", repo.join("links/deep")).unwrap();
        for (said, ignored) in [
            (include("../.gitconfig"), "one"),
            (include(&repo.join(".gitconfig").display().to_string()), "one"),
            (include("../conf/deep"), "two"),
            (include("../links/three.inc") + &include("../links/deep"), "two"),
            (include("../.gitconfig") + "[core]\n\texcludesFile = three.ignore\n", "three"),
            (format!("[core]\n\tworktree = ..\n{}", include("../.gitconfig")), "one"),
            (format!("[core]\n\tworktree = {}\n{}", repo.display(), include("../.gitconfig")), "one"),
        ] {
            config(&said);
            let kept = git_keeps(&linked);
            assert_eq!(kept.len(), 3, "{said}: {kept:?}");
            assert!(!kept.iter().any(|name| name == ignored), "{said}: {kept:?}");
            pack_sent(&dir, &linked, &kept.iter().map(String::as_str).collect::<Vec<_>>());
        }
        // A main worktree with a config of its own, which Git writes for it.
        config(&(include("../.gitconfig") + "[extensions]\n\tworktreeConfig = true\n"));
        dir.write("repo/.git/config.worktree", b"[core]\n\tbare = false\n\tsparseCheckout = false\n");
        pack_sent(&dir, &linked, &["a.txt", "three", "two"]);
        std::fs::remove_file(repo.join(".git/config.worktree")).unwrap();
        // What the nested one sets is taken: a mode changed is no change.
        for name in ["one", "two", "three"] {
            std::fs::remove_file(linked.join(name)).unwrap();
        }
        std::fs::set_permissions(linked.join("a.txt"), std::fs::Permissions::from_mode(0o755)).unwrap();
        config(&include("../.gitconfig"));
        assert!(!pack_sent(&dir, &linked, &["a.txt"]).dirty, "core.fileMode of a nested include");
        config(&include("../two.inc"));
        assert!(pack_sent(&dir, &linked, &["a.txt"]).dirty, "the mode of a.txt did change");
        std::fs::set_permissions(linked.join("a.txt"), std::fs::Permissions::from_mode(0o644)).unwrap();
        // Its remotes are the repository's, by which the member's own config ignores.
        dir.write("home/work.ignore", b"secret.key\n*.ignore\n");
        dir.write("home/work.inc", format!("[core]\n\texcludesFile = {}\n", dir.0.join("home/work.ignore").display()).as_bytes());
        dir.write("home/.gitconfig", b"[includeIf \"hasconfig:remote.*.url:https://**example.com/work/**\"]\n\tpath = work.inc\n");
        std::fs::write(linked.join("secret.key"), "SECRET").unwrap();
        dir.write("repo/remotes", b"[remote \"origin\"]\n\turl = https://me:TOKEN@example.com/work/a.git\n");
        config(&include("../remotes"));
        pack_sent(&dir, &linked, &["a.txt"]);
        std::fs::remove_file(dir.0.join("home/.gitconfig")).unwrap();
        std::fs::remove_file(linked.join("secret.key")).unwrap();
        // One that is not there is left out, as Git leaves it out.
        for path in ["../gone", "../gone/gone", "../conf/gone", "../gone/../../x"] {
            config(&include(path));
            let kept = git_keeps(&linked);
            assert_eq!(kept, ["a.txt", "one.ignore", "three.ignore", "two.ignore"], "{path}");
            pack_sent(&dir, &linked, &["a.txt", "one.ignore", "three.ignore", "two.ignore"]);
        }
    }

    /// Only a main working tree, and only for what the common config
    /// includes: nothing beside it or that a link in it leads to, none that a
    /// bare repository or one whose working tree is elsewhere is in, and
    /// neither a worktree's own config nor an excludes file reaches it.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_includes_nothing_but_from_a_main_working_tree() {
        use std::os::unix::fs::symlink;
        if !has_git() {
            return;
        }
        let out = "includes another file that is not in the repository";
        let include = |path: &str| format!("[include]\n\tpath = {path}\n");
        let harmless = b"[core]\n\teol = lf\n";
        let dir = Scratch::new("include-main-out");
        let (repo, linked, plain) = repo_with_worktree(&dir);
        let config = |said: &str| std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
        for at in ["outside/inc", "sibling", "repo2/inc", "repo/.gitconfig"] {
            dir.write(at, harmless);
        }
        dir.write("repo/further", include("../outside/inc").as_bytes());
        symlink(dir.0.join("outside/inc"), repo.join("out")).unwrap();
        symlink("../repo2", repo.join("outdir")).unwrap();
        symlink("nowhere", repo.join("dangling")).unwrap();
        // What a link's file names is beside the link: here, out of the repository.
        dir.write("repo/conf/deep", include("../sibling").as_bytes());
        symlink("conf/deep", repo.join("top")).unwrap();
        for path in [
            "../top",
            "../../outside/inc",
            "../../sibling",
            "../../repo2/inc",
            "../further",
            "../out",
            "../outdir/inc",
            "../dangling",
            "../dangling/x",
            "../outdir/gone",
            "../../outside/gone",
            "../../repo2/gone",
            "../../gone",
            "..",
        ] {
            config(&include(path));
            pack_refused(&dir, &linked, out);
        }
        // An excludes file is the worktree's or the Git folder's, as before.
        dir.write("repo/ignore", b"x\n");
        config(&format!("[core]\n\texcludesFile = {}\n", repo.join("ignore").display()));
        pack_refused(&dir, &linked, "whose core.excludesFile");
        // A working tree elsewhere, or that cannot be told.
        for said in [
            format!("worktree = {}", dir.0.join("outside").display()),
            "worktree = ../../outside".to_owned(),
            "worktree = ../gone".to_owned(),
            "worktree =".to_owned(),
            "worktree".to_owned(),
            "bare = true".to_owned(),
            "bare".to_owned(),
        ] {
            config(&format!("[core]\n\t{said}\n{}", include("../.gitconfig")));
            pack_refused(&dir, &linked, out);
            // Where Git moves it once worktrees have configs of their own.
            config(&format!("[extensions]\n\tworktreeConfig = true\n{}", include("../.gitconfig")));
            dir.write("repo/.git/config.worktree", format!("[core]\n\t{said}\n").as_bytes());
            pack_refused(&dir, &linked, out);
            std::fs::remove_file(repo.join(".git/config.worktree")).unwrap();
        }
        // From the worktree's own config, even as the common one may.
        for path in ["../../../.gitconfig".to_owned(), repo.join(".gitconfig").display().to_string(), "../../../gone".to_owned()] {
            config(&format!("[extensions]\n\tworktreeConfig = true\n{}", include("../.gitconfig")));
            let own = repo.join(".git/worktrees/linked/config.worktree");
            std::fs::write(&own, "").unwrap();
            pack_sent(&dir, &linked, &["a.txt"]);
            std::fs::write(&own, include(&path)).unwrap();
            pack_refused(&dir, &linked, out);
            std::fs::remove_file(&own).unwrap();
        }
        // The folder a bare repository is in is no working tree of it.
        config("");
        dir.write("bare/outside", harmless);
        for name in [".git", "bare.git"] {
            let (bare, of) = (dir.0.join("bare").join(name), dir.0.join(format!("of-{name}")));
            git_in(&repo, &["clone", "-q", "--bare", ".", &bare.to_string_lossy()]);
            git_in(&bare, &["worktree", "add", "-q", "--detach", &of.to_string_lossy()]);
            pack_sent(&dir, &of, &["a.txt"]);
            git_in(&bare, &["config", "include.path", "../outside"]);
            pack_refused(&dir, &of, out);
        }
    }

    /// The main one's `config.worktree` is asked wherever there is one, though
    /// Git reads it only with `extensions.worktreeConfig` on: one left over that
    /// says the repository is bare, or its working tree elsewhere, closes the
    /// main working tree to what the common config includes, and nothing else.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_asks_a_main_config_worktree_that_git_does_not_read() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main-left");
        let (repo, linked, plain) = repo_with_worktree(&dir);
        let config = |said: &str| std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
        let include = "[include]\n\tpath = ../.gitconfig\n";
        dir.write("repo/.gitconfig", b"[core]\n\teol = lf\n");
        for extension in ["", "[extensions]\n\tworktreeConfig = false\n"] {
            for said in ["bare = true", "worktree = ../../outside"] {
                let left = dir.write("repo/.git/config.worktree", format!("[core]\n\t{said}\n").as_bytes());
                // Git does not read it: to Git the main one is a working tree.
                config(&format!("{extension}{include}"));
                assert_eq!(git_in(&repo, &["rev-parse", "--is-bare-repository", "--show-toplevel"]), format!("false\n{}", repo.display()), "{extension}{said}");
                pack_refused(&dir, &linked, "includes another file that is not in the repository");
                // Only an include of the main one's is refused for it.
                config(extension);
                pack_sent(&dir, &linked, &["a.txt"]);
                // And only for what it says: not for being there.
                config(&format!("{extension}{include}"));
                std::fs::write(&left, "[core]\n\tbare = false\n").unwrap();
                pack_sent(&dir, &linked, &["a.txt"]);
                std::fs::remove_file(&left).unwrap();
                pack_sent(&dir, &linked, &["a.txt"]);
            }
        }
    }

    /// A main `config.worktree` that is a link, even to a harmless file of the
    /// repository's own, or a folder, cannot be asked, and so closes the main
    /// working tree, whether Git reads it or not.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_takes_no_main_config_worktree_that_is_a_link_or_a_folder() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main-kind");
        let (repo, linked, plain) = repo_with_worktree(&dir);
        let config = |said: &str| std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
        let include = "[include]\n\tpath = ../.gitconfig\n";
        let harmless = b"[core]\n\tbare = false\n";
        dir.write("repo/.gitconfig", b"[core]\n\teol = lf\n");
        dir.write("repo/.git/harmless", harmless);
        let at = repo.join(".git/config.worktree");
        for extension in ["", "[extensions]\n\tworktreeConfig = true\n"] {
            for link in [true, false] {
                if link {
                    std::os::unix::fs::symlink("harmless", &at).unwrap();
                } else {
                    std::fs::create_dir(&at).unwrap();
                }
                config(&format!("{extension}{include}"));
                pack_refused(&dir, &linked, "includes another file that is not in the repository");
                config(extension);
                pack_sent(&dir, &linked, &["a.txt"]);
                if link {
                    std::fs::remove_file(&at).unwrap();
                } else {
                    std::fs::remove_dir(&at).unwrap();
                }
            }
            // The same bytes in a file of its own are taken.
            std::fs::write(&at, harmless).unwrap();
            config(&format!("{extension}{include}"));
            pack_sent(&dir, &linked, &["a.txt"]);
            std::fs::remove_file(&at).unwrap();
        }
    }

    /// Where the common config and the main one's `config.worktree` differ on
    /// either setting, the one that says bare or elsewhere holds, whichever of
    /// the two it is in: not the last, as Git has it.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_takes_no_main_one_that_either_of_its_configs_denies() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main-differ");
        let (repo, linked, plain) = repo_with_worktree(&dir);
        dir.write("repo/.gitconfig", b"[core]\n\teol = lf\n");
        dir.write("outside/x", b"x");
        let say = |common: &str, main: &str| {
            let on = "[extensions]\n\tworktreeConfig = true\n[include]\n\tpath = ../.gitconfig\n";
            std::fs::write(repo.join(".git/config"), format!("{plain}[core]\n\t{common}\n{on}")).unwrap();
            dir.write("repo/.git/config.worktree", format!("[core]\n\t{main}\n").as_bytes());
        };
        let here = format!("worktree = {}", repo.display());
        for (fine, denies) in [
            ("bare = false", "bare = true"),
            ("worktree = ..", "worktree = ../../outside"),
            (here.as_str(), "worktree = ../../outside"),
            ("worktree = ..", "bare = true"),
            ("bare = false", "worktree = ../../outside"),
        ] {
            for (common, main) in [(fine, denies), (denies, fine)] {
                say(common, main);
                pack_refused(&dir, &linked, "includes another file that is not in the repository");
            }
            say(fine, fine);
            pack_sent(&dir, &linked, &["a.txt"]);
        }
        // Said in two ways, the same working tree is no difference.
        say("worktree = ..", &here);
        pack_sent(&dir, &linked, &["a.txt"]);
    }

    /// A main working tree is included from by its name as it is, where that
    /// has spaces and what a shell takes for a pattern: not from another that
    /// the pattern would match.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_includes_from_a_main_one_whose_name_is_a_pattern() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main-pattern");
        // `a [x]*?` as a pattern matches `a xyz`, and not itself.
        let named = Scratch(dir.0.join("a [x]*?"));
        let (repo, linked, plain) = repo_with_worktree(&named);
        let config = |said: &str| std::fs::write(repo.join(".git/config"), format!("{plain}{said}")).unwrap();
        for name in ["one", "two"] {
            std::fs::write(linked.join(name), "x").unwrap();
        }
        std::fs::write(linked.join("one.ignore"), "one\n*.ignore\n").unwrap();
        for at in ["a [x]*?/repo/.gitconfig", "a xyz/repo/.gitconfig"] {
            dir.write(at, b"[core]\n\texcludesFile = one.ignore\n");
        }
        for core in [String::new(), "[core]\n\tworktree = ..\n".to_owned(), format!("[core]\n\tworktree = {}\n", repo.display())] {
            for path in ["../.gitconfig".to_owned(), repo.join(".gitconfig").display().to_string()] {
                config(&format!("{core}[include]\n\tpath = {path}\n"));
                assert_eq!(git_keeps(&linked), ["a.txt", "two"], "{core}{path}");
                pack_sent(&dir, &linked, &["a.txt", "two"]);
            }
            for path in ["../../../a xyz/repo/.gitconfig".to_owned(), dir.0.join("a xyz/repo/.gitconfig").display().to_string()] {
                config(&format!("{core}[include]\n\tpath = {path}\n"));
                // Git itself follows it there.
                assert_eq!(git_keeps(&linked), ["a.txt", "two"], "{core}{path}");
                pack_refused(&dir, &linked, "includes another file that is not in the repository");
            }
        }
        // Nor is a working tree that the pattern matches taken for this one.
        config("[core]\n\tworktree = ../../../a xyz/repo\n[include]\n\tpath = ../.gitconfig\n");
        pack_refused(&dir, &linked, "includes another file that is not in the repository");
    }

    /// A main working tree that holds this machine's temporary folder, and so
    /// our own copy of what Git is told, is not included from.
    #[cfg(unix)]
    #[test]
    fn a_pack_of_a_worktree_includes_nothing_from_a_main_one_that_holds_the_temporary_folder() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-main-tmp");
        dir.write("a.txt", b"a");
        dir.write(".gitconfig", b"[core]\n\teol = lf\n");
        git_in(&dir.0, &["init", "-q"]);
        git_in(&dir.0, &["add", "a.txt"]);
        git_in(&dir.0, &["commit", "-q", "-m", "a"]);
        let linked = dir.0.join("linked");
        git_in(&dir.0, &["worktree", "add", "-q", "--detach", &linked.to_string_lossy()]);
        pack_sent(&dir, &linked, &["a.txt"]);
        git_in(&dir.0, &["config", "include.path", "../.gitconfig"]);
        pack_refused(&dir, &linked, "includes another file that is not in the repository");
    }

    /// A config that includes what is not a file of the repository, or that
    /// Git itself would not read, or without end, is refused, saying which on
    /// one line; nothing outside is read.
    #[cfg(unix)]
    #[test]
    fn a_pack_refuses_a_config_that_includes_what_it_may_not_read() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        if !has_git() {
            return;
        }
        let dir = Scratch::new("include-out");
        let repo = dir.0.join("repo");
        let outside = dir.write("outside/inc", b"[core]\n\tautocrlf = true\n");
        dir.write("home/inc", b"[core]\n\tautocrlf = true\n");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        let plain = std::fs::read_to_string(repo.join(".git/config")).unwrap();
        let git = repo.join(".git");
        let fine = dir.write("repo/.git/fine", b"[core]\n\teol = lf\n");
        // Beside `.git`: in it, such a link is refused whatever includes it.
        let links = repo.join("links");
        std::fs::create_dir(&links).unwrap();
        symlink(&outside, links.join("out")).unwrap();
        symlink("out", links.join("out2")).unwrap();
        symlink(dir.0.join("outside"), links.join("outdir")).unwrap();
        symlink("nowhere", links.join("dangling")).unwrap();
        symlink("round", links.join("round")).unwrap();
        dir.write("repo/.git/broken", b"[core\n");
        dir.write("repo/.git/large", format!("#{}\n", "x".repeat(1 << 20)).as_bytes());
        dir.write("repo/.git/condition", b"[includeIf \"gitdir:/\"]\n\tpath = fine\n");
        dir.write("repo/.git/further", b"[include]\n\tpath = ../../outside/inc\n");
        dir.write("repo/.git/itself", b"[include]\n\tpath = itself\n");
        dir.write("repo/.git/a", b"[include]\n\tpath = b\n");
        dir.write("repo/.git/b", b"[include]\n\tpath = a\n");
        for n in 1..=11 {
            dir.write(&format!("repo/.git/chain/{n}"), if n == 11 { String::new() } else { format!("[include]\n\tpath = {}\n", n + 1) }.as_bytes());
        }
        // Each includes the next twice: a few files, read a thousand times.
        for n in 1..=9 {
            dir.write(&format!("repo/.git/bomb/{n}"), if n == 9 { String::new() } else { format!("[include]\n\tpath = {0}\n\tpath = {0}\n", n + 1) }.as_bytes());
        }
        assert!(std::process::Command::new("mkfifo").arg(links.join("pipe")).status().unwrap().success());
        let include = |path: &str| format!("[include]\n\tpath = {path}\n");
        let (out, wrong, many) = ("includes another file that is not in the repository", "without naming it", "includes too many other files");
        let absolute = outside.display().to_string();
        let mut asked: Vec<(String, &str)> = vec![
            (include("../../outside/inc"), out),
            (include(&absolute), out),
            (include("/etc/passwd"), out),
            (include("../links/out"), out),
            (include("../links/out2"), out),
            (include("../links/outdir/inc"), out),
            (include("fine") + &include("further"), out),
            // Whether one outside is there is not said either.
            (include("../../outside/gone"), out),
            (include("../../gone/gone"), out),
            (include("../links/outdir/gone"), out),
            (include("/gone"), out),
            (include("../links/dangling"), out),
            (include("../links/dangling/x"), out),
            (include("../links/round"), out),
            (include("~/inc"), out),
            (include("~/gone"), out),
            (include("~"), out),
            (include("~root/inc"), out),
            (include("%(prefix)/inc"), out),
            (include("objects"), out),
            (include("../links/pipe"), out),
            (include("."), out),
            (include("large"), "cannot be read"),
            (include("broken"), "cannot be read"),
            (include(""), wrong),
            ("[include]\n\tpath\n".to_owned(), wrong),
            (include("\"fine\\n\""), "control character"),
            (include("\"a\\nb\""), "control character"),
            (include("a\u{1}b"), "control character"),
            (include("a\u{1b}[2Jb"), "control character"),
            (include(&"x/".repeat(2100)), "too long"),
            (include("condition"), "on a condition (includeIf)"),
            ("[includeIf \"gitdir:/\"]\n\tpath = gone\n".to_owned(), "on a condition (includeIf)"),
            (include("itself"), many),
            (include("a"), many),
            (include("config"), many),
            (include("chain/1"), many),
            (include("bomb/1"), many),
            (include("fine").repeat(33), many),
            (include("gone").repeat(33), many),
        ];
        // Root reads any file.
        std::fs::copy(&fine, git.join("unread")).unwrap();
        std::fs::set_permissions(git.join("unread"), std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(git.join("unread")).is_err() {
            asked.push((include("unread"), "cannot be read"));
        }
        for (said, why) in asked {
            std::fs::write(git.join("config"), format!("{plain}{said}")).unwrap();
            pack_refused(&dir, &repo, why);
            let (_, _, _, err) = pack_confined("sh", &dir, &repo);
            assert_eq!(err.matches(|c: char| c.is_control()).collect::<Vec<_>>(), ["\n"], "{said}: {err:?}");
            assert!(err.len() < 1000, "{said}: {err}");
        }
        std::fs::remove_dir_all(&links).unwrap();
        std::fs::write(git.join("config"), format!("{plain}{}", include("fine").repeat(32))).unwrap();
        pack_sent(&dir, &repo, &["a.txt"]);
        symlink(&outside, git.join("out")).unwrap();
        std::fs::write(git.join("config"), format!("{plain}{}", include("out"))).unwrap();
        pack_refused(&dir, &repo, "a part of which is a link that leads out of it");
    }

    /// Git says a section's whole name again for each key in it, so a small
    /// config may list as far more than a machine holds: one is refused past
    /// 4 MiB, whether its own, one it includes, or all of them together.
    #[cfg(unix)]
    #[test]
    fn a_pack_refuses_a_config_that_lists_as_far_more_than_it_is() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("config-listed");
        let repo = dir.0.join("repo");
        dir.write("repo/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["config", "extensions.worktreeConfig", "true"]);
        let git = repo.join(".git");
        let plain = std::fs::read_to_string(git.join("config")).unwrap();
        let config = |said: &str| std::fs::write(git.join("config"), format!("{plain}{said}")).unwrap();
        // Each key lists as `a.<name>.k` and the NUL that ends it.
        let keys = |name: usize, keys: usize| format!("[a \"{}\"]\n{}", "x".repeat(name), "k\n".repeat(keys));
        let include = |path: &str| format!("[include]\n\tpath = {path}\n");
        let over = "comes to more than 4 MiB of settings";
        // 48 KiB, which lists as 256 MiB.
        let hostile = keys(32 << 10, 8 << 10);
        config(&hostile);
        pack_refused(&dir, &repo, over);
        dir.write("repo/.git/hostile", hostile.as_bytes());
        dir.write("repo/.git/further", include("hostile").as_bytes());
        for path in ["hostile", "further"] {
            config(&include(path));
            pack_refused(&dir, &repo, over);
        }
        config("");
        std::fs::write(git.join("config.worktree"), &hostile).unwrap();
        pack_refused(&dir, &repo, over);
        std::fs::remove_file(git.join("config.worktree")).unwrap();
        // None of these is over alone: 1 MiB each, the last of them in the
        // worktree's own config.
        dir.write("repo/.git/part", keys((8 << 10) - 5, 128).as_bytes());
        config(&include("part").repeat(3));
        pack_sent(&dir, &repo, &["a.txt"]);
        config(&include("part").repeat(4));
        pack_refused(&dir, &repo, over);
        config(&include("part").repeat(3));
        std::fs::write(git.join("config.worktree"), include("part")).unwrap();
        pack_refused(&dir, &repo, over);
        std::fs::remove_file(git.join("config.worktree")).unwrap();
        // To the byte: the NUL at the end of a listing is not counted.
        config("");
        let listed = git_in(&repo, &["config", "--file", ".git/config", "--null", "--list"]).len();
        let last = |over: usize| format!("{}[b \"{}\"]\nk\n", keys((8 << 10) - 5, 511), "y".repeat((8 << 10) - 4 - listed + over));
        config(&last(0));
        assert_eq!(git_in(&repo, &["config", "--file", ".git/config", "--null", "--list"]).len(), (4 << 20) + 1);
        pack_sent(&dir, &repo, &["a.txt"]);
        for more in 1..=4 {
            config(&last(more));
            pack_refused(&dir, &repo, over);
        }
    }

    /// Another repository's commit is never read through a list of packs that
    /// names one of that repository's (`objects/pack/multi-pack-index`).
    #[cfg(unix)]
    #[test]
    fn a_pack_reads_no_pack_of_another_repository() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("midx");
        let (own, other) = (dir.0.join("own"), dir.0.join("other"));
        for (at, name) in [(&own, "own/a.txt"), (&other, "other/theirs.txt")] {
            dir.write(name, name.as_bytes());
            git_in(at, &["init", "-q"]);
            git_in(at, &["add", "-A"]);
            git_in(at, &["commit", "-q", "-m", "a"]);
        }
        // Its commit, whose tree only the other has.
        let tree = git_in(&other, &["rev-parse", "HEAD^{tree}"]);
        let commit = dir.write("commit", format!("{}\n", git_in(&other, &["cat-file", "commit", "HEAD"])).as_bytes());
        let theirs = git_in(&own, &["hash-object", "-t", "commit", "-w", &commit.to_string_lossy()]);
        std::fs::write(own.join(".git/HEAD"), format!("{theirs}\n")).unwrap();
        pill_git_confine::testing::name_a_pack_of(&own, &other, &tree);
        assert!(git_in(&own, &["ls-tree", "--name-only", "HEAD"]).contains("theirs.txt"), "unconfined, Git reads it");
        let git = pack_sent(&dir, &own, &["a.txt"]);
        assert_eq!((git.tree.as_deref(), git.dirty), (None, true), "{git:?}");
        assert!(!format!("{git:?}").contains("theirs.txt"), "{git:?}");
    }

    /// A repository some part of which is not in it is refused, never packed
    /// as a folder outside Git, which would send what Git ignores.
    #[cfg(unix)]
    #[test]
    fn a_pack_refuses_a_repository_that_leads_out_of_its_folder() {
        use std::os::unix::fs::symlink;
        if !has_git() {
            return;
        }
        let dir = Scratch::new("ledout");
        let other = dir.0.join("other");
        dir.write("other/theirs.txt", b"theirs");
        git_in(&other, &["init", "-q"]);
        git_in(&other, &["add", "-A"]);
        git_in(&other, &["commit", "-q", "-m", "theirs"]);
        let made = |name: &str| {
            let at = dir.0.join(name);
            dir.write(&format!("{name}/a.txt"), b"a");
            dir.write(&format!("{name}/.gitignore"), b"ignored\n");
            dir.write(&format!("{name}/ignored"), b"SECRET");
            git_in(&at, &["init", "-q"]);
            git_in(&at, &["add", "-A"]);
            git_in(&at, &["commit", "-q", "-m", "a"]);
            at
        };
        // Its `.git` is another repository: as a file, and through a link.
        let names_none = "does not name it back";
        dir.write("file/a.txt", b"a");
        dir.write("file/.git", format!("gitdir: {}\n", other.join(".git").display()).as_bytes());
        pack_refused(&dir, &dir.0.join("file"), names_none);
        dir.write("link/a.txt", b"a");
        symlink(other.join(".git"), dir.0.join("link/.git")).unwrap();
        pack_refused(&dir, &dir.0.join("link"), names_none);
        let at = made("filelink");
        std::fs::rename(at.join(".git"), at.join("kept")).unwrap();
        dir.write("names", format!("gitdir: {}\n", at.join("kept").display()).as_bytes());
        symlink(dir.0.join("names"), at.join(".git")).unwrap();
        pack_refused(&dir, &at, "is a link");
        // Its common folder is another's.
        let at = made("common");
        dir.write("common/.git/commondir", format!("{}\n", other.join(".git").display()).as_bytes());
        pack_refused(&dir, &at, names_none);
        std::fs::remove_file(at.join(".git/commondir")).unwrap();
        symlink(dir.0.join("names"), at.join(".git/commondir")).unwrap();
        pack_refused(&dir, &at, "commondir is not its own");
        // A part of it is a link out, by any case of its name, or a pipe.
        let not_its_own = "not a regular file";
        for (n, part) in ["refs/heads/x", "refs/tags/y", "info/exclude", "packed-refs", "OBJECTS", "logs/z"].into_iter().enumerate() {
            let at = made(&format!("part{n}"));
            let part = at.join(".git").join(part);
            std::fs::create_dir_all(part.parent().unwrap()).unwrap();
            let _ = std::fs::remove_file(&part);
            symlink(other.join(".git/HEAD"), &part).unwrap();
            pack_refused(&dir, &at, not_its_own);
        }
        let at = made("objects");
        std::fs::rename(at.join(".git/objects"), at.join(".git/kept")).unwrap();
        symlink(other.join(".git/objects"), at.join(".git/objects")).unwrap();
        pack_refused(&dir, &at, not_its_own);
        let at = made("pipe");
        assert!(std::process::Command::new("mkfifo").arg(at.join(".git/refs/heads/pipe")).status().unwrap().success());
        pack_refused(&dir, &at, not_its_own);
        // A name with a line break never passes for one of its own that is
        // spelled with the character a line break is read as.
        let at = made("break");
        for (name, led) in [("own\u{1}", at.join(".git/HEAD")), ("own\n", other.join(".git/HEAD"))] {
            symlink(led, at.join(".git/refs/heads").join(name)).unwrap();
        }
        pack_refused(&dir, &at, not_its_own);
        // A `..` is taken where the link before it leads, not as text, by
        // which this one never leaves its hooks (not looked through).
        let at = made("dotdot");
        std::fs::create_dir_all(at.join(".git/hooks/refs/heads")).unwrap();
        symlink(other.join(".git/refs"), at.join(".git/hooks/l")).unwrap();
        dir.write("other/.git/refs/heads/own", git_in(&other, &["rev-parse", "HEAD"]).as_bytes());
        symlink("../../hooks/l/../refs/heads/own", at.join(".git/refs/heads/x")).unwrap();
        pack_refused(&dir, &at, not_its_own);
        // A line break at the end of what a link names is part of the name.
        let at = made("lastbreak");
        dir.write("lastbreak/.git/hooks/f", b"");
        symlink(other.join(".git/HEAD"), at.join(".git/hooks/f\n")).unwrap();
        symlink("../../hooks/f\n", at.join(".git/refs/heads/x")).unwrap();
        pack_refused(&dir, &at, not_its_own);
        // Nor at the end of a folder's, which another one beside it is named
        // less: a link into it, an excludes file there, a `.git` leading to it
        // (taken for no repository, its ignored files would be sent), and the
        // folder packed itself.
        let at = made("lastdir");
        dir.write("lastdir/.git\n/secret", b"SECRET");
        symlink("../../../.git\n/secret", at.join(".git/refs/heads/x")).unwrap();
        pack_refused(&dir, &at, not_its_own);
        std::fs::remove_file(at.join(".git/refs/heads/x")).unwrap();
        dir.write("lastdir\n/exc", b"ignored\n");
        git_in(&at, &["config", "core.excludesFile", "../lastdir\n/exc"]);
        pack_refused(&dir, &at, "core.excludesFile");
        let at = made("lastgit");
        std::fs::rename(at.join(".git"), at.join(".gr\n")).unwrap();
        dir.write("lastgit/.git", b"gitdir: .gr\n/");
        pack_refused(&dir, &at, "a line break in its path");
        // (The slash keeps the name's end from being trimmed.)
        let at = made("lastpacked\n").join("");
        dir.write("lastpacked/b.txt", b"b");
        pack_refused(&dir, &at, "a line break in its path");
        // In no repository it is packed, what is named as a secret left out.
        std::fs::remove_dir_all(at.join(".git")).unwrap();
        dir.write("lastpacked\n/.ssh/id", b"SECRET");
        for shell in shells() {
            let (code, names, _, err) = pack_confined(shell, &dir, &at);
            assert_eq!((code, names), (Some(0), [".gitignore", "a.txt", "ignored"].map(str::to_owned).to_vec()), "{shell}: {err}");
        }
        // A folder of it that cannot be listed may hold such a link (root
        // lists any); nor is it whole where `find` says it failed.
        let at = made("unlisted");
        symlink(other.join(".git/HEAD"), at.join(".git/refs/heads/x")).unwrap();
        for mode in [0o311, 0o000] {
            use std::os::unix::fs::PermissionsExt;
            let heads = at.join(".git/refs/heads");
            std::fs::set_permissions(&heads, std::fs::Permissions::from_mode(mode)).unwrap();
            pack_refused(&dir, &at, "or cannot be read");
            std::fs::set_permissions(&heads, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let at = made("findfails");
        let path = std::env::var("PATH").unwrap();
        let bin = dir.0.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let script = format!("#!/bin/sh\nPATH={} find \"$@\"\nexit 1\n", sh_quote(&path));
        // Written by a process of its own, as `packed_by` does.
        let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", &script]).arg(bin.join("find")).status().unwrap();
        assert!(wrote.success());
        for shell in shells() {
            assert_eq!(pack_confined(shell, &dir, &at).0, Some(0), "{shell}");
            let (code, _, out, err) = pack_confined_with(shell, &dir, &at, &[("PATH", &format!("{}:{path}", bin.display()))]);
            assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {err}");
            assert!(err.contains("or cannot be read"), "{shell}: {err}");
        }
        // One that failed as a folder went while it looked (a commit, a branch
        // switched) is looked at again, not refused.
        let went = dir.0.join("went");
        let script = format!("#!/bin/sh\nPATH={}\nfind \"$@\" || exit\ncase \"$*\" in *'[hH][oO][oO][kK]'*) [ -s {went} ] || {{ echo x >> {went}; exit 1; }};; esac\n", sh_quote(&path), went = sh_quote(&went.to_string_lossy()));
        let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", &script]).arg(bin.join("find")).status().unwrap();
        assert!(wrote.success());
        for shell in shells() {
            let _ = std::fs::remove_file(&went);
            let (code, names, _, err) = pack_confined_with(shell, &dir, &at, &[("PATH", &format!("{}:{path}", bin.display()))]);
            assert_eq!((code, names), (Some(0), [".gitignore", "a.txt"].map(str::to_owned).to_vec()), "{shell}: {err}");
            assert!(went.exists(), "{shell}: it never failed");
        }
        // Git reads a name in its files as ending at a NUL, and one with a
        // carriage return whole: neither has it taken for no repository, whose
        // ignored files would be sent.
        for (name, rest) in [("nul", "\0/garbage\n"), ("nullast", "\0"), ("nulbreak", "\n\0")] {
            let at = made(name);
            std::fs::rename(at.join(".git"), at.join("kept")).unwrap();
            std::fs::write(at.join(".git"), format!("gitdir: {}{rest}", at.join("kept").display())).unwrap();
            pack_refused(&dir, &at, "not a file Git writes");
        }
        let at = made("return");
        std::fs::rename(at.join(".git"), at.join("ke\rpt")).unwrap();
        std::fs::write(at.join(".git"), "gitdir: ke\rpt\r\n").unwrap();
        std::fs::write(at.join("ke\rpt/info/exclude"), "ke*\n").unwrap();
        pack_sent(&dir, &at, &[".gitignore", "a.txt"]);
        let at = made("nulcommon");
        std::fs::write(at.join(".git/commondir"), ".\0/garbage\n").unwrap();
        pack_refused(&dir, &at, "commondir is not its own");
        // It borrows another folder's objects, or its own, whose borrowed ones
        // Git would go on to; a NUL hides no part of the name.
        let at = made("borrows");
        let theirs = other.join(".git/objects");
        for said in [format!("{}\n", theirs.display()), format!("# a note\n{}", theirs.display()), format!("{}\0/../../../borrows/.git/objects\n", theirs.display()), "../../../other/.git/objects\n".to_owned(), "../objects\n".to_owned(), "../x".to_owned(), "\r\n".to_owned(), "# a note\0\n../x\n".to_owned()] {
            std::fs::write(at.join(".git/objects/info/alternates"), said).unwrap();
            pack_refused(&dir, &at, "borrows objects from another folder");
        }
        // It says its working tree is another folder.
        let at = made("elsewhere");
        git_in(&at, &["config", "core.worktree", &other.to_string_lossy()]);
        pack_refused(&dir, &at, "its working tree is elsewhere");
        // Its worktree's own config is over it, as Git reads them.
        git_in(&at, &["config", "core.worktree", &at.to_string_lossy()]);
        git_in(&at, &["config", "extensions.worktreeConfig", "true"]);
        pack_sent(&dir, &at, &[".gitignore", "a.txt"]);
        dir.write("elsewhere/.git/config.worktree", format!("[core]\n\tworktree = {}\n", other.display()).as_bytes());
        pack_refused(&dir, &at, "its working tree is elsewhere");
        // Set to nothing, or to what is no yes or no, is not left out: Git
        // reads neither repository.
        for (said, why) in [
            ("[core]\n\tworktree =\n", "its working tree is elsewhere"),
            ("[core]\n\tworktree\n", "its working tree is elsewhere"),
            ("[core]\n\tbare = maybe\n", "whose config cannot be read"),
        ] {
            dir.write("elsewhere/.git/config.worktree", said.as_bytes());
            pack_refused(&dir, &at, why);
        }
        for (n, (said, why)) in [
            ("[core]\n\tworktree =\n", "its working tree is elsewhere"),
            ("[core]\n\tworktree\n", "its working tree is elsewhere"),
            ("[core]\n\tbare = maybe\n", "whose config cannot be read"),
            ("[extensions]\n\tworktreeConfig = maybe\n", "whose config cannot be read"),
        ]
        .into_iter()
        .enumerate()
        {
            let at = made(&format!("nothing{n}"));
            let config = std::fs::read_to_string(at.join(".git/config")).unwrap();
            std::fs::write(at.join(".git/config"), format!("{config}{said}")).unwrap();
            pack_refused(&dir, &at, why);
        }
        // Its config is a link, or none Git can parse.
        let at = made("config");
        std::fs::write(at.join(".git/config"), "[core\n").unwrap();
        pack_refused(&dir, &at, "whose config cannot be read");
        // This machine's temporary folder is in it: its config would be
        // whoever writes the folder's to change.
        git_in(&dir.0, &["init", "-q"]);
        dir.write("plain/a.txt", b"a");
        pack_refused(&dir, &dir.0.join("plain"), "holds this machine's temporary folder");
    }

    /// What Git itself makes is packed as before: a linked worktree (of a
    /// bare repository too), a submodule, a `HEAD` that is a link to its
    /// branch, a file of borrowed objects that names none; and how its files
    /// are read is carried over from its config.
    #[cfg(unix)]
    #[test]
    fn a_pack_sends_the_checkouts_git_makes() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("checkouts");
        let main = dir.0.join("main");
        dir.write("main/a.txt", b"a\n");
        dir.write("main/.gitignore", b"ignored\n");
        git_in(&main, &["init", "-q"]);
        git_in(&main, &["add", "-A"]);
        git_in(&main, &["commit", "-q", "-m", "a"]);
        let head = git_in(&main, &["rev-parse", "HEAD"]);
        let kept = [".gitignore", "a.txt"];
        let clean = |git: PackGit, what: &str| {
            assert_eq!((git.head.as_deref(), git.dirty), (Some(head.as_str()), false), "{what}: {:?}", git.dirty_paths);
        };

        let linked = dir.0.join("trees/linked");
        git_in(&main, &["worktree", "add", "-q", "--detach", &linked.to_string_lossy()]);
        dir.write("trees/linked/ignored", b"SECRET");
        clean(pack_sent(&dir, &linked, &kept), "a linked worktree");
        // Noted beside it as it was made: only that repository's.
        dir.write("trees/.linked.git-common", format!("{}\n", main.join(".git").display()).as_bytes());
        clean(pack_sent(&dir, &linked, &kept), "a worktree with its repository noted");
        dir.write("trees/.linked.git-common", format!("{}\n", dir.0.display()).as_bytes());
        pack_refused(&dir, &linked, "does not name it back");
        // A copy of its `.git` file elsewhere is no worktree of it.
        dir.write("copied/a.txt", b"a\n");
        std::fs::copy(linked.join(".git"), dir.0.join("copied/.git")).unwrap();
        pack_refused(&dir, &dir.0.join("copied"), "does not name it back");

        let bare = dir.0.join("bare.git");
        git_in(&dir.0, &["clone", "-q", "--bare", &main.to_string_lossy(), &bare.to_string_lossy()]);
        let of_bare = dir.0.join("trees/of-bare");
        git_in(&bare, &["worktree", "add", "-q", "--detach", &of_bare.to_string_lossy()]);
        clean(pack_sent(&dir, &of_bare, &kept), "a bare repository's worktree");

        let outer = dir.0.join("outer");
        dir.write("outer/o.txt", b"o\n");
        git_in(&outer, &["init", "-q"]);
        git_in(&outer, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &main.to_string_lossy(), "sub"]);
        clean(pack_sent(&dir, &outer.join("sub"), &kept), "a submodule");
        // Its sparse checkout has Git move where its working tree is to its
        // worktree's own config.
        git_in(&outer.join("sub"), &["sparse-checkout", "set", "--no-cone", "/*", "!/a.txt"]);
        assert!(git_in(&outer.join("sub"), &["config", "--worktree", "--list"]).contains("core.worktree="), "Git did not move it");
        clean(pack_sent(&dir, &outer.join("sub"), &[".gitignore"]), "a submodule with a sparse checkout");

        std::fs::remove_file(main.join(".git/HEAD")).unwrap();
        let branch = names_in(&main.join(".git/refs/heads")).remove(0);
        std::os::unix::fs::symlink(format!("refs/heads/{branch}"), main.join(".git/HEAD")).unwrap();
        dir.write("main/.git/objects/info/alternates", b"# none\n\n");
        clean(pack_sent(&dir, &main, &kept), "a HEAD that is a link");

        // A value of several lines is one value, whatever they look like.
        git_in(&main, &["config", "a.note", "x\nextensions.objectformat=sha256"]);
        clean(pack_sent(&dir, &main, &kept), "a value of several lines");

        // Line endings as its own config has them: clean, not changed.
        let crlf = dir.0.join("crlf");
        dir.write("crlf/a.txt", b"a\r\n");
        git_in(&crlf, &["init", "-q", "--object-format=sha256"]);
        git_in(&crlf, &["config", "core.autocrlf", "true"]);
        git_in(&crlf, &["add", "-A"]);
        git_in(&crlf, &["commit", "-q", "-m", "a"]);
        // Read anew, not trusted by its time.
        std::fs::File::options().write(true).open(crlf.join("a.txt")).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        let git = pack_sent(&dir, &crlf, &["a.txt"]);
        assert_eq!((git.head.map(|h| h.len()), git.dirty), (Some(64), false), "{:?}", git.dirty_paths);
    }

    /// A scratch folder of a test's own, by its real path, removed once
    /// dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
            let dir = std::env::temp_dir().join(format!("pill-pack-{name}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir.canonicalize().unwrap())
        }

        /// Writes `bytes` at `rel` inside it, making the folders on the way.
        fn write(&self, rel: &str, bytes: &[u8]) -> std::path::PathBuf {
            let at = self.0.join(rel);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, bytes).unwrap();
            at
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs a pack's line with `sh` from `at`, `home` its home folder, as a
    /// node whose data is `node` runs it ([`run_pack_on`]): its exit code,
    /// what it printed and what it said on stderr.
    fn run_pack(line: &str, at: &std::path::Path, home: &std::path::Path, node: &std::path::Path) -> (Option<i32>, String, String) {
        run_pack_on("sh", line, at, home, node)
    }

    /// As [`run_pack`], with `shell`: the node whose data is `node` gives
    /// the thread its own folder in its state and its own folder for
    /// archives, as `pill-node` does (`state_env`).
    fn run_pack_on(shell: &str, line: &str, at: &std::path::Path, home: &std::path::Path, node: &std::path::Path) -> (Option<i32>, String, String) {
        let (state, packs) = node_folders(node);
        run_pack_with(shell, line, at, home, Some(&state), Some(&packs))
    }

    /// The thread's own folder in the state of the node whose data is
    /// `node`, and its own folder for archives there.
    fn node_folders(node: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
        (node.join("threads").join(SELF), node.join(SANDBOX_PACKS_DIR).join(SELF))
    }

    /// As [`run_pack`], with `shell`, and the node naming `state` as the
    /// thread's own folder in its state, or none.
    #[cfg(unix)] // only the tests that make links use it
    fn run_pack_in(shell: &str, line: &str, at: &std::path::Path, home: &std::path::Path, state: Option<&std::path::Path>) -> (Option<i32>, String, String) {
        run_pack_with(shell, line, at, home, state, None)
    }

    /// As [`run_pack_in`], the node naming `packs` as the thread's own
    /// folder for archives, or none.
    fn run_pack_with(shell: &str, line: &str, at: &std::path::Path, home: &std::path::Path, state: Option<&std::path::Path>, packs: Option<&std::path::Path>) -> (Option<i32>, String, String) {
        let out = pack_command(shell, line, at, home, state, packs).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// The command [`run_pack_with`] runs: never with a folder the process
    /// running the tests was given by its own node.
    fn pack_command(shell: &str, line: &str, at: &std::path::Path, home: &std::path::Path, state: Option<&std::path::Path>, packs: Option<&std::path::Path>) -> std::process::Command {
        let mut sh = std::process::Command::new(shell);
        sh.arg("-c").arg(line).current_dir(at).env("HOME", home).env_remove(THREAD_STATE_VAR).env_remove(SANDBOX_PACKS_VAR).env_remove(SANDBOX_PACKER_VAR);
        if let Some(state) = state {
            sh.env(THREAD_STATE_VAR, state);
        }
        if let Some(packs) = packs {
            sh.env(SANDBOX_PACKS_VAR, packs);
        }
        sh
    }

    /// The names in a folder, sorted; none when it is not there.
    fn names_in(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    /// A thread working in its own folder in the node's state, a Git
    /// repository: the archive is written in its own folder for archives,
    /// outside the folder packed and its working tree, so a `git add -A`
    /// there never takes it up; the hub's clean-up removes it there. A
    /// folder for archives named for another thread than the node's state
    /// (one the process was given by a node of its own) is never written
    /// to: `.pill` in the thread's folder in the node's state is, as by a
    /// node from before. With no folder in the node's state (a node older
    /// still), the pack is refused, saying so, and nothing is written in
    /// the folder it runs in, whatever folder for archives is named; the
    /// clean-up there removes nothing and ends well.
    #[test]
    fn a_packs_archive_never_lands_in_the_folder_it_packs() {
        let dir = Scratch::new("outside");
        let (home, data) = (dir.0.join("home"), dir.0.join("node"));
        let state = data.join("threads").join(SELF);
        let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
        std::fs::create_dir_all(&home).unwrap();
        dir.write(&format!("node/threads/{SELF}/src/lib.rs"), b"pub fn a() {}");
        let git = std::process::Command::new("git").args(["init", "-q"]).current_dir(&state).status().is_ok_and(|s| s.success());
        for shell in shells() {
            let (code, out, err) = run_pack_with(shell, &pack_line(None, SELF, "sandbox-job_OUT.tgz"), &state, &home, Some(&state), Some(&packs));
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(std::path::Path::new(&archive), packs.join("sandbox-job_OUT.tgz"), "{shell}");
            assert!(!std::path::Path::new(&archive).starts_with(&state), "{shell}: {archive}");
            assert_eq!(names_in(&packs), ["sandbox-job_OUT.tgz"], "{shell}: only the archive is left, never its list");
            assert!(!state.join(".pill").exists(), "{shell}: nothing is written in the folder packed");
            if git {
                let status = std::process::Command::new("git").args(["status", "--porcelain", "--untracked-files=all"]).current_dir(&state).output().unwrap();
                let status = String::from_utf8_lossy(&status.stdout);
                assert!(!status.contains("sandbox-"), "{shell}: the working tree holds no archive: {status}");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&packs).unwrap().permissions().mode() & 0o077, 0, "{shell}: the folder for archives is its user's alone");
            }
            let (code, _, err) = run_pack_with(shell, &pack_clean_line("sandbox-job_OUT.tgz"), &state, &home, Some(&state), Some(&packs));
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert!(names_in(&packs).is_empty(), "{shell}: the clean-up removes it there");
            let _ = std::fs::remove_dir_all(data.join(SANDBOX_PACKS_DIR));

            // A folder for archives of another thread: never written to.
            let other = data.join(SANDBOX_PACKS_DIR).join("thr_01JD0000000000000000000009");
            let (code, out, err) = run_pack_with(shell, &pack_line(None, SELF, "sandbox-job_OLD.tgz"), &state, &home, Some(&state), Some(&other));
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(std::path::Path::new(&archive), state.join(".pill/sandbox-job_OLD.tgz"), "{shell}");
            assert_eq!(listed(&archive), ["src/lib.rs"], "{shell}: the archive, and its list, beside the folder packed are never packed into it");
            assert!(!other.exists(), "{shell}");
            let (code, _, _) = run_pack_with(shell, &pack_clean_line("sandbox-job_OLD.tgz"), &state, &home, Some(&state), Some(&other));
            assert_eq!((code, names_in(&state.join(".pill"))), (Some(0), Vec::<String>::new()), "{shell}");
            let _ = std::fs::remove_dir_all(state.join(".pill"));

            // No folder in the node's state: refused, never written where it runs.
            let work = dir.0.join("work");
            std::fs::create_dir_all(&work).unwrap();
            for folder in [None, Some(state.join("src"))] {
                let line = pack_line(folder.as_deref().map(|f| f.to_string_lossy()).as_deref(), SELF, "sandbox-job_CWD.tgz");
                let (code, out, err) = run_pack_with(shell, &line, &work, &home, None, Some(&packs));
                assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {folder:?}: {out} {err}");
                assert_eq!(err.trim(), PACK_NO_STATE_SAID, "{shell}");
                assert!(names_in(&work).is_empty(), "{shell}: nothing is written in the folder it runs in: {:?}", names_in(&work));
                assert!(!packs.exists(), "{shell}");
            }
            // A pulled archive's pieces and its unpack stage beside the packs
            // too: refused alike, writing nothing where it runs.
            for line in [pull_piece_line("sandbox-job_CWD.pull.tgz", 0, "eA=="), pull_unpack_line(None, None, SELF, "sandbox-job_CWD.pull.tgz", 1, 1, "ab", &[])] {
                let (code, out, err) = run_pack_with(shell, &line, &work, &home, None, Some(&packs));
                assert_eq!(code, Some(PACK_REFUSED), "{shell}: {out} {err}");
                assert_eq!(err.trim(), PULL_NO_STATE_SAID, "{shell}: a pull says it cannot bring files back, never that it packs");
                assert!(names_in(&work).is_empty() && !packs.exists(), "{shell}: {:?}", names_in(&work));
            }
            std::fs::create_dir_all(work.join(".pill")).unwrap();
            std::fs::write(work.join(".pill/sandbox-job_CWD.pull.tgz.0.part"), "x").unwrap();
            let (code, _, err) = run_pack_with(shell, &pull_clean_line("sandbox-job_CWD.pull.tgz"), &work, &home, None, None);
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert_eq!(names_in(&work.join(".pill")), ["sandbox-job_CWD.pull.tgz.0.part"], "{shell}: the pull's clean-up removes nothing where it runs");
            std::fs::remove_dir_all(work.join(".pill")).unwrap();
            // Where the old fallback wrote, and its clean-up removed.
            std::fs::create_dir_all(work.join(".pill")).unwrap();
            std::fs::write(work.join(".pill/sandbox-job_CWD.tgz"), "x").unwrap();
            let (code, _, err) = run_pack_with(shell, &pack_clean_line("sandbox-job_CWD.tgz"), &work, &home, None, None);
            assert_eq!(code, Some(0), "{shell}: {err}");
            assert_eq!(names_in(&work.join(".pill")), ["sandbox-job_CWD.tgz"], "{shell}: the clean-up removes nothing where it runs");
            std::fs::remove_dir_all(work.join(".pill")).unwrap();
        }
    }

    /// A pack stopped as it writes (the node ends a job's whole group with
    /// SIGTERM: its time ran out, or it was stopped) removes its archive and
    /// the list it was made from as it exits, never leaving it for a sweep;
    /// so does one whose `tar` fails. A `tar` stand-in on the `PATH` writes
    /// a little and waits.
    #[test]
    fn a_pack_stopped_or_failed_leaves_no_archive() {
        let dir = Scratch::new("stopped");
        let (home, data, bin) = (dir.0.join("home"), dir.0.join("node"), dir.0.join("bin"));
        let state = data.join("threads").join(SELF);
        let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
        std::fs::create_dir_all(&home).unwrap();
        dir.write(&format!("node/threads/{SELF}/a.txt"), b"x");
        #[cfg_attr(not(unix), allow(unused_variables))] // made runnable on Unix only
        let tar = dir.write("bin/tar", b"#!/bin/sh\ncase \"$*\" in *-czf*) ;; *) exit 1;; esac\nprintf partial\nif [ -n \"$FAIL\" ]; then exit 2; fi\nexec sleep 30\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tar, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let archive = packs.join("sandbox-job_STOP.tgz");
        for shell in shells() {
            let mut sh = pack_command(shell, &pack_line(None, SELF, "sandbox-job_STOP.tgz"), &state, &home, Some(&state), Some(&packs));
            sh.env("PATH", &path).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut sh, 0);
            let child = sh.spawn().unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !archive.exists() {
                assert!(std::time::Instant::now() < until, "{shell}: the pack never began its archive");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            // As the node stops a job: its whole group, SIGTERM.
            let killed = std::process::Command::new("sh").arg("-c").arg(format!("kill -TERM -{}", child.id())).status().unwrap();
            assert!(killed.success(), "{shell}");
            let out = child.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(PACK_SIGNALLED_TERM), "{shell}: a pack its node stopped exits as its trap says, which the hub reads as stopped");
            assert_eq!(pack_said(&String::from_utf8_lossy(&out.stdout)), None, "{shell}");
            assert!(names_in(&packs).is_empty(), "{shell}: a stopped pack left {:?}", names_in(&packs));

            // A `tar` that fails: nothing left either.
            let (code, out, err) = {
                let out = pack_command(shell, &pack_line(None, SELF, "sandbox-job_STOP.tgz"), &state, &home, Some(&state), Some(&packs)).env("PATH", &path).env("FAIL", "1").output().unwrap();
                (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
            };
            assert_eq!((code, pack_said(&out)), (Some(1), None), "{shell}: {err}");
            assert!(names_in(&packs).is_empty(), "{shell}: a failed pack left {:?}", names_in(&packs));
        }
        // A pack that said where its archive is leaves it, for the hub to read.
        let (code, out, err) = run_pack_with("sh", &pack_line(None, SELF, "sandbox-job_KEEP.tgz"), &state, &home, Some(&state), Some(&packs));
        let (_, _, kept) = pack_said(&out).unwrap_or_else(|| panic!("{code:?} {err}"));
        assert_eq!(names_in(&packs), ["sandbox-job_KEEP.tgz"]);
        assert_eq!(listed(&kept), ["a.txt"]);
        // Archives left behind longer than a pack and its pull take are
        // removed by the next pack of the thread; none sooner.
        let line = pack_line(None, SELF, "a.tgz");
        assert!(line.contains(&format!("-mmin +{PACK_STALE_MINUTES} ")) && !line.contains("-mmin +720"), "{line}");
        assert!(line.contains("trap 'exit 143\n)' TERM 2>/dev/null || trap 'exit 143' TERM; ") && line.contains("[ \"$k\" = 1 ] || rm -f \"$a\"' EXIT"), "{line}");
    }

    /// A signal that waits as the shell comes to a `$(...)` ends a pack, and
    /// an unpack, as any other does: its own exit code, nothing said, nothing
    /// left. Bash 5.2, as `sh` too, lost it where the trap was one line, and
    /// zsh as `sh` refuses the trap that is not ([`signal_traps`]).
    #[cfg(unix)]
    #[test]
    fn a_signal_that_waits_as_a_substitution_is_read_still_ends_a_pack_and_an_unpack() {
        let pull = Pulling::new("signal-waits");
        pull.dir.write("src/a.txt", b"a");
        let mut under: Vec<String> = shells().into_iter().map(str::to_string).collect();
        // Bash and zsh each as `sh` too, where they are here.
        for shell in ["bash", "zsh"] {
            let at = std::process::Command::new("sh").args(["-c", &format!("command -v {shell}")]).output().unwrap();
            if at.status.success() {
                let as_sh = pull.dir.0.join(format!("as-{shell}/sh"));
                std::fs::create_dir_all(as_sh.parent().unwrap()).unwrap();
                std::os::unix::fs::symlink(String::from_utf8_lossy(&at.stdout).trim(), &as_sh).unwrap();
                under.push(as_sh.to_str().unwrap().to_string());
            }
        }
        for shell in &under {
            for (signal, code) in [("HUP", PACK_SIGNALLED_HUP), ("INT", PACK_SIGNALLED_INT), ("TERM", PACK_SIGNALLED_TERM)] {
                let (size, sha) = pull.archive("src", 2);
                for (what, line) in [("pack", pack_line(None, SELF, "sandbox-job_S.tgz")), ("unpack", pull_unpack_line(None, None, SELF, "sandbox-job_P.pull.tgz", 2, size, &sha, &[]))] {
                    // Sent from one `$(...)` of a word, so that it waits as
                    // the shell comes to the next. Bash heeds an INT only
                    // while it reads what the first says, hence the sleep.
                    let traps = signal_traps();
                    assert_eq!(line.matches(&traps).count(), 1, "{what}: {line}");
                    let line = line.replace(&traps, &format!("{traps}mkdir -p \"$o\"; : > \"$a\"; : \"$(kill -{signal} $$; sleep 0.3)$(echo x)\"; echo 'went on'; exit 0; "));
                    let mut sh = pack_command(shell, &line, &pull.state, &pull.home, Some(&pull.state), Some(&pull.packs));
                    // A shell never traps a signal ignored as it started, as
                    // INT is in the background and HUP under `nohup`.
                    // SAFETY: `signal` is async-signal-safe.
                    unsafe {
                        std::os::unix::process::CommandExt::pre_exec(&mut sh, || {
                            for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                                libc::signal(signal, libc::SIG_DFL);
                            }
                            Ok(())
                        });
                    }
                    let out = sh.output().unwrap();
                    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                    assert_eq!((out.status.code(), said.as_str()), (Some(code), ""), "{shell}: {what}: {signal}");
                    let left: Vec<String> = names_in(&pull.packs).into_iter().filter(|name| what == "unpack" || !name.ends_with(".part")).collect();
                    assert!(left.is_empty(), "{shell}: {what}: {signal}: left {left:?}");
                }
            }
        }
    }

    /// The shells here a pack may run under: `sh` (bash on macOS), and
    /// `bash` and `dash` where they are. Bash's own `pwd -P` is the one that
    /// keeps a path through a link to `/` as `//…`.
    fn shells() -> Vec<&'static str> {
        let here: Vec<&str> = ["sh", "bash", "dash"].into_iter().filter(|shell| std::process::Command::new(shell).args(["-c", "exit 0"]).status().is_ok_and(|s| s.success())).collect();
        if cfg!(target_os = "linux") {
            assert!(here.contains(&"bash"), "bash is what these packs are checked under");
        }
        here
    }

    /// The files an archive holds, by name, sorted.
    fn listed(archive: &str) -> Vec<String> {
        let out = std::process::Command::new("tar").args(["-tzf", archive]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim_start_matches("./").to_owned()).filter(|l| !l.is_empty() && !l.ends_with('/')).collect();
        names.sort();
        names
    }

    /// R3, P2-1: a whole volume is refused by its real path, also reached
    /// through the data volume's other names, as `cd` and the kernel's real
    /// path ([`real_path_fn`]) see them: here on a scratch machine whose
    /// startup disk under `Volumes` is a link to the machine itself, and
    /// whose data volume's `Volumes` is a link to the machine's. A folder
    /// inside a volume is sent as any.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_whole_volume_is_never_packed_however_it_is_reached() {
        let machine = Scratch::new("volumes");
        for dir in ["Volumes/External/pill", "System/Volumes/Data/srv/app", "System/Volumes/VM", "srv/work/app"] {
            std::fs::create_dir_all(machine.0.join(dir)).unwrap();
        }
        std::os::unix::fs::symlink(&machine.0, machine.0.join("Volumes/Macintosh HD")).unwrap();
        std::os::unix::fs::symlink(machine.0.join("Volumes"), machine.0.join("System/Volumes/Data/Volumes")).unwrap();
        let case = volume_root_case(&format!("exit {PACK_REFUSED}"));
        for (spelled, refused) in [
            ("Volumes/External", true),
            ("System/Volumes/Data", true),
            ("System/Volumes/VM", true),
            ("System/Volumes/Data/Volumes/External", true),
            ("Volumes/Macintosh HD/Volumes/External", true),
            ("Volumes/Macintosh HD/System/Volumes/Data", true),
            ("Volumes/Macintosh HD/System/Volumes/VM", true),
            ("Volumes/Macintosh HD/System/Volumes/Data/Volumes/External", true),
            ("Volumes/External/pill", false),
            ("System/Volumes/Data/Volumes/External/pill", false),
            ("Volumes/Macintosh HD/Volumes/External/pill", false),
            ("Volumes/Macintosh HD/System/Volumes/Data/srv/app", false),
            ("Volumes/Macintosh HD/srv/work/app", false),
            ("srv/work/app", false),
        ] {
            let at = machine.0.join(spelled);
            // As the pack does: `cd`, the real path, lowered; read from the
            // scratch machine's root (`$M`).
            let line = format!("cd {} || exit 3; {}p=$(rp) || exit 3; l=$(printf '%s' \"${{p#\"$M\"}}\" | tr 'A-Z' 'a-z'); {case}exit 0", sh_quote(&at.to_string_lossy()), real_path_fn());
            for shell in shells() {
                let out = std::process::Command::new(shell).arg("-c").arg(&line).env("M", &machine.0).output().unwrap();
                assert_eq!(out.status.code(), Some(if refused { PACK_REFUSED } else { 0 }), "{shell}: {spelled}: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
        // On a Mac, the real ones.
        if cfg!(target_os = "macos") {
            let (home, thread, node) = (Scratch::new("volumes-home"), Scratch::new("volumes-thread"), Scratch::new("volumes-node"));
            for real in ["/System/Volumes/Data", "/System/Volumes/VM", "/System/Volumes", "/System/Volumes/Data/Volumes"] {
                for shell in shells() {
                    let (code, out, err) = run_pack_on(shell, &pack_line(Some(real), SELF, "a.tgz"), &thread.0, &home.0, &node.0);
                    assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {real}: {err}");
                }
            }
        }
        let line = pack_line(Some("/srv/app"), SELF, "a.tgz");
        assert!(line.contains(VOLUME_SAID), "{line}");
        // It runs before anything is listed or written.
        assert!(line.find(VOLUME_SAID).unwrap() < line.find("mkdir -p \"$o\"").unwrap());
    }

    /// P1-1: a shell's own `pwd -P` (bash's) keeps a path through a link to
    /// `/` as `//…`, which no refusal is spelled for; the pack takes the
    /// kernel's real path, of the folder, the home and the node's data
    /// alike. So the home, Pill's own state under it and the node's data
    /// are refused however they are reached, under every shell here; a
    /// folder reached the same way is still packed.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_home_or_pills_state_through_a_link_to_the_root_is_never_packed() {
        let dir = Scratch::new("root-link");
        let (thread, home, data) = (dir.0.join("thread"), dir.0.join("home"), dir.0.join("srv/pill-node"));
        let state = data.join("threads").join(SELF);
        for at in [&thread, &state.join("tree"), &data.join("keys")] {
            std::fs::create_dir_all(at).unwrap();
        }
        dir.write("home/.pill/hub/db.sqlite", b"x");
        dir.write("home/work/notes.md", b"x");
        dir.write("work/a.txt", b"x");
        std::os::unix::fs::symlink("/", dir.0.join("root")).unwrap();
        let via_root = |p: &std::path::Path| dir.0.join("root").join(p.strip_prefix("/").unwrap());
        let whole = "is a whole machine, home or system folder, or holds the home folder";
        let own_state = "holds pill's own state";
        // A node of its own elsewhere, outside every folder packed here, for
        // the folders it is not named for: its data never inside `dir`, so
        // a folder holding the home is refused for the home, not the data.
        let other = Scratch::new("root-link-node");
        let (elsewhere, _) = node_folders(&other.0);
        for shell in shells() {
            for (folder, state, said) in [
                (via_root(&home), elsewhere.clone(), whole),
                (via_root(&home.join(".pill")), elsewhere.clone(), own_state),
                (via_root(&home.join(".pill/hub")), elsewhere.clone(), own_state),
                (via_root(&data), state.clone(), own_state),
                (via_root(&data.join("keys")), state.clone(), own_state),
                // The node's data named through the link, the folder by its own name.
                (data.join("keys"), via_root(&state), own_state),
            ] {
                let (code, out, err) = run_pack_in(shell, &pack_line(Some(&folder.to_string_lossy()), SELF, "sandbox-test.tgz"), &thread, &home, Some(&state));
                assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {} was packed: {err}", folder.display());
                assert!(err.contains(said), "{shell}: {}: {err}", folder.display());
            }
            // The home named through the link: a folder that holds it is still refused.
            let (code, _, err) = run_pack_in(shell, &pack_line(Some(&dir.0.to_string_lossy()), SELF, "sandbox-test.tgz"), &thread, &via_root(&home), Some(&elsewhere));
            assert_eq!(code, Some(PACK_REFUSED), "{shell}: {err}");
            assert!(err.contains(whole), "{shell}: refused for the home it holds: {err}");
            // A folder reached the same way is packed as any.
            let (code, out, err) = run_pack_in(shell, &pack_line(Some(&via_root(&dir.0.join("work")).to_string_lossy()), SELF, "sandbox-test.tgz"), &thread, &home, Some(&elsewhere));
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(listed(&archive), ["a.txt"], "{shell}");
            std::fs::remove_file(&archive).unwrap();
        }
    }

    /// The names in `/var/tmp` integrations' temporary files are in, of a user
    /// there is none of here.
    #[cfg(unix)]
    fn temporary_names() -> [std::path::PathBuf; 2] {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let uid = 3_000_000_000 + u64::from(std::process::id()) * 100 + u64::from(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        [format!("/var/tmp/pill-{uid}"), format!("/var/tmp/pill-{uid}-3")].map(std::path::PathBuf::from)
    }

    /// L7-A Review 2 P2-2: the folders integrations' temporary files are in
    /// (a browser's cookies) are Pill's own state as `~/.pill` is: never
    /// packed, themselves, a folder in them or the one they are in, by any
    /// name. A folder merely named like one is packed as any.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn an_integrations_temporary_files_are_never_packed() {
        struct Made(Vec<std::path::PathBuf>);
        impl Drop for Made {
            fn drop(&mut self) {
                for at in &self.0 {
                    let _ = std::fs::remove_dir_all(at);
                }
            }
        }
        let dir = Scratch::new("temporary");
        let names = temporary_names();
        let alike = std::path::PathBuf::from(format!("{}-notes", names[0].display()));
        let made = Made(names.iter().cloned().chain([alike.clone()]).collect());
        for at in &made.0 {
            std::fs::create_dir_all(at.join("0123456789abcdef/t")).unwrap();
            std::fs::write(at.join("0123456789abcdef/t/Cookies"), b"session=1").unwrap();
        }
        std::os::unix::fs::symlink(&names[0], dir.0.join("link")).unwrap();
        let mut refused = vec![dir.0.join("link"), dir.0.join("link/0123456789abcdef/t"), "/var/tmp".into()];
        for name in &names {
            refused.extend([name.clone(), name.join("0123456789abcdef/t"), std::fs::canonicalize(name).unwrap()]);
        }
        for folder in refused {
            pack_refused(&dir, &folder, "holds pill's own state");
        }
        for shell in shells() {
            let (code, sent, _, err) = pack_confined(shell, &dir, &alike.join("0123456789abcdef/t"));
            assert_eq!((code, sent), (Some(0), vec!["Cookies".to_owned()]), "{shell}: {err}");
        }
    }

    /// R3: secrets are matched against each name with the folder's own path
    /// before it, so a secret named in several parts whose start is the
    /// folder sent (`auth.json` in `~/.codex`) is left out, whatever its
    /// case; the rest of the folder is sent.
    #[test]
    fn a_secret_whose_name_starts_with_the_folder_sent_is_left_out() {
        let dir = Scratch::new("secrets");
        let (thread, home) = (dir.0.join("thread"), dir.0.join("home"));
        for at in [&thread, &home] {
            std::fs::create_dir_all(at).unwrap();
        }
        let cases: [(&str, &[&str], &[&str]); 9] = [
            (".codex", &["auth.json", "config.toml"], &["config.toml"]),
            (".claude", &[".credentials.json", "settings.json"], &["settings.json"]),
            (".gemini", &["oauth_creds.json", "settings.json"], &["settings.json"]),
            (".config", &["gh/hosts.yml", "gcloud/credentials.db", "glab-cli/config.yml", "nvim/init.lua"], &["nvim/init.lua"]),
            (".local", &["share/pill/state.db", "share/opencode/auth.json", "share/opencode/log.txt", "bin/tool"], &["bin/tool", "share/opencode/log.txt"]),
            (".local/share", &["pill/state.db", "opencode/auth.json", "fonts/a.ttf"], &["fonts/a.ttf"]),
            (".local/share/opencode", &["auth.json", "log.txt"], &["log.txt"]),
            ("Library/Application Support", &["Pill/state.db", "Other/prefs.json"], &["Other/prefs.json"]),
            // Inside the folder sent, as before.
            ("work", &["app/.codex/auth.json", "app/.codex/config.toml", "app/.ssh/id_ed25519", "app/src/lib.rs"], &["app/.codex/config.toml", "app/src/lib.rs"]),
        ];
        for (n, (folder, files, kept)) in cases.into_iter().enumerate() {
            let root = dir.0.join(format!("u{n}")).join(folder);
            for file in files {
                dir.write(&format!("u{n}/{folder}/{file}"), b"x");
            }
            let (code, out, err) = run_pack(&pack_line(Some(&root.to_string_lossy()), SELF, "sandbox-test.tgz"), &thread, &home, &dir.0.join("node"));
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{folder}: {code:?} {err}"));
            assert_eq!(listed(&archive), kept, "{folder}");
            // And said, by their names in the folder sent alone.
            let mut said = left_out_said(&err);
            said.sort();
            let mut left: Vec<&str> = files.iter().copied().filter(|f| !kept.contains(f)).collect();
            left.sort_unstable();
            assert_eq!(said, left, "{folder}: {err}");
            assert!(!err.contains(&*dir.0.to_string_lossy()), "{folder}: {err}");
            std::fs::remove_file(&archive).unwrap();
        }
    }

    /// The names a pack said it left out, of a line that names them all.
    fn left_out_said(err: &str) -> Vec<String> {
        let (count, names) = err.strip_suffix('\n').and_then(|line| line.split_once(" not sent: ")).unwrap_or_else(|| panic!("one line saying what was not sent: {err:?}"));
        let names: Vec<String> = names.split(", ").map(str::to_owned).collect();
        assert_eq!(count, if names.len() == 1 { "1 file named as a secret or startup item was".to_owned() } else { format!("{} files named as secrets or startup items were", names.len()) }, "{err:?}");
        names
    }

    /// Packs `folder` under every shell here: the names its archive holds,
    /// where in Git it was packed from and what the pack said on stderr,
    /// the same under each.
    fn packed_saying(dir: &Scratch, folder: &std::path::Path) -> (Vec<String>, Option<PackGit>, String) {
        let (home, node) = (dir.0.join("home"), dir.0.join("node"));
        std::fs::create_dir_all(&home).unwrap();
        let mut seen = None;
        for shell in shells() {
            let (code, out, err) = run_pack_on(shell, &pack_line(Some(&folder.to_string_lossy()), SELF, "sandbox-job_SAID.tgz"), &dir.0, &home, &node);
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(code, Some(0), "{shell}: {err}");
            let (_, packs) = node_folders(&node);
            assert_eq!(names_in(&packs), ["sandbox-job_SAID.tgz"], "{shell}: only the archive is left");
            let got = (listed(&archive), pack_git_said(&out), err);
            std::fs::remove_file(&archive).unwrap();
            if let Some(before) = &seen {
                assert_eq!(&got, before, "{shell}");
            }
            seen = Some(got);
        }
        seen.expect("a shell")
    }

    /// A file named as a secret is never sent though Git tracks it, whatever
    /// its case and wherever it is, and the pack says so: the working tree
    /// is as clean as it was, so nothing else would tell the job that its
    /// folder is not all of the tree `PILL_JOB_GIT_TREE` names. A folder
    /// holding none says nothing.
    #[test]
    fn a_tracked_secret_named_file_is_left_out_and_said() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("left-out-said");
        let repo = dir.0.join("repo");
        dir.write("repo/package.json", b"{}");
        dir.write("repo/sub/npmrc.md", b"x");
        git_in(&repo, &["init", "-q"]);
        let commit = |what: &str| {
            git_in(&repo, &["add", "-A", "-f"]);
            git_in(&repo, &["commit", "-q", "-m", what]);
        };
        commit("none");
        let sent = ["package.json", "sub/npmrc.md"];
        let (names, git, err) = packed_saying(&dir, &repo);
        assert_eq!((names, err.as_str()), (sent.map(str::to_owned).to_vec(), ""), "nothing left out, nothing said");
        assert!(!git.unwrap().dirty);

        dir.write("repo/.npmrc", b"//registry.example.com/:_authToken=HUSH");
        commit("one");
        let (names, git, err) = packed_saying(&dir, &repo);
        assert_eq!((names, err.as_str()), (sent.map(str::to_owned).to_vec(), "1 file named as a secret or startup item was not sent: .npmrc\n"));
        let git = git.unwrap();
        assert_eq!((git.head, git.tree, git.dirty), (Some(git_in(&repo, &["rev-parse", "HEAD"])), Some(git_in(&repo, &["rev-parse", "HEAD^{tree}"])), false));

        dir.write("repo/sub/.npmrc", b"x");
        dir.write("repo/upper/.NPMRC", b"x");
        commit("three");
        let (names, git, err) = packed_saying(&dir, &repo);
        assert_eq!((names, err.as_str()), (sent.map(str::to_owned).to_vec(), "3 files named as secrets or startup items were not sent: .npmrc, sub/.npmrc, upper/.NPMRC\n"));
        assert!(!git.unwrap().dirty);
    }

    /// A folder Git keeps nothing of is listed again as outside Git
    /// ([`PACK_GIT_IGNORED`]): what that list leaves out is said, though Git
    /// ignores it too, whether or not anything else is sent; where Git keeps
    /// a file of the folder, one it ignores is no news. What a pack stopped
    /// before its own clean-up had written to say is never said by the next.
    #[test]
    fn a_folder_git_ignores_says_what_it_leaves_out() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("left-out-ignored");
        let repo = dir.0.join("repo");
        dir.write("repo/.gitignore", b"keyed/\nonlykey/\nplain/\n.npmrc\n");
        dir.write("repo/.npmrc", b"x");
        dir.write("repo/keyed/ok.txt", b"ok");
        dir.write("repo/keyed/.npmrc", b"x");
        dir.write("repo/keyed/.ssh/id_ed25519", b"KEY");
        dir.write("repo/onlykey/.ssh/id_ed25519", b"KEY");
        dir.write("repo/plain/a.txt", b"a");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "a"]);
        let (names, git, err) = packed_saying(&dir, &repo.join("keyed"));
        assert_eq!((names, git), (vec!["ok.txt".to_owned()], None), "{err}");
        let mut said = left_out_said(&err);
        said.sort();
        assert_eq!(said, [".npmrc", ".ssh/id_ed25519"], "{err}");
        // Nothing past the filters: still in Git, empty, and said why.
        let (names, git, err) = packed_saying(&dir, &repo.join("onlykey"));
        assert_eq!((names.len(), git.is_some()), (0, true), "{err}");
        assert_eq!(left_out_said(&err), [".ssh/id_ed25519"], "{err}");
        // The repository's root: Git ignores its `.npmrc`, so nothing is said.
        let (names, _, err) = packed_saying(&dir, &repo);
        assert_eq!((names, err.as_str()), (vec![".gitignore".to_owned()], ""));
        let (_, packs) = node_folders(&dir.0.join("node"));
        std::fs::write(packs.join("sandbox-job_SAID.tgz.list.drop"), "an earlier pack's\n").unwrap();
        let (names, git, err) = packed_saying(&dir, &repo.join("plain"));
        assert_eq!((names, git, err.as_str()), (vec!["a.txt".to_owned()], None, ""));
    }

    /// Git lists a file in conflict once for each side of it: it is one file
    /// left out.
    #[test]
    fn a_secret_named_file_in_conflict_is_said_once() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("left-out-conflict");
        let repo = dir.0.join("repo");
        dir.write("repo/a.txt", b"x");
        dir.write("repo/.npmrc", b"base");
        git_in(&repo, &["init", "-q"]);
        git_in(&repo, &["checkout", "-q", "-b", "ours"]);
        git_in(&repo, &["add", "-A", "-f"]);
        git_in(&repo, &["commit", "-q", "-m", "base"]);
        git_in(&repo, &["checkout", "-q", "-b", "theirs"]);
        dir.write("repo/.npmrc", b"theirs");
        git_in(&repo, &["commit", "-q", "-a", "-m", "theirs"]);
        git_in(&repo, &["checkout", "-q", "ours"]);
        dir.write("repo/.npmrc", b"ours");
        git_in(&repo, &["commit", "-q", "-a", "-m", "ours"]);
        let merged = std::process::Command::new("git").args(["-c", "user.name=pill", "-c", "user.email=pill@example.invalid", "merge", "-q", "theirs"]).current_dir(&repo).output().unwrap();
        assert!(!merged.status.success(), "the merge conflicts");
        assert_eq!(git_in(&repo, &["ls-files", "-u"]).lines().count(), 3, "listed once a side");
        let (names, _, err) = packed_saying(&dir, &repo);
        assert_eq!((names, err.as_str()), (vec!["a.txt".to_owned()], "1 file named as a secret or startup item was not sent: .npmrc\n"));
    }

    /// Past five, the rest are counted; a name's control characters are
    /// said as `?` and a long one is cut, never inside a character, so what
    /// is said is one short line whatever the names are.
    #[test]
    #[cfg(unix)] // names other systems do not take
    fn many_long_or_odd_secret_names_are_said_in_one_short_line() {
        let dir = Scratch::new("left-out-many");
        dir.write("many/a.txt", b"x");
        for n in 1..=5 {
            dir.write(&format!("many/d{n}/.npmrc"), b"x");
        }
        let (names, _, err) = packed_saying(&dir, &dir.0.join("many"));
        assert_eq!(names, ["a.txt"]);
        assert!(err.starts_with("5 files named as secrets or startup items were not sent: ") && !err.contains("more)"), "{err}");
        assert_eq!(left_out_said(&err).len(), 5, "{err}");
        for n in 6..=12 {
            dir.write(&format!("many/d{n}/.npmrc"), b"x");
        }
        let (names, _, err) = packed_saying(&dir, &dir.0.join("many"));
        assert_eq!(names, ["a.txt"]);
        assert!(err.starts_with("12 files named as secrets or startup items were not sent: ") && err.ends_with(" (+7 more)\n"), "{err}");
        assert_eq!((err.lines().count(), err.matches(".npmrc").count()), (1, 5), "{err}");

        dir.write("odd/.ssh/a\u{1b}[31m\tb\u{7f}", b"x");
        let (_, _, err) = packed_saying(&dir, &dir.0.join("odd"));
        assert_eq!(err, "1 file named as a secret or startup item was not sent: .ssh/a?[31m?b?\n");

        // 120 bytes are said whole; past them, 117 at most and `...`.
        dir.write(&format!("fits/.ssh/{}", "k".repeat(115)), b"x");
        let (_, _, err) = packed_saying(&dir, &dir.0.join("fits"));
        assert_eq!(err, format!("1 file named as a secret or startup item was not sent: .ssh/{}\n", "k".repeat(115)));
        dir.write(&format!("long/.ssh/{}", "k".repeat(116)), b"x");
        let (_, _, err) = packed_saying(&dir, &dir.0.join("long"));
        assert_eq!(err, format!("1 file named as a secret or startup item was not sent: .ssh/{}...\n", "k".repeat(112)));
        // `.ssh/k` and two-byte characters: byte 117 would be half of one.
        dir.write(&format!("wide/.ssh/k{}", "é".repeat(70)), b"x");
        let (_, _, err) = packed_saying(&dir, &dir.0.join("wide"));
        assert_eq!(err, format!("1 file named as a secret or startup item was not sent: .ssh/k{}...\n", "é".repeat(55)));
    }

    /// Pill's own housekeeping (a thread's harnesses' homes, the archives
    /// made beside its files) is left out as ever and never said: only what
    /// someone may have meant to send is.
    #[test]
    fn pills_own_files_are_left_out_unsaid() {
        let dir = Scratch::new("left-out-own");
        dir.write("work/a.txt", b"x");
        dir.write("work/.pill/notes.md", b"x");
        dir.write("work/.pill/sandbox-job_X.tgz", b"x");
        dir.write("work/.pill-overlays/gemini-home/token.json", b"x");
        dir.write("work/.pill-overlays/home/.npmrc", b"x");
        let (names, _, err) = packed_saying(&dir, &dir.0.join("work"));
        assert_eq!((names, err.as_str()), (vec![".pill/notes.md".to_owned(), "a.txt".to_owned()], ""));
        dir.write("work/.netrc", b"x");
        let (names, _, err) = packed_saying(&dir, &dir.0.join("work"));
        assert_eq!((names, err.as_str()), (vec![".pill/notes.md".to_owned(), "a.txt".to_owned()], "1 file named as a secret or startup item was not sent: .netrc\n"));
    }

    /// R3: the archive is capped as it is written: past the most, the pack
    /// stops there and then, is refused and leaves nothing behind; under
    /// it, the folder is packed whole. A pack's own most is 384 MiB.
    #[test]
    fn an_archive_past_the_most_is_stopped_as_it_is_written() {
        let dir = Scratch::new("cap");
        let (thread, home) = (dir.0.join("thread"), dir.0.join("home"));
        for at in [&thread, &home] {
            std::fs::create_dir_all(at).unwrap();
        }
        // Bytes gzip cannot shrink: 4 files of 256 KiB, past a 64 KiB most.
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut noise = |n: usize| -> Vec<u8> {
            (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x as u8
                })
                .collect()
        };
        for n in 0..4 {
            dir.write(&format!("big/blob{n}.bin"), &noise(256 * 1024));
        }
        dir.write("small/notes.md", b"a few words");
        let most = 64 * 1024;
        let node = dir.0.join("node");
        let (_, packs) = node_folders(&node);
        let (code, out, err) = run_pack(&pack_line_within(Some(&dir.0.join("big").to_string_lossy()), SELF, "sandbox-job_CAP.tgz", most, None), &thread, &home, &node);
        assert_eq!(code, Some(PACK_REFUSED), "{out} {err}");
        assert_eq!(pack_said(&out), None);
        assert!(err.contains("packs past 65536 bytes, the most a sandbox is sent"), "{err}");
        assert!(names_in(&packs).is_empty(), "nothing is left behind: {:?}", names_in(&packs));
        // A pack stopped before its own clean-up: the hub's removes all it wrote.
        for name in ["sandbox-job_CAP.tgz", "sandbox-job_CAP.tgz.list", "sandbox-job_CAP.tgz.list.nul", "sandbox-job_CAP.tgz.list.err", "sandbox-job_CAP.tgz.list.bad", "sandbox-job_CAP.tgz.list.drop", "sandbox-job_CAP.tgz.list.lerr"] {
            std::fs::write(packs.join(name), "x").unwrap();
        }
        let (code, _, err) = run_pack(&pack_clean_line("sandbox-job_CAP.tgz"), &thread, &home, &node);
        assert_eq!(code, Some(0), "{err}");
        assert!(names_in(&packs).is_empty(), "the clean-up left: {:?}", names_in(&packs));
        // Under the most: packed whole.
        let (code, out, err) = run_pack(&pack_line_within(Some(&dir.0.join("small").to_string_lossy()), SELF, "sandbox-job_OK.tgz", most, None), &thread, &home, &node);
        let (size, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{code:?} {err}"));
        assert!(size <= most);
        assert_eq!(listed(&archive), ["notes.md"]);
        // The pack a sandbox job runs stops past 384 MiB.
        let line = pack_line(Some("/srv/app"), SELF, "a.tgz");
        assert!(line.contains(&format!("head -c {} ", SANDBOX_ARCHIVE_MOST + 1)), "{line}");
        assert!(line.contains(&format!("-gt {} ]", SANDBOX_ARCHIVE_MOST)) && line.contains("packs past 384 MiB"), "{line}");
    }

    /// Puts `script` in the folder `bin` as its `tar`. Written by a process
    /// of its own: one still open for writing here as another test forks
    /// could not be run ("text file busy").
    #[cfg(unix)]
    fn stand_in_tar(bin: &std::path::Path, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let tar = bin.join("tar");
        let wrote = std::process::Command::new("sh").args(["-c", "printf '%s' \"$1\" > \"$2\"", "sh", script]).arg(&tar).status().unwrap();
        assert!(wrote.success());
        std::fs::set_permissions(&tar, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Puts a `find` and a `git` in the folder `bin` that say, as they list a
    /// folder to pack, that 130 folders in it may not be read, past the 4 KiB
    /// the hub keeps, and then do as the machine's own: what each says. (Folders
    /// that may not be read would say it too, but never to root.)
    #[cfg(unix)]
    fn stand_in_listers(bin: &std::path::Path) -> (String, String) {
        std::fs::create_dir_all(bin).unwrap();
        let path = sh_quote(&std::env::var("PATH").unwrap());
        let said = |start: &str| (0..130).map(|n| format!("{start}{n}/': Permission denied\n")).collect::<String>();
        let (find, git) = (said("find: './unreadable-folder-"), said("warning: could not open directory 'unreadable-folder-"));
        for (name, lists, says) in [("find", "*' -print0 '*", &find), ("git", "*' ls-files -z -co '*", &git)] {
            assert!(says.len() > 4 * 1024, "{name}: {}", says.len());
            stand_in(&bin.join(name), &format!("#!/bin/sh\nPATH={path}\ncase \" $* \" in {lists}) printf '%s' {} >&2;; esac\nexec {name} \"$@\"\n", sh_quote(says)));
        }
        (find, git)
    }

    /// Runs a pack of `folder` capped at `most` under `shell`, `fake` the
    /// body of a `tar` found first on the `PATH` (one asked its `--version`
    /// is the machine's own), with `env` set: how it exited, what it printed
    /// and said, and what it left in the thread's folder for archives.
    #[cfg(unix)]
    fn packed_by(shell: &str, dir: &Scratch, folder: &str, most: u64, fake: &str, env: &[(&str, &str)]) -> (Option<i32>, String, String, Vec<String>) {
        let (thread, home, node, bin) = (dir.0.join("thread"), dir.0.join("home"), dir.0.join("node"), dir.0.join("bin"));
        for at in [&thread, &home, &bin] {
            std::fs::create_dir_all(at).unwrap();
        }
        let path = std::env::var("PATH").unwrap();
        let script = format!("#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = --version ] && PATH={} exec tar \"$@\"; done\n{fake}\n", sh_quote(&path));
        stand_in_tar(&bin, &script);
        let (state, packs) = node_folders(&node);
        let line = pack_line_within(Some(&dir.0.join(folder).to_string_lossy()), SELF, "sandbox-job_T.tgz", most, None);
        let mut sh = pack_command(shell, &line, &thread, &home, Some(&state), Some(&packs));
        sh.env("PATH", format!("{}:{path}", bin.display())).envs(env.iter().copied());
        let out = sh.output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned(), names_in(&packs))
    }

    /// A pack whose `tar` failed only as files changed while it read them
    /// exits [`PACK_FILE_CHANGED`], and says which; any other failure, or
    /// one that says anything else too, or nothing, is a plain 1. None
    /// leaves an archive, nor a file of its own, behind.
    #[cfg(unix)]
    #[test]
    fn a_pack_whose_files_changed_as_they_were_read_is_told_apart() {
        let dir = Scratch::new("file-changed");
        dir.write("work/a.txt", b"x");
        let changed = "tar: ./a.txt: file changed as we read it\ntar: ./ünï cödé.txt: file changed as we read it\n";
        let mixed = format!("{changed}tar: ./b.txt: Cannot open: Permission denied\n");
        let blank_too = format!("\n{changed}\n");
        // A line that only holds the words, never ends with them.
        let inside = "tar: ./x: file changed as we read it: Cannot stat: No such file or directory\n";
        let cases: [(&str, i32, &str, i32); 9] = [
            ("only files that changed", 1, changed, PACK_FILE_CHANGED),
            ("blank lines among them", 1, &blank_too, PACK_FILE_CHANGED),
            ("another error too", 1, &mixed, 1),
            ("a fatal exit", 2, changed, 1),
            ("killed", 137, changed, 1),
            ("nothing said", 1, "", 1),
            ("blank lines alone", 1, "\n\n", 1),
            ("the words inside another error", 1, inside, 1),
            ("another warning alone", 1, "tar: ./a.txt: File removed before we read it\n", 1),
        ];
        for shell in shells() {
            for (what, exits, says, code) in cases {
                let fake = format!("printf 'half an archive'; printf '%s' {} >&2; exit {exits}", sh_quote(says));
                let (got, out, err, left) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &fake, &[]);
                assert_eq!((got, pack_said(&out)), (Some(code), None), "{shell}: {what}: {out} {err}");
                assert_eq!(err, says, "{shell}: {what}: what tar said is what the pack says");
                assert!(left.is_empty(), "{shell}: {what}: left {left:?}");
            }
        }
    }

    /// ... and so is one whose folder holds a file left out for its name:
    /// that is said only of a folder that was packed, never beside what
    /// `tar` said of one that was not, which would read as another failure.
    #[cfg(unix)]
    #[test]
    fn a_pack_whose_files_changed_is_told_apart_with_a_secret_named_file_there() {
        let dir = Scratch::new("file-changed-secret");
        dir.write("work/a.txt", b"x");
        dir.write("work/.npmrc", b"x");
        if has_git() {
            let repo = dir.0.join("work");
            git_in(&repo, &["init", "-q"]);
            git_in(&repo, &["add", "-A", "-f"]);
            git_in(&repo, &["commit", "-q", "-m", "a"]);
        }
        let changed = "tar: ./a.txt: file changed as we read it\n";
        for shell in shells() {
            for (exits, most, code) in [(1, SANDBOX_ARCHIVE_MOST, PACK_FILE_CHANGED), (2, SANDBOX_ARCHIVE_MOST, 1), (1, 4, PACK_REFUSED)] {
                let fake = format!("printf 'half an archive'; printf '%s' {} >&2; exit {exits}", sh_quote(changed));
                let (got, out, err, left) = packed_by(shell, &dir, "work", most, &fake, &[]);
                assert_eq!((got, pack_said(&out)), (Some(code), None), "{shell}: {out} {err}");
                assert!(!err.contains("not sent"), "{shell}: {err}");
                assert!(code == PACK_REFUSED || err == changed, "{shell}: {err}");
                assert!(left.is_empty(), "{shell}: left {left:?}");
            }
            // Packed, `tar` saying something: both are said, one a line,
            // the file left out first.
            let (got, out, err, _) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, "printf x; echo 'tar: a warning' >&2", &[]);
            assert!(got == Some(0) && pack_said(&out).is_some(), "{shell}: {got:?} {err}");
            let notice = "1 file named as a secret or startup item was not sent: .npmrc\n";
            assert_eq!(err, format!("{notice}tar: a warning\n"), "{shell}");
            // However much it warns of, what the hub keeps of a command's
            // stderr (`NODE_SAID_MOST`, its first 4 KiB) says it.
            let warns = "printf x; n=0; while [ $n -lt 200 ]; do echo \"tar: ./file-$n.txt: a warning\" >&2; n=$((n + 1)); done";
            let (got, _, err, _) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, warns, &[]);
            assert_eq!(got, Some(0), "{shell}: {err}");
            assert!(err.len() > 4 * 1024 && err[..4 * 1024].starts_with(notice), "{shell}: {err}");
            assert!(err.ends_with("tar: ./file-199.txt: a warning\n"), "{shell}: {err}");
        }
    }

    /// However much `find` or Git says as it lists the folder, what was left
    /// out and what packed it said come first, within the 4 KiB the hub shows:
    /// of a folder outside Git, one in it, and one it ignores, which both list.
    /// A pack that fails says why first, then what they said; one whose files
    /// changed says those files alone, as it is packed again.
    #[cfg(unix)]
    #[test]
    fn what_listing_a_folder_says_never_hides_what_was_left_out() {
        let dir = Scratch::new("listing-says");
        for at in ["plain", "repo", "repo/ignored"] {
            dir.write(&format!("{at}/a.txt"), b"x");
            dir.write(&format!("{at}/.npmrc"), b"x");
        }
        let (find, git) = stand_in_listers(&dir.0.join("bin"));
        let mut cases = vec![("plain", find.clone())];
        if has_git() {
            let repo = dir.0.join("repo");
            dir.write("repo/.gitignore", b"ignored/\n");
            git_in(&repo, &["init", "-q"]);
            git_in(&repo, &["add", "-A"]);
            git_in(&repo, &["add", "-f", ".npmrc"]);
            git_in(&repo, &["commit", "-q", "-m", "a"]);
            cases.extend([("repo", git.clone()), ("repo/ignored", format!("{git}{find}"))]);
        }
        let notice = "1 file named as a secret or startup item was not sent: .npmrc\n";
        let changed = "tar: ./a.txt: file changed as we read it\n";
        for shell in shells() {
            for (folder, listing) in &cases {
                let (got, out, err, left) = packed_by(shell, &dir, folder, SANDBOX_ARCHIVE_MOST, "printf x; echo 'tar: a warning' >&2", &[]);
                assert!(got == Some(0) && pack_said(&out).is_some(), "{shell}: {folder}: {got:?} {err}");
                assert_eq!(err, format!("{notice}tar: a warning\n{listing}"), "{shell}: {folder}");
                assert_eq!(left, ["sandbox-job_T.tgz"], "{shell}: {folder}");
                std::fs::remove_file(pack_said(&out).unwrap().2).unwrap();

                let broke = "tar: ./a.txt: Cannot open: Permission denied\ntar: Exiting with failure status due to previous errors\n";
                for (says, exits, code, then) in [(changed, 1, PACK_FILE_CHANGED, ""), (changed, 2, 1, listing.as_str()), (broke, 2, 1, listing.as_str())] {
                    let fake = format!("printf 'half an archive'; printf '%s' {} >&2; exit {exits}", sh_quote(says));
                    let (got, out, err, left) = packed_by(shell, &dir, folder, SANDBOX_ARCHIVE_MOST, &fake, &[]);
                    assert_eq!((got, pack_said(&out)), (Some(code), None), "{shell}: {folder}: {err}");
                    assert_eq!(err, format!("{says}{then}"), "{shell}: {folder}: exits {exits}");
                    assert!(left.is_empty(), "{shell}: {folder}: left {left:?}");
                }
                let (got, _, err, left) = packed_by(shell, &dir, folder, 4, "printf 'past the most'", &[]);
                assert_eq!(got, Some(PACK_REFUSED), "{shell}: {folder}: {err}");
                let why = err.strip_suffix(listing.as_str()).unwrap_or_else(|| panic!("{shell}: {folder}: {err}"));
                assert!(why.lines().count() == 1 && why.len() < 4 * 1024 && why.ends_with("packs past 4 bytes, the most a sandbox is sent: send a smaller folder\n"), "{shell}: {folder}: {err}");
                assert!(left.is_empty(), "{shell}: {folder}: left {left:?}");
            }
        }
    }

    /// ... and so where the hub has the clean tree and nothing is packed; and
    /// what listing it said leaves a clean tree signed, as it did.
    #[cfg(unix)]
    #[test]
    fn what_listing_a_clean_tree_the_hub_has_says_never_hides_what_was_left_out() {
        if !has_git() {
            return;
        }
        let dir = Scratch::new("listing-says-clean");
        let (repo, home, bin) = (dir.0.join("repo"), dir.0.join("home"), dir.0.join("bin"));
        std::fs::create_dir_all(&home).unwrap();
        dir.write("repo/a.txt", b"x");
        dir.write("repo/.npmrc", b"x");
        for args in [&["init", "-q"][..], &["config", "core.trustctime", "true"], &["config", "core.checkStat", "default"], &["add", "-A", "-f"], &["commit", "-q", "-m", "a"]] {
            git_in(&repo, args);
        }
        let (_, git) = stand_in_listers(&bin);
        let said = format!("1 file named as a secret or startup item was not sent: .npmrc\n{git}");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let (state, packs) = node_folders(&dir.0.join("node"));
        let packed = |shell: &str, sync: &PackSyncHint<'_>| {
            let line = pack_line_with_sync(Some(&repo.to_string_lossy()), SELF, "sandbox-job_C.tgz", Some(sync));
            let out = pack_command(shell, &line, &dir.0, &home, Some(&state), Some(&packs)).env("PATH", &path).output().unwrap();
            assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stderr).as_ref()), (Some(0), said.as_str()), "{shell}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        for shell in shells() {
            let out = packed(shell, &PackSyncHint::default());
            let (tree, signature) = pack_clean_said(&out).unwrap_or_else(|| panic!("{shell}: a clean tree is signed: {out}"));
            std::fs::remove_file(pack_said(&out).unwrap().2).unwrap();
            let had = [signature.clone()];
            let out = packed(shell, &PackSyncHint { clean_trees: &had, ..PackSyncHint::default() });
            assert_eq!(pack_clean_hit_said(&out), Some((tree, signature)), "{shell}: {out}");
            assert!(names_in(&packs).is_empty(), "{shell}: left {:?}", names_in(&packs));
        }
    }

    /// A node's program that is not there, or cannot be run, fails the pack:
    /// `tar` is never run in its place, and nothing is left.
    #[cfg(unix)]
    #[test]
    fn a_pack_whose_nodes_program_cannot_run_fails_and_never_runs_tar() {
        let dir = Scratch::new("packer-gone");
        dir.write("work/a.txt", b"x");
        let (gone, plain, ran) = (dir.0.join("gone"), dir.write("plain", b"#!/bin/sh\nexit 0\n"), dir.0.join("tar-ran"));
        let fake = format!(": > {}; exit 0", sh_quote(&ran.to_string_lossy()));
        for shell in shells() {
            for packer in [&gone, &plain] {
                let (code, out, err, left) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &fake, &[(SANDBOX_PACKER_VAR, &packer.to_string_lossy())]);
                assert_eq!((code, pack_said(&out)), (Some(1), None), "{shell}: {packer:?}: {err}");
                assert!(err.contains(&*packer.to_string_lossy()), "{shell}: says which: {err}");
                assert!(left.is_empty() && !ran.exists(), "{shell}: {packer:?}: left {left:?}, tar ran: {}", ran.exists());
            }
            // With none named, that `tar` is what packs.
            packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &fake, &[]);
            assert!(ran.exists(), "{shell}");
            std::fs::remove_file(&ran).unwrap();
        }
    }

    /// A pack packs and hashes with what lowers a program's priority, where
    /// that is there and may: else as it would without. However it is, what the
    /// packer writes, says and exits with is the pack's own, none of it what
    /// `nice` or `ionice` said.
    #[cfg(unix)]
    #[test]
    fn a_pack_gives_way_to_other_work_where_it_can_and_is_the_same_where_it_cannot() {
        let dir = Scratch::new("low-priority");
        dir.write("work/a.txt", b"x");
        let path = std::env::var("PATH").unwrap();
        let (bin, ran) = (dir.0.join("bin"), dir.0.join("ran"));
        let put = |name: &str, script: &str| {
            let wrote = std::process::Command::new("sh").args(["-c", "mkdir -p \"${2%/*}\" && printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", script]).arg(bin.join(name)).status().unwrap();
            assert!(wrote.success());
        };
        let here = |name: &str| format!("PATH={} exec {name}", sh_quote(&path));
        // Each says it ran, and with what, then runs what it was given.
        let works = |name: &str| format!("#!/bin/sh\necho \"{name} $*\" >> {}\nshift 2\nexec \"$@\"\n", sh_quote(&ran.to_string_lossy()));
        // As GNU `nice` where it is refused: says so, and runs it all the same.
        let warns = "#!/bin/sh\necho 'nice: cannot set niceness: Permission denied' >&2\nshift 2\nexec \"$@\"\n";
        // As `ionice` where it is refused, and as a shell of what is not there.
        let refused = "#!/bin/sh\necho 'ionice: ioprio_set failed: Operation not permitted' >&2\nexit 1\n";
        let gone = "#!/bin/sh\necho 'not found' >&2\nexit 127\n";
        let (nice, ionice) = (works("nice"), works("ionice"));
        let cases: [(&str, &str, &str, &[&str]); 6] = [
            ("both", &nice, &ionice, &["nice -n 10 ionice -c 3 "]),
            ("no ionice", &nice, gone, &["nice -n 10 "]),
            ("ionice refused", &nice, refused, &["nice -n 10 "]),
            ("no nice", gone, &ionice, &["ionice -c 3 "]),
            ("nice refused", warns, &ionice, &["ionice -c 3 "]),
            ("neither", gone, gone, &[]),
        ];
        let changed = "tar: ./a.txt: file changed as we read it\n";
        put("sha256sum", &format!("#!/bin/sh\n{} \"$@\"\n", here("sha256sum")));
        for shell in shells() {
            for (what, nice, ionice, with) in cases {
                put("nice", nice);
                put("ionice", ionice);
                let said = || std::fs::read_to_string(&ran).unwrap_or_default();
                for packer in ["tar", "the node's program"] {
                    let what = format!("{shell}: {what}: {packer}");
                    let own = dir.0.join("packer");
                    // What it packs with, saying `says`, writing `out`, exiting `exits`.
                    let pack = |out: &str, says: &str, exits: i32| {
                        let _ = std::fs::remove_file(&ran);
                        let body = format!("printf '%s' {}; printf '%s' {} >&2; exit {exits}", sh_quote(out), sh_quote(says));
                        if packer == "tar" {
                            return packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &body, &[]);
                        }
                        let wrote = std::process::Command::new("sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", &body]).arg(&own).status().unwrap();
                        assert!(wrote.success());
                        packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, "exit 9", &[(SANDBOX_PACKER_VAR, &own.to_string_lossy())])
                    };
                    let (code, out, err, _) = pack("an archive", "", 0);
                    let (size, sha, archive) = pack_said(&out).unwrap_or_else(|| panic!("{what}: {code:?} {err}"));
                    assert_eq!((code, err.as_str(), size), (Some(0), "", 10), "{what}");
                    assert_eq!(std::fs::read_to_string(&archive).unwrap(), "an archive", "{what}");
                    assert_eq!(sha, "9e691d5adacf0e102f203100842ffaba4e2a7dfe3dbd536827d3c0db8c7e88f1", "{what}");
                    // The packing, and the hashing, each with all there is.
                    let (ran, program) = (said(), if packer == "tar" { "tar ".to_owned() } else { format!("{} {SANDBOX_PACKER_ARG} ", own.display()) });
                    for program in [program.as_str(), "sha256sum "] {
                        assert_eq!(ran.lines().any(|line| with.iter().any(|with| line.starts_with(&format!("{with}{program}")))), !with.is_empty(), "{what}: {program}: {ran}");
                    }
                    assert!(!with.is_empty() || ran.is_empty(), "{what}: {ran}");
                    // Told apart by its exit code and its words, all of them.
                    for (says, exits, code) in [(changed, 1, PACK_FILE_CHANGED), (changed, 2, 1), ("pill-node: no such file\n", 2, 1), ("", 1, 1)] {
                        let (got, out, err, left) = pack("half an archive", says, exits);
                        assert_eq!((got, pack_said(&out), err.as_str()), (Some(code), None, says), "{what}: exits {exits}");
                        assert!(left.is_empty(), "{what}: left {left:?}");
                    }
                    let _ = std::fs::remove_dir_all(dir.0.join("node"));
                }
            }
        }
    }

    /// A pack is told from every other line a node is given, with a sync or
    /// without; a command that is only run nicely is none.
    #[test]
    fn a_pack_alone_is_told_as_giving_way() {
        let sync = PackSyncHint { base_id: Some("p1"), next_id: Some("p2"), ..Default::default() };
        for folder in [None, Some("~/work"), Some("/srv/app")] {
            assert!(gives_way(&pack_line(folder, "thr_1", "a.tgz")), "{folder:?}");
            assert!(gives_way(&pack_line_with_sync(folder, "thr_1", "a.tgz", Some(&sync))), "{folder:?}");
        }
        for other in [pack_clean_line("a.tgz"), pull_clean_line("a.tgz"), pull_piece_line("a.tgz", 0, "eA=="), "nice -n 10 ionice -c 3 cargo build".to_owned(), String::new()] {
            assert!(!gives_way(&other), "{other}");
        }
    }

    /// The text hubs send now, whole. Where this fails, [`PACK_LOW_PRIORITY`]
    /// was edited: keep this one known to [`gives_way`], and add the new one
    /// here. Nodes already out know only this one.
    #[test]
    fn the_pack_of_a_hub_already_out_is_told_as_giving_way() {
        let sent = r#"lp=; if n=$( { nice -n 10 true; } 2>&1) && [ -z "$n" ]; then lp='nice -n 10'; fi; if n=$( { $lp ionice -c 3 true; } 2>&1) && [ -z "$n" ]; then lp="$lp ionice -c 3"; fi; "#;
        assert!(gives_way(sent));
        assert_eq!(PACK_LOW_PRIORITY, sent, "nodes older than this edit no longer lower a pack's session");
    }

    /// And by the machine's own `nice`, what packs runs ten nicer than the pack.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_pack_is_ten_nicer_than_what_runs_it() {
        let nice = |sh: &str| std::process::Command::new("sh").args(["-c", sh]).output().unwrap();
        let (own, tried) = (nice("nice"), nice("nice -n 10 true"));
        if !own.status.success() || !tried.status.success() || !tried.stderr.is_empty() {
            return;
        }
        let own: i32 = String::from_utf8_lossy(&own.stdout).trim().parse().unwrap();
        let dir = Scratch::new("nicer");
        dir.write("work/a.txt", b"x");
        for shell in shells() {
            let (code, out, err, _) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, "nice", &[]);
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(std::fs::read_to_string(&archive).unwrap().trim(), (own + 10).min(19).to_string(), "{shell}");
        }
    }

    /// An archive past the most is refused as ever, though files changed as
    /// `tar` read them: packing it again would never make it fit.
    #[cfg(unix)]
    #[test]
    fn an_archive_past_the_most_is_refused_though_files_changed() {
        let dir = Scratch::new("file-changed-cap");
        dir.write("work/a.txt", b"x");
        let fake = "echo 'tar: ./a.txt: file changed as we read it' >&2; head -c 200 /dev/zero; exit 1";
        for shell in shells() {
            let (code, out, err, left) = packed_by(shell, &dir, "work", 100, fake, &[]);
            assert_eq!((code, pack_said(&out)), (Some(PACK_REFUSED), None), "{shell}: {err}");
            assert!(err.contains("packs past 100 bytes, the most a sandbox is sent"), "{shell}: {err}");
            assert!(left.is_empty(), "{shell}: left {left:?}");
        }
    }

    /// `tar` is asked to speak English whatever its machine's language,
    /// file names still read in the locale it had: `LC_ALL`, else
    /// `LC_CTYPE`, else `LANG`.
    #[cfg(unix)]
    #[test]
    fn a_packs_tar_speaks_english_and_keeps_its_machines_file_names() {
        let dir = Scratch::new("tar-locale");
        dir.write("work/ünï cödé.txt", b"x");
        let fake = "printf '[%s][%s][%s][%s]\\n' \"$LC_ALL\" \"$LC_MESSAGES\" \"$LANGUAGE\" \"$LC_CTYPE\" >&2; exit 1";
        let cases: [(&[(&str, &str)], &str); 4] = [
            (&[("LC_ALL", "C.UTF-8"), ("LC_CTYPE", "C"), ("LANG", "C"), ("LANGUAGE", "de"), ("LC_MESSAGES", "C.UTF-8")], "[][C][][C.UTF-8]\n"),
            (&[("LC_ALL", ""), ("LC_CTYPE", "C.UTF-8"), ("LANG", "C"), ("LANGUAGE", "de")], "[][C][][C.UTF-8]\n"),
            (&[("LC_ALL", ""), ("LC_CTYPE", ""), ("LANG", "C.UTF-8")], "[][C][][C.UTF-8]\n"),
            (&[("LC_ALL", ""), ("LC_CTYPE", ""), ("LANG", "")], "[][C][][]\n"),
        ];
        for shell in shells() {
            for (env, said) in cases {
                let (code, _, err, _) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, fake, env);
                // Ends with it: a Mac without that locale has its shell say so first.
                assert!(code == Some(1) && err.ends_with(said), "{shell}: {env:?}: {code:?} {err}");
            }
            // Its own `tar`, in that locale: the name is packed as it is.
            let real = format!("PATH={} exec tar \"$@\"", sh_quote(&std::env::var("PATH").unwrap()));
            let (code, out, err, left) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &real, &[("LC_ALL", "C.UTF-8")]);
            let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{shell}: {code:?} {err}"));
            assert_eq!(left, ["sandbox-job_T.tgz"], "{shell}");
            let names = std::process::Command::new("tar").env("LC_ALL", "C.UTF-8").args(["--no-same-owner", "-xzf", &archive, "-C"]).arg(dir.0.join("home")).status().unwrap();
            assert!(names.success());
            assert_eq!(std::fs::read(dir.0.join("home/ünï cödé.txt")).unwrap(), b"x", "{shell}");
            std::fs::remove_file(&archive).unwrap();
        }
    }

    /// The words GNU `tar` itself says as a file's times move under it (it
    /// is touched at each checkpoint while it is read) are those a pack
    /// tells apart; the same folder, left alone, is packed whole.
    #[cfg(target_os = "linux")]
    #[test]
    fn gnu_tars_own_words_for_a_file_that_changed_are_told_apart() {
        let version = std::process::Command::new("tar").arg("--version").output().unwrap().stdout;
        if !String::from_utf8_lossy(&version).contains("GNU tar") {
            return;
        }
        let dir = Scratch::new("file-changed-gnu");
        dir.write("work/big.bin", &vec![7; 4 * 1024 * 1024]);
        let real = format!("PATH={} exec tar", sh_quote(&std::env::var("PATH").unwrap()));
        for shell in shells() {
            let touching = format!("{real} --checkpoint=50 --checkpoint-action=exec='touch big.bin' \"$@\"");
            let (code, _, err, left) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &touching, &[("LC_ALL", "C.UTF-8")]);
            assert_eq!(code, Some(PACK_FILE_CHANGED), "{shell}: {err}");
            assert!(err.contains("./big.bin: file changed as we read it"), "{shell}: {err}");
            assert!(left.is_empty(), "{shell}: left {left:?}");
            let (code, out, err, _) = packed_by(shell, &dir, "work", SANDBOX_ARCHIVE_MOST, &format!("{real} \"$@\""), &[]);
            assert!(code == Some(0) && pack_said(&out).is_some(), "{shell}: {code:?} {err}");
        }
    }

    /// A file's extended attributes (a Mac's `com.apple.provenance`, on
    /// nearly every file) are never packed where `tar` can leave them out:
    /// a sandbox's GNU tar warns of each one it does not know as it
    /// unpacks, thousands of lines ahead of what the command prints.
    #[test]
    fn a_files_extended_attributes_are_never_packed() {
        let line = pack_line(None, SELF, "a.tgz");
        assert!(line.contains("x=; for w in --no-xattrs --no-acls --no-mac-metadata --no-fflags; do tar $w --version > /dev/null 2>&1 && x=\"$x $w\"; done; tp() {") && line.contains("COPYFILE_DISABLE=1 $lp tar $u $x -czf -"), "{line}");
        let (home, work, node) = (Scratch::new("xattrs-home"), Scratch::new("xattrs-work"), Scratch::new("xattrs-node"));
        let file = work.write("src/a.txt", b"x");
        let marked = if cfg!(target_os = "macos") {
            std::process::Command::new("xattr").args(["-w", "com.apple.provenance", "x"]).arg(&file).status()
        } else {
            std::process::Command::new("setfattr").args(["-n", "user.pill", "-v", "x"]).arg(&file).status()
        }
        .is_ok_and(|s| s.success());
        let (code, out, err) = run_pack(&pack_line(Some(&work.0.to_string_lossy()), SELF, "sandbox-xattrs.tgz"), &work.0, &home.0, &node.0);
        let (_, _, archive) = pack_said(&out).unwrap_or_else(|| panic!("{code:?} {err}"));
        assert_eq!(listed(&archive), ["src/a.txt"]);
        let raw = std::process::Command::new("gzip").arg("-dc").arg(&archive).output().unwrap().stdout;
        let raw = String::from_utf8_lossy(&raw);
        assert!(!raw.contains("xattr") && !raw.contains("user.pill") && !raw.contains("SCHILY.acl"), "no attribute packed (one was set: {marked})");
        // What tar said packing it is what the pack says: nothing.
        assert_eq!(err, "", "the pack said nothing of the attribute");
    }

    /// The flags a pack leaves metadata out with are those its `tar`
    /// knows, whichever tar it is: a `tar` shell function stands in for
    /// each (no file is run, so none can be busy being written), and
    /// `$o`, the pack's output folder, is left as it was.
    #[test]
    fn a_pack_leaves_out_the_metadata_its_tar_can() {
        let probe = |knows: &str| {
            let script = format!(
                "tar() {{ case \"$1\" in {knows}) [ \"$2\" = --version ];; *) return 1;; esac; }}\no=out; {PACK_NO_METADATA} printf '[%s][%s]' \"$x\" \"$o\""
            );
            let out = std::process::Command::new("sh").arg("-c").arg(script).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        // bsdtar (a Mac's): all four.
        assert_eq!(probe("--no-xattrs|--no-acls|--no-mac-metadata|--no-fflags"), "[ --no-xattrs --no-acls --no-mac-metadata --no-fflags][out]");
        // GNU tar: attributes and ACLs.
        assert_eq!(probe("--no-xattrs|--no-acls"), "[ --no-xattrs --no-acls][out]");
        // A minimal tar (busybox): none.
        assert_eq!(probe("--never-a-flag"), "[][out]");
    }

    /// A warm base, a time to live and a pull are checked before anything
    /// is made, as `image` and `timeout_s` are: never with a sandbox
    /// already running, a time to live within 1 minute and 8 hours and at
    /// least as long as the job may run, and pulled paths inside the work
    /// folder as written.
    #[test]
    fn a_warm_base_a_time_to_live_and_a_pull_are_checked_before_anything_is_made() {
        let sb = |f: fn(&mut JobSandbox)| {
            let mut s = JobSandbox::default();
            f(&mut s);
            s
        };
        // Kept as they are: `{}` still reads and writes as `{}`.
        let all = JobSandbox { from: Some("rust-warm".into()), ttl_s: Some(7_200), timeout_s: Some(3_600), keep: true, pull: Some(JobPull { paths: vec!["target/release/app".into(), "reports".into()], to: Some("~/work/out".into()) }), ..JobSandbox::default() };
        assert_eq!(all.check(), Ok(()));
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<JobSandbox>(&text).unwrap(), all);
        assert_eq!(serde_json::to_value(JobSandbox::default()).unwrap(), serde_json::json!({}));
        assert_eq!(serde_json::from_str::<JobSandbox>(r#"{"keep":true}"#).unwrap(), JobSandbox { keep: true, ..JobSandbox::default() }, "a job asked before these were reads the same");
        // A warm base: on one line, never an option, never with a sandbox running.
        for bad in ["", " ", "--privileged", "a\nb"] {
            assert!(JobSandbox { from: Some(bad.into()), ..JobSandbox::default() }.check().unwrap_err().contains("warm base"), "{bad:?}");
        }
        assert!(JobSandbox { from: Some("w".into()), sandbox: Some("sb-1".into()), ..JobSandbox::default() }.check().unwrap_err().contains("`from`"));
        // A time to live: 10 min to 8 h, never under the job's own time,
        // and its pull's beside it when it brings files back.
        assert_eq!(sb(|s| s.ttl_s = Some(SANDBOX_TTL_MOST_S)).check(), Ok(()));
        assert!(sb(|s| s.ttl_s = Some(SANDBOX_TTL_MOST_S + 1)).check().unwrap_err().contains("eight hours"));
        assert!(sb(|s| { s.ttl_s = Some(599); s.timeout_s = Some(30) }).check().unwrap_err().contains("600 to 28800"));
        assert_eq!(sb(|s| { s.ttl_s = Some(600); s.timeout_s = Some(600) }).check(), Ok(()));
        let pulls = |s: &mut JobSandbox| s.pull = Some(JobPull { paths: vec!["out".into()], to: None });
        let why = sb(|s| { s.ttl_s = Some(3_600); s.timeout_s = Some(3_600); s.pull = Some(JobPull { paths: vec!["out".into()], to: None }) }).check().unwrap_err();
        assert!(why.contains("and the 900 s its pull may take"), "{why}");
        let mut fits = sb(|s| { s.ttl_s = Some(4_500); s.timeout_s = Some(3_600) });
        pulls(&mut fits);
        assert_eq!(fits.check(), Ok(()));
        let why = sb(|s| s.ttl_s = Some(600)).check().unwrap_err();
        assert!(why.contains("`ttl_s` 600 is under `timeout_s` 3600"), "an hour when `timeout_s` is left out: {why}");
        assert!(sb(|s| { s.ttl_s = Some(600); s.timeout_s = Some(601) }).check().is_err());
        assert!(JobSandbox { ttl_s: Some(3_600), sandbox: Some("sb-1".into()), ..JobSandbox::default() }.check().unwrap_err().contains("`ttl_s`"));
        // A pull: 1 to 32 paths inside the work folder as written.
        let pull = |paths: &[&str]| JobSandbox { pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: None }), ..JobSandbox::default() };
        for ok in ["a", "target/release/app", "./out", "dist/", "a..b/c", ".hidden"] {
            assert_eq!(pull(&[ok]).check(), Ok(()), "{ok}");
        }
        for bad in ["", " ", "/etc/passwd", "~/x", "~", "..", "../x", "a/../../x", "a/..", "-rf", "a\nb", "a\0b", "a\rb", "..\\x"] {
            assert!(pull(&[bad]).check().is_err(), "{bad:?}");
        }
        assert!(pull(&[]).check().unwrap_err().contains("1 to 32"));
        let many: Vec<String> = (0..=PULL_PATHS_MOST).map(|n| format!("f{n}")).collect();
        assert!(pull(&many.iter().map(String::as_str).collect::<Vec<_>>()).check().unwrap_err().contains("1 to 32"));
        assert!(pull(&["a".repeat(PULL_PATH_MOST + 1).as_str()]).check().is_err());
        // Where it lands: the rules of a folder sent.
        for bad in ["relative", "/", "~", "~/.ssh", "/Volumes/External", "~/.pill/node/keys"] {
            let job = JobSandbox { pull: Some(JobPull { paths: vec!["a".into()], to: Some(bad.into()) }), ..JobSandbox::default() };
            assert!(job.check_for(Some(SELF)).unwrap_err().starts_with("the folder a pull lands in: "), "{bad}");
        }
        // Where nothing is ever written, for anyone: refused before anything
        // is asked, the folder itself or a path it would land at.
        for (to, path) in [
            ("~/Library/LaunchAgents", "agent.plist"),
            ("/srv/repo/.git/hooks", "pre-commit"),
            ("/srv/repo", ".git/hooks/pre-commit"),
            ("/opt/homebrew/bin", "tool"),
            ("~/.config/fish", "config.fish"),
            ("/srv/work", ".bashrc"),
            ("/srv/work", "keys/.ssh/id_ed25519"),
            ("/etc/cron.d", "job"),
        ] {
            let job = JobSandbox { pull: Some(JobPull { paths: vec![path.into()], to: Some(to.into()) }), ..JobSandbox::default() };
            assert!(job.check_for(Some(SELF)).is_err(), "{to} {path}");
            assert!(pull_dest_refused(to, &[path.to_owned()]).is_some(), "{to} {path}");
        }
        // The folder sent stands in for `to`, and is held to the same.
        let sent_git = JobSandbox { folder: Some("/srv/repo/.git".into()), pull: Some(JobPull { paths: vec!["x".into()], to: None }), ..JobSandbox::default() };
        assert!(sent_git.check().is_err());
        assert_eq!(pull_dest_refused("/srv/work/out", &["target/release/app".into(), "./reports/".into()]), None);
        let own = JobSandbox { pull: Some(JobPull { paths: vec!["a".into()], to: Some(format!("~/.pill/node/threads/{SELF}/out")) }), ..JobSandbox::default() };
        assert_eq!(own.check_for(Some(SELF)), Ok(()));
        assert!(own.check_for(Some(OTHER)).is_err());
        // It lands where it is sent to, else the folder sent, else the thread's own.
        assert_eq!(pull(&["a"]).pull_to(), None);
        let sent = JobSandbox { folder: Some("~/work/app".into()), ..pull(&["a"]) };
        assert_eq!(sent.pull_to(), Some("~/work/app"));
        assert_eq!(JobSandbox { pull: Some(JobPull { paths: vec!["a".into()], to: Some("/srv/out".into()) }), ..sent.clone() }.pull_to(), Some("/srv/out"));
        // A pull touches the thread's machine, sending nothing or not.
        assert!(JobSandbox { upload: false, ..pull(&["a"]) }.on_machine());
        assert!(!JobSandbox { upload: false, ..JobSandbox::default() }.on_machine());
    }

    /// What the hub sends a thread's machine of a pulled archive, its
    /// pieces in base64, comes out there as it went in.
    #[test]
    fn a_pulled_archives_pieces_are_written_beside_the_packs_as_sent() {
        let dir = Scratch::new("pull-piece");
        let (home, data) = (dir.0.join("home"), dir.0.join("node"));
        let state = data.join("threads").join(SELF);
        let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        // "hello\n" and three bytes past ASCII.
        for (n, b64, bytes) in [(0u64, "aGVsbG8K", b"hello\n".to_vec()), (1, "/+7d", vec![0xff, 0xee, 0xdd])] {
            let (code, _, err) = run_pack_with("sh", &pull_piece_line("sandbox-job_P.pull.tgz", n, b64), &state, &home, Some(&state), Some(&packs));
            assert_eq!(code, Some(0), "{err}");
            assert_eq!(std::fs::read(packs.join(format!("sandbox-job_P.pull.tgz.{n}.part"))).unwrap(), bytes);
        }
        assert_eq!(names_in(&packs), ["sandbox-job_P.pull.tgz.0.part", "sandbox-job_P.pull.tgz.1.part"], "nothing it was written under first is left");
        // A piece the line could carry: the whole line, a full piece's base64
        // in it, under the kernel's 128 KiB for one argument.
        let full = pull_piece_line("sandbox-job_01JD0000000000000000000001.pull.tgz", u64::MAX, &"A".repeat(PULL_PIECE.div_ceil(3) * 4));
        assert!(full.len() < 128 * 1024, "{}", full.len());
        let (code, _, _) = run_pack_with("sh", &pull_clean_line("sandbox-job_P.pull.tgz"), &state, &home, Some(&state), Some(&packs));
        assert_eq!((code, names_in(&packs)), (Some(0), Vec::<String>::new()));
    }

    /// A piece is there whole or not at all: one that could not be written
    /// leaves the piece sent before it as it was, and nothing of its own;
    /// what one killed half way left is removed with the pieces.
    #[test]
    fn a_pulled_archives_piece_is_moved_into_place_whole_or_not_at_all() {
        let dir = Scratch::new("pull-piece-whole");
        let (home, data) = (dir.0.join("home"), dir.0.join("node"));
        let state = data.join("threads").join(SELF);
        let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        let write = |b64: &str| run_pack_with("sh", &pull_piece_line("sandbox-job_W.pull.tgz", 0, b64), &state, &home, Some(&state), Some(&packs)).0;
        let part = packs.join("sandbox-job_W.pull.tgz.0.part");
        assert_eq!(write("aGVsbG8K"), Some(0));
        // Sent again: the same piece, in place of the first.
        assert_eq!(write("aGVsbG8K"), Some(0));
        assert_eq!(std::fs::read(&part).unwrap(), b"hello\n");
        // Its decoder fails part of the way through what it was given (a
        // Mac's passes over what is no base64).
        if cfg!(target_os = "linux") {
            assert_ne!(write("aGVsbG8K!!!!"), Some(0));
        }
        assert_eq!(std::fs::read(&part).unwrap(), b"hello\n", "the piece there is never torn");
        assert_eq!(names_in(&packs), ["sandbox-job_W.pull.tgz.0.part"], "nothing of the one that failed is left");
        // One killed before it was moved, its trap never run.
        std::fs::write(packs.join("sandbox-job_W.pull.tgz.1.4242.part"), "hel").unwrap();
        let (code, _, err) = run_pack_with("sh", &pull_clean_line("sandbox-job_W.pull.tgz"), &state, &home, Some(&state), Some(&packs));
        assert_eq!((code, names_in(&packs)), (Some(0), Vec::<String>::new()), "{err}");
    }

    /// One clean-up removes what every hand-over of a job's pull left, under
    /// each name they took, and nothing of another job's.
    #[test]
    fn a_pulls_clean_up_removes_what_every_hand_over_of_it_left_and_no_other_jobs() {
        let (x, y) = ("job_01JD0000000000000000000001", "job_01JD0000000000000000000002");
        assert_eq!(pull_archive(x, 1), format!("sandbox-{x}.pull.tgz"));
        assert_eq!(pull_archive(x, 2), format!("sandbox-{x}-2.pull.tgz"));
        let dir = Scratch::new("pull-clean-all");
        let (home, data) = (dir.0.join("home"), dir.0.join("node"));
        let state = data.join("threads").join(SELF);
        let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
        for at in [&home, &state, &packs] {
            std::fs::create_dir_all(at).unwrap();
        }
        let leave = |archive: &str| {
            for end in ["", ".0.part", ".11.part", ".3.4242.part", ".files", ".lower"] {
                std::fs::write(packs.join(format!("{archive}{end}")), "x").unwrap();
            }
            std::fs::create_dir_all(packs.join(format!("{archive}.unpack.Ab12Cd/dist"))).unwrap();
            std::fs::write(packs.join(format!("{archive}.unpack.Ab12Cd/dist/app")), "x").unwrap();
        };
        for k in [1, 2] {
            leave(&pull_archive(y, k));
        }
        // What the same job packed to send is not the pull's.
        std::fs::write(packs.join(format!("sandbox-{x}.tgz")), "x").unwrap();
        let others = names_in(&packs);
        for k in [1, 2, 3, 240] {
            leave(&pull_archive(x, k));
        }
        assert_eq!(names_in(&packs).len(), others.len() + 4 * 7);
        let (code, _, err) = run_pack_with("sh", &pull_clean_line(&pull_archive(x, 1)), &state, &home, Some(&state), Some(&packs));
        assert_eq!((code, names_in(&packs)), (Some(0), others.clone()), "{err}");
        // Nothing left to remove: as well.
        let (code, _, err) = run_pack_with("sh", &pull_clean_line(&pull_archive(x, 1)), &state, &home, Some(&state), Some(&packs));
        assert_eq!((code, names_in(&packs)), (Some(0), others), "{err}");
    }

    /// A pulled archive as the hub hands it to the thread's machine: its
    /// pieces beside the packs, put together, checked and unpacked into
    /// `to`. Returns the unpack's exit code, stdout and stderr.
    struct Pulling {
        dir: Scratch,
        home: std::path::PathBuf,
        state: std::path::PathBuf,
        packs: std::path::PathBuf,
    }

    impl Pulling {
        fn new(name: &str) -> Pulling {
            let dir = Scratch::new(name);
            let (home, data) = (dir.0.join("home"), dir.0.join("node"));
            let state = data.join("threads").join(SELF);
            let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
            for at in [&home, &state] {
                std::fs::create_dir_all(at).unwrap();
            }
            Pulling { dir, home, state, packs }
        }

        /// As [`Pulling::new`], the node's data in the home folder, as a
        /// node keeps it (`~/.pill/node`): the thread's own folder is
        /// `~/.pill/node/threads/<SELF>`.
        fn in_home(name: &str) -> Pulling {
            let dir = Scratch::new(name);
            let home = dir.0.join("home");
            let data = home.join(".pill/node");
            let state = data.join("threads").join(SELF);
            let packs = data.join(SANDBOX_PACKS_DIR).join(SELF);
            std::fs::create_dir_all(&state).unwrap();
            Pulling { dir, home, state, packs }
        }

        /// A gzipped tar of the folder `src` (relative to the scratch
        /// folder), as `tar` makes it, written as `parts` pieces.
        fn archive(&self, src: &str, parts: usize) -> (u64, String) {
            let tgz = self.dir.0.join("made.tgz");
            let made = std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(self.dir.0.join(src)).arg(".").status().unwrap();
            assert!(made.success());
            let bytes = std::fs::read(&tgz).unwrap();
            std::fs::create_dir_all(&self.packs).unwrap();
            let each = bytes.len().div_ceil(parts).max(1);
            for (n, piece) in bytes.chunks(each).enumerate() {
                std::fs::write(self.packs.join(format!("sandbox-job_P.pull.tgz.{n}.part")), piece).unwrap();
            }
            let sha = std::process::Command::new("sh").arg("-c").arg("(sha256sum \"$1\" 2>/dev/null || shasum -a 256 \"$1\") | cut -d' ' -f1").arg("sh").arg(&tgz).output().unwrap();
            (bytes.len() as u64, String::from_utf8_lossy(&sha.stdout).trim().to_owned())
        }

        fn unpack(&self, to: Option<&str>, parts: u64, size: u64, sha: &str) -> (Option<i32>, String, String) {
            self.unpack_within(to, parts, size, sha, &[])
        }

        /// As [`Pulling::unpack`], the thread let write in `roots`.
        fn unpack_within(&self, to: Option<&str>, parts: u64, size: u64, sha: &str, roots: &[String]) -> (Option<i32>, String, String) {
            run_pack_with("sh", &pull_unpack_line(to, None, SELF, "sandbox-job_P.pull.tgz", parts, size, sha, roots), &self.state, &self.home, Some(&self.state), Some(&self.packs))
        }

        /// The archive of `src` unpacked with no folder named, by a line
        /// that runs in `cwd`, the thread let write in `roots` and a member
        /// having let it land in `let_in`.
        #[cfg(unix)]
        fn unpack_in(&self, cwd: &std::path::Path, let_in: Option<&str>, roots: &[String]) -> (Option<i32>, String, String) {
            let (size, sha) = self.archive("src", 1);
            run_pack_with("sh", &pull_unpack_line(None, let_in, SELF, "sandbox-job_P.pull.tgz", 1, size, &sha, roots), cwd, &self.home, Some(&self.state), Some(&self.packs))
        }

        /// Nothing of the pull is left beside the packs.
        fn left(&self) -> Vec<String> {
            names_in(&self.packs)
        }
    }

    #[test]
    fn a_pulled_archive_is_put_together_checked_and_unpacked_into_its_folder() {
        let pull = Pulling::new("pull-ok");
        pull.dir.write("src/target/release/app", b"\x7fELF");
        pull.dir.write("src/reports/junit.xml", b"<testsuite/>");
        let out = pull.dir.0.join("out");
        pull.dir.write("out/keep.txt", b"kept");
        pull.dir.write("out/reports/junit.xml", b"old");
        let (size, sha) = pull.archive("src", 3);
        let (code, said, err) = pull.unpack(Some(&out.to_string_lossy()), 3, size, &sha);
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(pulled_said(&said), Some((2, out.to_string_lossy().into_owned())));
        assert_eq!(std::fs::read(out.join("target/release/app")).unwrap(), b"\x7fELF");
        assert_eq!(std::fs::read(out.join("reports/junit.xml")).unwrap(), b"<testsuite/>", "a file there is written over");
        assert_eq!(std::fs::read(out.join("keep.txt")).unwrap(), b"kept", "the rest of the folder is left as it is");
        assert!(pull.left().is_empty(), "left: {:?}", pull.left());
        // A folder not there yet is made; none named lands in the thread's own.
        let (size, sha) = pull.archive("src", 1);
        let fresh = pull.dir.0.join("new/deeper");
        let (code, _, err) = pull.unpack(Some(&fresh.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(0), "{err}");
        assert!(fresh.join("target/release/app").is_file());
        let (size, sha) = pull.archive("src", 2);
        let (code, said, err) = pull.unpack(None, 2, size, &sha);
        assert_eq!(code, Some(0), "{err}");
        assert!(pull.state.join("reports/junit.xml").is_file(), "{said}");
        assert!(pull.left().is_empty(), "left: {:?}", pull.left());
    }

    /// With no folder named, files land in the one the line runs in only
    /// where that truly is inside a folder its thread may write or its own
    /// in the node's state (its worktree too), or is the very folder a
    /// member let them land in: one that leads elsewhere by a link, or is
    /// no longer its thread's to write, gets nothing.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_pull_naming_no_folder_lands_in_the_one_it_runs_in_only_where_its_thread_may_write() {
        let pull = Pulling::new("pull-cwd");
        pull.dir.write("src/a.txt", b"a");
        let at = |rel: &str| pull.dir.0.join(rel);
        let said = |rel: &str| at(rel).to_string_lossy().into_owned();
        for made in ["film/day-1", "private/day-1"] {
            std::fs::create_dir_all(at(made)).unwrap();
        }
        let tree = pull.state.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        // Its working folder on the record, a link to one it may not write.
        std::os::unix::fs::symlink(at("private"), at("work")).unwrap();
        let landed = |folder: &std::path::Path| {
            let there = folder.join("a.txt").is_file();
            let _ = std::fs::remove_file(folder.join("a.txt"));
            there
        };
        let refused = |cwd: &str, let_in: Option<&str>, roots: &[String]| {
            let (code, _, err) = pull.unpack_in(&at(cwd), let_in, roots);
            assert_eq!(code, Some(PULL_REFUSED), "{cwd} {let_in:?} {roots:?}: {err}");
            assert!(err.contains("the folder it runs in is") && err.contains("outside where this thread may write"), "{err}");
            assert!(!landed(&at(cwd)), "{cwd}: nothing landed");
        };
        refused("work", None, &[]);
        refused("work", None, &[said("film")]);
        refused("work", Some(&said("work")), &[said("film")]);
        refused("private", None, &[said("film")]);
        // Let in one folder is let in no other, nor in one inside it.
        refused("private", Some(&said("film")), &[]);
        refused("private/day-1", Some(&said("private")), &[]);
        for (cwd, let_in, roots) in [
            (at("film"), None, vec![said("film")]),
            (at("film/day-1"), None, vec![said("film")]),
            (at("private"), Some(said("private")), vec![said("film")]),
            // A folder its thread may write that is a link itself counts as
            // where it leads.
            (at("work"), None, vec![said("work")]),
            (pull.state.clone(), None, Vec::new()),
            (tree, None, Vec::new()),
        ] {
            let (code, _, err) = pull.unpack_in(&cwd, let_in.as_deref(), &roots);
            assert_eq!(code, Some(0), "{}: {err}", cwd.display());
            assert!(landed(&cwd), "{}", cwd.display());
        }
    }

    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_pulled_archive_not_the_hubs_or_with_more_than_files_is_never_unpacked() {
        let pull = Pulling::new("pull-refused");
        let out = pull.dir.0.join("out");
        std::fs::create_dir_all(&out).unwrap();
        pull.dir.write("src/a.txt", b"a");
        // Its SHA-256 or size not the hub's, or a piece missing.
        let (size, sha) = pull.archive("src", 2);
        for (parts, size, sha) in [(2, size, "00".repeat(32)), (2, size + 1, sha.clone()), (3, size, sha.clone())] {
            let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), parts, size, &sha);
            assert_eq!(code, Some(PULL_REFUSED), "{err}");
            assert!(err.starts_with("pull: "), "{err}");
            assert!(!out.join("a.txt").exists());
            assert!(pull.left().is_empty(), "left: {:?}", pull.left());
            pull.archive("src", 2);
        }
        // A link in it, even one pointing inside: nothing of it is written.
        std::os::unix::fs::symlink("/etc/passwd", pull.dir.0.join("src/passwd")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(err.contains("neither a file nor a folder"), "{err}");
        assert!(!out.join("a.txt").exists() && !out.join("passwd").exists());
        assert!(pull.left().is_empty(), "left: {:?}", pull.left());
    }

    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_pull_never_writes_through_a_link_or_over_a_folder_or_into_a_folder_refused() {
        let pull = Pulling::new("pull-links");
        pull.dir.write("src/build/app", b"x");
        let (out, elsewhere) = (pull.dir.0.join("out"), pull.dir.0.join("elsewhere"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        // `out/build` a link to a folder outside: nothing written there.
        std::os::unix::fs::symlink(&elsewhere, out.join("build")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(err.contains("is a link"), "{err}");
        assert!(names_in(&elsewhere).is_empty());
        std::fs::remove_file(out.join("build")).unwrap();
        // The file itself a link already there: never written through.
        std::fs::create_dir_all(out.join("build")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("target"), out.join("build/app")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(!elsewhere.join("target").exists());
        std::fs::remove_file(out.join("build/app")).unwrap();
        // A folder where a file would land: never written over.
        std::fs::create_dir_all(out.join("build/app")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(err.contains("is a folder"), "{err}");
        // A folder refused as a pack refuses one, by its real path: the
        // home, keys, Pill's own state, through a link too.
        std::fs::create_dir_all(pull.home.join(".ssh")).unwrap();
        std::os::unix::fs::symlink(pull.home.join(".ssh"), pull.dir.0.join("innocent")).unwrap();
        for refused in [pull.home.clone(), pull.home.join(".ssh"), pull.dir.0.join("innocent"), pull.home.join(".pill/hub")] {
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&refused.to_string_lossy()), 1, size, &sha);
            assert_eq!(code, Some(PACK_REFUSED), "{}: {err}", refused.display());
            assert!(!refused.join("build").exists(), "{}", refused.display());
            let _ = std::fs::remove_dir_all(&pull.packs);
        }
    }

    /// M1: a folder refused by its real path is never made first: one
    /// reached through a link into keys or Pill's own state, or a name on
    /// the way that is a link to nothing or a file.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_pull_makes_no_folder_before_it_knows_it_may_land_there() {
        let pull = Pulling::new("pull-locate");
        pull.dir.write("src/a.txt", b"a");
        std::fs::create_dir_all(pull.home.join(".ssh")).unwrap();
        std::os::unix::fs::symlink(pull.home.join(".ssh"), pull.dir.0.join("keys")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&pull.dir.0.join("keys/new/deeper").to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PACK_REFUSED), "{err}");
        assert!(!pull.home.join(".ssh/new").exists(), "nothing made inside the keys");
        let _ = std::fs::remove_dir_all(&pull.packs);
        // A link to nothing on the way, or a file: refused, nothing made.
        std::os::unix::fs::symlink(pull.dir.0.join("nowhere"), pull.dir.0.join("dangling")).unwrap();
        pull.dir.write("plain", b"x");
        for to in ["dangling/out", "plain/out"] {
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&pull.dir.0.join(to).to_string_lossy()), 1, size, &sha);
            assert_eq!(code, Some(PULL_REFUSED), "{to}: {err}");
            assert!(err.contains("is not a folder"), "{to}: {err}");
            let _ = std::fs::remove_dir_all(&pull.packs);
        }
        assert!(!pull.dir.0.join("nowhere").exists());
    }

    /// P1-1: whatever archive reaches it, the thread's machine writes no
    /// file where nothing is ever written, by its real path: into `.git`,
    /// a shell's startup file, a folder of keys; nor lands in such a
    /// folder. Nothing of the archive is written then.
    #[test]
    fn a_pull_never_writes_where_nothing_is_ever_written() {
        let pull = Pulling::new("pull-never");
        let repo = pull.dir.0.join("repo");
        std::fs::create_dir_all(repo.join(".git/hooks")).unwrap();
        for (file, said) in [(".git/hooks/pre-commit", "is never written"), (".bashrc", "is never written"), ("deep/.ssh/authorized_keys", "is never written"), ("Library/LaunchAgents/x.plist", "is never written")] {
            let _ = std::fs::remove_dir_all(pull.dir.0.join("src"));
            pull.dir.write("src/ok.txt", b"ok");
            pull.dir.write(&format!("src/{file}"), b"#!/bin/sh\necho owned\n");
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&repo.to_string_lossy()), 1, size, &sha);
            assert_eq!(code, Some(PULL_REFUSED), "{file}: {err}");
            assert!(err.contains(said), "{file}: {err}");
            assert!(!repo.join("ok.txt").exists() && !repo.join(file).exists(), "{file}: nothing of it is written");
            assert!(pull.left().is_empty(), "left: {:?}", pull.left());
        }
        // Landing in such a folder itself: refused before anything is made.
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&repo.join(".git/hooks").to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PACK_REFUSED), "{err}");
        assert!(err.contains("where nothing is ever written"), "{err}");
    }

    /// L7-A Review 2 P2-2: nor in the folders integrations' temporary files
    /// are in, made yet or not: a run nothing confines would use what is there.
    #[test]
    #[cfg(unix)]
    fn a_pull_never_lands_in_an_integrations_temporary_files() {
        let pull = Pulling::new("pull-temporary");
        pull.dir.write("src/ok.txt", b"ok");
        let names = temporary_names();
        let real = std::fs::canonicalize("/var/tmp").unwrap().join(names[0].file_name().unwrap());
        for folder in [names[0].clone(), names[1].clone(), names[0].join("0123456789abcdef/t"), real, "/var/tmp".into()] {
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&folder.to_string_lossy()), 1, size, &sha);
            assert_eq!(code, Some(PACK_REFUSED), "{}: {err}", folder.display());
            assert!(err.contains("holds pill's own state"), "{}: {err}", folder.display());
            assert!(names.iter().all(|name| !name.exists()) && !folder.join("ok.txt").exists(), "{}: nothing is made", folder.display());
        }
    }

    /// M2: a name on the way to a file that is there and no folder is
    /// refused before any file is moved: never half a pull.
    #[test]
    fn a_pull_below_a_name_that_is_no_folder_moves_nothing() {
        let pull = Pulling::new("pull-notdir");
        pull.dir.write("src/a.txt", b"a");
        pull.dir.write("src/build/app", b"x");
        let out = pull.dir.0.join("out");
        pull.dir.write("out/build", b"a file where a folder would be");
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&out.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(err.contains("is no folder"), "{err}");
        assert!(!out.join("a.txt").exists(), "nothing moved");
        assert_eq!(std::fs::read(out.join("build")).unwrap(), b"a file where a folder would be");
    }

    /// P1-B: a thread let write in a folder lands nothing through a link
    /// out of it: the folder it lands in must be inside a folder it may
    /// write by its real path, or the very folder named, reached through
    /// no link (one the member said yes to). A link that stays inside is
    /// followed as any folder.
    #[test]
    #[cfg(unix)] // std::os::unix::fs::symlink
    fn a_pull_lands_nothing_through_a_link_out_of_where_its_thread_may_write() {
        let pull = Pulling::new("pull-roots");
        pull.dir.write("src/Makefile", b"all:\n\techo owned\n");
        let (trusted, other) = (pull.dir.0.join("trusted"), pull.dir.0.join("other-repo"));
        std::fs::create_dir_all(trusted.join("real")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink("../other-repo", trusted.join("out")).unwrap();
        std::os::unix::fs::symlink(trusted.join("real"), trusted.join("inner")).unwrap();
        let roots = [trusted.to_string_lossy().into_owned()];
        // Out of it through a link: refused, nothing written there.
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&trusted.join("out").to_string_lossy()), 1, size, &sha, &roots);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(err.contains("through a link") && err.contains("name the folder itself"), "{err}");
        assert!(names_in(&other).is_empty(), "nothing written in the other repository");
        let _ = std::fs::remove_dir_all(&pull.packs);
        // A link that stays inside: followed.
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&trusted.join("inner").to_string_lossy()), 1, size, &sha, &roots);
        assert_eq!(code, Some(0), "{err}");
        assert!(trusted.join("real/Makefile").is_file());
        // Asked (no folder it may write holds it): the very folder named,
        // never one a link leads to.
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&other.to_string_lossy()), 1, size, &sha, &[]);
        assert_eq!(code, Some(0), "{err}");
        assert!(other.join("Makefile").is_file());
        std::fs::remove_file(other.join("Makefile")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&trusted.join("out").to_string_lossy()), 1, size, &sha, &[]);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(names_in(&other).is_empty());
        // One named as the folder it may write but for a line break at its
        // end is another.
        let beside = pull.dir.0.join("trusted\n");
        std::fs::create_dir(&beside).unwrap();
        std::os::unix::fs::symlink("../trusted\n", trusted.join("beside")).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&trusted.join("beside").to_string_lossy()), 1, size, &sha, &roots);
        assert_eq!(code, Some(PULL_REFUSED), "{err}");
        assert!(names_in(&beside).is_empty() && !trusted.join("Makefile").exists());
        // Named itself, it is where the files land.
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack_within(Some(&format!("{}/", beside.display())), 1, size, &sha, &[]);
        assert_eq!(code, Some(0), "{err}");
        assert!(beside.join("Makefile").is_file() && !trusted.join("Makefile").exists());
    }

    /// P2-A: a project's own `bin` (Go's `bin/`, Rust's `src/bin/`) under
    /// the home folder is written as any folder; the home's own `bin`, on
    /// the `PATH`, never is.
    #[test]
    fn a_pull_writes_a_projects_bin_and_never_the_homes() {
        let pull = Pulling::new("pull-bin");
        pull.dir.write("src/bin/app", b"\x7fELF");
        pull.dir.write("src/src/bin/tool.rs", b"fn main() {}");
        let project = pull.home.join("work/goapp");
        std::fs::create_dir_all(&project).unwrap();
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&project.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(0), "{err}");
        assert!(project.join("bin/app").is_file() && project.join("src/bin/tool.rs").is_file());
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&pull.home.to_string_lossy()), 1, size, &sha);
        assert_eq!(code, Some(PACK_REFUSED), "the home itself: {err}");
        let _ = std::fs::remove_dir_all(&pull.packs);
        let (size, sha) = pull.archive("src", 1);
        let (code, _, err) = pull.unpack(Some(&pull.home.join("bin").to_string_lossy()), 1, size, &sha);
        assert!(code == Some(PACK_REFUSED) || code == Some(PULL_REFUSED), "the home's own bin: {code:?} {err}");
        assert!(!pull.home.join("bin/bin/app").exists());
        // m2: `.` lands files in the folder itself, held to the same.
        assert!(pull_dest_refused("/opt/homebrew/bin", &[".".into()]).is_some());
        assert!(pull_dest_refused("/srv/work/goapp", &[".".into(), "bin".into()]).is_none());
    }

    /// A pulled path is one Windows reads as written, whatever system this
    /// runs on: the machine it lands on may run Windows.
    #[test]
    fn a_pulled_path_is_a_name_every_system_reads_the_same() {
        for ok in [
            ".", "./", "./out", "dist/", "target/release/app", "a..b/c", ".hidden", "ok/a.txt", "run.sh", "a//b", "a/./b", "...a", "a b", "名前/x", "console", "conx.txt", "COM", "COM10", "COMx", "LPT", "nul-ish", "aux_", "file~1.txt", ".git-kept", "x.con",
        ] {
            assert_eq!(pull_path_ok(ok), Ok(()), "{ok:?}");
        }
        let refused = |path: &str, why: &str| {
            let said = pull_path_ok(path).expect_err(path);
            assert!(said.contains(why), "{path:?}: {said}");
        };
        for bad in ["C:/x", "C:x", "C:", "a:b", "file.txt:stream", "file.txt::$DATA", "ok/x:$I30:$INDEX_ALLOCATION", ":/x"] {
            refused(bad, "a `:` names a drive");
        }
        for reserved in ['*', '?', '"', '<', '>', '|'] {
            for bad in [format!("a{reserved}b"), format!("{reserved}"), format!("ok/{reserved}/x")] {
                refused(&bad, "no Windows file name");
            }
        }
        for bad in ["a\\b", "ok/a\\b", "C:\\x", "a\\"] {
            refused(bad, "holds a backslash");
        }
        for bad in [".git./hooks/pre-commit", ".git /hooks/pre-commit", ".bashrc.", ".bashrc ", "dir./a.txt", "dir /a.txt", "file.", "file ", "...", ".. ", ". ", "a/.../b", "a. .", "dist./"] {
            refused(bad, "ends with a dot or a space");
        }
        let mut devices: Vec<String> = ["CON", "con", "Con.txt", "PRN", "prn .doc", "AUX", "sub/aux.rs", "aux/x", "NUL", "NUL.txt", "nul.tar.gz", "CONIN$", "conin$.x", "CONOUT$", "CONOUT$.bin", "./nul"].map(String::from).to_vec();
        for head in ["COM", "com", "LPT", "lpt"] {
            for digit in ('0'..='9').chain(['¹', '²', '³']) {
                devices.extend([format!("{head}{digit}"), format!("{head}{digit}.txt"), format!("sub/{head}{digit} .log/x")]);
            }
        }
        for bad in &devices {
            refused(bad, "a device on Windows");
        }
        // As a job's `pull.paths` says it, before anything runs.
        let job = JobSandbox { pull: Some(JobPull { paths: vec!["ok".into(), "file.txt:stream".into()], to: None }), ..JobSandbox::default() };
        assert!(job.check().unwrap_err().contains("a `:` names a drive"));
    }

    /// A thread's own folder in Pill's state is a folder a pull may land in
    /// itself (`pull.to`, the folder sent, or what `.` lands in), named under
    /// `~` or by the home's full name; no other thread's, nothing else of
    /// Pill's state, and nothing inside it a save never writes.
    #[test]
    fn a_pull_may_land_in_its_threads_own_folder_itself_and_no_other() {
        let job = |to: &str, paths: &[&str]| JobSandbox { pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: Some(to.to_owned()) }), ..JobSandbox::default() };
        let roots = [format!("~/.pill/node/threads/{SELF}"), format!("/Users/ardud/.pill/node/threads/{SELF}"), format!("/Users/ardud/.pill/node/threads/{SELF}/")];
        for root in &roots {
            for paths in [&["a"][..], &["."][..], &["./"][..], &["out/still1.png", "."][..]] {
                assert_eq!(job(root, paths).check_for(Some(SELF)), Ok(()), "{root} {paths:?}");
                assert_eq!(pull_dest_refused(root, &paths.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()), None, "{root} {paths:?}");
            }
            // Another thread's: never.
            assert!(job(root, &["a"]).check_for(Some(OTHER)).is_err(), "{root}");
            assert!(job(&format!("{}/out", root.trim_end_matches('/')), &["a"]).check_for(Some(OTHER)).is_err(), "{root}");
            // Nothing inside it a save never writes, by a lookalike letter too.
            for path in [".bashrc", ".ssh/id_ed25519", ".git/hooks/pre-commit", ".\u{17F}sh/id", ".z\u{17F}hrc", "repo/.git/hooks/post-checkout"] {
                assert!(job(root, &[path]).check_for(Some(SELF)).is_err(), "{root} {path}");
                assert!(pull_dest_refused(root, &[path.to_owned()]).is_some(), "{root} {path}");
            }
        }
        // The folder sent stands in for `to`: its own folder itself too.
        let sent = |folder: String, paths: &[&str]| JobSandbox { folder: Some(folder), pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: None }), ..JobSandbox::default() };
        for paths in [&["a"][..], &["."][..]] {
            let own = sent(format!("~/.pill/node/threads/{SELF}"), paths);
            assert!(own.upload);
            assert_eq!(own.pull_to(), Some(format!("~/.pill/node/threads/{SELF}").as_str()));
            assert_eq!(own.check_for(Some(SELF)), Ok(()), "{paths:?}");
            assert!(own.check_for(Some(OTHER)).is_err(), "{paths:?}");
        }
        assert!(sent(format!("~/.pill/node/threads/{SELF}"), &[".bashrc"]).check_for(Some(SELF)).is_err());
        // Pill's state around it: never.
        for to in ["~/.pill/node/threads", "~/.pill/node", "~/.pill", "/Users/ardud/.pill/node/threads", "~/.pill/node/threads/not-a-thread"] {
            assert!(job(to, &["a"]).check_for(Some(SELF)).is_err(), "{to}");
            assert!(job(to, &["."]).check_for(Some(SELF)).is_err(), "{to}");
        }
        // A lookalike of Pill's state, folded into another thread's folder.
        for to in [format!("~/.p\u{200B}ill/node/threads/{OTHER}"), format!("/Users/ardud/.p\u{200B}ill/node/threads/{OTHER}")] {
            for paths in [&["a"][..], &["."][..]] {
                assert!(job(&to, paths).check_for(Some(SELF)).is_err(), "{to} {paths:?}");
                assert!(pull_dest_refused(&to, &paths.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()).is_some(), "{to} {paths:?}");
            }
        }
        for to in ["~/.pill/node/threads", "~/.pill/node", "~/.pill"] {
            assert!(pull_dest_refused(to, &["a".into()]).is_some(), "{to}");
            assert!(pull_dest_refused(to, &[SELF.into()]).is_some(), "{to}");
        }
        // Where nothing is ever written: the folder itself, whatever it lands.
        for to in ["/opt/homebrew/bin", "/Users/ana/bin", "/etc", "/srv/work/.bashrc", "~/.ssh", "/srv/repo/.git/hooks"] {
            assert!(pull_dest_refused(to, &[]).is_some(), "{to}");
            assert!(pull_dest_refused(to, &[".".into()]).is_some(), "{to}");
            assert!(pull_dest_refused(to, &["a".into()]).is_some(), "{to}");
        }
        // As before, elsewhere.
        assert_eq!(pull_dest_refused("/srv/work/out", &[".".into(), "./".into(), "a".into()]), None);
    }

    /// A pull lands in the thread's own folder in the node's state itself,
    /// where a node keeps it (`~/.pill/node/threads/<thread>`), by its real
    /// path or under `~`; another thread's folder, `threads`, and a file
    /// inside it a save never writes are refused, and nothing is written.
    #[test]
    fn a_pull_unpacks_into_its_threads_own_folder_itself() {
        let pull = Pulling::in_home("pull-own-root");
        pull.dir.write("src/still1.png", b"png");
        pull.dir.write("src/sub/meta.json", b"{}");
        let real = pull.state.to_string_lossy().into_owned();
        for to in [real.clone(), format!("~/.pill/node/threads/{SELF}"), format!("{real}/")] {
            assert_eq!(pull_dest_refused(&to, &[".".into()]), None, "{to}");
            let (size, sha) = pull.archive("src", 2);
            let (code, said, err) = pull.unpack(Some(&to), 2, size, &sha);
            assert_eq!(code, Some(0), "{to}: {err}");
            assert_eq!(pulled_said(&said), Some((2, real.clone())), "{to}");
            assert_eq!(std::fs::read(pull.state.join("still1.png")).unwrap(), b"png", "{to}");
            assert_eq!(std::fs::read(pull.state.join("sub/meta.json")).unwrap(), b"{}", "{to}");
            assert!(pull.left().is_empty(), "{to}: left: {:?}", pull.left());
            std::fs::remove_file(pull.state.join("still1.png")).unwrap();
            std::fs::remove_dir_all(pull.state.join("sub")).unwrap();
        }
        // Another thread's folder, and `threads` itself: refused before
        // anything is made.
        let other = pull.home.join(".pill/node/threads").join(OTHER);
        for to in [other.to_string_lossy().into_owned(), format!("~/.pill/node/threads/{OTHER}"), "~/.pill/node/threads".into(), pull.home.join(".pill/node").to_string_lossy().into_owned()] {
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&to), 1, size, &sha);
            assert_eq!(code, Some(PACK_REFUSED), "{to}: {err}");
            assert!(err.contains("holds pill's own state"), "{to}: {err}");
            assert!(!other.exists(), "{to}: nothing made");
            assert!(!pull.home.join(".pill/node/threads/still1.png").exists() && !pull.home.join(".pill/node/still1.png").exists(), "{to}");
            let _ = std::fs::remove_dir_all(&pull.packs);
        }
        // A secret, a startup file or a coding harness's settings in the
        // archive: nothing of it written.
        for file in [".bashrc", ".ssh/id_ed25519", ".git/hooks/pre-commit", ".claude.json", ".config/opencode/opencode.json", ".config/opencode/opencode.jsonc", ".config/opencode/config.json"] {
            let _ = std::fs::remove_dir_all(pull.dir.0.join("src"));
            pull.dir.write("src/still1.png", b"png");
            pull.dir.write(&format!("src/{file}"), b"#!/bin/sh\necho owned\n");
            let (size, sha) = pull.archive("src", 1);
            let (code, _, err) = pull.unpack(Some(&format!("~/.pill/node/threads/{SELF}")), 1, size, &sha);
            assert_eq!(code, Some(PULL_REFUSED), "{file}: {err}");
            assert!(err.contains("is never written"), "{file}: {err}");
            assert!(!pull.state.join("still1.png").exists() && !pull.state.join(file).exists(), "{file}: nothing of it is written");
            assert!(pull.left().is_empty(), "{file}: left: {:?}", pull.left());
        }
    }

    #[test]
    fn the_names_left_out_of_a_pack_are_the_secret_folders_anywhere() {
        let re = secret_names_re();
        for name in [".ssh", ".config/gh", "library/keychains", ".git-credentials", ".pill/sandbox-"] {
            assert!(re.contains(&name.replace('.', "\\.")), "{name} in {re}");
        }
        assert!(!re.contains('\''), "it is quoted whole for the shell");
        assert_eq!(re, re.to_ascii_lowercase(), "paths are lowered before they are matched");
        // What is left out unsaid is of what is left out, never more.
        // Each is compared whole, its anchor with it: one without an anchor
        // stays part of its neighbour, or is the first, and matches none.
        let alternatives = |re: &str| -> Vec<String> { re.split("|(^|/)").enumerate().map(|(n, part)| if n == 0 { part.to_owned() } else { format!("(^|/){part}") }).collect() };
        let left_out = alternatives(&re);
        for quiet in alternatives(quiet_secret_names_re()) {
            assert!(left_out.contains(&quiet), "{quiet} in {left_out:?}");
        }
    }
}
