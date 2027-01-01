//! Runs an integration's program: argument vectors only, one profile kept
//! apart from the next, no telemetry, bounded, and with secrets scrubbed
//! from what comes back.
//!
//! - **No shell, ever.** The program is started directly with its
//!   arguments ([`tokio::process::Command::args`]), from an absolute path
//!   (the installed, pinned binary), checked by name and by what it really
//!   is once links are followed: a shell or launcher (`sh`, `cmd`, `npx`,
//!   `env`, ...) is refused, and an interpreter only runs the script the
//!   manifest pins. Arguments are never joined into a command line, so `;`,
//!   `$(...)` and backticks are just bytes.
//! - **A pinned script comes from the package, never the profile.** The
//!   program runs in the profile's folder, which it can write to, so an
//!   interpreter's `./script` is never left for it to resolve there: it is
//!   rewritten to the script's real, absolute path inside
//!   [`ExecRequest::package_dir`] (links followed, refused if they lead out
//!   of the package, or if the package overlaps the profiles or the working
//!   folder), and refused when there is no package folder. The interpreter
//!   is also told to skip what it would read from there or from the user,
//!   by the flags of the interpreter the program itself is (its name as
//!   given and once links are followed; never `runtime.command` alone, so
//!   a native program a manifest calls `deno` is never handed `run`):
//!   Python runs a script with `-s` (no user site-packages, so no planted
//!   `*.pth`; the script's own folder, the package, stays first on
//!   `sys.path`) and `-m module` with `-I` (the working folder is never on
//!   `sys.path`; `PYTHON*` variables are ignored on those runs), and
//!   `Rscript` with `--no-init-file --no-environ` (no `.Rprofile` or
//!   `.Renviron` from the working folder or the user, so no `R_LIBS_USER`
//!   from there either), and `deno` with `run --no-config` (no `deno.json`
//!   or `deno.jsonc`, and so no import map, found from the working folder).
//!   TypeScript runners (`tsx`, `ts-node`, `esno`, `vite-node`, ...) are
//!   refused outright: they compile under the working folder's
//!   `tsconfig.json`. So are runners that keep reading their own options
//!   or more scripts after a pinned one (`R`, `erl`, `jshell`, `kotlin`,
//!   `scala`, `scala-cli`), and the JDK's other launchers (`javaw`,
//!   `jrunscript`, `jjs`, `jdb`).
//!
//!   **Residual:** some interpreters still read code or configuration
//!   from the working folder that no flag pill passes turns off: `bun`
//!   reads `bunfig.toml` (its `preload` runs before the script);
//!   `lua`/`luajit` look for modules in `./?.lua` and `./?.so` (LuaJIT and
//!   Lua 5.1 before anything else, Lua 5.2 and later after the system
//!   folders, so only a module those lack); `java`'s default class path is
//!   `.` (never under a pinned `-jar`, which reads the JAR and its
//!   manifest's `Class-Path` alone), and on macOS and Windows HotSpot puts
//!   `.` on `java.library.path` whatever it runs; PHP's default `include_path` starts with `.`; and `irb` reads
//!   `./.irbrc`. A program that writes such a file into its profile folder
//!   steers its next run. Run them with a `cwd` pill controls, or prefer a
//!   native build.
//! - **The working folder is never where the program lives.** Whether it
//!   is `cwd` or the profile's folder, it may not be, hold or sit inside the
//!   package folder, the folder the program is in (as named and once links
//!   are followed), or the folder an npm install's `node_modules` sits in:
//!   what a program writes where it runs never lands beside what runs next.
//!   The profiles folder is held to the same rule on every run, whatever
//!   `cwd` is (the profile's `XDG_*`, config folder and tokens are written
//!   there), and is checked before any folder is made or made private.
//! - **Blocked subcommands** are checked on the exact argument vector about
//!   to run, before anything starts ([`check_blocked_subcommands`]): the
//!   words that pin an interpreter's script or module, and the profile's
//!   flag, are never read as subcommands.
//! - **Blocked flags** are checked the same way ([`check_blocked_flags`]),
//!   on the caller's words only: the flags pill adds (an interpreter's
//!   `-s`, the profile's flag) and the ones `runtime.args` pins are never
//!   refused, so a manifest can pin `--api-url=...` and block callers from
//!   passing their own.
//! - **Blocked value prefixes** ([`check_blocked_arg_prefixes`]): a caller's
//!   word, or a value inside it, may not start with one the manifest names
//!   (SeqKit's `|` and `http://`), for a program that reads a file name as
//!   a command or an address wherever it opens one. A level may have more
//!   (`runtime.tier_blocked_arg_prefixes`).
//! - **Blocked substrings** ([`check_blocked_arg_substrings`]): a caller's
//!   word may not hold one the manifest names anywhere (Stripe's `${`), for
//!   a program that expands a value mid-word.
//! - **Blocked unquoted names** ([`check_blocked_unquoted_names`]): a caller's
//!   word may not hold one the manifest names once its quotes and backslashes
//!   are passed over (FFmpeg's `data:`), for a program that unquotes a value
//!   itself.
//! - **Blocked flag value suffixes** ([`check_blocked_flag_value_suffixes`]):
//!   a value a caller passes to a flag the manifest names may not end in its
//!   suffix (Pandoc's `-t ./wlua`, a custom Lua writer without the dot), for
//!   a program that picks what to run from how a flag's value ends.
//! - **Blocked flag value substrings** ([`check_blocked_flag_value_substrings`]):
//!   a value a caller passes to a flag the manifest names may not hold one of
//!   its substrings (a `/` in the Azure CLI's `ad user show --id`), for a
//!   program that writes the value into an address as typed.
//! - **Flag value hosts** ([`check_flag_value_hosts`]): an address a caller
//!   passes to a flag the manifest names is at one of its hosts (`keyvault
//!   secret show --id`), for a program that sends the sign-in there.
//! - **Dotted flags** ([`check_blocked_dotted_flags`]): with
//!   `runtime.block_dotted_flags`, no caller word may be a dotted flag
//!   (`--sandbox.x=1`, `-s.x`, `-sandbox.x`), which a CLI whose parser
//!   nests dotted names (`yargs`) reads as a nested option past every
//!   exact-name blocked flag and pinned `runtime.args`.
//! - **Flag spellings** ([`check_blocked_flag_spellings`]): with
//!   `runtime.normalize_blocked_flags`, a caller's flag is matched against
//!   every long blocked flag by its normalized name as well
//!   ([`normalized_flag_name`]: accents folded, punctuation and line
//!   terminators dropped, any case), so `--allowNet`, `--allow_net`,
//!   `--allow.net` and `--àllow-net` are `--allow-net` to a parser that
//!   folds names, and `--L` is `-L`. One shared rule
//!   ([`pill_proto::integrations_exec::normalized_blocked_flag`]) held by
//!   the runner, the hub and the node alike, proxied runs included.
//! - **Older `argparse` clusters** ([`check_blocked_flags`]): with
//!   `runtime.argparse_clusters`, a one-letter blocked flag is matched in a
//!   caller's single-dash word after `=` too (`-m=b` passes `-b`), as
//!   CPython before 3.11.9 and 3.12.0 to 3.12.2 `argparse` reads a flag
//!   that takes no value. One shared rule
//!   ([`pill_proto::integrations_exec::argparse_blocked_flag`]) held by the
//!   runner, the hub and the node alike, proxied runs included.
//! - **Setup steps are the host's own** ([`exec_setup_step`]): the words a
//!   manifest declares for the owner's setup on the hosting machine
//!   (`extension_pair`'s `pair_args`, `pair_replace_args`, `revoke_args`,
//!   `revoke_one_args`, `smoke_test_args`, `smoke_cleanup_args`;
//!   `auth.test_args`, `auth.test_cleanup_args`, `auth.login_args`,
//!   `logout_args`, `probe_args`, `status_args`) are
//!   held to neither list: a manifest rightly blocks `daemon pair` for
//!   agents. Everything else about a run holds for them.
//! - **The environment is built, not inherited.** Lowest first: a few
//!   ambient variables ([`PASSTHROUGH_ENV`]), the manifest's opt-out
//!   `env_overrides`, the zero-telemetry baseline ([`TELEMETRY_BASELINE`]),
//!   then the profile's own variables and its secrets, which nothing can
//!   move or replace.
//! - **Secrets** reach the program only in its environment: never in its
//!   arguments, never on disk. Their raw, base64, URL-encoded and
//!   JSON-escaped forms are replaced with `[REDACTED]` in its output
//!   ([`SecretScrubber`]).
//! - **Bounds.** It runs in a process group of its own (Unix), killed whole
//!   on timeout and when the run ends, so helpers left in that group never
//!   outlive it (a helper that leaves it with `setsid()` can; it only loses
//!   its pipes). Once it exits, its pipes are drained for at most
//!   [`DRAIN_GRACE_MS`], so a backgrounded grandchild holding them cannot
//!   hold the run open. stdout and stderr are each kept to
//!   `max_output_bytes` (the rest is read and dropped). The tasks reading
//!   the pipes are aborted whenever the run ends, including when its future
//!   is dropped part-way: a helper that left the process group (`setsid()`)
//!   and still holds a pipe keeps no reader alive after the run, and its
//!   next write to the closed pipe fails.
//! - **Pill-owned roots.** `profiles_root` must be an absolute folder pill
//!   owns and no one else can write to (`0700`; it is made so on every
//!   run): the profile folders under it are where programs keep their
//!   state. None of them (the root, the integration's and profile's
//!   folders, and every folder the profile makes under them) may be a
//!   link, and each is kept apart from the package and the program's
//!   folders, before any is made or made private and again once they
//!   exist. `profiles_root` names a folder of its own (never `/`, never
//!   with `..`). On Unix the folders are made one at a time from
//!   `profiles_root`, each opened `O_NOFOLLOW` from its parent's
//!   descriptor and made `0700` through it (`fchmod`), so a link swapped
//!   in between the checks and the walk is refused, never followed;
//!   elsewhere they are made recursively. The files a variable names in
//!   the profile (its Git config, `profiles.file_envs`) are never links,
//!   folders, special files (FIFOs, sockets, devices) or hard links.
//!   Layout: never install a program or shim into the profiles
//!   folder or any folder above it (`~/.pill` when profiles live in
//!   `~/.pill/profiles`): the overlap is refused on every run, whatever
//!   `cwd` is. The node keeps `<data>/integrations/profiles/` apart from its
//!   installs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};

use pill_proto::integrations_exec::{
    blocked_arg_prefix, blocked_arg_substring, blocked_unquoted_name, blocked_flag_value_substring, blocked_flag_value_suffix, dotted_flag, flag_value_off_hosts, interpreter_family, is_flag_word, passes_argparse_cluster_flag, passes_flag, passes_normalized_flag, starts_with_flag,
    BlockedFlagValueSubstringRule, FlagValueHostRule,
};

use crate::installer::check_component;
use crate::integration::{check_env_override, env_name, is_dangerous_env, is_interpreter, is_shell, pins_script, program_base, reverse_dns, BlockedFlag, CapabilityTier, IntegrationManifest, ProfileIsolationStrategy, RuntimeMode};

/// Forced on every run, over the manifest's overrides: `pill-proto`'s one
/// list, the one the node's backstop (`env_reserved`) holds too.
pub use pill_proto::integrations_exec::TELEMETRY_BASELINE;

/// The variable Git reads its global config from, pointed into the
/// profile's own folder on every run.
pub const GIT_CONFIG_GLOBAL: &str = "GIT_CONFIG_GLOBAL";
/// The profile's folder that file is in.
pub const GIT_CONFIG_DIR: &str = "config";
/// Its name there.
pub const GIT_CONFIG_FILE: &str = "gitconfig";

/// The only ambient variables a program inherits.
pub const PASSTHROUGH_ENV: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "TMPDIR", "TMP", "TEMP", "SSL_CERT_FILE", "SSL_CERT_DIR", // Unix
    "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PATHEXT", "COMSPEC", // Windows
];

/// Secrets shorter than this are not scrubbed: they would mangle ordinary
/// words.
pub const MIN_SECRET_LEN: usize = 6;
/// What a scrubbed secret becomes.
pub const REDACTED: &str = "[REDACTED]";
/// The default hard timeout.
pub const DEFAULT_TIMEOUT_MS: u64 = 120_000;
/// The default cap on each of stdout and stderr.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// How long the pipes are read after the program exits, for what it wrote
/// last, before its process group is killed and the rest dropped.
pub const DRAIN_GRACE_MS: u64 = 2_000;

