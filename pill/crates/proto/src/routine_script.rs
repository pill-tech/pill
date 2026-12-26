//! What a routine runs as a program: a script, where it runs, the gate that
//! decides whether a run goes ahead, and how a supervised watcher stands.
//!
//! These are shared, word for word, by the record (which checks and keeps
//! them), the node (which runs them) and the hub (which places them and
//! reports back). Nothing here starts a process or opens a port: a watcher
//! is a long-running program on a node that the node supervises, never an
//! endpoint anyone calls in on.
//!
//! The one decision every side must make the same way, whether a gate's
//! output means "go", "skip" or "error", is [`evaluate_gate_result`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::ids::{Millis, NodeId, PlaceId, RoleId, ThreadId};

// ----------------------------------------------------------------- limits

/// The most a payload (a trigger's, or a gate's output passed on) may hold,
/// in bytes. Longer is cut at a character boundary.
pub const ROUTINE_PAYLOAD_MAX: usize = 65_536;
/// The longest an inline script may be, in bytes.
pub const ROUTINE_SCRIPT_MAX: usize = 65_536;
/// The longest a program, an interpreter's path or a working folder may be,
/// in bytes.
pub const ROUTINE_PROGRAM_MAX: usize = 1_024;
/// The most arguments a program may be given, and the longest each, in bytes.
pub const ROUTINE_ARGS_MAX: usize = 64;
pub const ROUTINE_ARG_MAX: usize = 4_096;
/// The most environment names a script may be given, and the longest each.
pub const ROUTINE_ENV_KEYS_MAX: usize = 32;
pub const ROUTINE_ENV_KEY_MAX: usize = 128;
/// The longest an error message kept from a script may be, in bytes.
pub const ROUTINE_ERROR_MAX: usize = 2_048;

/// How long an event or a watcher waits for more before it runs the
/// routine, when it says nothing, and the least and most it may say.
pub const DEBOUNCE_DEFAULT_MS: u64 = 5_000;
pub const DEBOUNCE_MIN_MS: u64 = 1_000;
pub const DEBOUNCE_MAX_MS: u64 = 3_600_000;
/// How long a gate may run, unless it says, and the least and most.
pub const GATE_TIMEOUT_DEFAULT_MS: u64 = 30_000;
pub const GATE_TIMEOUT_MIN_MS: u64 = 1_000;
pub const GATE_TIMEOUT_MAX_MS: u64 = 300_000;
/// How long a script action may run, unless it says, and the least and most.
pub const SCRIPT_TIMEOUT_DEFAULT_MS: u64 = 60_000;
pub const SCRIPT_TIMEOUT_MIN_MS: u64 = 1_000;
pub const SCRIPT_TIMEOUT_MAX_MS: u64 = 570_000;
/// The most a gate's and a script's timeouts may add up to: half a minute
/// under the ten minutes after which a run is cut, so a program that runs
/// out of time reads "timed out", never "cut".
pub const ROUTINE_PROGRAMS_MAX_MS: u64 = 570_000;
/// The longest a skip's reason may be, in bytes.
pub const ROUTINE_REASON_MAX: usize = 256;
/// The longest an event's name may be, in bytes.
pub const ROUTINE_EVENT_MAX: usize = 128;
/// The most events' payloads one run keeps when events fold into it; past
/// that (or past [`ROUTINE_PAYLOAD_MAX`] in all) they are counted as
/// dropped.
pub const ROUTINE_FOLD_MAX: usize = 64;
/// Gate skips in a day after which a routine is taken to be in a storm:
/// it turns off and asks.
pub const ROUTINE_SKIPS_MAX_PER_DAY: u32 = 2_000;
/// Environment names a script is never given, whatever it asks: what a
/// shell, a loader or an interpreter reads to change what runs.
pub const ROUTINE_ENV_DENIED: &[&str] = &[
    "PATH", "HOME", "SHELL", "USER", "LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT", "BASH_ENV", "ENV", "IFS",
    "NODE_OPTIONS", "NODE_PATH", "PERLLIB", "ZDOTDIR", "GIT_SSH_COMMAND", "GIT_SSH", "GIT_EXEC_PATH",
    "SHELLOPTS", "BASHOPTS", "PS4", "PROMPT_COMMAND", "JAVA_TOOL_OPTIONS", "GIT_ASKPASS",
    "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND", "GIT_TEMPLATE_DIR", "SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "EDITOR", "VISUAL", "PAGER",
    "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS",
    // Names a shell keeps read-only (bash run as `sh`): exporting one stops
    // the shell before anything it was given is cleaned up.
    "PPID", "UID", "EUID", "BASH_VERSINFO",
];
/// Prefixes of environment names a script is never given, for the same
/// reason: a loader's (`LD_`, `DYLD_`), an interpreter's own (`PYTHON`,
/// `RUBY`, `PERL5`), git's configuration (`GIT_CONFIG_`), and pill.dev's
/// own (`PILL_`, which the node sets for every script).
pub const ROUTINE_ENV_DENIED_PREFIXES: &[&str] = &["LD_", "DYLD_", "PYTHON", "RUBY", "PERL5", "GIT_CONFIG_", ROUTINE_ENV_OWN_PREFIX];
/// The prefix of the names pill.dev sets for a script itself
/// (`PILL_ROUTINE_ID` and the rest).
pub const ROUTINE_ENV_OWN_PREFIX: &str = "PILL_";
/// A watcher that fails this many times within [`WATCH_CRASH_WINDOW_MS`] of
/// its first failure has crashed: it is not restarted again on its own.
pub const WATCH_CRASH_FAILURES: u32 = 5;
pub const WATCH_CRASH_WINDOW_MS: Millis = 5 * 60_000;
/// The first wait before a failed watcher is started again; it doubles with
/// each failure, up to [`WATCH_BACKOFF_MAX_MS`].
pub const WATCH_BACKOFF_BASE_MS: Millis = 2_000;
pub const WATCH_BACKOFF_MAX_MS: Millis = 5 * 60_000;

/// The interpreters an inline script may name by their bare name. Any
/// other is named by its absolute path.
pub const ROUTINE_INTERPRETERS: &[&str] = &["bash", "sh", "zsh", "python3", "python", "node", "bun", "deno", "ruby", "perl"];

fn yes() -> bool {
    true
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Reads a field that may be set (`{...}`), cleared (`null`) or left out.
pub(crate) fn set_or_clear<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

// ----------------------------------------------------------------- script

/// A program a routine runs on a node.
// `argv` runs the program with its arguments and no shell, so nothing in
// them is expanded or split; `cwd` left out is the routine's own folder.
// `inline` is a script the hub keeps, written to the routine's own folder
// on the node and run by its interpreter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineScript {
    /// A program and its arguments, no shell.
    Argv {
        program: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    /// A script run by `interpreter`.
    Inline { interpreter: String, content: String },
}

// Their schemas, said flat: one object with its `kind` and the fields each
// kind takes, rather than a branch a kind. The same JSON either way, at a
// fraction of what every routine tool is sent (`tool_budgets`).
impl JsonSchema for RoutineScript {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("RoutineScript")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "`argv`: `program` with `args`, no shell (`cwd` optional). `inline`: `content` run by `interpreter`.",
            "properties": {
                "kind": { "enum": ["argv", "inline"] },
                "program": { "type": "string" },
                "args": { "type": "array", "items": { "type": "string" } },
                "cwd": { "type": "string" },
                "interpreter": { "type": "string" },
                "content": { "type": "string" },
            },
            "required": ["kind"],
        })
    }
}

impl JsonSchema for RoutineRunsOn {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("RoutineRunsOn")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Where its program runs: `node` (`node`), `kind` (`node_kind`), `place` (`place`), or `project_default`.",
            "properties": {
                "kind": { "enum": ["project_default", "node", "kind", "place"] },
                "node": { "type": "string" },
                "node_kind": { "type": "string" },
                "place": { "type": "string" },
            },
            "required": ["kind"],
        })
    }
}

/// When an Assistant routine runs, as its tool is told: it never watches,
/// so its schema leaves the watcher (and an event's filter) out. What it
/// reads is a `RoutineWhen` all the same.
pub(crate) fn assistant_when_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "description": "`every` (`interval` ms), `at` (`at.times`: minutes after midnight; `at.days`, empty for every day), `on` (`event`: a record event's name) or `manual`.",
        "properties": {
            "kind": { "enum": ["every", "at", "on", "manual"] },
            "interval": { "type": "integer" },
            "at": {
                "type": "object",
                "properties": {
                    "times": { "type": "array", "items": { "type": "integer" } },
                    "days": { "type": "array", "items": { "enum": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] } },
                },
            },
            "event": { "type": "string" },
        },
        "required": ["kind"],
    })
}

/// Whether text holds a character no program, path or argument holds: a NUL.
fn has_nul(text: &str) -> bool {
    text.contains('\0')
}

/// What a path to an interpreter may be made of: letters, digits and `.`,
/// `_`, `/`, `+`, `@`, `-`, so no shell reads it as more than one word.
fn plain_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '+' | '@' | '-'))
        && path.split('/').all(|segment| segment != "..")
}

impl RoutineScript {
    /// Whether it is well formed: see each limit above. The words say what
    /// is wrong.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            RoutineScript::Argv { program, args, cwd } => {
                if program.trim().is_empty() {
                    return Err("a script's program cannot be empty".into());
                }
                if program.trim() != program {
                    return Err("a script's program has no spaces around it".into());
                }
                if program.len() > ROUTINE_PROGRAM_MAX {
                    return Err(format!("a script's program is at most {ROUTINE_PROGRAM_MAX} bytes"));
                }
                if program.chars().any(char::is_control) {
                    return Err("a script's program holds no control characters".into());
                }
                if args.len() > ROUTINE_ARGS_MAX {
                    return Err(format!("a script takes at most {ROUTINE_ARGS_MAX} arguments"));
                }
                for arg in args {
                    if arg.len() > ROUTINE_ARG_MAX {
                        return Err(format!("a script's argument is at most {ROUTINE_ARG_MAX} bytes"));
                    }
                    if has_nul(arg) {
                        return Err("a script's argument holds no NUL".into());
                    }
                }
                if let Some(cwd) = cwd {
                    if cwd.trim().is_empty() {
                        return Err("a script's folder, when named, cannot be empty".into());
                    }
                    if cwd.len() > ROUTINE_PROGRAM_MAX {
                        return Err(format!("a script's folder is at most {ROUTINE_PROGRAM_MAX} bytes"));
                    }
                    if cwd.chars().any(char::is_control) {
                        return Err("a script's folder holds no control characters".into());
                    }
                }
                Ok(())
            }
            RoutineScript::Inline { interpreter, content } => {
                let known = ROUTINE_INTERPRETERS.contains(&interpreter.as_str());
                if !known && !(interpreter.len() <= ROUTINE_PROGRAM_MAX && plain_path(interpreter)) {
                    return Err(format!(
                        "a script's interpreter is one of {} or an absolute path of plain characters",
                        ROUTINE_INTERPRETERS.join(", ")
                    ));
                }
                if content.trim().is_empty() {
                    return Err("a script cannot be empty".into());
                }
                if content.len() > ROUTINE_SCRIPT_MAX {
                    return Err(format!("a script is at most {ROUTINE_SCRIPT_MAX} bytes"));
                }
                if has_nul(content) {
                    return Err("a script holds no NUL".into());
                }
                Ok(())
            }
        }
    }

    /// The SHA-256 of an inline script's text, in lowercase hex: what the
    /// node checks the file it wrote against. None for a program.
    pub fn content_sha256(&self) -> Option<String> {
        match self {
            RoutineScript::Inline { content, .. } => Some(hex(&Sha256::digest(content.as_bytes()))),
            RoutineScript::Argv { .. } => None,
        }
    }

    /// The SHA-256 of the whole script as JSON, in lowercase hex: changes
    /// whenever what would run changes.
    pub fn fingerprint(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        hex(&Sha256::digest(text.as_bytes()))
    }

    /// What it runs, in one line, for an approval: the program and its
    /// arguments, or the interpreter, the script's size and its hash.
    pub fn words(&self) -> String {
        match self {
            RoutineScript::Argv { program, args, cwd } => {
                let mut line = program.clone();
                for arg in args {
                    line.push(' ');
                    line.push_str(&shell_quoted(arg));
                }
                if let Some(cwd) = cwd {
                    line.push_str(&format!(" (in {cwd})"));
                }
                line
            }
            RoutineScript::Inline { interpreter, content } => format!(
                "a {interpreter} script of {} bytes, sha256 {}",
                content.len(),
                self.content_sha256().unwrap_or_default()
            ),
        }
    }
}

/// A fence of backticks longer than any run of them in `text`, so the
/// text can never close it.
fn fence_for(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    "`".repeat((longest + 1).max(3))
}

/// Text fenced word for word: a fence no line in it can close.
pub fn fenced_verbatim(text: &str) -> String {
    let fence = fence_for(text);
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}\n{text}{newline}{fence}")
}