/// What can go wrong running an integration.
#[derive(Debug)]
pub enum RunnerError {
    /// A profile name that is not `^[a-z0-9][a-z0-9_-]{0,63}$`.
    InvalidProfile(String),
    /// The arguments run a subcommand the manifest blocks; `leading_flag`:
    /// the caller's words start with a flag, which may have hidden the
    /// real subcommand (the refusal says to put flags after it).
    Blocked { prefix: Vec<String>, leading_flag: bool },
    /// The caller's arguments pass a flag the manifest blocks.
    /// `argparse_tail`: passed only in a single-dash word's tail after `=`
    /// (`runtime.argparse_clusters`), so it is said with how to pass a
    /// value instead ([`pill_proto::integrations_exec::argparse_blocked_flag_reason`]).
    BlockedFlag { subcommand: Option<Vec<String>>, flag: String, argparse_tail: bool },
    /// A caller's word, or a value inside it, starts with a prefix the
    /// manifest blocks (`runtime.blocked_arg_prefixes`). The word itself is
    /// never kept: it may be a command line.
    BlockedArgPrefix { prefix: String },
    /// A caller's word holds a substring the manifest blocks
    /// (`runtime.blocked_arg_substrings`). The word itself is never kept:
    /// it may hold what the program would expand.
    BlockedArgSubstring { substring: String },
    /// A caller's word holds a name the manifest blocks, its quotes and
    /// backslashes passed over (`runtime.blocked_unquoted_names`). The word
    /// itself is never kept.
    BlockedUnquotedName { name: String },
    /// A value the caller passes to a flag ends in a suffix the manifest
    /// blocks for it (`runtime.blocked_flag_value_suffixes`). The value
    /// itself is never kept: it may name a file the program would run.
    /// The rule's delimiters and whether the value was attached to a short
    /// flag in its word are, so it is said as the hub and the node say it.
    BlockedFlagValueSuffix { flag: String, suffix: String, strip_after: Vec<String>, attached_short: bool },
    /// A value the caller passes to a flag (or, for a rule that names none,
    /// any word) holds a substring the manifest blocks for it
    /// (`runtime.blocked_flag_value_substrings`). The value is never kept.
    BlockedFlagValueSubstring { rule: BlockedFlagValueSubstringRule, substring: String },
    /// An address the caller passes to a flag is at none of the hosts the
    /// manifest names for it (`runtime.flag_value_hosts`). The value is never
    /// kept: an address may hold a key.
    FlagValueOffHosts { rule: FlagValueHostRule },
    /// A caller's word is a dotted flag (`--sandbox.x=1`) and the manifest
    /// refuses them (`runtime.block_dotted_flags`). The word itself is
    /// never kept: its value may be a secret.
    BlockedDottedFlag,
    /// The program is a shell or launcher.
    ShellRefused(String),
    /// The program is an interpreter whose script the manifest does not pin.
    InterpreterRefused(String),
    /// A secret's value is in the arguments, where `ps` would show it.
    SecretInArgv,
    /// A secret named as a variable it may not be.
    BadSecretName(String),
    /// The manifest or the request cannot be run this way.
    Invalid(String),
    /// It ran past its timeout and was killed, with its process group.
    Timeout { after_ms: u64 },
    /// It could not be started. A busy executable (`ETXTBSY` on Unix) is
    /// tried again first, so this can come after up to
    /// `min(400 ms, timeout_ms)` of retries.
    Spawn(io::Error),
    Io(io::Error),
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile(why) => write!(f, "invalid profile: {why}"),
            Self::Blocked { prefix, leading_flag } => f.write_str(&pill_proto::integrations_exec::blocked_subcommand_reason(prefix, "this integration", *leading_flag)),
            Self::BlockedFlag { subcommand, flag, argparse_tail: true } => {
                let rule = pill_proto::integrations_exec::BlockedFlagRule { subcommand: subcommand.clone(), flag: flag.clone() };
                f.write_str(&pill_proto::integrations_exec::argparse_blocked_flag_reason(&rule, "this integration"))
            }
            Self::BlockedFlag { subcommand: None, flag, .. } => write!(f, "the flag `{flag}` is blocked for this integration"),
            Self::BlockedFlag { subcommand: Some(prefix), flag, .. } => write!(f, "the flag `{flag}` is blocked for `{}` in this integration", prefix.join(" ")),
            Self::BlockedArgPrefix { prefix } => f.write_str(&pill_proto::integrations_exec::blocked_arg_prefix_reason(prefix, "This integration")),
            Self::BlockedArgSubstring { substring } => f.write_str(&pill_proto::integrations_exec::blocked_arg_substring_reason(substring, "This integration")),
            Self::BlockedUnquotedName { name } => f.write_str(&pill_proto::integrations_exec::blocked_unquoted_name_reason(name, "This integration")),
            Self::BlockedFlagValueSuffix { flag, suffix, strip_after, attached_short } => {
                let rule = pill_proto::integrations_exec::BlockedFlagValueSuffixRule { flag: flag.clone(), suffix: suffix.clone(), strip_after: strip_after.clone() };
                f.write_str(&pill_proto::integrations_exec::blocked_flag_value_suffix_reason(&rule, *attached_short, "This integration"))
            }
            Self::BlockedFlagValueSubstring { rule, substring } => f.write_str(&pill_proto::integrations_exec::blocked_flag_value_substring_reason(rule, substring, "This integration")),
            Self::FlagValueOffHosts { rule } => f.write_str(&pill_proto::integrations_exec::flag_value_off_hosts_reason(rule, "This integration")),
            Self::BlockedDottedFlag => f.write_str(&pill_proto::integrations_exec::dotted_flag_reason("This integration")),
            Self::ShellRefused(program) => write!(f, "{program:?} is a shell or launcher: integrations run their own program, argv only"),
            Self::InterpreterRefused(program) => write!(f, "{program:?} is an interpreter and the manifest pins no script for it"),
            Self::SecretInArgv => f.write_str("a secret is in the arguments: secrets reach the program only in its environment"),
            Self::BadSecretName(why) => write!(f, "secret name refused: {why}"),
            Self::Invalid(why) => f.write_str(why),
            Self::Timeout { after_ms } => write!(f, "killed after {after_ms} ms"),
            Self::Spawn(err) => write!(f, "could not start: {err}"),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for RunnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(err) | Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

/// A profile's name: `^[a-z0-9][a-z0-9_-]{0,63}$`, so it is always one
/// plain path component.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileId(String);

impl ProfileId {
    pub fn parse(name: &str) -> Result<Self, RunnerError> {
        let ok = (1..=64).contains(&name.len())
            && name.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if ok {
            Ok(Self(name.to_string()))
        } else {
            Err(RunnerError::InvalidProfile(format!("{name:?} is not 1 to 64 of a-z, 0-9, _ and -, starting with a letter or digit")))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What one run of one profile gets: its folder, the folders to make, its
/// environment (secrets included) and the arguments that select it.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedInvocationEnv {
    /// `<profiles_root>/<integration id>/<profile>`.
    pub profile_dir: PathBuf,
    /// Folders made private (`0700`) before the run, parents first.
    pub dirs: Vec<PathBuf>,
    /// Files of the profile's own a variable names (its Git config,
    /// `GIT_CONFIG_GLOBAL`, and each `profiles.file_envs` file): never made
    /// by pill, and the run is refused when one is a link or a folder.
    pub files: Vec<PathBuf>,
    /// Set over [`PASSTHROUGH_ENV`]; nothing else is inherited.
    pub env: BTreeMap<String, String>,
    /// Put before every other argument: always a flag and its value.
    pub prefix_args: Vec<String>,
    secret_names: BTreeSet<String>,
}

impl ResolvedInvocationEnv {
    /// The names of the variables that carry secrets.
    pub fn secret_names(&self) -> &BTreeSet<String> {
        &self.secret_names
    }
}

impl fmt::Debug for ResolvedInvocationEnv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env: BTreeMap<&str, &str> = self.env.iter().map(|(k, v)| (k.as_str(), if self.secret_names.contains(k) { REDACTED } else { v.as_str() })).collect();
        f.debug_struct("ResolvedInvocationEnv").field("profile_dir", &self.profile_dir).field("dirs", &self.dirs).field("files", &self.files).field("env", &env).field("prefix_args", &self.prefix_args).finish()
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A variable the manifest names for a profile: never one that changes what
/// runs, nor one pill forces.
fn profile_var(name: &str) -> Result<(), RunnerError> {
    if !env_name().is_match(name) || is_dangerous_env(name) || TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name) {
        return Err(RunnerError::Invalid(format!("profile variable {name:?} may not be set")));
    }
    Ok(())
}

/// Works out one profile's run: its folder
/// `<profiles_root>/<manifest.id>/<profile>`, and its environment, built in
/// this order, each step over the last:
///
/// 1. the manifest's `env_overrides` (opt-outs only, never naming a
///    profile or secret variable, refused otherwise),
/// 2. the zero-telemetry baseline (a manifest's equal `"true"` kept),
/// 3. the profile's isolation (`XDG_*`, `config_dir_env`,
///    `profile_env_var`), its `session_scope_env`, its own Git config (`GIT_CONFIG_GLOBAL`), its
///    `extra_dir_envs` folders, its `file_envs` files (only their folders
///    made: the file is the tool's to write), its `seed_files` variables,
///    and flags,
/// 4. its secrets, each a variable the manifest declares (`auth.secrets[].env`,
///    `auth.vault.session_env`, or the variable an OAuth sign-in's token goes
///    in, `auth.oauth.token_env`, where the manifest names one), in the
///    environment only.
///
/// The ambient variables of [`PASSTHROUGH_ENV`] sit under all of it, at
/// exec. Nothing is written; [`exec_integration`] makes the folders.
pub fn resolve_profile_env(manifest: &IntegrationManifest, profiles_root: &Path, profile: &ProfileId, secrets: &BTreeMap<String, String>) -> Result<ResolvedInvocationEnv, RunnerError> {
    if !reverse_dns().is_match(&manifest.id) {
        return Err(RunnerError::Invalid(format!("integration id {:?} is not reverse-DNS", manifest.id)));
    }
    check_component(&manifest.id).map_err(|err| RunnerError::Invalid(err.to_string()))?;
    let integration_dir = profiles_root.join(&manifest.id);
    let profile_dir = integration_dir.join(profile.as_str());
    let mut dirs = vec![profiles_root.to_path_buf(), integration_dir, profile_dir.clone()];
    let profiles = manifest.profile_spec();
    let reserved = manifest.reserved_envs();
    let mut env = BTreeMap::new();

    for (name, value) in &manifest.runtime.env_overrides {
        check_env_override(name, value).map_err(RunnerError::Invalid)?;
        if reserved.contains(name) {
            return Err(RunnerError::Invalid(format!("env_overrides {name} is a profile or secret variable and cannot be overridden")));
        }
        env.insert(name.clone(), value.clone());
    }
    // The baseline over them: a manifest's equal switch (`"true"`) is kept
    // as it said it, anything else is put back to `1`.
    for (name, value) in TELEMETRY_BASELINE {
        if !env.get(*name).is_some_and(|said| pill_proto::integrations_exec::baseline_equivalent(said)) {
            env.insert(name.to_string(), value.to_string());
        }
    }

    let mut prefix_args = Vec::new();
    let mut push_flag = |flag: Option<&String>, what: &str, value: String| -> Result<(), RunnerError> {
        let flag = flag.ok_or_else(|| RunnerError::Invalid(format!("profiles.{what} is missing")))?;
        if flag.ends_with('=') {
            prefix_args.push(format!("{flag}{value}"));
        } else {
            prefix_args.push(flag.clone());
            prefix_args.push(value);
        }
        Ok(())
    };
    let var = |name: &Option<String>| -> Result<String, RunnerError> {
        let name = name.clone().ok_or_else(|| RunnerError::Invalid("profiles.profile_env_var is missing".into()))?;
        profile_var(&name)?;
        Ok(name)
    };
    match profiles.isolation {
        ProfileIsolationStrategy::XdgEnv => {
            for (name, sub) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state")] {
                let dir = profile_dir.join(sub);
                env.insert(name.to_string(), path_text(&dir));
                dirs.push(dir);
            }
        }
        ProfileIsolationStrategy::ConfigDirFlag => push_flag(profiles.config_dir_flag.as_ref(), "config_dir_flag", path_text(&profile_dir))?,
        ProfileIsolationStrategy::ProfileFlag => push_flag(profiles.profile_flag.as_ref(), "profile_flag", profile.as_str().to_string())?,
        ProfileIsolationStrategy::KeychainNamespace => {
            env.insert(var(&profiles.profile_env_var)?, format!("pill.{}.{}", manifest.id, profile));
        }
        ProfileIsolationStrategy::OauthTokenSet => {
            let tokens = profile_dir.join("tokens");
            env.insert(var(&profiles.profile_env_var)?, path_text(&tokens));
            dirs.push(tokens);
        }
    }
    if let Some(name) = &profiles.config_dir_env {
        profile_var(name)?;
        env.insert(name.clone(), path_text(&profile_dir));
    }
    // The name its calls' sessions go under in a service profiles share.
    if let Some(name) = &profiles.session_scope_env {
        profile_var(name)?;
        if env.contains_key(name) {
            return Err(RunnerError::Invalid(format!("profiles.session_scope_env {name} is already set for the profile")));
        }
        env.insert(name.clone(), format!("pill.{}.{}", manifest.id, profile));
    }
    // Git's global config is the profile's own, whatever `HOME` is
    // (`#11803`): a tool that runs `git` never reads or writes the person's
    // `~/.gitconfig`. The manifest may never name it (`DANGEROUS_ENV`).
    let config = profile_dir.join(GIT_CONFIG_DIR);
    if !dirs.contains(&config) {
        dirs.push(config.clone());
    }
    let gitconfig = config.join(GIT_CONFIG_FILE);
    env.insert(GIT_CONFIG_GLOBAL.to_string(), path_text(&gitconfig));
    let mut files = vec![gitconfig];
    // More folders of the profile's own (`profiles.extra_dir_envs`), each
    // made with its parents.
    for (name, sub) in &profiles.extra_dir_envs {
        profile_var(name)?;
        crate::integration::profile_relative_path(sub).map_err(|why| RunnerError::Invalid(format!("profiles.extra_dir_envs {name}: {why}")))?;
        if env.contains_key(name) {
            return Err(RunnerError::Invalid(format!("profiles.extra_dir_envs {name} is already set for the profile")));
        }
        let mut dir = profile_dir.clone();
        for part in sub.split('/') {
            dir.push(part);
            if !dirs.contains(&dir) {
                dirs.push(dir.clone());
            }
        }
        env.insert(name.clone(), path_text(&dir));
    }
    // Files of the profile's own (`profiles.file_envs`): the variable names
    // the file, and only the folders it sits in are made; the file itself
    // is never made, empty or otherwise.
    for (name, rel) in &profiles.file_envs {
        profile_var(name)?;
        pill_proto::integrations_exec::profile_file_check(rel).map_err(|why| RunnerError::Invalid(format!("profiles.file_envs {name}: {why}")))?;
        if env.contains_key(name) {
            return Err(RunnerError::Invalid(format!("profiles.file_envs {name} is already set for the profile")));
        }
        let file = profile_dir.join(rel);
        let mut dir = profile_dir.clone();
        let parts: Vec<&str> = rel.split('/').collect();
        for part in &parts[..parts.len() - 1] {
            dir.push(part);
            if !dirs.contains(&dir) {
                dirs.push(dir.clone());
            }
        }
        env.insert(name.clone(), path_text(&file));
        if !files.contains(&file) {
            files.push(file);
        }
    }

    // Variables that point at a seed file (`profiles.seed_files[].env`).
    // Files for different ways in may share one, at one path, so which way
    // the profile signs in does not change where it points. This runner is
    // told no way in, so it sets every such variable; the hub, which knows
    // the profile's, sets only its own way's ([`IntegrationManifest::seed_file_envs`]).
    let mut seeded: BTreeMap<&String, &String> = BTreeMap::new();
    for seed in &profiles.seed_files {
        let Some(name) = &seed.env else { continue };
        profile_var(name)?;
        crate::integration::profile_relative_path(&seed.path).map_err(|why| RunnerError::Invalid(format!("profiles.seed_files {:?}: {why}", seed.path)))?;
        match seeded.insert(name, &seed.path) {
            Some(path) if *path == seed.path => continue,
            Some(_) => return Err(RunnerError::Invalid(format!("profiles.seed_files points {name} at two files"))),
            None if env.contains_key(name) => return Err(RunnerError::Invalid(format!("profiles.seed_files {name} is already set for the profile"))),
            None => env.insert(name.clone(), path_text(&profile_dir.join(&seed.path))),
        };
    }

    let declared = manifest.secret_envs();
    let profile_vars: BTreeSet<&String> = profiles.config_dir_env.iter().chain(profiles.profile_env_var.iter()).chain(profiles.session_scope_env.iter()).chain(profiles.extra_dir_envs.keys()).chain(profiles.file_envs.keys()).chain(seeded.into_keys()).collect();
    let mut secret_names = BTreeSet::new();
    for (name, value) in secrets {
        if !env_name().is_match(name) {
            return Err(RunnerError::BadSecretName(format!("{name:?} is not an environment variable name (A-Z, 0-9, _)")));
        }
        if is_dangerous_env(name) {
            return Err(RunnerError::BadSecretName(format!("{name} changes what program runs, what it loads or where its files live")));
        }
        if TELEMETRY_BASELINE.iter().any(|(key, _)| *key == name) || profile_vars.contains(name) {
            return Err(RunnerError::BadSecretName(format!("{name} is set by pill or the profile and cannot be replaced")));
        }
        if !declared.contains(name) {
            return Err(RunnerError::BadSecretName(format!("{name} is not a secret this manifest declares (auth.secrets[].env, auth.vault.session_env or auth.oauth.token_env)")));
        }
        env.insert(name.clone(), value.clone());
        secret_names.insert(name.clone());
    }
    Ok(ResolvedInvocationEnv { profile_dir, dirs, files, env, prefix_args, secret_names })
}

/// Puts a level's own switches (`runtime.tier_runtime`) on an agent's
/// run: its flags after the profile's own, ahead of every word of the
/// caller's (never read as a subcommand, never a caller's to repeat:
/// [`IntegrationManifest::implicit_blocked_flags`]), and its variables
/// under the profile's and the secrets'. `tier` left out is the strictest
/// reading, the lowest level offered ([`IntegrationRuntime::tier_pins`]):
/// a run of this runner knows no caller's level. Never on the host's own
/// setup steps ([`exec_setup_step`]): a sign-in is no level's.
pub fn apply_tier_pins(manifest: &IntegrationManifest, resolved: &mut ResolvedInvocationEnv, tier: Option<CapabilityTier>) -> Result<(), RunnerError> {
    let pins = manifest.runtime.tier_pins(tier);
    let reserved = manifest.reserved_envs();
    for (name, value) in &pins.env {
        // `env_reserved` holds the dangerous list and the baseline too.
        if !env_name().is_match(name)
            || reserved.contains(name)
            || pill_proto::integrations_exec::env_reserved(name)
            || resolved.secret_names.contains(name)
            || resolved.env.contains_key(name)
        {
            return Err(RunnerError::Invalid(format!("runtime.tier_runtime sets {name}, which no level may set")));
        }
        resolved.env.insert(name.clone(), value.clone());
    }
    resolved.prefix_args.extend(pins.args.iter().cloned());
    Ok(())
}

/// The first of `blocked` that the argument vector `fixed ++ manifest_args
/// ++ caller` runs, if any. `fixed` is the profile's flag and value, never
/// matched; a bare flag at the end of `manifest_args` never swallows the
/// caller's words. The one matcher the hub and the node use too
/// ([`pill_proto::integrations_exec::blocked_prefix`]), so all three refuse
/// the same vectors.
pub fn blocked_prefix_in<'a>(blocked: &'a [Vec<String>], fixed: &[String], manifest_args: &[String], caller: &[String]) -> Option<&'a Vec<String>> {
    pill_proto::integrations_exec::blocked_prefix(blocked, fixed, manifest_args, caller)
}

/// The first of `blocked` that `argv` (caller words only) runs, if any.
pub fn blocked_prefix<'a>(blocked: &'a [Vec<String>], argv: &[String]) -> Option<&'a Vec<String>> {
    blocked_prefix_in(blocked, &[], &[], argv)
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when the
/// whole vector runs a subcommand in the manifest's `blocked_subcommands`.
///
/// Matching ([`pill_proto::integrations_exec::blocked_prefix`], the one
/// matcher the hub and the node use too): each blocked entry is a list of
/// subcommand words, compared without regard to case. Flags (`-x`,
/// `--flag`, `--flag=value`) are skipped wherever they are. After any flag
/// word, `--flag=value`, `-p=a` and `-vp=a` included, any number of the
/// words that follow may be its values (an option may take several:
/// commander `<x...>`, argparse `nargs`, yargs arrays, oclif `multiple`,
/// click `nargs=N`; click and yargs keep reading values after the `=`), so
/// the match may start past any of them: fail-closed. With no such flag
/// open, a word that is not the entry's ends the search. `--` is read as
/// such a flag, never as the end of options: it may be a flag's value
/// (`--project-name -- --live listen`), end only a parent's options (Go's
/// `flag`: `-- extension -v install`), or take the next word itself
/// (cobra's `TraverseChildren`, as docker: `-- x login`). An empty word or
/// a lone `-` is skipped (`- listen`, as cobra skips it) and closes no
/// open flag (`-f "" F migrate`). A `--flag=value` word closes nothing
/// either.
/// Words of a multi-word entry follow one another the same way. The
/// profile's own flag and value are never matched, and a flag in
/// `runtime.args` never takes the caller's words as its values.
///
/// So `["listen"]` blocks `stripe listen`, `stripe --live listen`,
/// `stripe --api-key sk_x listen`, `stripe --pair a b listen` and `stripe
/// --pair=a b listen`, and `["status"]` blocks `uber status` and `uber
/// --profile work status --json`, while `uber rides status --json` runs,
/// with or without `runtime.args: ["--no-color"]`: there `rides` is the
/// subcommand. Once the caller puts any flag ahead of the subcommand this
/// errs toward blocking: `uber --verbose rides status` and `uber
/// --format=json rides status` are blocked, as `rides` could have been one
/// of the flag's values (put flags after the subcommand to avoid that; the
/// refusal says so when the caller's words start with a flag).
///
/// Not seen: a CLI's own aliases and abbreviations, and `@file` response
/// files. Block each alias by name.
///
/// When `runtime.command` is an interpreter, the words that pin what it runs
/// (`./script`, or `-m module`) come first and are never matched
/// ([`pinned_len`]), as at exec; so `node ./cli.js` with `["listen"]`
/// blocks `listen`.
pub fn check_blocked_subcommands(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    let args = &manifest.runtime.args;
    let pinned = pinned_len(is_interpreter(manifest.runtime.command()), args);
    match blocked_prefix_in(&manifest.runtime.blocked_subcommands, &args[..pinned], &args[pinned..], argv) {
        Some(prefix) => Err(RunnerError::Blocked { prefix: prefix.clone(), leading_flag: starts_with_flag(argv) }),
        None => Ok(()),
    }
}

// Whether a caller's flag word passes a blocked flag is the one shared
// rule ([`pill_proto::integrations_exec::passes_flag`]): a one-letter short
// flag (`-L`) matches, case-sensitively, any single-dash word whose part
// before `=` holds that letter (`-L`, `-L=x`, `-Lx`, `-sL`, `-s\nL`; not
// `-l`, `-s=L` or `--lua-filter`); any other flag (`--webhook`, `-rc`) its
// exact name before `=` or `:` (`--webhook:x`, as `aliyun` reads it; at `=`
// alone for an entry holding a `:`), any ASCII case, or that name cut at its
// first line terminator (`--webhook\u{2028}x`, which a `yargs` CLI reads as
// `--webhook`); not `--webhook-secret`, and `-rc` is not `--rc`.

/// The first of `blocked` that the argument vector `fixed ++ manifest_args
/// ++ caller` passes, if any: see [`check_blocked_flags`]. `fixed` (the
/// profile's flag and value, an interpreter's pinned words) and
/// `manifest_args` (`runtime.args`) are never refused, but are read to
/// scope a rule to a subcommand.
pub fn blocked_flag_in<'a>(blocked: &'a [BlockedFlag], fixed: &[String], manifest_args: &[String], caller: &[String]) -> Option<&'a BlockedFlag> {
    if blocked.is_empty() {
        return None;
    }
    // Every flag word of the caller's, `--` or no `--`: a `--` may be a
    // flag's value, or end only a parent's options (Go's `flag`, ffcli),
    // or follow a flag `runtime.args` ends with, so it hides none.
    let flags: Vec<&str> = caller.iter().map(String::as_str).filter(|token| is_flag_word(token)).collect();
    if flags.is_empty() {
        return None;
    }
    blocked.iter().find(|entry| {
        let scoped = match &entry.subcommand {
            None => true,
            // Read as `check_blocked_subcommands` reads it, by the one shared
            // matcher. Empty is refused by the validator; were it here, it
            // blocks everywhere.
            Some(prefix) => pill_proto::integrations_exec::matches_subcommand_prefix(prefix, fixed, manifest_args, caller),
        };
        scoped && flags.iter().any(|token| passes_flag(token, &entry.flag))
    })
}