impl RoutineScript {
    /// The script word for word, for the member's yes: an inline script's
    /// interpreter, SHA-256 and text fenced exactly as it is (every line,
    /// brace and id kept); a program, its arguments as JSON (one string
    /// each, so none can read as two) and its folder.
    pub fn verbatim(&self) -> String {
        match self {
            RoutineScript::Inline { interpreter, content } => {
                let fence = fence_for(content);
                let tag: String = interpreter.rsplit('/').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                let newline = if content.ends_with('\n') { "" } else { "\n" };
                format!(
                    "Interpreter: {interpreter}\nSHA-256: {}\n{fence}{tag}\n{content}{newline}{fence}",
                    self.content_sha256().unwrap_or_default()
                )
            }
            RoutineScript::Argv { program, args, cwd } => {
                let list = serde_json::to_string(args).unwrap_or_default();
                let fence = fence_for(&format!("{program}{list}"));
                let folder = match cwd {
                    Some(cwd) => format!("\nFolder: {cwd}"),
                    None => "\nFolder: the routine's own".to_owned(),
                };
                format!("Program, with no shell:\n{fence}\n{program}\n{list}\n{fence}{folder}")
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An argument as a shell would read it back as one word, for showing.
fn shell_quoted(arg: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | ':' | '=' | '@' | '%' | '+' | ',' | '-');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_owned();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

/// Checks a list of environment names a script is given: each a plain
/// identifier (`GITHUB_TOKEN`), never a value, none twice, at most
/// [`ROUTINE_ENV_KEYS_MAX`].
pub fn validate_env_keys(keys: &[String]) -> Result<(), String> {
    if keys.len() > ROUTINE_ENV_KEYS_MAX {
        return Err(format!("a script is given at most {ROUTINE_ENV_KEYS_MAX} environment names"));
    }
    for (i, key) in keys.iter().enumerate() {
        let mut chars = key.chars();
        let ok = key.len() <= ROUTINE_ENV_KEY_MAX
            && chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok {
            return Err(format!(
                "`{}` is not an environment name: letters, digits and `_`, not starting with a digit, at most {ROUTINE_ENV_KEY_MAX}; name a secret, never give its value",
                key.chars().take(40).collect::<String>()
            ));
        }
        if key.starts_with(ROUTINE_ENV_OWN_PREFIX) {
            return Err(format!("`{key}`: an environment name may not start with {ROUTINE_ENV_OWN_PREFIX}, which pill.dev sets itself"));
        }
        if ROUTINE_ENV_DENIED.contains(&key.as_str()) || ROUTINE_ENV_DENIED_PREFIXES.iter().any(|prefix| key.starts_with(prefix)) {
            return Err(format!("`{key}` changes what a shell or loader runs: a script is never given it"));
        }
        if keys[..i].contains(key) {
            return Err(format!("`{key}` is named twice"));
        }
    }
    Ok(())
}

/// Checks the environment variables a program (a routine's, or a job's) is
/// given a kept secret under by another name (`env_secrets`: each
/// variable's name to the secret's): no name both there and in `env_keys`,
/// every name as [`validate_env_keys`] checks them all together (at most
/// [`ROUTINE_ENV_KEYS_MAX`] in all), and each secret named as a kept one
/// is ([`crate::ask::secret_name_ok`]), never one the hub keeps for itself
/// ([`crate::ask::secret_name_reserved`]). Names alone, never a value.
pub fn validate_env_secrets(env_keys: &[String], env_secrets: &BTreeMap<String, String>) -> Result<(), String> {
    if env_secrets.is_empty() {
        return validate_env_keys(env_keys);
    }
    if let Some(both) = env_secrets.keys().find(|key| env_keys.contains(key)) {
        return Err(format!("`{both}` is in both `env_keys` and `env_secrets`: name each variable once"));
    }
    let all: Vec<String> = env_keys.iter().chain(env_secrets.keys()).cloned().collect();
    validate_env_keys(&all)?;
    for (key, secret) in env_secrets {
        if !crate::ask::secret_name_ok(secret) {
            return Err(format!(
                "`{key}` names its secret with no spaces or line breaks, at most {} characters; name a kept secret, never give its value",
                crate::ask::SECRET_NAME_MOST
            ));
        }
        if crate::ask::secret_name_reserved(secret) {
            return Err(format!("`{key}`: `{secret}` is a secret the hub keeps for itself"));
        }
    }
    Ok(())
}

/// Checks the secrets a job is given (`Job::secrets`) as a routine's are
/// ([`validate_env_secrets`]), but for the one name of the hub's own a job
/// may hold: a secret lease's ([`crate::ask::lease_secret_name_ok`]), which
/// the hub writes there itself and refuses from anyone else. One the hub
/// holds no lease for fails its job as it starts.
pub fn validate_job_secrets(secrets: &BTreeMap<String, String>) -> Result<(), String> {
    let (leased, kept): (BTreeMap<String, String>, BTreeMap<String, String>) = secrets.iter().map(|(key, name)| (key.clone(), name.clone())).partition(|(_, name)| crate::ask::lease_secret_name_ok(name));
    validate_env_secrets(&leased.into_keys().collect::<Vec<_>>(), &kept)
}

/// Checks a time in milliseconds is within a range, for what `what` names.
fn within(value: Option<u64>, min: u64, max: u64, what: &str) -> Result<(), String> {
    match value {
        Some(v) if v < min || v > max => Err(format!("{what} is from {min} to {max} milliseconds")),
        _ => Ok(()),
    }
}

/// A debounce as given, checked.
pub fn validate_debounce(debounce_ms: Option<u64>) -> Result<(), String> {
    within(debounce_ms, DEBOUNCE_MIN_MS, DEBOUNCE_MAX_MS, "a debounce")
}

/// A debounce as used: the default when none is given, held to its range.
pub fn debounce_or_default(debounce_ms: Option<u64>) -> u64 {
    debounce_ms.unwrap_or(DEBOUNCE_DEFAULT_MS).clamp(DEBOUNCE_MIN_MS, DEBOUNCE_MAX_MS)
}

// ---------------------------------------------------------------- where

/// Where a routine's program runs, apart from where its turn runs.
// A script can watch on one machine and wake an agent on another (the
// routine's `settings.place` / `settings.target`), or in a sandbox.
// `project_default` is an online node serving the routine's work, never a
// provider's sandbox; `kind` names kinds as connections do (`RunsOn::Kind`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineRunsOn {
    #[default]
    ProjectDefault,
    Node { node: NodeId },
    Kind { node_kind: String },
    Place { place: PlaceId },
}

impl RoutineRunsOn {
    pub fn is_default(&self) -> bool {
        *self == RoutineRunsOn::ProjectDefault
    }

    /// Whether it is well formed by itself; that what it names is there
    /// and serves the routine's work is the record's to check.
    pub fn validate(&self) -> Result<(), String> {
        if let RoutineRunsOn::Kind { node_kind } = self {
            let kind = node_kind.trim();
            if kind.is_empty() || kind.len() > 80 || kind != node_kind || kind.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err("a node kind is one word of at most 80 characters".into());
            }
        }
        Ok(())
    }
}

// ----------------------------------------------------------------- watch

/// A supervised program on a node; each line it prints sets the routine off.
// Lines debounce (`debounce_ms`, 5 s when left out); with `coalesce` they
// fold into one run, their payloads batched, else extra ones are dropped.
// `env_keys` names secrets, never their values; `env_secrets` gives one
// under a variable of another name (`GH_TOKEN` -> `github-token`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineWatch {
    pub script: RoutineScript,
    #[serde(default, skip_serializing_if = "RoutineRunsOn::is_default")]
    pub runs_on: RoutineRunsOn,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debounce_ms: Option<u64>,
    #[serde(default = "yes")]
    pub coalesce: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_secrets: BTreeMap<String, String>,
}

/// What an `on` routine's event must match, each part when given.
// `channel`: the line it came on; `labels`: all of them; `state`: the row's
// state after it; `actor_kind`: `member`, `thread`, `hub` or `outside` (a
// routine is never one, invariant 9).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineEventFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_kind: Option<String>,
}

impl RoutineEventFilter {
    pub fn is_empty(&self) -> bool {
        *self == RoutineEventFilter::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        let short = |text: &str| !text.trim().is_empty() && text.len() <= 200 && !text.chars().any(char::is_control);
        for (value, what) in [(&self.channel, "a channel"), (&self.state, "a state"), (&self.actor_kind, "an actor kind")] {
            if value.as_deref().is_some_and(|v| !short(v)) {
                return Err(format!("{what} to match is one line of at most 200 bytes"));
            }
        }
        if self.labels.len() > 16 || self.labels.iter().any(|l| !short(l)) {
            return Err("at most 16 labels to match, each one line of at most 200 bytes".into());
        }
        if let Some(kind) = &self.actor_kind {
            if !["member", "thread", "hub", "outside"].contains(&kind.as_str()) {
                return Err("an actor kind is `member`, `thread`, `hub` or `outside`".into());
            }
        }
        Ok(())
    }

    /// Whether an event with these parts matches: every part given must.
    pub fn matches(&self, channel: Option<&str>, labels: &[String], state: Option<&str>, actor_kind: Option<&str>) -> bool {
        let same = |want: &Option<String>, have: Option<&str>| want.as_deref().is_none_or(|w| have == Some(w));
        same(&self.channel, channel)
            && same(&self.state, state)
            && same(&self.actor_kind, actor_kind)
            && self.labels.iter().all(|l| labels.contains(l))
    }
}

// ------------------------------------------------------------------ gate

/// Errors exit non-zero; nothing new: empty output (exit 1 in exit_code).
// How a gate's ending is read: see `evaluate_gate_result`. (The line above
// is what a model reads of it, so every routine tool carries the gate's
// contract; held short for `hub/tests/tool_budgets.rs`.) `output`: exit 0 with output goes, exit 0 with nothing (or a JSON skip)
// skips, anything else is an error. `exit_code`: 0 goes, 1 skips, anything
// else is an error.
//
// A failure and "nothing new" are never the same ending: a gate whose API
// call, sign-in or parse fails exits non-zero (2 or more in `exit_code`
// mode), and its run fails loudly; only a gate that looked and found
// nothing prints nothing (or `{"skip": true}`, or exits 1 in `exit_code`
// mode). A gate that swallows its error and prints nothing would skip every
// run quietly, for ever.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GateMode {
    #[default]
    Output,
    ExitCode,
}

impl GateMode {
    pub fn is_default(&self) -> bool {
        *self == GateMode::Output
    }
}

/// Checked before each run: whether it goes ahead.
// A program run before each run. What it prints (output mode) is given to what the routine does. Its
// timeout left out is 30 s.
//
// The gate-first pattern: a routine that polls or watches on a schedule
// puts its check here, so a poll that finds nothing wakes no one and
// spends no tokens. The contract ([`GateMode`], [`evaluate_gate_result`]):
// - an error (API, auth, network, parse, a crash) exits non-zero, so the
//   run fails loudly and, in a row, asks; never an empty stdout;
// - nothing new: exit 0 with empty stdout or `{"skip": true}` (`output`
//   mode), or exit 1 (`exit_code` mode);
// - something new: exit 0 printing what the run is given.
// A gate never advances its cursor (a file, a `since` marker) for what it
// prints: the run that handles it does, so an item a failed run dropped is
// found again next time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineGate {
    pub script: RoutineScript,
    #[serde(default, skip_serializing_if = "RoutineRunsOn::is_default")]
    pub runs_on: RoutineRunsOn,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "GateMode::is_default")]
    pub mode: GateMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_secrets: BTreeMap<String, String>,
    /// An integration called first, on the node that keeps it; what it
    /// prints (scrubbed, at most [`ROUTINE_PAYLOAD_MAX`]) is what the
    /// script is given to filter. Left out of the tools' schema so every
    /// routine tool stays within its ceiling (`tool_budgets`: even a
    /// one-line hint would pass their few bytes of room). Its JSON shape,
    /// defaults and two-phase run are documented in
    /// `docs/plugins/integration.md` ("Routines: the trigger and gate JSON
    /// shapes").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub integration_poll: Option<IntegrationPollSpec>,
}

impl RoutineGate {
    pub fn validate(&self) -> Result<(), String> {
        self.script.validate()?;
        self.runs_on.validate()?;
        within(self.timeout_ms, GATE_TIMEOUT_MIN_MS, GATE_TIMEOUT_MAX_MS, "a gate's timeout")?;
        if let Some(poll) = &self.integration_poll {
            poll.validate()?;
            if self.mode != GateMode::Output {
                return Err("a gate that calls an integration filters what it printed: its mode is `output`".into());
            }
        }
        validate_env_secrets(&self.env_keys, &self.env_secrets)
    }

    pub fn timeout(&self) -> u64 {
        self.timeout_ms.unwrap_or(GATE_TIMEOUT_DEFAULT_MS)
    }
}

/// What a gate's ending means.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GateEvaluation {
    /// The run goes ahead, given what the gate printed (cut to
    /// [`ROUTINE_PAYLOAD_MAX`], `truncated` when it was).
    Triggered {
        #[serde(default)]
        payload: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        truncated: bool,
    },
    /// Nothing to do this time: no thread is woken and no wake is used.
    Skipped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The gate failed: the run fails, loudly.
    Error { message: String },
}

/// Cuts text to at most `max` bytes at a character boundary; whether it cut.
pub fn truncate_utf8(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut at = max;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    (&text[..at], true)
}

/// A payload as kept or passed on: cut to [`ROUTINE_PAYLOAD_MAX`].
pub fn bounded_payload(text: &str) -> (String, bool) {
    let (kept, cut) = truncate_utf8(text, ROUTINE_PAYLOAD_MAX);
    (kept.to_owned(), cut)
}

/// The tail of what a failed script said, for its error: the last
/// [`ROUTINE_ERROR_MAX`] bytes of stderr, or of stdout when stderr is empty.
fn error_tail(stdout: &str, stderr: &str) -> String {
    let said = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
    if said.len() <= ROUTINE_ERROR_MAX {
        return said.to_owned();
    }
    let mut at = said.len() - ROUTINE_ERROR_MAX;
    while !said.is_char_boundary(at) {
        at += 1;
    }
    format!("...{}", &said[at..])
}

/// A gate's JSON that says skip, and its reason: `{"trigger": false}` or
/// `{"skip": true}`, with an optional `"reason"` string. None when the
/// output is not such an object.
fn json_skip(stdout: &str) -> Option<Option<String>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let object = value.as_object()?;
    let skip = object.get("trigger").and_then(|v| v.as_bool()) == Some(false)
        || object.get("skip").and_then(|v| v.as_bool()) == Some(true);
    if !skip {
        return None;
    }
    Some(
        object
            .get("reason")
            .and_then(|v| v.as_str())
            .map(|r| truncate_utf8(r.trim(), ROUTINE_REASON_MAX).0.to_owned())
            .filter(|r| !r.is_empty()),
    )
}

/// How a gate ended, read by its mode. `exit_code` is None when a signal
/// ended it. A timeout is always an error, whatever it printed.
///
/// In `output` mode, after exit 0, the whole of stdout (trimmed) is read
/// once as JSON, and only a JSON *object* can skip: `{"trigger": false}`
/// (the boolean `false`, not the string `"false"`) or `{"skip": true}`
/// skips, either one enough (`{"trigger": true, "skip": true}` skips). Any
/// other output triggers with that output as its payload: other JSON
/// (`false`, `null`, `[]`, `{"trigger": "false"}`), and an object after log
/// lines, which is not JSON as a whole. Empty or blank stdout skips. A
/// skip's optional `"reason"` string is kept, cut to
/// [`ROUTINE_REASON_MAX`]. In `exit_code` mode, exit 1 skips with that
/// reason, else the first line it printed.
pub fn evaluate_gate_result(mode: GateMode, exit_code: Option<i32>, timed_out: bool, stdout: &str, stderr: &str) -> GateEvaluation {
    let error = |what: String| {
        let tail = error_tail(stdout, stderr);
        GateEvaluation::Error { message: if tail.is_empty() { what } else { format!("{what}: {tail}") } }
    };
    if timed_out {
        return error("the gate timed out".into());
    }
    let Some(code) = exit_code else {
        return error("the gate was ended by a signal".into());
    };
    let triggered = || {
        let (payload, truncated) = bounded_payload(stdout.trim());
        GateEvaluation::Triggered { payload, truncated }
    };
    match (mode, code) {
        (GateMode::Output, 0) => {
            if stdout.trim().is_empty() {
                return GateEvaluation::Skipped { reason: None };
            }
            match json_skip(stdout) {
                Some(reason) => GateEvaluation::Skipped { reason },
                None => triggered(),
            }
        }
        (GateMode::ExitCode, 0) => triggered(),
        (GateMode::ExitCode, 1) => GateEvaluation::Skipped {
            reason: json_skip(stdout).flatten().or_else(|| {
                let line = stdout.lines().map(str::trim).find(|l| !l.is_empty())?;
                Some(truncate_utf8(line, ROUTINE_REASON_MAX).0.to_owned())
            }),
        },
        (_, code) => error(format!("the gate exited with code {code}")),
    }
}