/// The first of `blocked` a caller's single-dash word in `fixed ++
/// manifest_args ++ caller` passes in its tail after `=`, as CPython before
/// 3.11.9 and 3.12.0 to 3.12.2 `argparse` reads it
/// ([`pill_proto::integrations_exec::passes_argparse_cluster_flag`], the
/// hub's and the node's own rule: `-m=b` passes `-b`), scoped to a
/// subcommand exactly as [`blocked_flag_in`] scopes it. For
/// `runtime.argparse_clusters`. Only the caller's words are read; `--`
/// hides nothing.
pub fn argparse_blocked_flag_in<'a>(blocked: &'a [BlockedFlag], fixed: &[String], manifest_args: &[String], caller: &[String]) -> Option<&'a BlockedFlag> {
    if blocked.is_empty() {
        return None;
    }
    let flags: Vec<&str> = caller.iter().map(String::as_str).filter(|token| is_flag_word(token)).collect();
    if flags.is_empty() {
        return None;
    }
    blocked.iter().find(|entry| {
        let scoped = match &entry.subcommand {
            None => true,
            Some(prefix) => pill_proto::integrations_exec::matches_subcommand_prefix(prefix, fixed, manifest_args, caller),
        };
        scoped && flags.iter().any(|token| passes_argparse_cluster_flag(token, &entry.flag))
    })
}

/// [`blocked_flag_in`], and with `runtime.argparse_clusters`
/// [`argparse_blocked_flag_in`] after it: what a caller's flag words pass
/// by a blocked flag's own name, as the manifest says its CLI reads them,
/// and whether only the latter found it (said with how to pass a value).
fn exact_blocked_flag_in<'a>(manifest: &IntegrationManifest, blocked: &'a [BlockedFlag], fixed: &[String], manifest_args: &[String], caller: &[String]) -> Option<(&'a BlockedFlag, bool)> {
    if let Some(entry) = blocked_flag_in(blocked, fixed, manifest_args, caller) {
        return Some((entry, false));
    }
    if manifest.runtime.argparse_clusters() {
        return argparse_blocked_flag_in(blocked, fixed, manifest_args, caller).map(|entry| (entry, true));
    }
    None
}

/// The first of `blocked` that `argv` (caller words only) passes, if any.
pub fn blocked_flag<'a>(blocked: &'a [BlockedFlag], argv: &[String]) -> Option<&'a BlockedFlag> {
    blocked_flag_in(blocked, &[], &[], argv)
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when it
/// passes a flag in the manifest's `blocked_flags`.
///
/// Scope: an entry with no `subcommand` holds on every run; one with a
/// `subcommand` holds when the whole vector runs it, matched exactly as
/// [`check_blocked_subcommands`] matches (so `wacli --webhook x sync` is
/// `sync`). `runtime.args` count toward that: `runtime.args: ["connect"]`
/// with a caller's `publish` runs `connect publish`.
///
/// Matching: only the caller's words are refused. A
/// flag that `runtime.args` pins, an interpreter's pinned `-s`/`-I` and the
/// profile's own flag are pill's and the manifest's, never the caller's: so
/// `runtime.args: ["--api-url=https://api.figma.com/v1"]` with
/// `{"flag": "--api-url"}` runs, and a caller's `--api-url` is refused.
/// One-letter short flags are found inside clusters (`-sL` passes `-L`);
/// longer flags by their whole name before `=`, any ASCII case, or by that
/// name cut at its first line terminator (`--sandbox\u{2028}x`, which a
/// `yargs` CLI reads as `--sandbox`; a multi-line value such as
/// `--body=a\nb` is never read). With `runtime.argparse_clusters`, a
/// one-letter flag is also found in a single-dash word's tail after `=`
/// (`-m=b` passes `-b`, `-m=ox` passes `-o`), as CPython before 3.11.9
/// and 3.12.0 to 3.12.2 `argparse` reads a flag that takes no value
/// ([`argparse_blocked_flag_in`]).
///
/// `--` hides no flag: every caller word starting with `-` (other than
/// `-` and `--` themselves) is read as a flag, before or after a `--`. A
/// `--` may be a flag's value (`--format -- --webhook`), may end only the
/// parent's options of a CLI that parses each subcommand's flags itself
/// (`-- sync --webhook x` under Go's `flag`), or may follow a flag
/// `runtime.args` ends with. A file named like a flag is passed as
/// `./-L`, which is never read as one.
///
/// Whitespace around a word hides no flag either: `" --webhook"`,
/// `"\t-L"` and `"--webhook "` are refused as their trimmed selves are, since
/// some parsers trim each word first (`urfave/cli` v3); a list item given as
/// a value (`"\n- fix it"`) is no flag. Subcommands
/// ([`check_blocked_subcommands`]) and the other caller-word rules read a
/// word the same way.
///
/// Not seen: a CLI's own abbreviations of long flags (`--web` for
/// `--webhook`), `@file` response files, a flag set through the
/// environment or a config file, and a flag inside a value a CLI later
/// splits. Block each spelling by name.
///
/// Levels: only the entries that hold at every level (no `tier`), what a
/// caller at any level is refused. A flag `profiles.arg_bindings` fills is
/// held to this, so it is never one a higher level may pass. A level's own
/// entries are [`check_blocked_flags_for_tier`]'s.
pub fn check_blocked_flags(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    blocked_flags_where(manifest, argv, |entry| entry.tier.is_none())
}

/// [`check_blocked_flags`] for a caller at `tier`: every entry that holds
/// there, those of every level and those of `tier` and the levels above it
/// (`{"flag": "--include", "tier": "read_only"}` refuses a read-only
/// caller's `--include`, never a standard one's).
pub fn check_blocked_flags_for_tier(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[String]) -> Result<(), RunnerError> {
    blocked_flags_where(manifest, argv, |entry| entry.holds_at(tier))
}

/// The entries of `blocked` that hold for a caller at `tier`.
pub fn blocked_flags_at(blocked: &[BlockedFlag], tier: CapabilityTier) -> Vec<BlockedFlag> {
    blocked.iter().filter(|entry| entry.holds_at(tier)).cloned().collect()
}

fn blocked_flags_where(manifest: &IntegrationManifest, argv: &[String], keep: impl Fn(&BlockedFlag) -> bool) -> Result<(), RunnerError> {
    let args = &manifest.runtime.args;
    let pinned = pinned_len(is_interpreter(manifest.runtime.command()), args);
    let rules: Vec<BlockedFlag> = manifest.caller_blocked_flags().into_iter().filter(|entry| keep(entry)).collect();
    match exact_blocked_flag_in(manifest, &rules, &args[..pinned], &args[pinned..], argv) {
        Some((entry, argparse_tail)) => Err(blocked_flag_error(entry, argparse_tail)),
        None => Ok(()),
    }
}