// ---------------------------------------------------------- script action

/// Whom a failed script wakes, with this prompt and the error.
// In the thread named, else a new one, as the role named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptErrorWake {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
}

/// Checks a script action's own fields; what they name is the record's.
pub fn validate_script_action(script: &RoutineScript, runs_on: &RoutineRunsOn, timeout_ms: Option<u64>, env_keys: &[String], env_secrets: &BTreeMap<String, String>) -> Result<(), String> {
    script.validate()?;
    runs_on.validate()?;
    within(timeout_ms, SCRIPT_TIMEOUT_MIN_MS, SCRIPT_TIMEOUT_MAX_MS, "a script's timeout")?;
    validate_env_secrets(env_keys, env_secrets)
}

// ------------------------------------------------------- watcher's health

/// How a routine's watcher stands, as the record keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RoutineWatchStatus {
    #[default]
    Stopped,
    Starting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
    },
    Running { node: NodeId, started_at: Millis },
    /// It failed and is started again at `next_retry_at`.
    Backoff { node: NodeId, attempt: u32, next_retry_at: Millis, last_error: String },
    /// It failed too often too fast: it is not started again until the
    /// routine is turned on again.
    Crashed { consecutive_failures: u32, last_error: String },
    /// It is to run, and runs nowhere yet: its node is offline or full, or
    /// no node that may run it is connected. No failure: it starts once
    /// one may.
    Waiting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        reason: String,
    },
}

/// A routine's watcher, its status and the failures that count toward a
/// crash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineWatchHealth {
    #[serde(default)]
    pub status: RoutineWatchStatus,
    /// Failures one after another within the crash window.
    #[serde(default)]
    pub consecutive_failures: u32,
    /// When the first of them was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_failure_at: Option<Millis>,
    #[serde(default)]
    pub updated_at: Millis,
}

/// What the hub says of a watcher: the record works out backoff and
/// crashes from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RoutineWatchReport {
    Starting { node: NodeId },
    Running { node: NodeId, started_at: Millis },
    /// It exited or could not start. `parked`: the node gave up on it
    /// after repeated crashes, and starts it again only when its routine
    /// changes (or its `restart_nonce` does): the record takes it as
    /// crashed at once.
    Failed {
        node: NodeId,
        error: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        parked: bool,
    },
    Stopped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// It is to run and runs nowhere yet (see [`RoutineWatchStatus::Waiting`]).
    Waiting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        reason: String,
    },
}

/// How long a watcher waits before its `attempt`th restart (from 1).
pub fn watch_backoff(attempt: u32) -> Millis {
    let shift = attempt.saturating_sub(1).min(20);
    (WATCH_BACKOFF_BASE_MS << shift).min(WATCH_BACKOFF_MAX_MS)
}

// ------------------------------------------------------------- run outcome

/// The stage a run is at while it waits on the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStage {
    /// Its gate is running.
    Gate,
    /// Its script action is running.
    Script,
}

/// Where a run failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineErrorStage {
    Gate,
    Script,
    Watch,
    Dispatch,
    /// The turn it sent failed: before the agent answered, partway through
    /// its answer, or stuck and ended by the hub.
    Turn,
}

/// What a run came to, beside its result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineRunOutcome {
    /// It went ahead: its turn was sent or its task filed.
    Triggered,
    /// Its gate said skip: nobody was woken and no wake was used.
    Skipped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default)]
        gate_ms: u64,
    },
    /// Its script ran and exited 0.
    ScriptOk {
        #[serde(default)]
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
    },
    Error { stage: RoutineErrorStage, message: String },
}

/// What set a run off, kept on the run: the event, the payloads of every
/// event folded into it, oldest first (at most [`ROUTINE_FOLD_MAX`], and
/// [`ROUTINE_PAYLOAD_MAX`] bytes in all), and how many it folded or
/// dropped past those bounds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunTrigger {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub event: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub payloads: Vec<String>,
    /// A payload was cut to fit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Events folded into this one while it waited, itself aside.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub coalesced: u32,
    /// Payloads left out past the bounds.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u32,
    /// The record event that set it off (the newest), by its place in the
    /// history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<u64>,
}

impl RunTrigger {
    /// One event, its payload cut to [`ROUTINE_PAYLOAD_MAX`].
    pub fn new(event: &str, payload: Option<&str>, cause: Option<u64>) -> RunTrigger {
        let mut trigger = RunTrigger { event: event.trim().to_owned(), cause, ..RunTrigger::default() };
        if let Some(payload) = payload {
            let (kept, cut) = bounded_payload(payload);
            trigger.truncated = cut;
            trigger.payloads.push(kept);
        }
        trigger
    }

    /// A newer event folds into this one: its payloads are kept after
    /// these, as far as the bounds allow; past them, they are counted as
    /// dropped. The event and cause are the newest's.
    pub fn fold(&mut self, newer: RunTrigger) {
        self.coalesced += 1 + newer.coalesced;
        self.dropped += newer.dropped;
        self.truncated |= newer.truncated;
        let mut room = ROUTINE_PAYLOAD_MAX.saturating_sub(self.payloads.iter().map(String::len).sum());
        for payload in newer.payloads {
            if self.payloads.len() < ROUTINE_FOLD_MAX && payload.len() <= room {
                room -= payload.len();
                self.payloads.push(payload);
            } else {
                self.dropped += 1;
            }
        }
        self.event = newer.event;
        self.cause = newer.cause.or(self.cause);
    }

    /// What its events carried, together, oldest first, one per line: what
    /// the routine is given. None when they carried nothing.
    pub fn given(&self) -> Option<String> {
        let kept: Vec<&str> = self.payloads.iter().map(String::as_str).filter(|p| !p.trim().is_empty()).collect();
        (!kept.is_empty()).then(|| kept.join("\n"))
    }
}

// ------------------------------------------------- integration triggers

/// The shortest a `poll` trigger's interval may be, whatever its manifest
/// or routine says (the manifest validator's own floor).
pub const TRIGGER_POLL_LEAST_SECS: u64 = 5;
/// The longest a routine may slow a `poll` trigger to: a day.
pub const TRIGGER_POLL_MOST_SECS: u64 = 86_400;
/// The longest an integration's, a profile's or a trigger's id may be.
pub const TRIGGER_ID_MAX: usize = 128;
/// The most item ids a trigger keeps as seen, per routine and trigger: the
/// oldest are forgotten first, so its store never grows without bound.
pub const TRIGGER_SEEN_MAX: usize = 10_000;
/// The longest an item's id or a cursor kept for a trigger may be, in
/// bytes; longer is not kept (an event with such an id is never deduped
/// by it, a cursor that long is not advanced to).
pub const TRIGGER_KEY_MAX: usize = 512;
/// The most items one poll passes on; past it the rest wait for the next
/// poll, its cursor left where the last one passed on put it.
pub const TRIGGER_ITEMS_PER_POLL_MAX: usize = 256;
/// The deepest a dotted field path (`cursor_field`, `dedupe_key`) reads.
pub const TRIGGER_PATH_DEPTH_MAX: usize = 16;
/// How long a poll's command may run before it is ended, whatever its
/// interval: two minutes. Polls never overlap: the next waits for it.
pub const TRIGGER_POLL_TIMEOUT_MS: u64 = 120_000;
/// The longest a rate limit (`Retry-After`) may hold a poll back.
pub const TRIGGER_RETRY_AFTER_MOST_SECS: u64 = 3_600;

/// One of an integration's `triggers[]`, run on the node that keeps its
/// profile: each event sets the routine off.
///
/// A supervised outbound `stream` or a cursor `poll`, never a webhook. Each
/// event comes wrapped ([`NormalizedTriggerEvent`]) and debounces like a
/// watcher's line.
///
/// Rollback: a hub from before `params` and `match_filter` reads neither,
/// and writes the row back without them at the routine's next change. So one
/// that has either (a narrowed one) is written with [`NARROWED_MARK`] after
/// its `trigger_id`: that hub knows no such trigger, and the routine waits,
/// saying so, rather than wake for every event. Where that hub wrote the row
/// back, the mark is all that is left: this hub keeps it from running too
/// ([`IntegrationTriggerWatch::lost_scope`]) until its trigger is set again.
/// One with neither is written as it always was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "StoredTriggerWatch", into = "StoredTriggerWatch")]
pub struct IntegrationTriggerWatch {
    /// The catalog's id (`github`).
    pub integration_id: String,
    /// The profile, by its id or its slug.
    pub profile_id: String,
    /// One of the manifest's `triggers[].id` (`prs.opened`).
    pub trigger_id: String,
    /// Slower than the manifest's poll, never faster; a stream has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_interval_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debounce_ms: Option<u64>,
    #[serde(default = "yes")]
    pub coalesce: bool,
    /// What fills the trigger's own `params`, by name: each one its
    /// manifest declares, held to its type and pattern by the hub and again
    /// by the node.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// Only the events that match set the routine off, on the trigger's
    /// `filter_fields` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_filter: Option<TriggerMatchFilter>,
}

/// What follows the `trigger_id` of a narrowed trigger as it is written
/// ([`IntegrationTriggerWatch`]): no trigger's id holds a `#`.
pub const NARROWED_MARK: &str = "#narrowed";

/// [`IntegrationTriggerWatch`] as it is written and read: field for field,
/// but for the mark on a narrowed one's `trigger_id`. One with no mark reads
/// as it is, so a person or an agent never has to write it.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "IntegrationTriggerWatch")]
struct StoredTriggerWatch {
    integration_id: String,
    profile_id: String,
    trigger_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    poll_interval_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    debounce_ms: Option<u64>,
    #[serde(default = "yes")]
    coalesce: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    match_filter: Option<TriggerMatchFilter>,
}

impl From<StoredTriggerWatch> for IntegrationTriggerWatch {
    fn from(stored: StoredTriggerWatch) -> Self {
        let StoredTriggerWatch { integration_id, profile_id, mut trigger_id, poll_interval_secs, debounce_ms, coalesce, params, match_filter } = stored;
        // With nothing left that narrows it, the mark stays: it lost that.
        if !params.is_empty() || match_filter.is_some() {
            if let Some(id) = trigger_id.strip_suffix(NARROWED_MARK) {
                trigger_id = id.to_owned();
            }
        }
        IntegrationTriggerWatch { integration_id, profile_id, trigger_id, poll_interval_secs, debounce_ms, coalesce, params, match_filter }
    }
}

impl From<IntegrationTriggerWatch> for StoredTriggerWatch {
    fn from(watch: IntegrationTriggerWatch) -> Self {
        let IntegrationTriggerWatch { integration_id, profile_id, mut trigger_id, poll_interval_secs, debounce_ms, coalesce, params, match_filter } = watch;
        if !params.is_empty() || match_filter.is_some() {
            trigger_id.push_str(NARROWED_MARK);
        }
        StoredTriggerWatch { integration_id, profile_id, trigger_id, poll_interval_secs, debounce_ms, coalesce, params, match_filter }
    }
}

/// The most what narrows a trigger may be, its parameters and its filter
/// together as JSON, in bytes: little enough that whoever approves it is
/// shown, and can read, all of it.
pub const TRIGGER_SCOPE_MAX: usize = 4_096;
/// The most clauses a [`TriggerMatchFilter`] holds.
pub const TRIGGER_FILTER_CLAUSES_MAX: usize = 16;
/// The most values one `in` names.
pub const TRIGGER_FILTER_VALUES_MAX: usize = 64;
/// The longest a text to match may be, in bytes.
pub const TRIGGER_FILTER_TEXT_MAX: usize = 512;
/// The most fields a trigger's `filter_fields` or `diff_fields` names.
pub const TRIGGER_FIELDS_MAX: usize = 32;

/// How a clause compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMatchOp {
    /// The field is this value.
    Eq,
    /// It is not (a field that is not there is not).
    NotEq,
    /// It is one of these (`value` is a list).
    In,
    /// Its text holds this text, or its list this value.
    Contains,
    /// Its text starts with this text.
    Prefix,
}

/// One thing an event must be: the value at `field` (a dotted path into its
/// payload, one of the trigger's `filter_fields`) compared with `value`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerMatchClause {
    pub field: String,
    pub op: TriggerMatchOp,
    pub value: serde_json::Value,
    /// Text is compared whatever its case.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub case_insensitive: bool,
}

/// What an event must match to be passed on: every clause of it.
///
/// Read from the event's payload in code, on the node, with no script and no
/// model. A number or a boolean matches its own text too (`42` and `"42"`),
/// so an id matches however it is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TriggerMatchFilter {
    pub clauses: Vec<TriggerMatchClause>,
}

/// Whether two scalars are the same: numbers by value, else by their text.
fn same_scalar(have: &serde_json::Value, want: &serde_json::Value, any_case: bool) -> bool {
    use serde_json::Value;
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    if have == want {
        return true;
    }
    if let (Value::Number(a), Value::Number(b)) = (have, want) {
        // `1` and `1.0`; two whole numbers were compared exactly above.
        return (a.is_f64() || b.is_f64()) && a.as_f64() == b.as_f64();
    }
    match (text(have), text(want)) {
        (Some(a), Some(b)) if any_case => a.to_lowercase() == b.to_lowercase(),
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

impl TriggerMatchClause {
    fn validate(&self) -> Result<(), String> {
        let field = &self.field;
        if !crate::integrations_exec::trigger_items_path_ok(field) {
            return Err(format!("a filter's field is a dotted path of letters, digits, `_` and `-`, at most {TRIGGER_PATH_DEPTH_MAX} parts"));
        }
        let scalar = |value: &serde_json::Value| match value {
            serde_json::Value::String(text) if text.len() > TRIGGER_FILTER_TEXT_MAX => Err(format!("what `{field}` is matched with is at most {TRIGGER_FILTER_TEXT_MAX} bytes")),
            serde_json::Value::String(text) if text.chars().any(char::is_control) => Err(format!("what `{field}` is matched with holds no control character")),
            serde_json::Value::Array(_) | serde_json::Value::Object(_) => Err(format!("`{field}` is matched with a text, a number, a boolean or null")),
            _ => Ok(()),
        };
        match (self.op, &self.value) {
            (TriggerMatchOp::In, serde_json::Value::Array(values)) if !values.is_empty() && values.len() <= TRIGGER_FILTER_VALUES_MAX => values.iter().try_for_each(scalar),
            (TriggerMatchOp::In, _) => Err(format!("`in` on `{field}` takes a list of 1 to {TRIGGER_FILTER_VALUES_MAX} values")),
            (TriggerMatchOp::Prefix, serde_json::Value::String(text)) if !text.is_empty() => scalar(&self.value),
            (TriggerMatchOp::Prefix, _) => Err(format!("`prefix` on `{field}` takes a text that is not empty")),
            (TriggerMatchOp::Contains, serde_json::Value::Null) => Err(format!("`contains` on `{field}` takes a value")),
            (TriggerMatchOp::Contains, serde_json::Value::String(text)) if text.is_empty() => Err(format!("`contains` on `{field}` takes a text that is not empty")),
            _ => scalar(&self.value),
        }
    }

    fn matches(&self, payload: &serde_json::Value) -> bool {
        use serde_json::Value;
        let found = json_path(payload, &self.field).unwrap_or(&Value::Null);
        let same = |have: &Value, want: &Value| same_scalar(have, want, self.case_insensitive);
        let cased = |text: &str| if self.case_insensitive { text.to_lowercase() } else { text.to_owned() };
        match self.op {
            TriggerMatchOp::Eq => same(found, &self.value),
            TriggerMatchOp::NotEq => !same(found, &self.value),
            TriggerMatchOp::In => self.value.as_array().is_some_and(|values| values.iter().any(|want| same(found, want))),
            TriggerMatchOp::Contains => match (found, &self.value) {
                (Value::Array(items), want) => items.iter().any(|item| same(item, want)),
                (Value::String(text), Value::String(want)) => cased(text).contains(&cased(want)),
                _ => false,
            },
            TriggerMatchOp::Prefix => match (found, &self.value) {
                (Value::String(text), Value::String(want)) => cased(text).starts_with(&cased(want)),
                _ => false,
            },
        }
    }
}

impl TriggerMatchFilter {
    /// Whether it is well formed by itself; that each field is one the
    /// trigger's manifest lets a routine filter on is the hub's to check
    /// ([`TriggerMatchFilter::fields`]).
    pub fn validate(&self) -> Result<(), String> {
        if self.clauses.is_empty() || self.clauses.len() > TRIGGER_FILTER_CLAUSES_MAX {
            return Err(format!("a trigger's filter holds 1 to {TRIGGER_FILTER_CLAUSES_MAX} clauses"));
        }
        self.clauses.iter().try_for_each(TriggerMatchClause::validate)
    }

    /// The fields it reads.
    pub fn fields(&self) -> impl Iterator<Item = &str> {
        self.clauses.iter().map(|clause| clause.field.as_str())
    }

    /// Whether an event is passed on: every clause holds of its payload.
    pub fn matches(&self, event: &NormalizedTriggerEvent) -> bool {
        self.clauses.iter().all(|clause| clause.matches(&event.payload))
    }

    /// [`TriggerMatchFilter::matches`] of an event read off its line, by the
    /// hub: a node may have left its payload out, too long for one line. A
    /// clause on a field that went with it cannot be told, and holds: an
    /// event too many, said to be cut, never one lost in silence.
    pub fn may_match(&self, event: &NormalizedTriggerEvent) -> bool {
        let cut = event.payload_dropped || event.payload.get("snapshot_dropped") == Some(&serde_json::Value::Bool(true));
        self.clauses.iter().all(|clause| clause.matches(&event.payload) || (cut && json_path(&event.payload, &clause.field).is_none()))
    }

    /// Whether it reads one of WhatsApp's addresses ([`WHATSAPP_JID_FIELDS`]).
    pub fn reads_whatsapp_jid(&self) -> bool {
        self.fields().any(|field| WHATSAPP_JID_FIELDS.contains(&field))
    }
}

/// The fields of a WhatsApp message a node puts a phone number's address in,
/// where the message named a LID: a filter on one cannot be read of a message
/// whose LIDs could not be asked for.
pub const WHATSAPP_JID_FIELDS: [&str; 4] = ["chat_jid", "chat_lid", "sender_jid", "sender_lid"];

/// The longest a field kept of a payload left out may be, as JSON: twice
/// what a filter compares with ([`TRIGGER_FILTER_TEXT_MAX`]), and little
/// enough that all of a trigger's [`TRIGGER_FIELDS_MAX`] fit one line.
pub const TRIGGER_KEPT_FIELD_MAX: usize = 1_024;

/// `fields` (dotted paths) of a payload and nothing else of it, each where
/// it was: null for one that is not there, none at all for one longer than
/// [`TRIGGER_KEPT_FIELD_MAX`].
pub fn picked_fields(payload: &serde_json::Value, fields: &[String]) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    // The outer first: one inside another kept whole is there already, and
    // never stands in its place.
    let mut fields: Vec<&String> = fields.iter().collect();
    fields.sort_by_key(|field| field.split('.').count());
    for field in fields {
        let value = json_path(payload, field).cloned().unwrap_or_default();
        if serde_json::to_string(&value).map_or(true, |text| text.len() > TRIGGER_KEPT_FIELD_MAX) {
            continue;
        }
        let mut parts: Vec<&str> = field.split('.').collect();
        let Some(last) = parts.pop() else { continue };
        let mut at = Some(&mut out);
        for part in parts {
            at = at.and_then(|map| map.entry(part).or_insert_with(|| serde_json::Value::Object(serde_json::Map::new())).as_object_mut());
        }
        if let Some(map) = at {
            map.entry(last).or_insert(value);
        }
    }
    serde_json::Value::Object(out)
}

/// JSON with each character that reorders or hides the text around it (a
/// bidirectional control, a zero-width one) as its `\u` escape: the same
/// JSON, read the way it is written.
pub fn visible_json(json: &str) -> String {
    json.chars()
        .map(|c| match c {
            '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        })
        .collect()
}

/// Whether an id is plain: lower-case letters, digits and `-`, `_`, `.`,
/// starting with a letter or digit, at most [`TRIGGER_ID_MAX`] bytes.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= TRIGGER_ID_MAX
        && id.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// A profile's id or slug as a routine names it: a row id
/// (`ipr_01...`, any case of its letters) or a slug.
fn profile_named(id: &str) -> bool {
    !id.is_empty() && id.len() <= TRIGGER_ID_MAX && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl IntegrationTriggerWatch {
    /// Whether it is well formed by itself; that the trigger exists, is a
    /// stream or a poll, and its profile is the routine's to use is the
    /// hub's and the record's to check.
    pub fn validate(&self) -> Result<(), String> {
        if !plain_id(&self.integration_id) {
            return Err("an integration's id is lower-case letters, digits, `-`, `_` and `.`".into());
        }
        if !profile_named(&self.profile_id) {
            return Err("name the profile by its id or its slug".into());
        }
        if let Some(why) = self.lost_scope() {
            return Err(why);
        }
        if !plain_id(&self.trigger_id) {
            return Err("a trigger's id is lower-case letters, digits, `-`, `_` and `.` (`prs.opened`)".into());
        }
        if let Some(secs) = self.poll_interval_secs {
            if !(TRIGGER_POLL_LEAST_SECS..=TRIGGER_POLL_MOST_SECS).contains(&secs) {
                return Err(format!("a poll runs every {TRIGGER_POLL_LEAST_SECS} to {TRIGGER_POLL_MOST_SECS} seconds"));
            }
        }
        if self.params.len() > crate::integrations_exec::TRIGGER_PARAMS_MAX {
            return Err(format!("a trigger takes at most {} parameters", crate::integrations_exec::TRIGGER_PARAMS_MAX));
        }
        for (name, value) in &self.params {
            if !crate::integrations_exec::trigger_param_name_ok(name) {
                return Err("a parameter's name is lower-case letters, digits and `_`, starting with a letter".into());
            }
            crate::integrations_exec::trigger_param_text_ok(name, value)?;
        }
        if let Some(filter) = &self.match_filter {
            filter.validate()?;
        }
        if self.scope_json().iter().map(|(_, json)| json.len()).sum::<usize>() > TRIGGER_SCOPE_MAX {
            return Err(format!("a trigger's parameters and filter are at most {TRIGGER_SCOPE_MAX} bytes together, so whoever approves them can read them all"));
        }
        validate_debounce(self.debounce_ms)
    }

    /// Why it may not run, where an older hub dropped what narrowed it
    /// (see its `Rollback:` note): run as it is, it would wake its routine
    /// for every event, which nobody approved.
    pub fn lost_scope(&self) -> Option<String> {
        self.trigger_id.strip_suffix(NARROWED_MARK).map(|id| format!("an older version of Pill dropped the parameters and filter that narrowed its trigger `{id}`: set the routine's trigger again"))
    }

    /// Its parameters and its filter as JSON, each with what it is.
    fn scope_json(&self) -> Vec<(&'static str, String)> {
        let params = (!self.params.is_empty()).then(|| ("With the parameters", serde_json::to_string(&self.params).unwrap_or_default()));
        let filter = self.match_filter.as_ref().map(|filter| ("Only for events that match all of", serde_json::to_string(&filter.clauses).unwrap_or_default()));
        params.into_iter().chain(filter).collect()
    }

    /// Whether anything narrows it, in a few words ending in `; `, for a
    /// line of its own ([`IntegrationTriggerWatch::scope_verbatim`] says
    /// what). Empty when nothing does.
    pub fn scope_words(&self) -> String {
        let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        let params = (!self.params.is_empty()).then(|| count(self.params.len(), "parameter"));
        let clauses = self.match_filter.as_ref().map(|filter| count(filter.clauses.len(), "filter clause"));
        let parts: Vec<String> = params.into_iter().chain(clauses).collect();
        if parts.is_empty() { String::new() } else { format!("narrowed by {}; ", parts.join(" and ")) }
    }

    /// What narrows it, whole and word for word, for the member's yes: each
    /// part as JSON in a fence no text in it can close, a character that
    /// would turn the text around it (a bidirectional control) written as
    /// its escape. Never cut: more than [`TRIGGER_SCOPE_MAX`] is refused
    /// when the routine is made. None when nothing does.
    pub fn scope_verbatim(&self) -> Option<String> {
        let parts: Vec<String> = self.scope_json().into_iter().map(|(what, json)| format!("{what}:\n{}", fenced_verbatim(&visible_json(&json)))).collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    /// The interval a poll runs at: the slowest of the manifest's, the
    /// routine's and [`TRIGGER_POLL_LEAST_SECS`].
    pub fn poll_every(&self, manifest_secs: Option<u64>) -> u64 {
        manifest_secs.unwrap_or(TRIGGER_POLL_LEAST_SECS).max(self.poll_interval_secs.unwrap_or(0)).max(TRIGGER_POLL_LEAST_SECS)
    }
}

/// A gate's integration call: run on the node that keeps the integration's
/// profile (through the hub when the gate runs elsewhere), its scrubbed
/// output handed to the gate's script as what set the run off. Its words
/// are the integration's own arguments, never a shell's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationPollSpec {
    pub integration_id: String,
    /// The profile, by its id or its slug.
    pub profile_id: String,
    /// The integration's own arguments (`["pr", "list", "--json", "number"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The level it runs at: at most what the routine's place is given;
    /// left out, the least that lets the call run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::integrations::CapabilityTier>,
}

impl IntegrationPollSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !plain_id(&self.integration_id) {
            return Err("an integration's id is lower-case letters, digits, `-`, `_` and `.`".into());
        }
        if !profile_named(&self.profile_id) {
            return Err("name the profile by its id or its slug".into());
        }
        if self.args.len() > ROUTINE_ARGS_MAX {
            return Err(format!("an integration call takes at most {ROUTINE_ARGS_MAX} arguments"));
        }
        for arg in &self.args {
            if arg.len() > ROUTINE_ARG_MAX {
                return Err(format!("an integration call's argument is at most {ROUTINE_ARG_MAX} bytes"));
            }
            if arg.chars().any(char::is_control) {
                return Err("an integration call's argument holds no NUL, line break or other control character".into());
            }
        }
        Ok(())
    }

    /// What it runs, for the member's yes: the integration, the profile,
    /// the level and the arguments as JSON (one string each, so none can
    /// read as two), fenced.
    pub fn verbatim(&self) -> String {
        let list = serde_json::to_string(&self.args).unwrap_or_default();
        let tier = self.tier.map_or("least that lets it run (at most its place's)".to_owned(), |t| t.as_str().replace('_', "-"));
        format!(
            "Integration call, with no shell: `{}`, profile `{}`, at the {tier} level, with arguments:\n{}",
            self.integration_id,
            self.profile_id,
            fenced_verbatim(&list)
        )
    }
}

/// Which kind of trigger runs: the manifest's `kind`, as a node is told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TriggerRunKind {
    /// A long-running outbound call printing one JSON event per line.
    Stream,
    /// One call every interval, printing what is new since `{cursor}`.
    Poll,
    /// One call every interval of a tool that only reads, on the
    /// integration's own MCP server.
    McpPoll,
}

impl TriggerRunKind {
    /// Whether it asks every interval, rather than being told.
    pub fn polls(self) -> bool {
        matches!(self, TriggerRunKind::Poll | TriggerRunKind::McpPoll)
    }
}

/// One event of an integration's trigger, as every routine is given it:
/// the same shape for a stream's line and a poll's item. `item_id` is the
/// value at the manifest's `dedupe_key` ([`dedupe_id`]), `cursor` the value at its
/// `cursor_field` (each a scalar, else none); `timestamp` is when the node
/// read it, in ms since the epoch; `payload` the event as the integration
/// printed it, scrubbed of every secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedTriggerEvent {
    pub integration_id: String,
    pub profile_id: String,
    pub event_type: String,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    pub timestamp: Millis,
    #[serde(default)]
    pub payload: serde_json::Value,
    /// The payload was left out: as one JSON line it would pass
    /// [`ROUTINE_PAYLOAD_MAX`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub payload_dropped: bool,
}

impl NormalizedTriggerEvent {
    /// The event as one JSON line, within [`ROUTINE_PAYLOAD_MAX`]: a
    /// payload too large to fit is left out (`payload_dropped`), never cut
    /// mid-JSON.
    pub fn line(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        if text.len() <= ROUTINE_PAYLOAD_MAX {
            return text;
        }
        let mut lean = self.clone();
        lean.payload = serde_json::Value::Null;
        lean.payload_dropped = true;
        for field in [&mut lean.item_id, &mut lean.cursor] {
            if field.as_ref().is_some_and(|f| f.len() > TRIGGER_KEY_MAX) {
                *field = None;
            }
        }
        serde_json::to_string(&lean).unwrap_or_default()
    }