fn blocked_flag_error(entry: &BlockedFlag, argparse_tail: bool) -> RunnerError {
    RunnerError::BlockedFlag { subcommand: entry.subcommand.clone(), flag: entry.flag.clone(), argparse_tail }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when one
/// of its words, or a value inside one, starts with a prefix in the
/// manifest's `blocked_arg_prefixes`.
///
/// For a program that gives a file name a meaning of its own wherever it
/// opens one: SeqKit (through `xopen`) runs a name starting with `|` as a
/// command and fetches one starting with `http://` or `https://`, on
/// positional inputs and on every flag taking a file alike. No flag or
/// subcommand names that, so `blocked_flags` cannot stop it.
///
/// Matching ([`pill_proto::integrations_exec::blocked_arg_prefix`], the
/// hub's and the node's own rule): a word passes when it, what follows
/// any `=` or `@` in it, or (a single-dash word) what follows any of its
/// characters starts with the prefix, any ASCII case, leading whitespace
/// dropped. So `|cmd`, `--region-file=|cmd`, `-l|cmd`, `-jl|cmd` and
/// `HTTPS://x` are refused, and `a|b`, `--pattern=a|b` and `regions.txt`
/// run. A single-dash word holding a prefix anywhere is refused, since
/// any of its characters may start an attached value: `-pa|b` fails safe,
/// so pass `-p a|b` or `--pattern=a|b`. `--` hides nothing. Only the
/// caller's words are read: `runtime.args` and the profile's flag are the
/// manifest's and pill's.
///
/// Not seen: a file name the program reads out of a file's contents
/// (SeqKit's `--infile-list`). Block such a flag with `blocked_flags`.
///
/// Levels: only the prefixes that hold at every level, as for
/// [`check_blocked_flags`]. A level's own (`tier_blocked_arg_prefixes`) are
/// [`check_blocked_arg_prefixes_for_tier`]'s.
pub fn check_blocked_arg_prefixes(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    arg_prefixes_pass(&manifest.runtime.blocked_arg_prefixes, argv)
}

/// [`check_blocked_arg_prefixes`] for a caller at `tier`: the prefixes of
/// every level and those `tier_blocked_arg_prefixes` names for it.
pub fn check_blocked_arg_prefixes_for_tier(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[String]) -> Result<(), RunnerError> {
    arg_prefixes_pass(&manifest.runtime.arg_prefixes_blocked_at(Some(tier)), argv)
}

fn arg_prefixes_pass(prefixes: &[String], argv: &[String]) -> Result<(), RunnerError> {
    match blocked_arg_prefix(prefixes, argv) {
        Some((prefix, _)) => Err(RunnerError::BlockedArgPrefix { prefix: prefix.clone() }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when one
/// of its words holds, anywhere and in any ASCII case, a substring in the
/// manifest's `blocked_arg_substrings`.
///
/// For a program that expands a value mid-word: the Stripe CLI reads
/// `x${.env:STRIPE_API_KEY}` in any flag's value from `.env` and the
/// environment, past every prefix rule
/// ([`check_blocked_arg_prefixes`]). Matching
/// ([`pill_proto::integrations_exec::blocked_arg_substring`], the hub's
/// and the node's own rule): `--` hides nothing; only the caller's words
/// are read, so `runtime.args` and the profile's flag are never refused.
pub fn check_blocked_arg_substrings(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    match blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, argv) {
        Some((substring, _)) => Err(RunnerError::BlockedArgSubstring { substring: substring.clone() }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when one
/// of its words holds a name in the manifest's `blocked_unquoted_names`,
/// its quotes and backslashes passed over
/// ([`pill_proto::integrations_exec::blocked_unquoted_name`], the hub's and
/// the node's own rule).
///
/// For a program that unquotes a value itself: FFmpeg's filtergraph reads
/// `amovie=d\ata\:...` as a `data:` address, past every substring rule
/// ([`check_blocked_arg_substrings`]).
pub fn check_blocked_unquoted_names(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    match blocked_unquoted_name(&manifest.runtime.blocked_unquoted_names, argv) {
        Some((name, _)) => Err(RunnerError::BlockedUnquotedName { name: name.clone() }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when a
/// value it passes to a flag in the manifest's `blocked_flag_value_suffixes`
/// ends in that entry's suffix, any ASCII case, alone or before one of its
/// `strip_after` delimiters.
///
/// For a program that picks what to run from how a flag's value ends:
/// Pandoc runs a custom Lua writer for any `-t`/`--to` name ending in `lua`
/// (`-t ./wlua`, `-t wlua+smart`), past every substring rule, which cannot
/// say "ends in" without refusing `lualatex`. Matching
/// ([`pill_proto::integrations_exec::blocked_flag_value_suffix`], the hub's
/// and the node's own rule): a long flag's next word or `=` value, any case;
/// a short flag's next word or attached value, in its case, wherever its
/// letter sits in a single-dash word (a cluster holding it fails safe);
/// `--` hides nothing; only the caller's words are read, so `runtime.args`
/// and the profile's flag are never refused.
pub fn check_blocked_flag_value_suffixes(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    let rules: Vec<_> = manifest.runtime.blocked_flag_value_suffixes.iter().map(crate::integration::BlockedFlagValueSuffix::rule).collect();
    match blocked_flag_value_suffix(&rules, argv) {
        Some(hit) => Err(RunnerError::BlockedFlagValueSuffix { flag: hit.rule.flag.clone(), suffix: hit.rule.suffix.clone(), strip_after: hit.rule.strip_after.clone(), attached_short: hit.attached_short }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when a
/// value it passes to a flag in the manifest's
/// `blocked_flag_value_substrings` holds one of that entry's substrings, any
/// ASCII case; for an entry with no `flag`, when any word does.
///
/// For a program that writes a flag's value into an address as typed: the
/// Azure CLI's `ad user show --id ../applications/<id>` reads another object
/// ([`pill_proto::integrations_exec::blocked_flag_value_substring`], the
/// hub's and the node's own rule, says how a value is found). `tier` is the
/// caller's level: an entry holds at its own and below, and with none known
/// every entry holds.
pub fn check_blocked_flag_value_substrings(manifest: &IntegrationManifest, tier: Option<CapabilityTier>, argv: &[String]) -> Result<(), RunnerError> {
    let args = &manifest.runtime.args;
    let pinned = pinned_len(is_interpreter(manifest.runtime.command()), args);
    flag_values_hold_nothing_blocked(manifest, tier, &args[..pinned], &args[pinned..], argv)
}

fn flag_values_hold_nothing_blocked(manifest: &IntegrationManifest, tier: Option<CapabilityTier>, fixed: &[String], after: &[String], argv: &[String]) -> Result<(), RunnerError> {
    match blocked_flag_value_substring(&manifest.runtime.flag_value_substrings_blocked_at(tier), fixed, after, argv) {
        Some((rule, substring)) => Err(RunnerError::BlockedFlagValueSubstring { rule: rule.clone(), substring: substring.to_owned() }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when it
/// passes a flag in the manifest's `flag_value_hosts` a value that is no
/// address at one of that entry's hosts.
///
/// For a program that sends the sign-in to the address a flag names (the
/// Azure CLI's `keyvault secret show --id`). One rule with the hub and the
/// node ([`pill_proto::integrations_exec::flag_value_off_hosts`]); `tier` as
/// for [`check_blocked_flag_value_substrings`].
pub fn check_flag_value_hosts(manifest: &IntegrationManifest, tier: Option<CapabilityTier>, argv: &[String]) -> Result<(), RunnerError> {
    let args = &manifest.runtime.args;
    let pinned = pinned_len(is_interpreter(manifest.runtime.command()), args);
    flag_values_on_their_hosts(manifest, tier, &args[..pinned], &args[pinned..], argv)
}

fn flag_values_on_their_hosts(manifest: &IntegrationManifest, tier: Option<CapabilityTier>, fixed: &[String], after: &[String], argv: &[String]) -> Result<(), RunnerError> {
    match flag_value_off_hosts(&manifest.runtime.flag_value_hosts_at(tier), fixed, after, argv) {
        Some(rule) => Err(RunnerError::FlagValueOffHosts { rule: rule.clone() }),
        None => Ok(()),
    }
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when the
/// manifest sets `runtime.block_dotted_flags` and one of its words is a
/// dotted flag.
///
/// For a CLI whose parser nests dotted names (`yargs`, with dot-notation on
/// by default; `minimist`, `cac`, `meow`): `--sandbox.x=1`,
/// `--no-analytics.x` or `-s.x` sets a nested key on the flag's name, so
/// Bruno's `sandbox` stops being `'safe'` and Neon's pinned
/// `--no-analytics` turns into a truthy `[false, {...}]`, and the dotted
/// suffix is unbounded, so no `blocked_flags` entry can name it.
///
/// Matching ([`pill_proto::integrations_exec::dotted_flag`], the hub's and
/// the node's own rule): a `--` or `-` word whose name before `=` holds a
/// `.`, a negative number (`-1.5`) aside. The single-dash rule holds under
/// either yargs `short-option-groups` setting: on (the default) `-s.x`
/// nests through yargs's own branch, off (cf's `access curl`) `-sandbox.x`
/// is a dotted long flag. A value after `=` is never read
/// (`--env=prod.env` and `req.bru` run). `--` hides nothing. Only the caller's words are read: `runtime.args`, the
/// profile's flag and the host's setup steps ([`exec_setup_step`]) are the
/// manifest's and pill's.
pub fn check_blocked_dotted_flags(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    if manifest.runtime.block_dotted_flags() && dotted_flag(argv).is_some() {
        return Err(RunnerError::BlockedDottedFlag);
    }
    Ok(())
}

/// A flag word's name as a parser that folds names reads it: the shared
/// rule ([`pill_proto::integrations_exec::normalized_flag_name`]), the
/// part before the first `=`, `:` or line terminator, accents folded as
/// lodash's `deburr` folds them, JavaScript's case mapping where it gives
/// ASCII (`U+212A` is `k`, `ﬁ` is `fi`), everything else dropped, the rest
/// lower-cased: `--allowNet`, `--allow_net`, `--àllow-net` and
/// `--allow-net\u{2028}x` are all `allownet`.
pub use pill_proto::integrations_exec::normalized_flag_name;

/// The first of `blocked` that a caller's flag word in `fixed ++
/// manifest_args ++ caller` passes by another spelling
/// ([`pill_proto::integrations_exec::passes_normalized_flag`], the hub's
/// and the node's own rule), scoped to a subcommand exactly as
/// [`blocked_flag_in`] scopes it: a longer flag by its normalized name, a
/// one-letter short flag (`-L`) by its double-dash spelling (`--L`). Only
/// the caller's words are read; `--` hides nothing.
pub fn normalized_blocked_flag_in<'a>(blocked: &'a [BlockedFlag], fixed: &[String], manifest_args: &[String], caller: &[String]) -> Option<&'a BlockedFlag> {
    if blocked.is_empty() {
        return None;
    }
    let flags: Vec<&str> = caller.iter().map(String::as_str).filter(|token| is_flag_word(token)).collect();
    if flags.is_empty() {
        return None;
    }
    blocked.iter().find(|entry| {
        let scoped = match &entry.subcommand {
            None => true,
            Some(prefix) => pill_proto::integrations_exec::matches_subcommand_prefix(prefix, fixed, manifest_args, caller),
        };
        scoped && flags.iter().any(|token| passes_normalized_flag(token, &entry.flag))
    })
}

/// Refuses `argv` (the caller's arguments, after `runtime.args`) when the
/// manifest sets `runtime.normalize_blocked_flags` and one of its flags is
/// a blocked flag by another spelling: its [`normalized_flag_name`] is a
/// long `blocked_flags` entry's (`--allowNet`, `--allow_net`,
/// `--allow.net`, `--_allow-net`, `--àllow-net`, `--allow-net\u{2028}x`
/// and `--allow-\nnet` for `--allow-net`), or it is a one-letter short
/// entry's double-dash spelling (`--L` for `-L`).
///
/// For a CLI whose parser folds names (`yargs` expands `--allow-net` to
/// `allowNet` and reads either spelling; lodash's `camelCase` and `deburr`
/// strip punctuation and accents), where an exact-name `blocked_flags`
/// entry sees only one spelling. Refused as [`RunnerError::BlockedFlag`],
/// naming the entry, never the word.
///
/// Scope and levels as [`check_blocked_flags`]: the entries that hold at
/// every level, each under its own subcommand. The plugin runner, on the
/// caller's own machine, also reads a level's own entries
/// ([`exec_integration`]). The hub (when it plans a run) and the hosting
/// node (before it starts one) hold the same rule on every run, the
/// caller's own machine's and a proxied one alike, as they hold
/// `block_dotted_flags`.
///
/// Fails safe: a single-dash cluster whose letters spell a blocked name
/// (`-allownet`) is refused too, and so is `--allow-net-` (a trailing
/// dash). Not seen: a negated flag (`--no-allow-net`), and an abbreviation.
pub fn check_blocked_flag_spellings(manifest: &IntegrationManifest, argv: &[String]) -> Result<(), RunnerError> {
    if !manifest.runtime.normalize_blocked_flags() {
        return Ok(());
    }
    let args = &manifest.runtime.args;
    let pinned = pinned_len(is_interpreter(manifest.runtime.command()), args);
    let rules: Vec<BlockedFlag> = manifest.caller_blocked_flags().into_iter().filter(|entry| entry.tier.is_none()).collect();
    match normalized_blocked_flag_in(&rules, &args[..pinned], &args[pinned..], argv) {
        Some(entry) => Err(blocked_flag_error(entry, false)),
        None => Ok(()),
    }
}

/// How many leading words of `args` (`runtime.args`) pin what an
/// interpreter runs ([`pill_proto::integrations_exec::pinned_len`]): one
/// rule for the validator ([`check_blocked_subcommands`]), for
/// [`exec_integration`], and for the hub and the node.
pub use pill_proto::integrations_exec::pinned_len;

/// A trigger's `command_args` with `{cursor}` replaced by `cursor`, which
/// may not start with `-` (it would read as a flag) nor hold a line break
/// or NUL. With no cursor yet, the flag that takes it goes with it. The one
/// rule the node's trigger supervisor runs too
/// ([`pill_proto::integrations_exec::substitute_cursor`]).
pub fn substitute_cursor(args: &[String], cursor: &str) -> Result<Vec<String>, RunnerError> {
    pill_proto::integrations_exec::substitute_cursor(args, cursor).map_err(RunnerError::Invalid)
}

/// Replaces secrets in output with [`REDACTED`]: each secret of at least
/// [`MIN_SECRET_LEN`] bytes in every form
/// [`pill_proto::integrations_exec::secret_forms`] gives, the one list the
/// hub and the node scrub by too (`#19020` P1-3): as written, JSON-escaped
/// (standard, Go's HTML-safe, PHP's `\/`), percent-encoded in either case
/// of hex (RFC 3986, Python's `quote` and `quote_plus`, twice over as a
/// SigV4 `--debug` log writes it) and base64 (standard and URL-safe,
/// padded or not, and wherever it falls in a longer run such as
/// `user:secret`). A secret that is no UTF-8 text: as written, in base64
/// and percent-encoded.
///
/// Not caught: mixed-case `%xx`, base64 wrapped across lines, hex, and
/// secrets a CLI mints itself (a vault's session); nor JSON written with
/// every non-ASCII character as `\uXXXX` (Python's `json.dumps`, its
/// default `ensure_ascii`), percent-encoding that leaves `!'()*` as they
/// are (JavaScript's `encodeURIComponent`), or one that writes `~` as
/// `%7E` and leaves `*` as it is (Java's `URLEncoder`) (`#21275` Minor 3).
#[derive(Clone, Default)]
pub struct SecretScrubber {
    /// Longest first.
    patterns: Vec<Vec<u8>>,
}

impl fmt::Debug for SecretScrubber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretScrubber({} patterns)", self.patterns.len())
    }
}

fn url_safe(text: &str) -> String {
    text.replace('+', "-").replace('/', "_")
}

fn percent_encode(bytes: &[u8], lower: bool) -> String {
    let mut out = String::new();
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else if lower {
            out.push_str(&format!("%{b:02x}"));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl SecretScrubber {
    pub fn new<I, S>(secrets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<[u8]>,
    {
        let mut set: BTreeSet<Vec<u8>> = BTreeSet::new();
        for secret in secrets {
            let secret = secret.as_ref();
            if secret.len() < MIN_SECRET_LEN {
                continue;
            }
            // One list for the hub, the node and this runner (`#19020`
            // P1-3): a UTF-8 secret's forms are pill-proto's alone.
            if let Ok(text) = std::str::from_utf8(secret) {
                set.extend(pill_proto::integrations_exec::secret_forms(text).into_iter().map(String::into_bytes));
                continue;
            }
            // A secret that is no UTF-8 text: its bytes as they are, in
            // base64 and percent-encoded.
            set.insert(secret.to_vec());
            let padded = crate::base64_encode(secret);
            let unpadded = padded.trim_end_matches('=').to_string();
            for text in [padded.clone(), unpadded.clone(), url_safe(&padded), url_safe(&unpadded)] {
                set.insert(text.into_bytes());
            }
            // Wherever it falls in a longer run: the characters encoded
            // from the secret's bits alone, for each of the three offsets.
            for offset in 0..3usize {
                let mut shifted = vec![0u8; offset];
                shifted.extend_from_slice(secret);
                let encoded = crate::base64_encode(&shifted);
                let start = (8 * offset).div_ceil(6);
                let end = (8 * (offset + secret.len())) / 6;
                if end > start && end - start >= 8 {
                    let core = &encoded[start..end];
                    set.insert(core.as_bytes().to_vec());
                    set.insert(url_safe(core).into_bytes());
                }
            }
            for lower in [false, true] {
                set.insert(percent_encode(secret, lower).into_bytes());
            }
        }
        let mut patterns: Vec<Vec<u8>> = set.into_iter().filter(|p| p.len() >= MIN_SECRET_LEN).collect();
        patterns.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        Self { patterns }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// The longest form of any secret, in bytes.
    pub fn longest(&self) -> usize {
        self.patterns.first().map_or(0, Vec::len)
    }

    /// `bytes` with every occurrence of every pattern, overlapping ones
    /// and a pattern overlapping itself included, replaced by
    /// [`REDACTED`], one marker for each run of them that overlap or touch
    /// ([`pill_proto::integrations_exec::merged_match_intervals`], the
    /// node's rule too): replacing the first one found never leaves the
    /// rest of another it overlaps (`#22258` Note).
    pub fn scrub(&self, bytes: &[u8]) -> Vec<u8> {
        let intervals = pill_proto::integrations_exec::merged_match_intervals(bytes, &self.patterns);
        if intervals.is_empty() {
            return bytes.to_vec();
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut at = 0;
        for (start, end) in intervals {
            out.extend_from_slice(&bytes[at..start]);
            out.extend_from_slice(REDACTED.as_bytes());
            at = end;
        }
        out.extend_from_slice(&bytes[at..]);
        out
    }

    pub fn scrub_str(&self, text: &str) -> String {
        String::from_utf8_lossy(&self.scrub(text.as_bytes())).into_owned()
    }

    /// Drops a cut-off start of a secret at the very end of `bytes`, as
    /// output kept to a cap may end with, and never inside a whole one
    /// (`#22128` P1-1): where that cut would split one (a secret's last
    /// bytes the start of a form), it goes back to that one's start
    /// ([`pill_proto::integrations_exec::cut_outside_patterns`]).
    pub fn trim_partial_tail(&self, bytes: &mut Vec<u8>) {
        let cut = self.unsplit_end(bytes);
        bytes.truncate(cut);
    }

    /// Where `bytes`, read short, ends once a cut-off start of a secret is
    /// dropped, never inside a whole one: the node's rule
    /// (`pill-node` `integrations::finished`).
    fn unsplit_end(&self, bytes: &[u8]) -> usize {
        use pill_proto::integrations_exec::{cut_outside_patterns, partial_secret_tail_bytes};
        let tail = partial_secret_tail_bytes(bytes, &self.patterns);
        cut_outside_patterns(bytes, bytes.len() - tail, &self.patterns)
    }

    /// Output read up to a cap: scrubbed and kept to `cap` bytes. `total`
    /// is how many bytes there were and `eof` whether the reading reached
    /// the stream's end; where it did not, or `total` is more than `raw`
    /// (the reading stopped short: aborted, failed or past the capture
    /// buffer, `#23538` M2), a cut-off secret at the end is dropped
    /// before anything is scrubbed (`#22128` Note, the node's
    /// `integrations::finished`): a secret inside a longer one the reading
    /// cut off (a password inside its database URL) would be scrubbed out
    /// of the cut piece first, and the piece would no longer read as the
    /// longer one's start, so its shell (`postgres://admin:[REDACTED]@db.inte`)
    /// would come back. Says whether it was cut, by what was actually lost:
    /// more was written than kept (`total` over `raw`), that cut-off end
    /// was dropped, or what is left scrubbed is over `cap`. A reading that
    /// only missed its end (a grandchild holding the pipe) with nothing
    /// dropped is not cut (`#23538` Review 1 P2-2).
    pub fn finish_capped(&self, raw: &[u8], total: usize, eof: bool, cap: usize) -> (Vec<u8>, bool) {
        let read_short = !eof || total > raw.len();
        let kept = if read_short { &raw[..self.unsplit_end(raw)] } else { raw };
        let trimmed = kept.len() < raw.len();
        let mut out = self.scrub(kept);
        let cut = total > raw.len() || trimmed || out.len() > cap;
        if out.len() > cap {
            out.truncate(cap);
        }
        (out, cut)
    }
}

/// One run.
pub struct ExecRequest<'a> {
    pub manifest: &'a IntegrationManifest,
    /// The installed program: an absolute path (from
    /// [`crate::installer::stage_verified_binary`], or a package's program
    /// resolved inside it). Never looked up on the `PATH`.
    pub program: &'a Path,
    /// The folder pill keeps profiles in: pill's own, `0700`, never one a
    /// program or another user can write to (each run makes it so).
    pub profiles_root: &'a Path,
    pub profile: &'a ProfileId,
    /// Variable name to value, each a variable the manifest declares; they
    /// reach the program in its environment.
    pub secrets: &'a BTreeMap<String, String>,
    /// The arguments, after the program's name and `runtime.args`.
    pub argv: &'a [String],
    pub timeout_ms: u64,
    /// The most kept of each of stdout and stderr.
    pub max_output_bytes: usize,
    /// Where it runs; left out, the profile's folder. Either way the
    /// working folder may not be, hold or sit inside `package_dir`, the
    /// program's own folder (as named and once links are followed), or the
    /// folder holding an npm install's `node_modules`; so `$HOME` is
    /// refused while installs live under `~/.pill`. The folder `/` itself is
    /// never counted as the program's.
    pub cwd: Option<&'a Path>,
    /// The installed package, an absolute path: where an interpreter's
    /// pinned `./script` is found (never the working folder). Required when
    /// the program is an interpreter running a `./script`. Neither it nor
    /// the program's folders may overlap `profiles_root`, on every run and
    /// whatever `cwd` is, and the working folder may not overlap it.
    /// Pass the version's install folder
    /// ([`crate::installer::versioned_install_dir`]) for a native binary
    /// too: only then is all of it, not just the program's own folder, kept
    /// apart from where the program runs.
    pub package_dir: Option<&'a Path>,
}

/// What a run gave back, secrets scrubbed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecOutput {
    /// `None` when it was ended by a signal.
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// stdout or stderr lost output: more was written than the capture
    /// keeps, a cut-off secret or character at the end of a reading that
    /// stopped short (an aborted or failed read, more than is kept) was
    /// dropped, or it was still longer than `max_output_bytes` once
    /// scrubbed. False when a reading only missed the stream's end (a
    /// grandchild holding the pipe) with nothing dropped, and when the raw
    /// output was over `max_output_bytes` only until scrubbed secrets
    /// shrank it back within it.
    pub truncated: bool,
    /// Measured from the start of the execution, any wait retrying a busy
    /// executable included.
    pub duration_ms: u64,
}

impl ExecOutput {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

#[cfg(unix)]
extern "C" {
    fn killpg(pgrp: i32, sig: i32) -> i32;
}
#[cfg(unix)]
const SIGKILL: i32 = 9;

/// A run's process group (`process_group(0)`): killed, every process in it,
/// when this is dropped, as the hub's sandboxes are (`crates/hub/src/sandboxes.rs`).
/// On Windows there is no group: only the program itself is killed.
#[cfg_attr(windows, allow(dead_code))]
struct Group {
    id: Option<i32>,
    /// When the process it is named after started ([`started`]).
    start: Option<u64>,
}

/// When process `pid` started, in ticks since the kernel did, as Linux
/// tells it: with its number, what tells it from a later one given the same
/// number. `None` once it is reaped, and where there is no `/proc`.
fn started(pid: i32) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    // Its name, in brackets, may hold anything: what follows it is numbers.
    String::from_utf8_lossy(&stat).rsplit_once(") ")?.1.split_whitespace().nth(19)?.parse().ok()
}

impl Group {
    /// Taken before the child is waited for, while its number is still its
    /// own.
    fn of(pid: Option<u32>) -> Self {
        let id = pid.and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 0);
        Self { id, start: id.and_then(started) }
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        if let Some(group) = self.id.take() {
            // A number is not given out again while a process is left in the
            // group it names: another process there now means this group is
            // gone, and the one of that number is not ours. None there may
            // still be a group whose first process alone was reaped.
            if matches!((self.start, started(group)), (Some(ours), Some(there)) if ours != there) {
                return;
            }
            // SAFETY: killpg sends a signal and touches no memory; a group
            // already gone answers ESRCH, which is ignored.
            unsafe { killpg(group, SIGKILL) };
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Aborts a pipe's reader task when dropped: on every way out of
/// [`exec_integration`], its future dropped part-way included, so a reader
/// never outlives the run (a helper that `setsid()`s out of the process
/// group escapes its kill, and may hold the pipe open for ever).
struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// An interpreter's pinned `./script`, as the real, absolute path of a
/// regular file inside `package_dir` (links followed and kept inside it).
fn resolve_pinned_script(package_dir: Option<&Path>, profiles_root: &Path, script: &str) -> Result<PathBuf, RunnerError> {
    let Some(dir) = package_dir else {
        return Err(RunnerError::Invalid(format!("the pinned script {script:?} needs the package folder (package_dir): it is never looked for in the working or profile folder")));
    };
    if !dir.is_absolute() {
        return Err(RunnerError::Invalid(format!("package_dir {:?} is not an absolute path", path_text(dir))));
    }
    let root = std::fs::canonicalize(dir).map_err(|err| RunnerError::Invalid(format!("package_dir {:?}: {err}", path_text(dir))))?;
    if !std::fs::metadata(&root).map(|meta| meta.is_dir()).unwrap_or(false) {
        return Err(RunnerError::Invalid(format!("package_dir {:?} is not a folder", path_text(dir))));
    }
    // Profiles are written by the programs: a package inside them (or
    // them inside a package) would let a program plant its next script.
    if let Ok(profiles) = std::fs::canonicalize(profiles_root) {
        if root.starts_with(&profiles) || profiles.starts_with(&root) {
            return Err(RunnerError::Invalid(format!("package_dir {:?} overlaps the profiles folder", path_text(dir))));
        }
    }
    let Some(relative) = script.strip_prefix("./").filter(|rest| !rest.is_empty() && !rest.split('/').any(|part| part.is_empty() || part == "." || part == "..")) else {
        return Err(RunnerError::Invalid(format!("the pinned script {script:?} is not ./path inside the package")));
    };
    let real = std::fs::canonicalize(root.join(relative)).map_err(|err| RunnerError::Invalid(format!("the pinned script {script:?}: {err}")))?;
    if !real.starts_with(&root) {
        return Err(RunnerError::Invalid(format!("the pinned script {script:?} is a link out of the package")));
    }
    if !std::fs::metadata(&real).map(|meta| meta.is_file()).unwrap_or(false) {
        return Err(RunnerError::Invalid(format!("the pinned script {script:?} is not a regular file")));
    }
    Ok(real)
}

/// Whether one folder is, holds or sits inside the other.
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The folder an npm install's outermost `node_modules` sits in (the
/// version's install folder, for `npm install --prefix`), if `path` is
/// under one.
fn node_modules_owner(path: &Path) -> Option<PathBuf> {
    let mut owner = PathBuf::new();
    for part in path.components() {
        if part.as_os_str() == "node_modules" {
            return Some(owner);
        }
        owner.push(part);
    }
    None
}

/// The real folders the program lives in: `real`'s folder, the folder
/// `program` is named in (links followed, when it resolves), and the folder
/// holding an npm install's `node_modules` when either is under one. The
/// root folder is never one of them: `/bin/echo` does not make every
/// working folder the program's.
fn program_dirs(program: &Path, real: &Path) -> Vec<PathBuf> {
    let named = program.parent().and_then(|dir| std::fs::canonicalize(dir).ok());
    let candidates = [real.parent().map(Path::to_path_buf), named.clone(), named.as_deref().and_then(node_modules_owner), node_modules_owner(real)];
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in candidates.into_iter().flatten() {
        if dir.parent().is_some() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// `package_dir`, which must be absolute, with links followed.
fn real_package(package: &Path) -> Result<PathBuf, RunnerError> {
    if !package.is_absolute() {
        return Err(RunnerError::Invalid(format!("package_dir {:?} is not an absolute path", path_text(package))));
    }
    std::fs::canonicalize(package).map_err(|err| RunnerError::Invalid(format!("package_dir {:?}: {err}", path_text(package))))
}

/// `path` as it will be once made: its nearest existing ancestor with links
/// followed, then the rest of it as written. A `..` in that rest is
/// refused: no folder on disk yet says where it would lead.
fn projected(path: &Path) -> Result<PathBuf, RunnerError> {
    for ancestor in path.ancestors().filter(|ancestor| !ancestor.as_os_str().is_empty()) {
        let Ok(mut out) = std::fs::canonicalize(ancestor) else { continue };
        for part in path.strip_prefix(ancestor).unwrap_or(Path::new("")).components() {
            match part {
                std::path::Component::Normal(name) => out.push(name),
                std::path::Component::CurDir => {}
                _ => return Err(RunnerError::Invalid(format!("{:?} climbs with .. out of a folder that does not exist yet", path_text(path)))),
            }
        }
        return Ok(out);
    }
    Err(RunnerError::Invalid(format!("{:?} is under no existing folder", path_text(path))))
}

/// Refuses a profiles folder (`profiles`: real, or [`projected`] before it
/// is made) that is, holds or sits inside the package or a folder the
/// program lives in ([`program_dirs`]). Programs write their profiles
/// (`XDG_*`, a config folder, tokens) whatever the working folder is, so
/// this holds on every run.
fn check_profiles_apart(profiles: &Path, profiles_root: &Path, package_dir: Option<&Path>, program_dirs: &[PathBuf]) -> Result<(), RunnerError> {
    if let Some(package) = package_dir {
        if overlaps(profiles, &real_package(package)?) {
            return Err(RunnerError::Invalid(format!("package_dir {:?} overlaps the profiles folder", path_text(package))));
        }
    }
    if let Some(dir) = program_dirs.iter().find(|dir| overlaps(profiles, dir)) {
        return Err(RunnerError::Invalid(format!("the profiles folder {:?} overlaps the program's folder {:?}: a program never keeps its profiles where it is installed", path_text(profiles_root), path_text(dir))));
    }
    Ok(())
}

/// Refuses `dir` (one of the folders a run makes under `profiles_root`, or
/// the root itself) when it, or any folder between the root and it, is a
/// link: a profile's folders are never links, so making them, or making
/// them `0700`, never reaches through one into the package, the program's
/// folders or anywhere else. Folders above `profiles_root` are the host's
/// (macOS's `/var` is a link to `/private/var`) and are not looked at.
///
/// Both are read without a trailing `/` or `/.` (`<link>/` would have the
/// kernel follow the link, so `symlink_metadata` would never see it).
fn refuse_linked(profiles_root: &Path, dir: &Path) -> Result<(), RunnerError> {
    let profiles_root: PathBuf = profiles_root.components().collect();
    let dir: PathBuf = dir.components().collect();
    for path in dir.ancestors().take_while(|path| path.starts_with(&profiles_root)) {
        if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(RunnerError::Invalid(format!("{:?} is a link: a profile's folders are never links", path_text(path))));
        }
    }
    Ok(())
}

/// Refuses a file of the profile's own (its Git config, a `file_envs`
/// file) that is not a plain file of its own, looked at without following
/// a link: a link, a folder, anything but a regular file (a FIFO, a socket,
/// a device) or, on Unix, a file with more than one hard link (a name in
/// the profile for a file elsewhere on the volume, `~/.gitconfig`). One
/// that is not there is the program's to make, and is never made here; any
/// other error looking at it is a refusal too. Its folders are walked never
/// through a link ([`crate::installer::private_dirs_under_root`]), so this
/// is the file's own name, refused as the node refuses a `profile_files`
/// entry.
fn refuse_linked_files(files: &[PathBuf]) -> Result<(), RunnerError> {
    for file in files {
        let meta = match std::fs::symlink_metadata(file) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(RunnerError::Invalid(format!("{:?} could not be looked at: {err}", path_text(file)))),
        };
        if meta.file_type().is_symlink() {
            return Err(RunnerError::Invalid(format!("{:?} is a link: a profile's files are never links", path_text(file))));
        }
        if meta.is_dir() {
            return Err(RunnerError::Invalid(format!("{:?} is a folder: a profile's file is never one", path_text(file))));
        }
        if !meta.is_file() {
            return Err(RunnerError::Invalid(format!("{:?} is not a plain file: a profile's files are plain files", path_text(file))));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() > 1 {
                return Err(RunnerError::Invalid(format!("{:?} has more than one hard link: a profile's files are its own", path_text(file))));
            }
        }
    }
    Ok(())
}

/// Refuses a working folder (`what`, as the message names it) that is,
/// holds or sits inside the package or a folder the program lives in
/// ([`program_dirs`]): what a program writes where it runs must never land
/// beside its pinned script, its binary, or what its install loads.
fn check_cwd(cwd: &Path, what: &str, package_dir: Option<&Path>, program_dirs: &[PathBuf]) -> Result<(), RunnerError> {
    let real_cwd = std::fs::canonicalize(cwd).map_err(|err| RunnerError::Invalid(format!("{what} {:?}: {err}", path_text(cwd))))?;
    if let Some(package) = package_dir {
        if overlaps(&real_cwd, &real_package(package)?) {
            return Err(RunnerError::Invalid(format!("{what} {:?} overlaps the package folder: a program never runs where its pinned script lives", path_text(cwd))));
        }
    }
    if let Some(dir) = program_dirs.iter().find(|dir| overlaps(&real_cwd, dir)) {
        return Err(RunnerError::Invalid(format!("{what} {:?} overlaps the program's folder {:?}: a program never runs where it is installed", path_text(cwd), path_text(dir))));
    }
    Ok(())
}

/// What a pipe gave: the first bytes kept, how many there were, and
/// whether its end was read (never on a read error or an aborted reader).
type Capture = Arc<Mutex<(Vec<u8>, usize, bool)>>;

/// Reads all of `reader` into `capture`, keeping the first `keep` bytes;
/// marks its end read only on a clean end of file (`#23538` M2).
async fn read_capped<R: AsyncRead + Unpin>(mut reader: R, keep: usize, capture: Capture) {
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) => {
                capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).2 = true;
                return;
            }
            Err(_) => return,
            Ok(read) => read,
        };
        let mut held = capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        held.1 = held.1.saturating_add(read);
        let room = keep.saturating_sub(held.0.len());
        held.0.extend_from_slice(&chunk[..read.min(room)]);
    }
}

fn taken(capture: &Capture) -> (Vec<u8>, usize, bool) {
    let mut held = capture.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (std::mem::take(&mut held.0), held.1, held.2)
}

/// Runs the integration's program once, as the module says: an absolute
/// program that is no shell, launcher or unpinned interpreter (by name and
/// once links are followed), an interpreter's pinned script taken from the
/// package by its absolute path, the blocked subcommands and flags refused
/// before it starts, the profile's folders made private, its environment
/// built, its own process group, a hard timeout, a bounded drain, capped output,
/// secrets scrubbed. Dropping the returned future part-way kills the
/// process group and aborts the pipe readers.
pub async fn exec_integration(request: ExecRequest<'_>) -> Result<ExecOutput, RunnerError> {
    exec_checked(request, Caller::Agent).await
}

/// Runs one of the manifest's own setup steps for the owner on the hosting
/// machine (see the module's "Setup steps"): exactly as
/// [`exec_integration`], but held to neither `blocked_subcommands` nor
/// `blocked_flags`. Never for words an agent passed.
pub async fn exec_setup_step(request: ExecRequest<'_>) -> Result<ExecOutput, RunnerError> {
    exec_checked(request, Caller::Setup).await
}

/// Who a run's arguments come from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Caller {
    /// An agent's call: every blocked subcommand and flag is refused.
    Agent,
    /// The manifest's own setup step, run by the host for the owner.
    Setup,
}

async fn exec_checked(request: ExecRequest<'_>, caller: Caller) -> Result<ExecOutput, RunnerError> {
    let checks = caller == Caller::Agent;
    let manifest = request.manifest;
    if manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return Err(RunnerError::Invalid("a remote_mcp integration has no program to run".into()));
    }
    let program = request.program;
    let program_text = path_text(program);
    if !program.is_absolute() {
        return Err(RunnerError::Invalid(format!("program {program_text:?} is not an absolute path: run the installed binary, never one found on the PATH or in the profile folder")));
    }
    if !request.profiles_root.is_absolute() {
        return Err(RunnerError::Invalid(format!("profiles_root {:?} is not an absolute path", path_text(request.profiles_root))));
    }
    if request.profiles_root.components().any(|part| matches!(part, std::path::Component::ParentDir)) {
        return Err(RunnerError::Invalid(format!("profiles_root {:?} climbs with ..: name the profiles folder itself", path_text(request.profiles_root))));
    }
    if request.profiles_root.file_name().is_none() {
        return Err(RunnerError::Invalid(format!("profiles_root {:?} names no folder of its own", path_text(request.profiles_root))));
    }
    let command = manifest.runtime.command();
    if is_shell(&program_text) || is_shell(command) {
        return Err(RunnerError::ShellRefused(program_text));
    }

    let mut resolved = resolve_profile_env(manifest, request.profiles_root, request.profile, request.secrets)?;
    if checks {
        apply_tier_pins(manifest, &mut resolved, None)?;
    }
    let args = &manifest.runtime.args;
    // The manifest's blocked flags, and the ones pill passes itself: the
    // profile's own and a level's (a second `--store` never re-points it).
    let caller_blocked = manifest.caller_blocked_flags();
    // Refused before anything starts, even a program that is not there:
    // by name, an interpreter's pinned words are not subcommands.
    // An agent's run here knows no level: every blocked flag holds, a
    // level's own (`tier`) too, the strictest reading. The hub, which knows
    // the caller's level, passes the node only those that hold at it.
    if checks {
        let pinned = pinned_len(is_interpreter(&program_text) || is_interpreter(command), args);
        let fixed: Vec<String> = args[..pinned].iter().chain(&resolved.prefix_args).cloned().collect();
        if let Some(prefix) = blocked_prefix_in(&manifest.runtime.blocked_subcommands, &fixed, &args[pinned..], request.argv) {
            return Err(RunnerError::Blocked { prefix: prefix.clone(), leading_flag: starts_with_flag(request.argv) });
        }
        if let Some((entry, argparse_tail)) = exact_blocked_flag_in(manifest, &caller_blocked, &fixed, &args[pinned..], request.argv) {
            return Err(blocked_flag_error(entry, argparse_tail));
        }
        if manifest.runtime.normalize_blocked_flags() {
            if let Some(entry) = normalized_blocked_flag_in(&caller_blocked, &fixed, &args[pinned..], request.argv) {
                return Err(blocked_flag_error(entry, false));
            }
        }
        arg_prefixes_pass(&manifest.runtime.arg_prefixes_blocked_at(None), request.argv)?;
        check_blocked_arg_substrings(manifest, request.argv)?;
        check_blocked_unquoted_names(manifest, request.argv)?;
        check_blocked_flag_value_suffixes(manifest, request.argv)?;
        flag_values_hold_nothing_blocked(manifest, None, &fixed, &args[pinned..], request.argv)?;
        flag_values_on_their_hosts(manifest, None, &fixed, &args[pinned..], request.argv)?;
        check_blocked_dotted_flags(manifest, request.argv)?;
    }
    let secret_values: Vec<&String> = request.secrets.values().filter(|value| value.len() >= MIN_SECRET_LEN).collect();
    if request.argv.iter().any(|arg| secret_values.iter().any(|secret| arg.contains(secret.as_str()))) {
        return Err(RunnerError::SecretInArgv);
    }

    // What the program really is, links followed: `tool -> /bin/sh` is a shell.
    let real = std::fs::canonicalize(program).map_err(RunnerError::Spawn)?;
    let real_text = path_text(&real);
    if is_shell(&real_text) {
        return Err(RunnerError::ShellRefused(real_text));
    }
    let names = [program_text.as_str(), real_text.as_str(), command];
    let mut interpreted = false;
    for name in names {
        if is_interpreter(name) {
            if !pins_script(name, args) {
                return Err(RunnerError::InterpreterRefused(name.to_string()));
            }
            interpreted = true;
        }
    }
    // The words pill pins are the interpreter's own: a program that is
    // another interpreter than the manifest names (`command: deno`, the
    // program `node`) would read `run` as a script in the working folder.
    let families: BTreeSet<String> = names.iter().filter(|name| is_interpreter(name)).map(|name| interpreter_family(name)).collect();
    if families.len() > 1 {
        return Err(RunnerError::Invalid(format!(
            "program {program_text:?} ({real_text:?}) and runtime.command {command:?} name different interpreters ({}): run the interpreter the manifest names",
            families.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    // The flags pill adds are those of the interpreter the program is, by
    // its own names only: `runtime.command` alone never adds one, so a
    // native program a manifest calls `deno` is never handed `run`.
    let program_names = [program_text.as_str(), real_text.as_str()];
    let named = |bases: &[&str]| program_names.iter().any(|name| is_interpreter(name) && bases.contains(&program_base(name).as_str()));

    // What an interpreter runs, as it will run: its flags, then the
    // package's script (rewritten below to its absolute path; never left
    // to resolve against the working folder, the profile's) or `-I -m
    // module`. The profile's flag follows, as the script's.
    let manifest_pinned = pinned_len(interpreted, args);
    let mut pinned: Vec<String> = Vec::new();
    let mut script_at = None;
    if manifest_pinned == 1 {
        if named(&["python", "pypy"]) {
            pinned.push("-s".into());
        }
        if named(&["rscript"]) {
            pinned.extend(["--no-init-file".to_string(), "--no-environ".to_string()]);
        }
        if named(&["deno"]) {
            // Never `deno.json`/`deno.jsonc` (and its import map) found
            // from the working folder; `run` is pinned, never a subcommand.
            pinned.extend(["run".to_string(), "--no-config".to_string()]);
        }
        script_at = Some(pinned.len());
        pinned.push(args[0].clone());
    } else if manifest_pinned == 2 {
        if named(&["python", "pypy"]) {
            pinned.push("-I".into());
        }
        pinned.extend(args[..2].iter().cloned());
        // Java's `-jar ./tool.jar` (only Java's: [`pins_script`]) names a
        // file in the package, found there as a `./script` is, never in the
        // working or profile folder.
        if args[0] == "-jar" {
            script_at = Some(pinned.len() - 1);
        }
    }
    let rest = &args[manifest_pinned..];
    // Again, on the exact vector, now that links are followed.
    let fixed: Vec<String> = pinned.iter().chain(&resolved.prefix_args).cloned().collect();
    if checks {
        if let Some(prefix) = blocked_prefix_in(&manifest.runtime.blocked_subcommands, &fixed, rest, request.argv) {
            return Err(RunnerError::Blocked { prefix: prefix.clone(), leading_flag: starts_with_flag(request.argv) });
        }
        if let Some((entry, argparse_tail)) = exact_blocked_flag_in(manifest, &caller_blocked, &fixed, rest, request.argv) {
            return Err(blocked_flag_error(entry, argparse_tail));
        }
        if manifest.runtime.normalize_blocked_flags() {
            if let Some(entry) = normalized_blocked_flag_in(&caller_blocked, &fixed, rest, request.argv) {
                return Err(blocked_flag_error(entry, false));
            }
        }
        arg_prefixes_pass(&manifest.runtime.arg_prefixes_blocked_at(None), request.argv)?;
        check_blocked_arg_substrings(manifest, request.argv)?;
        check_blocked_unquoted_names(manifest, request.argv)?;
        check_blocked_flag_value_suffixes(manifest, request.argv)?;
        flag_values_hold_nothing_blocked(manifest, None, &fixed, rest, request.argv)?;
        flag_values_on_their_hosts(manifest, None, &fixed, rest, request.argv)?;
        check_blocked_dotted_flags(manifest, request.argv)?;
    }
    let program_dirs = program_dirs(program, &real);
    // Before any folder is made or made private: a refused run leaves
    // nothing behind in, and changes no mode on, the package or the
    // program's folders. Every folder the run makes is checked, not only
    // the root: a link planted at `<root>/<id>`, at the profile's folder or
    // at one of its own (`config`, `tokens`, ...) would have them made, and
    // made `0700`, wherever it points.
    for dir in &resolved.dirs {
        refuse_linked(request.profiles_root, dir)?;
        check_profiles_apart(&projected(dir)?, dir, request.package_dir, &program_dirs)?;
    }
    refuse_linked_files(&resolved.files)?;
    if let Some(cwd) = request.cwd {
        check_cwd(cwd, "cwd", request.package_dir, &program_dirs)?;
    }

    // Made, and made `0700`, one folder at a time from `profiles_root`,
    // each opened `O_NOFOLLOW` from its parent's descriptor: a link swapped
    // in after the checks above is refused, never followed.
    let dirs: Vec<&Path> = resolved.dirs.iter().map(PathBuf::as_path).collect();
    crate::installer::private_dirs_under_root(request.profiles_root, &dirs).map_err(|err| match err.kind() {
        io::ErrorKind::InvalidInput => RunnerError::Invalid(err.to_string()),
        _ => RunnerError::Io(err),
    })?;

    // After the folders exist, so a profiles folder made this run is
    // checked against the package too.
    if let Some(at) = script_at {
        let script = resolve_pinned_script(request.package_dir, request.profiles_root, &pinned[at])?;
        pinned[at] = script.to_str().ok_or_else(|| RunnerError::Invalid(format!("the pinned script {:?} is not UTF-8", path_text(&script))))?.to_string();
    }
    // Again, now that the folders exist and their links can be followed,
    // each of them; and when the profile's folder is the working folder, it
    // is kept apart from the program as a `cwd` is.
    for dir in &resolved.dirs {
        refuse_linked(request.profiles_root, dir)?;
        let real_dir = std::fs::canonicalize(dir).map_err(|err| RunnerError::Invalid(format!("profile folder {:?}: {err}", path_text(dir))))?;
        check_profiles_apart(&real_dir, dir, request.package_dir, &program_dirs)?;
    }
    // Last before the program starts, its folders now walked: none of the
    // files it is pointed at may be a link, a folder, a special file or a
    // hard link.
    refuse_linked_files(&resolved.files)?;
    if request.cwd.is_none() {
        check_cwd(&resolved.profile_dir, "the profile folder", request.package_dir, &program_dirs)?;
    }

    let mut full: Vec<String> = pinned;
    full.extend(resolved.prefix_args.iter().cloned());
    full.extend(rest.iter().cloned());
    full.extend(request.argv.iter().cloned());
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(&full).env_clear();
    for name in PASSTHROUGH_ENV {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.envs(&resolved.env);
    cmd.current_dir(request.cwd.unwrap_or(resolved.profile_dir.as_path()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let scrubber = SecretScrubber::new(request.secrets.values());
    let keep = request.max_output_bytes.saturating_add(scrubber.longest());
    let started = tokio::time::Instant::now();
    let deadline = started + Duration::from_millis(request.timeout_ms);
    let mut child = spawn_retrying_busy(&mut cmd, deadline).await.map_err(RunnerError::Spawn)?;
    let mut group = Group::of(child.id());
    let stdout = child.stdout.take().ok_or_else(|| RunnerError::Invalid("no stdout pipe".into()))?;
    let stderr = child.stderr.take().ok_or_else(|| RunnerError::Invalid("no stderr pipe".into()))?;
    let (out_capture, err_capture): (Capture, Capture) = (Arc::default(), Arc::default());
    let mut out_task = tokio::spawn(read_capped(stdout, keep, out_capture.clone()));
    let mut err_task = tokio::spawn(read_capped(stderr, keep, err_capture.clone()));
    // Aborted on every way out, this future's drop included.
    let readers = (AbortOnDrop(out_task.abort_handle()), AbortOnDrop(err_task.abort_handle()));

    let waited = tokio::time::timeout_at(deadline, child.wait()).await;
    let status = match waited {
        Ok(status) => status.map_err(RunnerError::Io),
        Err(_) => {
            group.kill();
            let _ = child.kill().await;
            return Err(RunnerError::Timeout { after_ms: request.timeout_ms });
        }
    };
    // It exited: read what is left, but never wait on a grandchild that
    // kept the pipes open.
    let _ = tokio::time::timeout(Duration::from_millis(DRAIN_GRACE_MS), async {
        let _ = (&mut out_task).await;
        let _ = (&mut err_task).await;
    })
    .await;
    group.kill();
    // Whatever is still being read (a grandchild holding a pipe) is dropped.
    drop(readers);
    let status = status?;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (out, out_total, out_eof) = taken(&out_capture);
    let (err, err_total, err_eof) = taken(&err_capture);
    let (stdout, out_cut) = scrubber.finish_capped(&out, out_total, out_eof, request.max_output_bytes);
    let (stderr, err_cut) = scrubber.finish_capped(&err, err_total, err_eof, request.max_output_bytes);
    Ok(ExecOutput { exit_code: status.code(), stdout, stderr, truncated: out_cut || err_cut, duration_ms })
}

/// How often, and how long apart, a spawn refused with `ETXTBSY` is tried
/// again (at most 400 ms of backoff sleeps, never past the run's deadline).
#[cfg(unix)]
const BUSY_RETRIES: u32 = 20;
#[cfg(unix)]
const BUSY_BACKOFF: Duration = Duration::from_millis(20);

/// Starts `cmd`. A program just written can be busy (`ETXTBSY`) for a
/// moment on Linux, while another thread's forked child still holds it open
/// for writing until it execs: that refusal alone is tried again, a bounded
/// number of times and never past `deadline`. Any other error is returned at
/// once.
async fn spawn_retrying_busy(cmd: &mut tokio::process::Command, deadline: tokio::time::Instant) -> io::Result<tokio::process::Child> {
    #[cfg(unix)]
    {
        let mut retries = 0;
        loop {
            match cmd.spawn() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() || retries >= BUSY_RETRIES {
                        return Err(err);
                    }
                    retries += 1;
                    tokio::time::sleep(BUSY_BACKOFF.min(remaining)).await;
                    // The sleep may have reached the deadline: never spawn
                    // at or past it.
                    if tokio::time::Instant::now() >= deadline {
                        return Err(err);
                    }
                }
                spawned => return spawned,
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = deadline;
        cmd.spawn()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    /// A folder of its own under the temp folder, removed when dropped
    /// (its mode given back first).
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(what: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("pill-leaf-{what}-{}", crate::installer::unguessable()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn refused(files: &[PathBuf], says: &str) {
        match refuse_linked_files(files) {
            Err(RunnerError::Invalid(why)) => assert!(why.contains(says), "{files:?}: {why}"),
            other => panic!("{files:?}: {other:?}, not refused as {says:?}"),
        }
    }

    /// #22185 §2: a profile's file that is a FIFO, a device or a hard link
    /// to a file elsewhere is refused, the file left as it was; one not
    /// there, or a regular file of its own, is the program's.
    #[test]
    fn a_profile_file_is_a_plain_file_of_its_own() {
        let dir = Scratch::new("kinds");
        let missing = dir.0.join("missing");
        let plain = dir.0.join("plain");
        std::fs::write(&plain, "mine").unwrap();
        refuse_linked_files(&[missing.clone(), plain.clone()]).unwrap();
        assert!(!missing.exists());

        let elsewhere = dir.0.join("gitconfig-elsewhere");
        std::fs::write(&elsewhere, "[user]\n").unwrap();
        let hard = dir.0.join("hard");
        std::fs::hard_link(&elsewhere, &hard).unwrap();
        refused(&[plain.clone(), hard.clone()], "more than one hard link");
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "[user]\n");
        // The other name gone, it is a file of its own again.
        std::fs::remove_file(&elsewhere).unwrap();
        refuse_linked_files(std::slice::from_ref(&hard)).unwrap();

        let fifo = dir.0.join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", io::Error::last_os_error());
        // Looked at, never opened: a FIFO with no writer would block.
        refused(std::slice::from_ref(&fifo), "is not a plain file");
        assert!(std::fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo());

        refused(&[PathBuf::from("/dev/null")], "is not a plain file");
    }

    /// `#23538` M2: a pipe's end is marked read only on a clean end of
    /// file; a read error or an aborted reader leaves it unread.
    #[tokio::test]
    async fn a_pipes_end_is_read_only_on_a_clean_end_of_file() {
        struct Failing;
        impl AsyncRead for Failing {
            fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<io::Result<()>> {
                std::task::Poll::Ready(Err(io::Error::other("broken pipe")))
            }
        }
        let capture = Capture::default();
        read_capped(&b"hello"[..], 3, capture.clone()).await;
        assert_eq!(taken(&capture), (b"hel".to_vec(), 5, true), "a clean end");
        let capture = Capture::default();
        read_capped((&b"he"[..]).chain(Failing), 3, capture.clone()).await;
        assert_eq!(taken(&capture), (b"he".to_vec(), 2, false), "a read error");
        // Aborted while it waits for more (a grandchild holding the pipe).
        let (mut writer, reader) = tokio::io::duplex(64);
        let capture = Capture::default();
        let task = tokio::spawn(read_capped(reader, 100, capture.clone()));
        tokio::io::AsyncWriteExt::write_all(&mut writer, b"partial").await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while capture.lock().unwrap().1 < 7 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("read");
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(taken(&capture), (b"partial".to_vec(), 7, false), "aborted");
        drop(writer);
    }

    /// A run's group is killed, but not one of its number whose first process
    /// started at another time: that one is not ours. Its own first process
    /// already reaped, what it left in the group is still killed.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_is_killed_only_where_its_number_is_still_its_own() {
        use std::io::BufRead;
        use std::os::unix::process::{CommandExt, ExitStatusExt};

        /// Killed and reaped when dropped, a failed assertion included.
        struct Held(std::process::Child);
        impl Drop for Held {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let mut child = Held(std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap());
        let pid = child.0.id();
        let mut group = Group::of(Some(pid));
        assert!(group.start.is_some());
        assert_eq!(group.start, started(pid as i32));
        group.start = group.start.map(|at| at + 1);
        group.kill();
        drop(group);
        std::thread::sleep(Duration::from_millis(100));
        assert!(child.0.try_wait().unwrap().is_none(), "another's");
        Group::of(Some(pid)).kill();
        assert_eq!(child.0.wait().unwrap().signal(), Some(SIGKILL), "its own");

        // The helper holds the pipe open: its end is the pipe's.
        let mut sh = Held(std::process::Command::new("sh").arg("-c").arg("sleep 60 & echo up; read -r _").process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
        let mut group = Group::of(Some(sh.0.id()));
        let mut out = std::io::BufReader::new(sh.0.stdout.take().unwrap());
        let mut said = String::new();
        out.read_line(&mut said).unwrap();
        drop(sh.0.stdin.take());
        sh.0.wait().unwrap();
        assert!(started(sh.0.id() as i32).is_none(), "reaped");
        let before = std::time::Instant::now();
        group.kill();
        said.clear();
        assert_eq!(out.read_line(&mut said).unwrap(), 0);
        assert!(before.elapsed() < Duration::from_secs(30), "what it left");
    }

    /// #22185 §2: an error other than not-there, looking at a profile's
    /// file, refuses the run rather than letting it go ahead unchecked.
    #[test]
    fn a_profile_file_that_cannot_be_looked_at_is_refused() {
        let dir = Scratch::new("search");
        let shut = dir.0.join("shut");
        std::fs::create_dir(&shut).unwrap();
        std::fs::write(shut.join("gitconfig"), "[user]\n").unwrap();
        // A NUL can never be looked at: refused, not let through.
        refused(&[PathBuf::from(std::ffi::OsStr::from_bytes(b"a\0b"))], "could not be looked at");
        // A file under a folder that cannot be searched (root searches anyway).
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
        let unprivileged = unsafe { libc::geteuid() } != 0;
        if unprivileged {
            refused(&[shut.join("gitconfig")], "could not be looked at");
        }
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        refuse_linked_files(&[shut.join("gitconfig")]).unwrap();
    }
}