    /// [`NormalizedTriggerEvent::line`], a payload too large to fit keeping
    /// `fields` of it ([`picked_fields`]): what is left out is said the same
    /// way (`payload_dropped`), and a filter on one of them can still be read.
    pub fn line_keeping(&self, fields: &[String]) -> String {
        let whole = self.line();
        if fields.is_empty() || serde_json::to_string(self).is_ok_and(|text| text.len() <= ROUTINE_PAYLOAD_MAX) {
            return whole;
        }
        let short = |id: &Option<String>| id.clone().filter(|id| id.len() <= TRIGGER_KEY_MAX);
        let lean = NormalizedTriggerEvent { payload: picked_fields(&self.payload, fields), payload_dropped: true, item_id: short(&self.item_id), cursor: short(&self.cursor), ..self.clone() };
        serde_json::to_string(&lean).ok().filter(|text| text.len() <= ROUTINE_PAYLOAD_MAX).unwrap_or(whole)
    }
}

/// The value at a dotted path in a JSON object (`pull_request.number`,
/// `items.0.id`): each part an object's key, or an array's index. None for
/// an empty path, a part that is not there, or one past
/// [`TRIGGER_PATH_DEPTH_MAX`] parts.
pub fn json_path<'a>(value: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let mut at = value;
    for (depth, part) in path.split('.').enumerate() {
        if depth >= TRIGGER_PATH_DEPTH_MAX || part.is_empty() {
            return None;
        }
        at = match at {
            serde_json::Value::Object(map) => map.get(part)?,
            serde_json::Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(at)
}

/// A scalar as text: a string as it is, a number or a boolean as JSON
/// writes it; none for null, an object, an array, or text longer than
/// [`TRIGGER_KEY_MAX`] bytes or holding a control character.
pub fn scalar_text(value: &serde_json::Value) -> Option<String> {
    let text = match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    (!text.is_empty() && text.len() <= TRIGGER_KEY_MAX && !text.chars().any(char::is_control)).then_some(text)
}

/// What a poll printed, as its items: a JSON array of objects, or one JSON
/// object per line (blank lines passed over). Nothing printed is no item.
/// Anything else (a line that is not an object, an array holding something
/// else) is an error: the poll failed, and its cursor does not move.
pub fn parse_poll_items(stdout: &str) -> Result<Vec<serde_json::Value>, String> {
    let text = stdout.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.starts_with('[') {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|err| format!("the poll printed an array that is not JSON: {err}"))?;
        let serde_json::Value::Array(items) = value else { return Err("the poll printed something other than a JSON array".into()) };
        if let Some(at) = items.iter().position(|item| !item.is_object()) {
            return Err(format!("item {at} of what the poll printed is not a JSON object"));
        }
        return Ok(items);
    }
    let mut items = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).map_err(|_| format!("line {} of what the poll printed is not JSON", n + 1))?;
        if !value.is_object() {
            return Err(format!("line {} of what the poll printed is not a JSON object", n + 1));
        }
        items.push(value);
    }
    Ok(items)
}

/// What joins a trigger's `dedupe_key` of several paths, as its manifest
/// writes it (`id+updated_at`).
pub const TRIGGER_KEY_PARTS: char = '+';
/// The most paths one `dedupe_key` joins.
pub const TRIGGER_KEY_PARTS_MAX: usize = 4;

/// Whether a `dedupe_key` joins several paths.
pub fn is_composite_key(dedupe_key: &str) -> bool {
    dedupe_key.contains(TRIGGER_KEY_PARTS)
}

/// What an event is known by: the scalar at its `dedupe_key`, or, for one
/// of several paths (`id+updated_at`: an issue is an event again each time
/// it is updated), the scalar at each, joined with U+001F, which none of
/// them holds. None where any is not there.
pub fn dedupe_id(payload: &serde_json::Value, dedupe_key: &str) -> Option<String> {
    let parts: Option<Vec<String>> = dedupe_key.split(TRIGGER_KEY_PARTS).map(|path| json_path(payload, path).and_then(scalar_text)).collect();
    parts.map(|parts| parts.join("\u{1f}"))
}

/// One event wrapped as routines are given it ([`NormalizedTriggerEvent`]),
/// its `item_id` and `cursor` read at the manifest's paths.
pub fn normalize_trigger_event(
    integration_id: &str,
    profile_id: &str,
    trigger_id: &str,
    cursor_field: Option<&str>,
    dedupe_key: Option<&str>,
    payload: serde_json::Value,
    now: Millis,
) -> NormalizedTriggerEvent {
    let read = |path: Option<&str>| path.and_then(|path| json_path(&payload, path)).and_then(scalar_text);
    NormalizedTriggerEvent {
        integration_id: integration_id.to_owned(),
        profile_id: profile_id.to_owned(),
        event_type: trigger_id.to_owned(),
        item_id: dedupe_key.and_then(|key| dedupe_id(&payload, key)),
        cursor: read(cursor_field),
        timestamp: now,
        payload,
        payload_dropped: false,
    }
}

/// A `Retry-After` in seconds, as a tool says it in its error output:
/// `Retry-After: 30`, `retry after 30`, `"retry_after": 30`.
pub fn retry_after_secs(said: &str) -> Option<u64> {
    let lower = said.to_ascii_lowercase();
    for marker in ["retry-after", "retry_after", "retry after"] {
        let mut from = 0;
        while let Some(found) = lower[from..].find(marker) {
            let rest = &lower[from + found + marker.len()..];
            let digits: String = rest.trim_start_matches(|c: char| c == '"' || c == ':' || c == '=' || c.is_whitespace()).chars().take_while(char::is_ascii_digit).collect();
            if let Ok(secs) = digits.parse::<u64>() {
                return Some(secs);
            }
            from += found + marker.len();
        }
    }
    None
}

/// Whether what a failed poll printed says it was rate limited: a 429, or
/// the words for it.
pub fn says_rate_limited(said: &str) -> bool {
    let lower = said.to_ascii_lowercase();
    // `429` as a number of its own, never inside a longer one (`#4291`).
    let status = lower.match_indices("429").any(|(at, _)| {
        let before = lower[..at].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
        let after = lower[at + 3..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
        before && after
    });
    status || lower.contains("rate limit") || lower.contains("rate-limit") || lower.contains("too many requests") || retry_after_secs(said).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(mode: GateMode, code: Option<i32>, out: &str) -> GateEvaluation {
        evaluate_gate_result(mode, code, false, out, "")
    }

    #[test]
    fn output_mode_goes_with_what_it_printed() {
        assert_eq!(
            eval(GateMode::Output, Some(0), "  3 new invoices\n"),
            GateEvaluation::Triggered { payload: "3 new invoices".into(), truncated: false }
        );
        // JSON that does not say skip is a payload like any other.
        assert_eq!(
            eval(GateMode::Output, Some(0), r#"{"trigger": true, "count": 2}"#),
            GateEvaluation::Triggered { payload: r#"{"trigger": true, "count": 2}"#.into(), truncated: false }
        );
    }

    #[test]
    fn output_mode_skips_on_nothing_or_on_json_that_says_so() {
        assert_eq!(eval(GateMode::Output, Some(0), ""), GateEvaluation::Skipped { reason: None });
        assert_eq!(eval(GateMode::Output, Some(0), " \n\t "), GateEvaluation::Skipped { reason: None });
        assert_eq!(eval(GateMode::Output, Some(0), r#"{"trigger": false}"#), GateEvaluation::Skipped { reason: None });
        assert_eq!(
            eval(GateMode::Output, Some(0), r#"{"skip": true, "reason": "  nothing new "}"#),
            GateEvaluation::Skipped { reason: Some("nothing new".into()) }
        );
        assert_eq!(
            eval(GateMode::Output, Some(0), r#"{"trigger": false, "reason": 3}"#),
            GateEvaluation::Skipped { reason: None },
            "a reason that is not a string is left out"
        );
    }

    #[test]
    fn output_mode_fails_loudly_on_exit_one() {
        // A Python traceback exits 1: in output mode that is an error, never
        // a quiet skip.
        let got = evaluate_gate_result(GateMode::Output, Some(1), false, "", "Traceback (most recent call last):\nKeyError: 'x'");
        let GateEvaluation::Error { message } = got else { panic!("{got:?}") };
        assert!(message.contains("code 1") && message.contains("KeyError"), "{message}");
        assert!(matches!(eval(GateMode::Output, Some(2), "x"), GateEvaluation::Error { .. }));
        assert!(matches!(eval(GateMode::Output, Some(-1), ""), GateEvaluation::Error { .. }));
    }

    #[test]
    fn exit_code_mode_reads_the_code() {
        assert_eq!(eval(GateMode::ExitCode, Some(0), ""), GateEvaluation::Triggered { payload: String::new(), truncated: false });
        assert_eq!(eval(GateMode::ExitCode, Some(0), "go\n"), GateEvaluation::Triggered { payload: "go".into(), truncated: false });
        assert_eq!(eval(GateMode::ExitCode, Some(1), ""), GateEvaluation::Skipped { reason: None });
        assert_eq!(eval(GateMode::ExitCode, Some(1), "\nquiet day\nmore"), GateEvaluation::Skipped { reason: Some("quiet day".into()) });
        assert_eq!(
            eval(GateMode::ExitCode, Some(1), r#"{"skip": true, "reason": "weekend"}"#),
            GateEvaluation::Skipped { reason: Some("weekend".into()) }
        );
        let GateEvaluation::Error { message } = eval(GateMode::ExitCode, Some(2), "") else { panic!() };
        assert!(message.contains("code 2"));
    }

    /// A gate that failed is never read as one that found nothing: a
    /// non-zero exit is an error even when it printed nothing at all, in
    /// `output` mode; in `exit_code` mode only 1 skips. Empty output (or a
    /// JSON skip) after exit 0 skips; output after exit 0 goes.
    #[test]
    fn a_failed_gate_is_an_error_never_a_quiet_skip() {
        for code in [1, 2, 70, 127, -1] {
            let got = evaluate_gate_result(GateMode::Output, Some(code), false, "", "");
            assert!(matches!(got, GateEvaluation::Error { .. }), "output mode, exit {code}, nothing said: {got:?}");
            let got = evaluate_gate_result(GateMode::Output, Some(code), false, r#"{"skip": true}"#, "");
            assert!(matches!(got, GateEvaluation::Error { .. }), "output mode, exit {code}: a skip after a failure is still a failure: {got:?}");
        }
        for code in [2, 70, 127, -1] {
            let got = evaluate_gate_result(GateMode::ExitCode, Some(code), false, "", "");
            assert!(matches!(got, GateEvaluation::Error { .. }), "exit_code mode, exit {code}: {got:?}");
        }
        assert_eq!(evaluate_gate_result(GateMode::ExitCode, Some(1), false, "", ""), GateEvaluation::Skipped { reason: None });
        assert_eq!(evaluate_gate_result(GateMode::Output, Some(0), false, "", ""), GateEvaluation::Skipped { reason: None });
        assert_eq!(evaluate_gate_result(GateMode::Output, Some(0), false, "{\"skip\": true}\n", ""), GateEvaluation::Skipped { reason: None });
        assert_eq!(
            evaluate_gate_result(GateMode::Output, Some(0), false, "2 new\n", ""),
            GateEvaluation::Triggered { payload: "2 new".into(), truncated: false }
        );
        assert_eq!(evaluate_gate_result(GateMode::ExitCode, Some(0), false, "2 new", ""), GateEvaluation::Triggered { payload: "2 new".into(), truncated: false });
        for mode in [GateMode::Output, GateMode::ExitCode] {
            assert!(matches!(evaluate_gate_result(mode, Some(0), true, "", ""), GateEvaluation::Error { .. }), "{mode:?}: a timeout");
            assert!(matches!(evaluate_gate_result(mode, None, false, "", ""), GateEvaluation::Error { .. }), "{mode:?}: a signal");
        }
    }

    #[test]
    fn a_timeout_or_a_signal_is_an_error_in_either_mode() {
        for mode in [GateMode::Output, GateMode::ExitCode] {
            let GateEvaluation::Error { message } = evaluate_gate_result(mode, Some(0), true, "partial output", "") else { panic!() };
            assert!(message.contains("timed out"), "{message}");
            let GateEvaluation::Error { message } = evaluate_gate_result(mode, None, false, "", "killed") else { panic!() };
            assert!(message.contains("signal") && message.contains("killed"), "{message}");
        }
    }

    #[test]
    fn a_long_payload_is_cut_at_a_character_boundary() {
        // 'é' is two bytes: an odd limit falls inside one.
        let long = "é".repeat(ROUTINE_PAYLOAD_MAX);
        let GateEvaluation::Triggered { payload, truncated } = eval(GateMode::Output, Some(0), &long) else { panic!() };
        assert!(truncated);
        assert!(payload.len() <= ROUTINE_PAYLOAD_MAX);
        assert_eq!(payload.len(), ROUTINE_PAYLOAD_MAX, "an even limit lands on a boundary");
        let (cut, did) = truncate_utf8("aé", 2);
        assert_eq!((cut, did), ("a", true));
        assert_eq!(truncate_utf8("abc", 3), ("abc", false));
        // An error keeps only the tail of what was said.
        let noisy = "x".repeat(10 * ROUTINE_ERROR_MAX);
        let GateEvaluation::Error { message } = evaluate_gate_result(GateMode::Output, Some(3), false, "", &noisy) else { panic!() };
        assert!(message.len() < ROUTINE_ERROR_MAX + 64);
    }

    #[test]
    fn scripts_are_checked() {
        let argv = |program: &str, args: Vec<String>| RoutineScript::Argv { program: program.into(), args, cwd: None };
        assert!(argv("/usr/bin/env", vec!["python3".into(), "check.py".into()]).validate().is_ok());
        assert!(argv("gh", vec!["a b; rm -rf /".into()]).validate().is_ok(), "an argument is never read by a shell");
        assert!(argv("", vec![]).validate().is_err());
        assert!(argv(" gh", vec![]).validate().is_err());
        assert!(argv("gh\0", vec![]).validate().is_err());
        assert!(argv(&"a".repeat(ROUTINE_PROGRAM_MAX + 1), vec![]).validate().is_err());
        assert!(argv("gh", vec!["x".into(); ROUTINE_ARGS_MAX + 1]).validate().is_err());
        assert!(argv("gh", vec!["x".repeat(ROUTINE_ARG_MAX + 1)]).validate().is_err());
        assert!(argv("gh", vec!["a\0b".into()]).validate().is_err());
        assert!(RoutineScript::Argv { program: "gh".into(), args: vec![], cwd: Some("a\0".into()) }.validate().is_err());

        let inline = |interpreter: &str, content: &str| RoutineScript::Inline { interpreter: interpreter.into(), content: content.into() };
        assert!(inline("bash", "echo hi").validate().is_ok());
        assert!(inline("/opt/homebrew/bin/python3", "print(1)").validate().is_ok());
        assert!(inline("bash -c", "echo").validate().is_err(), "one word");
        assert!(inline("/bin/sh;rm", "echo").validate().is_err());
        assert!(inline("/usr/../bin/sh", "echo").validate().is_err());
        assert!(inline("python3\n", "echo").validate().is_err());
        assert!(inline("perlx", "echo").validate().is_err(), "a bare name off the list");
        assert!(inline("bash", "  \n").validate().is_err());
        assert!(inline("bash", "a\0b").validate().is_err());
        assert!(inline("bash", &"#".repeat(ROUTINE_SCRIPT_MAX + 1)).validate().is_err());
        assert!(inline("bash", &"#".repeat(ROUTINE_SCRIPT_MAX)).validate().is_ok());
    }

    #[test]
    fn an_inline_scripts_hash_is_stable_and_a_programs_is_none() {
        let a = RoutineScript::Inline { interpreter: "bash".into(), content: "abc".into() };
        // The standard SHA-256 test vector for "abc".
        assert_eq!(a.content_sha256().unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(a.content_sha256(), a.clone().content_sha256());
        assert_eq!(RoutineScript::Argv { program: "gh".into(), args: vec![], cwd: None }.content_sha256(), None);
        let b = RoutineScript::Inline { interpreter: "sh".into(), content: "abc".into() };
        assert_eq!(a.content_sha256(), b.content_sha256(), "the text's hash");
        assert_ne!(a.fingerprint(), b.fingerprint(), "the whole script's differs");
    }

    #[test]
    fn env_keys_are_names_not_values() {
        assert!(validate_env_keys(&["GITHUB_TOKEN".into(), "_X1".into()]).is_ok());
        assert!(validate_env_keys(&["1X".into()]).is_err());
        assert!(validate_env_keys(&["TOKEN=abc".into()]).is_err());
        assert!(validate_env_keys(&["ghp_abc def".into()]).is_err());
        assert!(validate_env_keys(&["A".into(), "A".into()]).is_err());
        let many: Vec<String> = (0..=ROUTINE_ENV_KEYS_MAX).map(|i| format!("K{i}")).collect();
        assert!(validate_env_keys(&many).is_err());
    }

    #[test]
    fn times_are_held_to_their_ranges() {
        assert!(validate_debounce(None).is_ok());
        assert!(validate_debounce(Some(999)).is_err());
        assert!(validate_debounce(Some(DEBOUNCE_MAX_MS + 1)).is_err());
        assert_eq!(debounce_or_default(None), DEBOUNCE_DEFAULT_MS);
        let gate = |timeout_ms| RoutineGate { script: RoutineScript::Argv { program: "true".into(), args: vec![], cwd: None }, runs_on: RoutineRunsOn::ProjectDefault, timeout_ms, mode: GateMode::Output, env_keys: vec![], env_secrets: BTreeMap::new(), integration_poll: None };
        assert!(gate(None).validate().is_ok());
        assert_eq!(gate(None).timeout(), GATE_TIMEOUT_DEFAULT_MS);
        assert!(gate(Some(500)).validate().is_err());
        assert!(gate(Some(GATE_TIMEOUT_MAX_MS + 1)).validate().is_err());
        let script = RoutineScript::Argv { program: "true".into(), args: vec![], cwd: None };
        assert!(validate_script_action(&script, &RoutineRunsOn::ProjectDefault, Some(SCRIPT_TIMEOUT_MAX_MS + 1), &[], &BTreeMap::new()).is_err());
        assert!(validate_script_action(&script, &RoutineRunsOn::Kind { node_kind: "linux box".into() }, None, &[], &BTreeMap::new()).is_err());
        assert_eq!(watch_backoff(1), WATCH_BACKOFF_BASE_MS);
        assert_eq!(watch_backoff(2), 2 * WATCH_BACKOFF_BASE_MS);
        assert_eq!(watch_backoff(40), WATCH_BACKOFF_MAX_MS);
    }

    #[test]
    fn the_shapes_read_from_json_with_their_defaults() {
        let watch: RoutineWatch = serde_json::from_value(serde_json::json!({
            "script": {"kind": "argv", "program": "tail", "args": ["-F", "/var/log/app.log"]}
        }))
        .unwrap();
        assert_eq!(watch.runs_on, RoutineRunsOn::ProjectDefault);
        assert!(watch.coalesce, "coalescing is on unless turned off");
        assert_eq!(watch.debounce_ms, None);
        let on: RoutineRunsOn = serde_json::from_value(serde_json::json!({"kind": "kind", "node_kind": "linux"})).unwrap();
        assert_eq!(on, RoutineRunsOn::Kind { node_kind: "linux".into() });
        let gate: RoutineGate = serde_json::from_value(serde_json::json!({
            "script": {"kind": "inline", "interpreter": "python3", "content": "print('x')"},
            "mode": "exit_code"
        }))
        .unwrap();
        assert_eq!(gate.mode, GateMode::ExitCode);
        let filter = RoutineEventFilter { labels: vec!["bug".into()], actor_kind: Some("member".into()), ..Default::default() };
        assert!(filter.validate().is_ok());
        assert!(filter.matches(None, &["bug".into(), "p1".into()], None, Some("member")));
        assert!(!filter.matches(None, &["p1".into()], None, Some("member")));
        assert!(!filter.matches(None, &["bug".into()], None, Some("thread")));
        assert!(RoutineEventFilter { actor_kind: Some("routine".into()), ..Default::default() }.validate().is_err());
    }

    // ----------------------------------------------- rows from before

    const RTN: &str = "rtn_01M9DNM255QG8H4KPQZ1QFB8JA";
    const RUN: &str = "run_01M9DNM255QG8H4KPQZ1QFB8JB";

    #[test]
    fn legacy_whens_and_does_read_as_before() {
        use crate::rows::{RoutineDoes, RoutineTarget, RoutineWhen};
        let every: RoutineWhen = serde_json::from_str(r#"{"kind":"every","interval":3600000}"#).unwrap();
        assert_eq!(every, RoutineWhen::Every { interval: 3_600_000 });
        let at: RoutineWhen = serde_json::from_str(r#"{"kind":"at","at":{"times":[540]}}"#).unwrap();
        assert!(matches!(at, RoutineWhen::At { .. }));
        let on: RoutineWhen = serde_json::from_str(r#"{"kind":"on","event":"item.closed"}"#).unwrap();
        assert_eq!(on, RoutineWhen::on("item.closed"), "an old `on` gets no filter, the default debounce and coalescing");
        assert_eq!(on.start_floor(), DEBOUNCE_DEFAULT_MS as Millis);
        assert!(on.coalesces());
        // Written back, an old `on` reads the same as it was, plus `coalesce`.
        assert_eq!(serde_json::to_value(&on).unwrap(), serde_json::json!({"kind": "on", "event": "item.closed", "coalesce": true}));
        let manual: RoutineWhen = serde_json::from_str(r#"{"kind":"manual"}"#).unwrap();
        assert_eq!(manual.start_floor(), 60_000);
        assert!(!manual.by_event());

        let turn: RoutineDoes = serde_json::from_str(r#"{"kind":"turn","text":"Sum up the night."}"#).unwrap();
        assert_eq!(turn, RoutineDoes::turn("Sum up the night."));
        assert!(turn.runs_here() && !turn.is_script());
        assert_eq!(turn.target(), Some(RoutineTarget::NewThread));
        let file: RoutineDoes = serde_json::from_str(r#"{"kind":"file"}"#).unwrap();
        assert!(matches!(file, RoutineDoes::File { outcome: None }));
        assert!(!file.runs_here(), "a reader's routine is the hub's reader's");
    }

    #[test]
    fn a_legacy_routine_and_run_read_with_the_new_fields_empty() {
        use crate::rows::{Routine, RunResult, Run};
        let routine: Routine = serde_json::from_value(serde_json::json!({
            "id": RTN,
            "scope": {"kind": "workspace"},
            "name": "Morning brief",
            "state": "on",
            "when": {"kind": "every", "interval": 3600000},
            "does": {"kind": "turn", "text": "Sum up the night."},
            "running": {"run": RUN, "started": 1, "test": false},
            "runs": 4,
            "rev": 7,
            "created_rev": 3
        }))
        .unwrap();
        assert_eq!(routine.gate, None);
        assert_eq!(routine.watch, None);
        assert_eq!((routine.skips_today, routine.last_skip_at, routine.pending.clone()), (0, None, None));
        assert_eq!(routine.last_active_at, None);
        assert_eq!(routine.running.as_ref().unwrap().stage, None);
        assert!(!routine.runs_scripts());
        // Written back, none of the new fields is said.
        let back = serde_json::to_value(&routine).unwrap();
        for field in ["gate", "watch", "skips_today", "last_skip_at", "last_active_at", "pending"] {
            assert!(back.get(field).is_none(), "{field} is left out when empty");
        }
        assert!(back["running"].get("stage").is_none());

        let run: Run = serde_json::from_value(serde_json::json!({
            "id": RUN,
            "routine": RTN,
            "started": 1,
            "ended": 2,
            "result": "ok",
            "summary": "Started Morning brief",
            "rev": 9,
            "created_rev": 8
        }))
        .unwrap();
        assert_eq!(run.result, Some(RunResult::Ok));
        assert_eq!((run.outcome.clone(), run.trigger.clone(), run.gate_output.clone()), (None, None, None));
        assert!(!run.infra, "a run from before `infra` failed for no node's sake");
        let back = serde_json::to_value(&run).unwrap();
        for field in ["outcome", "trigger", "gate_output", "infra"] {
            assert!(back.get(field).is_none(), "{field} is left out when empty");
        }
        let skipped: RunResult = serde_json::from_str(r#""skipped""#).unwrap();
        assert_eq!(skipped, RunResult::Skipped);
    }

    #[test]
    fn the_new_shapes_round_trip() {
        use crate::rows::{RoutineDoes, RoutineWhen};
        let watch: RoutineWhen = serde_json::from_value(serde_json::json!({
            "kind": "watch",
            "script": {"kind": "inline", "interpreter": "bash", "content": "inotifywait -m ."},
            "runs_on": {"kind": "node", "node": "nod_01M9DNM255QG8H4KPQZ1QFB8JC"},
            "debounce_ms": 2000,
            "coalesce": false,
            "env_keys": ["HOME_DIR"]
        }))
        .unwrap();
        assert!(watch.by_event());
        assert_eq!(watch.start_floor(), 2_000);
        assert!(!watch.coalesces());
        assert_eq!(serde_json::from_value::<RoutineWhen>(serde_json::to_value(&watch).unwrap()).unwrap(), watch);

        let script: RoutineDoes = serde_json::from_value(serde_json::json!({
            "kind": "script",
            "script": {"kind": "argv", "program": "/usr/local/bin/backup", "args": ["--quiet"]},
            "timeout_ms": 120000,
            "on_error": {"prompt": "The backup failed: look into it."}
        }))
        .unwrap();
        assert!(script.is_script() && script.runs_here());
        assert_eq!(script.target(), Some(crate::rows::RoutineTarget::NewThread), "a failed script wakes a new thread");
        assert_eq!(serde_json::from_value::<RoutineDoes>(serde_json::to_value(&script).unwrap()).unwrap(), script);

        let outcome = RoutineRunOutcome::Skipped { reason: Some("nothing new".into()), gate_ms: 40 };
        assert_eq!(serde_json::to_value(&outcome).unwrap(), serde_json::json!({"kind": "skipped", "reason": "nothing new", "gate_ms": 40}));
        let status = RoutineWatchStatus::Backoff { node: "nod_01M9DNM255QG8H4KPQZ1QFB8JC".parse().unwrap(), attempt: 2, next_retry_at: 5, last_error: "exit 1".into() };
        assert_eq!(serde_json::from_value::<RoutineWatchStatus>(serde_json::to_value(&status).unwrap()).unwrap(), status);

        // A run failed for its node's or the hub's sake says so, and reads back.
        let run: crate::rows::Run = serde_json::from_value(serde_json::json!({
            "id": RUN,
            "routine": RTN,
            "started": 1,
            "ended": 2,
            "result": "failed",
            "error": "its node is asleep",
            "infra": true,
            "rev": 9,
            "created_rev": 8
        }))
        .unwrap();
        assert!(run.infra);
        let back = serde_json::to_value(&run).unwrap();
        assert_eq!(back["infra"], serde_json::json!(true));
        assert_eq!(serde_json::from_value::<crate::rows::Run>(back).unwrap(), run);
        let mut real = run.clone();
        real.infra = false;
        assert!(serde_json::to_value(&real).unwrap().get("infra").is_none(), "left out when false");
    }

    #[test]
    fn a_script_is_shown_word_for_word_and_can_never_close_its_fence() {
        let content = "echo {a}\n```\nfoo_01ARZ3NDEKTSV4RRFFQ69G5FAV\n";
        let shown = RoutineScript::Inline { interpreter: "/usr/bin/python3".into(), content: content.into() }.verbatim();
        assert!(shown.contains(content), "{shown}");
        assert!(shown.contains("\n````python3\n"), "a fence longer than any in it: {shown}");
        assert!(shown.ends_with("\n````"), "{shown}");
        let argv = RoutineScript::Argv { program: "gh".into(), args: vec!["a b".into(), "c\nd".into()], cwd: Some("/srv".into()) }.verbatim();
        assert!(argv.contains("gh\n[\"a b\",\"c\\nd\"]"), "each argument one string: {argv}");
        assert!(argv.contains("Folder: /srv"));
        assert_eq!(fenced_verbatim("x"), "```\nx\n```");
    }

    /// Track 3: a kept secret given under a variable of another name. The
    /// names are checked as `env_keys` are, all together; none is in both;
    /// each secret is named as a kept one is, never the hub's own.
    /// F7 (NI-W4): `lease:` is the hub's own: a routine never names one, and
    /// a job only as the hub writes it, for a whole lease's id.
    #[test]
    fn a_lease_names_a_jobs_secret_alone_and_only_by_its_whole_id() {
        let of = |name: &str| BTreeMap::from([("CF_API_TOKEN".to_owned(), name.to_owned())]);
        let lease = "lease:slse_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        assert!(validate_env_secrets(&[], &of(lease)).unwrap_err().contains("keeps for itself"));
        assert_eq!(validate_job_secrets(&of(lease)), Ok(()));
        for bad in ["lease:", "lease:nope", "Lease:slse_01ARZ3NDEKTSV4RRFFQ69G5FAV", "lease:lease:slse_01ARZ3NDEKTSV4RRFFQ69G5FAV", "signin:x"] {
            assert!(validate_job_secrets(&of(bad)).is_err(), "{bad}");
        }
        assert_eq!(validate_job_secrets(&of("github-token")), Ok(()));
        assert!(validate_job_secrets(&BTreeMap::from([("1X".to_owned(), lease.to_owned())])).is_err(), "its variable is checked too");
    }

    #[test]
    fn env_secrets_alias_kept_secrets_under_checked_names() {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<String, String>>();
        assert!(validate_env_secrets(&[], &BTreeMap::new()).is_ok());
        assert!(validate_env_secrets(&["NPM_TOKEN".into()], &map(&[("GH_TOKEN", "github-token"), ("DEPLOY", "deploy/key")])).is_ok());
        // Backward-compatible: `env_keys` alone reads as it always did.
        assert_eq!(validate_env_secrets(&["1X".into()], &BTreeMap::new()), validate_env_keys(&["1X".into()]));
        // One variable in both: refused, naming it.
        let both = validate_env_secrets(&["GH_TOKEN".into()], &map(&[("GH_TOKEN", "github-token")])).unwrap_err();
        assert!(both.contains("both `env_keys` and `env_secrets`"), "{both}");
        // The variable's name: the same deny-list.
        for bad in ["PATH", "LD_PRELOAD", "PILL_JOB", "NODE_OPTIONS", "GIT_SSH_COMMAND", "1X", "A-B"] {
            assert!(validate_env_secrets(&[], &map(&[(bad, "github-token")])).is_err(), "{bad}");
        }
        // The secret's name: a kept one's, never the hub's own.
        for bad in ["", "has space", "line\nbreak", "api:openrouter", "SIGNIN:claude", "account:Claude", "sandbox_thread:x"] {
            assert!(validate_env_secrets(&[], &map(&[("TOKEN", bad)])).is_err(), "{bad:?}");
        }
        // At most 32 in all, `env_keys` and `env_secrets` together.
        let keys: Vec<String> = (0..ROUTINE_ENV_KEYS_MAX).map(|n| format!("K{n}")).collect();
        assert!(validate_env_secrets(&keys, &BTreeMap::new()).is_ok());
        assert!(validate_env_secrets(&keys, &map(&[("ONE_MORE", "x")])).is_err());
    }

    #[test]
    fn what_changes_what_a_shell_or_loader_runs_is_never_given() {
        for key in ["PATH", "HOME", "LD_PRELOAD", "LD_ANYTHING", "DYLD_INSERT_LIBRARIES", "BASH_ENV", "ENV", "IFS", "NODE_OPTIONS", "PYTHONPATH", "PYTHONSTARTUP", "PYTHONINSPECT", "RUBYOPT", "PERL5OPT", "PERL5DB", "PERLLIB", "ZDOTDIR", "GIT_SSH_COMMAND", "SHELL", "USER",
            "SHELLOPTS", "BASHOPTS", "PS4", "PROMPT_COMMAND", "JAVA_TOOL_OPTIONS", "GIT_ASKPASS", "GIT_CONFIG_COUNT", "GIT_CONFIG_KEY_0", "GIT_CONFIG_GLOBAL",
            "GIT_EXTERNAL_DIFF", "GIT_PROXY_COMMAND", "GIT_TEMPLATE_DIR", "SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "EDITOR", "VISUAL", "PAGER", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS",
            "PPID", "UID", "EUID", "BASH_VERSINFO"] {
            assert!(validate_env_keys(&[key.to_owned()]).is_err(), "{key}");
        }
        // pill.dev's own names, said plainly.
        let own = validate_env_keys(&["PILL_TOKEN".to_owned()]).unwrap_err();
        assert!(own.contains("may not start with PILL_"), "{own}");
        assert!(validate_env_keys(&["GITHUB_TOKEN".into(), "HOMEBREW_GITHUB_API_TOKEN".into()]).is_ok());
    }

    #[test]
    fn a_skips_reason_is_bounded() {
        let long = format!(r#"{{"skip": true, "reason": "{}"}}"#, "é".repeat(ROUTINE_REASON_MAX));
        let GateEvaluation::Skipped { reason: Some(reason) } = eval(GateMode::Output, Some(0), &long) else { panic!() };
        assert!(reason.len() <= ROUTINE_REASON_MAX);
        let GateEvaluation::Skipped { reason: Some(reason) } = eval(GateMode::ExitCode, Some(1), &"z".repeat(1_000)) else { panic!() };
        assert_eq!(reason.len(), ROUTINE_REASON_MAX);
        // The JSON reading, as documented: only an object with the boolean.
        assert!(matches!(eval(GateMode::Output, Some(0), r#"{"trigger": "false"}"#), GateEvaluation::Triggered { .. }));
        assert!(matches!(eval(GateMode::Output, Some(0), "false"), GateEvaluation::Triggered { .. }));
        assert!(matches!(eval(GateMode::Output, Some(0), r#"{"trigger": true, "skip": true}"#), GateEvaluation::Skipped { .. }));
        assert!(matches!(eval(GateMode::Output, Some(0), "log line\n{\"skip\": true}"), GateEvaluation::Triggered { .. }));
    }

    #[test]
    fn a_trigger_gives_its_payloads_together_oldest_first() {
        let mut first = RunTrigger::new("watch", Some("one"), Some(1));
        first.fold(RunTrigger::new("watch", None, Some(2)));
        first.fold(RunTrigger::new("watch", Some("three"), Some(3)));
        assert_eq!(first.given().as_deref(), Some("one\nthree"));
        assert_eq!((first.coalesced, first.cause), (2, Some(3)));
        assert_eq!(RunTrigger::new("item.closed", None, None).given(), None);
    }

    // ------------------------------------------- integration triggers

    #[test]
    fn an_integration_trigger_is_checked_and_reads_with_its_defaults() {
        let watch: IntegrationTriggerWatch = serde_json::from_value(serde_json::json!({
            "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened"
        }))
        .unwrap();
        assert!(watch.validate().is_ok());
        assert!(watch.coalesce, "coalescing is on unless turned off");
        assert_eq!(watch.poll_every(Some(60)), 60, "the manifest's interval");
        assert_eq!(watch.poll_every(None), TRIGGER_POLL_LEAST_SECS);
        let slower = IntegrationTriggerWatch { poll_interval_secs: Some(300), ..watch.clone() };
        assert_eq!(slower.poll_every(Some(60)), 300, "the member may slow it");
        let faster = IntegrationTriggerWatch { poll_interval_secs: Some(10), ..watch.clone() };
        assert_eq!(faster.poll_every(Some(60)), 60, "never faster than the manifest");
        for bad in [
            IntegrationTriggerWatch { poll_interval_secs: Some(4), ..watch.clone() },
            IntegrationTriggerWatch { poll_interval_secs: Some(TRIGGER_POLL_MOST_SECS + 1), ..watch.clone() },
            IntegrationTriggerWatch { debounce_ms: Some(10), ..watch.clone() },
            IntegrationTriggerWatch { integration_id: "Git Hub".into(), ..watch.clone() },
            IntegrationTriggerWatch { integration_id: String::new(), ..watch.clone() },
            IntegrationTriggerWatch { profile_id: "a/b".into(), ..watch.clone() },
            IntegrationTriggerWatch { trigger_id: "prs opened".into(), ..watch.clone() },
            IntegrationTriggerWatch { trigger_id: "x".repeat(TRIGGER_ID_MAX + 1), ..watch.clone() },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        // As a routine's `when`, tagged as every other.
        let when: crate::rows::RoutineWhen = serde_json::from_value(serde_json::json!({
            "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened", "debounce_ms": 2000
        }))
        .unwrap();
        assert!(when.by_event() && when.supervised() && when.coalesces());
        assert_eq!(when.start_floor(), 2_000);
        assert_eq!(serde_json::from_value::<crate::rows::RoutineWhen>(serde_json::to_value(&when).unwrap()).unwrap(), when);
    }

    #[test]
    fn a_trigger_from_before_params_and_filters_reads_and_writes_as_it_did() {
        let before = serde_json::json!({ "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened", "coalesce": true });
        let watch: IntegrationTriggerWatch = serde_json::from_value(before.clone()).unwrap();
        assert!(watch.params.is_empty() && watch.match_filter.is_none() && watch.scope_words().is_empty());
        assert_eq!(serde_json::to_value(&watch).unwrap(), before, "nothing new is written, so its fingerprint stays");

        let scoped = IntegrationTriggerWatch {
            params: BTreeMap::from([("repo".to_owned(), "octo/app".to_owned())]),
            match_filter: Some(TriggerMatchFilter { clauses: vec![clause("author.login", TriggerMatchOp::Eq, serde_json::json!("octo"))] }),
            ..watch.clone()
        };
        assert!(scoped.validate().is_ok());
        assert_eq!(scoped.scope_words(), "narrowed by 1 parameter and 1 filter clause; ");
        let shown = scoped.scope_verbatim().unwrap();
        assert!(shown.contains(r#"{"repo":"octo/app"}"#) && shown.contains(r#""field":"author.login""#) && shown.contains(r#""value":"octo""#), "{shown}");
        assert_eq!(watch.scope_verbatim(), None);
        let with = |name: &str, value: &str| IntegrationTriggerWatch { params: BTreeMap::from([(name.to_owned(), value.to_owned())]), ..watch.clone() }.validate();
        assert!(with("count", "-5").is_ok(), "a whole number may be negative; its manifest says whether it is one");
        for (name, value) in [("repo", ""), ("repo", "a\nb"), ("repo", "a\tb"), ("repo", "a\0b"), ("repo", "a\rb"), ("repo", "--hostname=x"), ("repo", "-x"), ("repo", "-05"), ("Repo", "a"), ("re po", "a"), ("", "a")] {
            assert!(with(name, value).is_err(), "{name:?}={value:?}");
        }
        assert!(with("repo", &"x".repeat(crate::integrations_exec::TRIGGER_PARAM_LEN_MAX + 1)).is_err());
        let many = (0..=crate::integrations_exec::TRIGGER_PARAMS_MAX).map(|n| (format!("p{n}"), "x".to_owned())).collect();
        assert!(IntegrationTriggerWatch { params: many, ..watch.clone() }.validate().is_err());
        assert!(IntegrationTriggerWatch { match_filter: Some(TriggerMatchFilter { clauses: Vec::new() }), ..watch }.validate().is_err(), "a filter that filters nothing");
    }

    /// What narrows a trigger is shown whole, in a fence nothing in it can
    /// close, and none of it can turn the words around it.
    #[test]
    fn what_narrows_a_trigger_is_shown_whole_and_only_ever_as_much_as_can_be_read() {
        let base: IntegrationTriggerWatch = serde_json::from_value(serde_json::json!({ "integration_id": "wacli", "profile_id": "me", "trigger_id": "messages.new" })).unwrap();
        let named = |value: serde_json::Value| IntegrationTriggerWatch { match_filter: Some(TriggerMatchFilter { clauses: vec![clause("chat_name", TriggerMatchOp::Eq, value)] }), ..base.clone() };
        let shown = named(serde_json::json!("``` \u{202e}evil\u{2066} \u{200b}")).scope_verbatim().unwrap();
        assert!(shown.contains("\n````\n"), "a longer fence: {shown}");
        assert!(shown.contains(r"\u202eevil\u2066 \u200b") && !shown.contains('\u{202e}') && !shown.contains('\u{200b}'), "{shown}");
        let listed = |n: usize| named(serde_json::Value::from(vec!["x".repeat(100); n])).match_filter.map(|mut f| {
            f.clauses[0].op = TriggerMatchOp::In;
            IntegrationTriggerWatch { match_filter: Some(f), ..base.clone() }
        }).unwrap();
        assert!(listed(38).validate().is_ok());
        assert!(listed(40).validate().unwrap_err().contains("at most 4096 bytes together"), "refused, never shown in part");
    }

    /// A payload left out for its length keeps the fields a filter may read,
    /// so the hub reads the filter as the node would have; one it cannot
    /// tell is passed on, never lost.
    #[test]
    fn a_filter_is_still_read_of_an_event_whose_payload_was_left_out() {
        let fields: Vec<String> = ["chat.id", "chat.name", "body", "gone"].map(String::from).to_vec();
        let event = |id: &str| normalize_trigger_event("ex", "me", "messages.new", None, Some("id"), serde_json::json!({ "id": "m1", "chat": { "id": id, "name": "Ada", "about": "x" }, "body": "y".repeat(ROUTINE_PAYLOAD_MAX) }), 1);
        let filter = |field: &str, value: &str| TriggerMatchFilter { clauses: vec![clause(field, TriggerMatchOp::Eq, value.into())] };
        let line = event("c1").line_keeping(&fields);
        assert!(line.len() < ROUTINE_PAYLOAD_MAX);
        let read: NormalizedTriggerEvent = serde_json::from_str(&line).unwrap();
        assert_eq!((read.payload_dropped, &read.payload), (true, &serde_json::json!({ "chat": { "id": "c1", "name": "Ada" }, "gone": null })));
        assert!(filter("chat.id", "c1").may_match(&read) && !filter("chat.id", "c2").may_match(&read));
        assert!(!filter("gone", "x").may_match(&read), "known not to be there");
        assert!(filter("body", "x").may_match(&read), "it cannot be told: passed on");
        assert!(!TriggerMatchFilter { clauses: vec![clause("body", TriggerMatchOp::Eq, "x".into()), clause("chat.id", TriggerMatchOp::Eq, "c2".into())] }.may_match(&read));
        // A field inside another, in either order: the outer stays whole.
        for fields in [["chat.id", "chat"], ["chat", "chat.id"]] {
            let picked = picked_fields(&serde_json::json!({ "chat": { "id": "c1", "name": "Ada" } }), &fields.map(String::from));
            assert_eq!(picked, serde_json::json!({ "chat": { "id": "c1", "name": "Ada" } }), "{fields:?}");
        }
        // One that fits is as it was, and read as it is.
        let small = NormalizedTriggerEvent { payload: serde_json::json!({ "chat": { "id": "c1" } }), ..event("c1") };
        assert_eq!(small.line_keeping(&fields), small.line());
        assert!(!filter("body", "x").may_match(&small), "a field that is not there is not");
        assert_eq!(event("c1").line_keeping(&[]), event("c1").line());
    }

    /// The `Rollback:` note on [`IntegrationTriggerWatch`], held to: an older
    /// hub, which reads and writes only the fields it knows, never runs a
    /// narrowed trigger wide, nor does this one after it.
    #[test]
    fn an_older_hub_never_runs_a_narrowed_trigger_wide_and_nor_does_this_one_after_it() {
        /// The struct as it was before `params` and `match_filter`.
        #[derive(Serialize, Deserialize)]
        struct Older {
            integration_id: String,
            profile_id: String,
            trigger_id: String,
            #[serde(default = "yes")]
            coalesce: bool,
        }
        let json = |watch: &IntegrationTriggerWatch| serde_json::to_value(watch).unwrap();
        let plain: IntegrationTriggerWatch = serde_json::from_value(serde_json::json!({ "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened" })).unwrap();
        assert_eq!(json(&plain)["trigger_id"], "prs.opened", "one with nothing to lose is written as ever");
        for narrowed in [
            IntegrationTriggerWatch { params: BTreeMap::from([("repo".to_owned(), "octo/app".to_owned())]), ..plain.clone() },
            IntegrationTriggerWatch { match_filter: Some(TriggerMatchFilter { clauses: vec![clause("state", TriggerMatchOp::Eq, "open".into())] }), ..plain.clone() },
        ] {
            let stored = json(&narrowed);
            assert_eq!(serde_json::from_value::<IntegrationTriggerWatch>(stored.clone()).unwrap(), narrowed, "read back as it is, its id its own");
            assert_eq!(narrowed.trigger_id, "prs.opened");
            let older: Older = serde_json::from_value(stored).unwrap();
            assert!(!plain_id(&older.trigger_id), "no id an older hub's catalog or checks take: {}", older.trigger_id);
            // It wrote the row back; this hub reads what is left.
            let left: IntegrationTriggerWatch = serde_json::from_value(serde_json::to_value(&older).unwrap()).unwrap();
            assert_ne!(left.trigger_id, "prs.opened");
            assert!(left.lost_scope().is_some_and(|why| why.contains("set the routine's trigger again")));
            assert!(left.validate().is_err());
            assert_eq!(serde_json::from_value::<IntegrationTriggerWatch>(json(&left)).unwrap(), left, "and stays so, however often it is written");
        }
    }

    fn clause(field: &str, op: TriggerMatchOp, value: serde_json::Value) -> TriggerMatchClause {
        TriggerMatchClause { field: field.into(), op, value, case_insensitive: false }
    }

    #[test]
    fn a_filter_reads_an_events_payload_and_every_clause_of_it_must_hold() {
        use serde_json::json;
        use TriggerMatchOp::*;
        let payload = json!({
            "chat_id": 42, "ratio": 1.0, "is_from_me": false, "sender": "Straße Ada", "none": null, "list": ["status", 7],
            "author": { "login": "Octo" }, "big": 9_007_199_254_740_993_u64
        });
        let event = normalize_trigger_event("x", "work", "messages.new", None, None, payload, 1);
        let holds = |field: &str, op: TriggerMatchOp, value: serde_json::Value, any_case: bool| {
            let filter = TriggerMatchFilter { clauses: vec![TriggerMatchClause { case_insensitive: any_case, ..clause(field, op, value) }] };
            assert!(filter.validate().is_ok(), "{filter:?}");
            filter.matches(&event)
        };
        for (field, op, value, any_case, want) in [
            ("chat_id", Eq, json!(42), false, true),
            ("chat_id", Eq, json!("42"), false, true),
            ("chat_id", Eq, json!(43), false, false),
            ("ratio", Eq, json!(1), false, true),
            ("big", Eq, json!(9_007_199_254_740_992_u64), false, false),
            ("is_from_me", Eq, json!(false), false, true),
            ("is_from_me", NotEq, json!(true), false, true),
            ("author.login", Eq, json!("octo"), false, false),
            ("author.login", Eq, json!("octo"), true, true),
            ("author.login", NotEq, json!("octo"), true, false),
            // Not there is null: no value of anyone's, and not any value.
            ("missing.path", Eq, json!("x"), false, false),
            ("missing.path", NotEq, json!("x"), false, true),
            ("missing.path", Eq, json!(null), false, true),
            ("none", NotEq, json!(null), false, false),
            ("author", Eq, json!("Octo"), false, false),
            ("chat_id", In, json!([1, "42"]), false, true),
            ("chat_id", In, json!([1, 2]), false, false),
            ("missing", In, json!([1, 2]), false, false),
            ("sender", Contains, json!("Ada"), false, true),
            ("sender", Contains, json!("ada"), false, false),
            ("sender", Contains, json!("STRASSE"), true, false),
            ("sender", Contains, json!("STRAßE"), true, true),
            ("list", Contains, json!("status"), false, true),
            ("list", Contains, json!("stat"), false, false),
            ("list", Contains, json!("7"), false, true),
            ("chat_id", Contains, json!("4"), false, false),
            ("missing", Contains, json!("x"), false, false),
            ("sender", Prefix, json!("Stra"), false, true),
            ("sender", Prefix, json!("Ada"), false, false),
            ("sender", Prefix, json!("stra"), true, true),
            ("chat_id", Prefix, json!("4"), false, false),
        ] {
            assert_eq!(holds(field, op, value.clone(), any_case), want, "{field} {op:?} {value} (any case: {any_case})");
        }
        let both = |second: &str| TriggerMatchFilter { clauses: vec![clause("chat_id", Eq, json!(42)), clause("author.login", Eq, json!(second))] }.matches(&event);
        assert!(both("Octo") && !both("someone"), "every clause, never any one");
    }

    #[test]
    fn a_filter_that_is_not_well_formed_is_refused() {
        use serde_json::json;
        use TriggerMatchOp::*;
        let refused = |clauses: Vec<TriggerMatchClause>| TriggerMatchFilter { clauses }.validate().unwrap_err();
        assert!(TriggerMatchFilter { clauses: vec![clause("a", Eq, json!(1)); TRIGGER_FILTER_CLAUSES_MAX] }.validate().is_ok());
        assert!(refused(vec![clause("a", Eq, json!(1)); TRIGGER_FILTER_CLAUSES_MAX + 1]).contains("1 to 16 clauses"));
        for field in ["", "a..b", "$.a", "a[0]", "a b", &["a"; TRIGGER_PATH_DEPTH_MAX + 1].join(".")] {
            assert!(refused(vec![clause(field, Eq, json!(1))]).contains("dotted path"), "{field:?}");
        }
        for (op, value) in [
            (Eq, json!({ "a": 1 })),
            (Eq, json!([1])),
            (Eq, json!("a\nb")),
            (NotEq, json!("x".repeat(TRIGGER_FILTER_TEXT_MAX + 1))),
            (In, json!("x")),
            (In, json!([])),
            (In, json!([[1]])),
            (In, json!(vec![1; TRIGGER_FILTER_VALUES_MAX + 1])),
            (Contains, json!("")),
            (Contains, json!(null)),
            (Prefix, json!("")),
            (Prefix, json!(4)),
        ] {
            assert!(TriggerMatchFilter { clauses: vec![clause("a", op, value.clone())] }.validate().is_err(), "{op:?} {value}");
        }
        assert!(serde_json::from_value::<TriggerMatchFilter>(json!({ "clauses": [{ "field": "a", "op": "regex", "value": "x" }] })).is_err(), "no other op");
    }

    #[test]
    fn a_gates_integration_poll_is_backward_compatible_and_checked() {
        let gate: RoutineGate = serde_json::from_value(serde_json::json!({
            "script": {"kind": "inline", "interpreter": "python3", "content": "print('x')"}
        }))
        .unwrap();
        assert_eq!(gate.integration_poll, None, "a gate from before reads with none");
        assert!(serde_json::to_value(&gate).unwrap().get("integration_poll").is_none(), "and writes none back");
        let polled: RoutineGate = serde_json::from_value(serde_json::json!({
            "script": {"kind": "inline", "interpreter": "python3", "content": "import sys; print(sys.stdin.read())"},
            "integration_poll": {"integration_id": "github", "profile_id": "work", "args": ["pr", "list", "--json", "number"], "tier": "read_only"}
        }))
        .unwrap();
        assert!(polled.validate().is_ok());
        let poll = polled.integration_poll.clone().unwrap();
        assert_eq!(poll.tier, Some(crate::integrations::CapabilityTier::ReadOnly));
        let shown = poll.verbatim();
        assert!(shown.contains("`github`") && shown.contains("`work`") && shown.contains(r#"["pr","list","--json","number"]"#) && shown.contains("read-only"), "{shown}");
        let bad = |poll: IntegrationPollSpec| RoutineGate { integration_poll: Some(poll), ..polled.clone() }.validate().is_err();
        assert!(bad(IntegrationPollSpec { args: vec!["a\nb".into()], ..poll.clone() }), "no line break");
        assert!(bad(IntegrationPollSpec { args: vec!["a\0b".into()], ..poll.clone() }), "no NUL");
        assert!(bad(IntegrationPollSpec { args: vec!["x".into(); ROUTINE_ARGS_MAX + 1], ..poll.clone() }));
        assert!(bad(IntegrationPollSpec { integration_id: "../x".into(), ..poll.clone() }));
        assert!(RoutineGate { mode: GateMode::ExitCode, ..polled.clone() }.validate().is_err(), "a filter's output is what goes on");
    }

    #[test]
    fn a_polls_output_reads_as_an_array_or_json_lines() {
        assert_eq!(parse_poll_items("").unwrap(), Vec::<serde_json::Value>::new());
        assert_eq!(parse_poll_items("  \n ").unwrap().len(), 0);
        let array = parse_poll_items(r#"[{"id": 1}, {"id": 2}]"#).unwrap();
        assert_eq!(array.len(), 2);
        let lines = parse_poll_items("{\"id\": 1}\n\n{\"id\": 2}\r\n").unwrap();
        assert_eq!(lines, array);
        assert!(parse_poll_items("[1, 2]").is_err(), "an array of objects alone");
        assert!(parse_poll_items("{\"id\": 1}\nnot json").is_err());
        assert!(parse_poll_items("\"text\"").is_err());
        assert!(parse_poll_items("[{\"id\": 1}").is_err());
    }

    #[test]
    fn an_events_ids_are_read_at_dotted_paths_as_scalars() {
        let event = serde_json::json!({"id": 7, "pr": {"number": 42, "head": {"sha": "abc"}}, "list": [{"x": "y"}], "flag": true, "none": null, "obj": {}});
        assert_eq!(json_path(&event, "pr.head.sha").and_then(scalar_text).as_deref(), Some("abc"));
        assert_eq!(json_path(&event, "list.0.x").and_then(scalar_text).as_deref(), Some("y"));
        assert_eq!(json_path(&event, "id").and_then(scalar_text).as_deref(), Some("7"));
        assert_eq!(json_path(&event, "flag").and_then(scalar_text).as_deref(), Some("true"));
        assert_eq!(json_path(&event, "none").and_then(scalar_text), None);
        assert_eq!(json_path(&event, "obj").and_then(scalar_text), None);
        assert_eq!(json_path(&event, "pr..number"), None);
        assert_eq!(json_path(&event, ""), None);
        assert_eq!(json_path(&event, "list.x"), None);
        let deep = (0..=TRIGGER_PATH_DEPTH_MAX).map(|_| "a").collect::<Vec<_>>().join(".");
        assert_eq!(json_path(&event, &deep), None);
        assert_eq!(scalar_text(&serde_json::json!("a\nb")), None, "no control characters");
        assert_eq!(scalar_text(&serde_json::json!("x".repeat(TRIGGER_KEY_MAX + 1))), None);

        let normal = normalize_trigger_event("github", "work", "prs.opened", Some("pr.number"), Some("id"), event.clone(), 1_000);
        assert_eq!((normal.item_id.as_deref(), normal.cursor.as_deref(), normal.timestamp), (Some("7"), Some("42"), 1_000));
        let line: serde_json::Value = serde_json::from_str(&normal.line()).unwrap();
        for key in ["integration_id", "profile_id", "event_type", "item_id", "cursor", "timestamp", "payload"] {
            assert!(line.get(key).is_some(), "{key}: {line}");
        }
        assert_eq!(line["event_type"], "prs.opened");
        // A payload too large to pass on is left out whole, never cut.
        let big = normalize_trigger_event("github", "work", "prs.opened", None, None, serde_json::json!({"body": "x".repeat(ROUTINE_PAYLOAD_MAX)}), 1);
        let lean: NormalizedTriggerEvent = serde_json::from_str(&big.line()).unwrap();
        assert!(lean.payload_dropped && lean.payload.is_null());
        assert!(big.line().len() <= ROUTINE_PAYLOAD_MAX);
    }

    #[test]
    fn an_event_may_be_known_by_several_fields_together() {
        let id = |payload: serde_json::Value, key: &str| dedupe_id(&payload, key);
        let issue = serde_json::json!({ "id": 7, "fields": { "updated": "2026-12-24T10:00:00Z" }, "none": null });
        assert_eq!(id(issue.clone(), "id").as_deref(), Some("7"), "one path, as ever");
        assert_eq!(id(issue.clone(), "id+fields.updated").as_deref(), Some("7\u{1f}2026-12-24T10:00:00Z"));
        assert_eq!(id(issue.clone(), "id+none"), None, "a part that is not there: never known by the rest alone");
        assert_eq!(id(issue, "id+"), None);
        // Never two events under one id, wherever the parts are cut.
        assert_ne!(id(serde_json::json!({ "a": "1", "b": "23" }), "a+b"), id(serde_json::json!({ "a": "12", "b": "3" }), "a+b"));
        assert_eq!(id(serde_json::json!({ "a": "1\u{1f}2", "b": "3" }), "a+b"), None, "nor by a value holding the joint");
        assert!(is_composite_key("id+updated_at") && !is_composite_key("fields.id"));
    }

    #[test]
    fn a_rate_limited_poll_is_told_apart_and_its_wait_read() {
        assert_eq!(retry_after_secs("HTTP 429: Retry-After: 30"), Some(30));
        assert_eq!(retry_after_secs(r#"{"retry_after": 12}"#), Some(12));
        assert_eq!(retry_after_secs("please retry after 7 seconds"), Some(7));
        assert_eq!(retry_after_secs("retry-after: soon"), None);
        assert!(says_rate_limited("API rate limit exceeded"));
        assert!(says_rate_limited("HTTP 429 Too Many Requests"));
        assert!(!says_rate_limited("not found"));
        assert!(!says_rate_limited("issue #4291 not found"), "a 429 inside a longer number is not one");
        assert!(says_rate_limited("status=429"));
    }
}
