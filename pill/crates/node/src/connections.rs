//! A connection's check on this machine ([`HubFrame::CheckConnection`]):
//! is its CLI here and does its health probe pass, does its MCP server
//! answer, does its reader script say it is healthy. The hub fits what this
//! says to the connection's state.
//!
//! Nothing here runs a shell. A program is found on the node's `PATH` (or
//! at the absolute path given, `~/` meaning the home folder) and run with
//! its arguments as they are; a probe runs with no input, for a bounded
//! time, and only its first few KiB of output are read. What is said back
//! is one short line, its control characters and long secret-like words
//! taken out. The OS keeps Pill's own data from what is run, and none of the
//! node's own `PILL_*` variables reach it ([`crate::data_walls`]).
//!
//! - **CLI**: found and runnable is `ok` when it has no health probe; a probe
//!   (which must start with the program itself) passes on exit 0, asks to
//!   sign in when it says so, and otherwise fails.
//! - **MCP server**: one of the node's own servers by its exact name (its
//!   MCP servers that are on, and its tool servers): one for every thread,
//!   or one named for every project the connection serves. It must answer
//!   `initialize`; with a health tool named, `tools/list` must list it. No
//!   tool is ever called.
//! - **Reader**: not checked here yet; such an order is answered `broken`
//!   with nothing run (the hub sends none).
//!
//! [`HubFrame::CheckConnection`]: pill_proto::wire::HubFrame::CheckConnection

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use pill_platform::process::os;
use pill_proto::rows::ConnectionBackend;
use pill_proto::ProjectId;
use pill_proto::wire::{ConnectionCheckFrame, ConnectionCheckOrder, ConnectionCheckOutcome, NodeFrame};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::data_walls::DataWalls;
use crate::harness_tools::{parse_target, Target};
use crate::node::Node;
use crate::tasks::{AbortOnDrop, REAP, kill_within};

/// How long a CLI's or a reader's health probe may run.
pub const CLI_WAIT: Duration = Duration::from_secs(15);
/// How long an MCP server has to answer, whole.
pub const MCP_WAIT: Duration = Duration::from_secs(10);
/// The most of a probe's stdout, and of its stderr, that is read.
const OUTPUT_MOST: usize = 8 << 10;
/// The most of an MCP server's answers that is read.
pub const MCP_MOST: usize = 4 << 20;
/// How much of what a probe wrote is looked through for words that ask to
/// sign in: its first meaningful lines, at most this many bytes.
const SIGN_IN_LINES: usize = 10;
const SIGN_IN_BYTES: usize = 1 << 10;
/// Where CLIs are often installed though a node started by the system
/// (with a short `PATH`) does not have them on its `PATH`: looked in after
/// it. `~/` is the home folder.
const MORE_BIN: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "~/.local/bin", "~/.cargo/bin"];
/// Pages of `tools/list` followed at most.
pub(crate) const TOOL_PAGES: usize = 20;
/// How long the output of a probe that ended is still waited for (a
/// process it left behind may hold its pipes).
const DRAIN_GRACE: Duration = Duration::from_millis(300);
/// The longest reason said back.
pub(crate) const REASON_MOST: usize = 300;
/// The protocol version asked for in `initialize`.
const MCP_VERSION: &str = "2025-06-18";
const SESSION_HEADER: &str = "mcp-session-id";
const VERSION_HEADER: &str = "mcp-protocol-version";

/// Check a connection off the line of orders, and send what it found.
pub fn take(node: &Arc<Node>, order: ConnectionCheckOrder) {
    let node = node.clone();
    tokio::spawn(async move {
        let checker = Checker::of(&node);
        let frame = checker.check(&order).await;
        tracing::info!(connection = %order.connection, version = order.version, outcome = ?frame.outcome, "a connection was checked");
        node.link.send(NodeFrame::ConnectionChecked(frame));
    });
}

/// One of the node's MCP servers, as a check finds it.
#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    pub on: bool,
    /// Its command or address; why it cannot be read.
    pub target: Result<Target, String>,
    /// What a tool server's command is given in its environment.
    pub env: BTreeMap<String, String>,
    /// The projects it is named for. Empty: every thread's.
    pub projects: Vec<ProjectId>,
}

/// What a check looks at: the node's `PATH`, its home, its MCP servers.
#[derive(Clone, Debug)]
pub struct Checker {
    pub path: OsString,
    pub home: PathBuf,
    pub servers: Vec<Server>,
    pub cli_wait: Duration,
    pub mcp_wait: Duration,
    /// The most of an MCP server's answers read.
    pub mcp_most: usize,
    /// Pill's data, kept from every probe.
    pub walls: DataWalls,
}

impl Checker {
    /// The node as it is now.
    pub fn of(node: &Node) -> Checker {
        let settings = node.shared.settings();
        let mut servers: Vec<Server> = settings
            .mcp_servers
            .iter()
            .map(|server| Server {
                name: server.name.clone(),
                on: server.on,
                target: parse_target(&server.target),
                env: BTreeMap::new(),
                projects: server.projects.clone(),
            })
            .collect();
        servers.extend(node.shared.tool_servers.iter().map(|server| Server {
            name: server.name.clone(),
            on: true,
            target: Ok(Target::Command { command: server.command.clone(), args: server.args.clone() }),
            env: server.env.clone(),
            projects: Vec::new(),
        }));
        let home = crate::harness_tools::real_home();
        let config = &node.shared.config;
        let path = path_with_more(std::env::var_os("PATH").unwrap_or_default(), &home);
        Checker {
            walls: DataWalls::of(&config.data, config.key_file.as_deref(), &home, &path),
            path,
            home,
            servers,
            cli_wait: CLI_WAIT,
            mcp_wait: MCP_WAIT,
            mcp_most: MCP_MOST,
        }
    }

    pub async fn check(&self, order: &ConnectionCheckOrder) -> ConnectionCheckFrame {
        let (outcome, reason) = match &order.backend {
            ConnectionBackend::Cli { program, health_cmd, .. } => self.cli(program, health_cmd).await,
            ConnectionBackend::Mcp { server, health_tool } => self.mcp(server, health_tool.as_deref(), order.projects.as_deref()).await,
            // A reader's check comes with reading through it; nothing is
            // run for one now.
            ConnectionBackend::Reader => broken("reader checks are not supported yet".into()),
        };
        let reason = match outcome {
            ConnectionCheckOutcome::Ok => None,
            _ => reason.map(|reason| clean(&reason)).filter(|reason| !reason.is_empty()),
        };
        ConnectionCheckFrame { id: order.id.clone(), outcome, reason }
    }

    /// Where a program is: at its absolute path (`~/` is the home folder),
    /// or on `PATH`, in a folder named absolutely. Only a runnable file.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        let program = program.trim();
        if program.is_empty() || program.chars().any(char::is_control) {
            return None;
        }
        if program.contains('/') {
            let path = match program.strip_prefix("~/") {
                Some(rest) if !self.home.as_os_str().is_empty() => self.home.join(rest),
                Some(_) => return None,
                None => PathBuf::from(program),
            };
            return (path.is_absolute() && crate::setup::runnable(&path)).then_some(path);
        }
        std::env::split_paths(&self.path)
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| crate::setup::runnable_as(dir.join(program)))
    }

    async fn cli(&self, program: &str, health_cmd: &[String]) -> (ConnectionCheckOutcome, Option<String>) {
        let program = program.trim();
        let Some(path) = self.find(program) else {
            return broken(format!("{} is not installed on this machine", shown(program)));
        };
        let Some((first, args)) = health_cmd.split_first() else {
            return (ConnectionCheckOutcome::Ok, None);
        };
        if first.trim() != program {
            return broken("health probe must run the declared program directly".into());
        }
        probe(&self.walls, &path, args, self.cli_wait, &format!("{}'s health probe", shown(program))).await
    }

    /// The MCP server a connection names, as this check may use it: on, of
    /// its exact name, and every thread's, or named for every project the
    /// connection serves (and it serves some).
    fn server(&self, name: &str, projects: Option<&[ProjectId]>) -> Option<&Server> {
        self.servers.iter().find(|server| {
            server.on
                && server.name.trim() == name
                && (server.projects.is_empty() || projects.is_some_and(|projects| !projects.is_empty() && projects.iter().all(|project| server.projects.contains(project))))
        })
    }

    async fn mcp(&self, name: &str, health_tool: Option<&str>, projects: Option<&[ProjectId]>) -> (ConnectionCheckOutcome, Option<String>) {
        let name = name.trim();
        let missing = || broken(format!("MCP server '{}' is not configured or enabled on this machine", shown(name)));
        let Some(server) = self.server(name, projects) else {
            return missing();
        };
        let health_tool = health_tool.map(str::trim).filter(|tool| !tool.is_empty());
        let asked = match &server.target {
            Err(why) => return broken(format!("MCP server '{}' cannot be started: {why}", shown(name))),
            Ok(Target::Address(address)) => {
                let url = match crate::mcp_http::parse_url(address) {
                    Ok(url) => url,
                    Err(why) => return broken(format!("MCP server '{}': {why}", shown(name))),
                };
                tokio::time::timeout(self.mcp_wait, mcp_http(url, health_tool, self.mcp_most)).await
            }
            Ok(Target::Command { command, args }) => {
                let Some(path) = self.find(command) else {
                    return broken(format!("MCP server '{}' runs {}, which is not installed on this machine", shown(name), shown(command)));
                };
                tokio::time::timeout(self.mcp_wait, mcp_stdio(&self.walls, &path, args, &server.env, health_tool, self.mcp_most)).await
            }
        };
        let said = match asked {
            Err(_) => return failing(format!("MCP server '{}' did not answer within {}s", shown(name), self.mcp_wait.as_secs())),
            Ok(said) => said,
        };
        match said {
            Mcp::Ready { tools } => match (health_tool, tools) {
                (Some(tool), Some(tools)) if !tools.iter().any(|listed| listed == tool) => {
                    broken(format!("MCP server '{}' does not expose tool '{}'", shown(name), shown(tool)))
                }
                _ => (ConnectionCheckOutcome::Ok, None),
            },
            Mcp::SignIn(why) => (ConnectionCheckOutcome::SignIn, Some(format!("MCP server '{}' asks to be signed in: {why}", shown(name)))),
            Mcp::Failed(why) => {
                let outcome = if signs_in(&why) { ConnectionCheckOutcome::SignIn } else { ConnectionCheckOutcome::Failing };
                (outcome, Some(format!("MCP server '{}' {why}", shown(name))))
            }
        }
    }
}

/// `PATH` with [`MORE_BIN`] after it, each folder once.
pub fn path_with_more(path: OsString, home: &Path) -> OsString {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for more in MORE_BIN {
        let dir = match more.strip_prefix("~/") {
            Some(rest) if !home.as_os_str().is_empty() => home.join(rest),
            Some(_) => continue,
            None => PathBuf::from(more),
        };
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).unwrap_or(path)
}

fn broken(reason: String) -> (ConnectionCheckOutcome, Option<String>) {
    (ConnectionCheckOutcome::Broken, Some(reason))
}

fn failing(reason: String) -> (ConnectionCheckOutcome, Option<String>) {
    (ConnectionCheckOutcome::Failing, Some(reason))
}

/// Something named in a reason: one line, short.
fn shown(text: &str) -> String {
    let text: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if text.chars().count() > 80 {
        format!("{}…", text.chars().take(80).collect::<String>())
    } else {
        text
    }
}

/// A reason as it is sent: control characters made spaces, bidirectional
/// formatting characters ([`bidi_control`]) dropped, secrets taken out, at
/// most [`REASON_MOST`] characters. Taken out: the value of a secret-like key
/// (`token=`, `password:`, `"token":"…"` and the like, or the word after it),
/// unless it is a word that says what is wrong (`token=missing`), and when
/// that value opens a quote or a bracket its word does not close (`"two
/// words"`, `{"user": "dana"}`), every word to the one that closes it; what
/// follows `Bearer`, `Basic` or `Token`; an address's user, its query and
/// fragment values, and its path parts that look like tokens (with or without
/// a scheme, as `host/path?token=…`); and a long word that looks like a token
/// (a path, an address, a UUID or a lower-case name is kept), a string in a
/// list (`["…"]`) included.
pub fn clean(reason: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut hide: Option<Hide> = None;
    for word in one_spaced(reason).split(' ').filter(|word| !word.is_empty()) {
        let (said, next) = clean_word(word, hide.take());
        words.push(said);
        hide = next;
    }
    let joined = words.join(" ");
    if joined.chars().count() > REASON_MOST {
        format!("{}…", joined.chars().take(REASON_MOST - 1).collect::<String>())
    } else {
        joined
    }
}

/// `text` on one line, one space between its words. Its bidi controls are
/// dropped, not made spaces: one inside a word must not split a secret's key
/// or value from the rest of it.
fn one_spaced(text: &str) -> String {
    let flat: String = text.chars().filter(|&c| !bidi_control(c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`clean`] with nothing `scrub` knows left in it: scrubbed as it is and as
/// a screen shows it ([`shown_scrubbed`]), then on one line, all before
/// [`clean`] cuts it, so no piece of a secret is left at the cut; and once
/// more as it is said.
pub(crate) fn clean_scrubbed(reason: &str, scrub: &dyn Fn(&str) -> String) -> String {
    clean_shown(&shown_scrubbed(reason, scrub), scrub)
}

/// The end of [`clean_scrubbed`], for what is scrubbed as it shows already.
fn clean_shown(shown: &str, scrub: &dyn Fn(&str) -> String) -> String {
    scrub(&clean(&scrub(&one_spaced(shown))))
}

/// `text` as a screen shows it ([`shown_lines`]), with nothing `scrub` knows
/// in it: scrubbed as it is, then with its terminal escapes out, where a
/// secret one of them split (`hun<ESC>[1mter2`) is whole again, then with one
/// space between a line's words, where a secret with a space in it is.
/// Where the reading of `text` was cut short, [`cut_end_scrubbed`] goes
/// first.
pub(crate) fn shown_scrubbed(text: &str, scrub: &dyn Fn(&str) -> String) -> String {
    let shown = scrub(&shown_lines(&scrub(text)).join("\n"));
    scrub(&shown.lines().map(one_spaced).collect::<Vec<_>>().join("\n"))
}

/// `text`, whose end was cut off, scrubbed without what the cut left there of
/// one of `forms` (every form of the secrets `scrub` knows): looked for as it
/// is, with terminal escapes and bidi controls out, then with one space
/// between words. That piece is dropped, never marked, so what is left of it
/// is still at the end for the next look; and the blanks at the end stay, so
/// no look takes the whole word or line before them for the cut one. `scrub`
/// is told once, with the escapes out, that what it is given ends at the cut.
pub(crate) fn cut_end_scrubbed(text: &str, forms: &[String], scrub: &dyn Fn(&str, bool) -> String) -> String {
    let each_line = |text: &str, show: fn(&str) -> String| text.split('\n').map(show).collect::<Vec<_>>().join("\n");
    let look = |text: &str, at_cut: bool| scrub(crate::integrations::before_cut_secret(text, forms), at_cut);
    let shown = look(&each_line(&look(text, false), unescaped), true);
    look(&each_line(&shown, |line| one_spaced(line) + if line.ends_with(char::is_whitespace) { " " } else { "" }), false)
}

/// A Unicode bidirectional formatting character (`Cf`): the Arabic letter
/// mark, the left-to-right and right-to-left marks, the embeddings and
/// overrides, and the isolates. Untrusted output could reorder how a reason
/// reads with them (Trojan Source); the letters of right-to-left scripts
/// themselves are kept.
fn bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// One word as it is said, given what the words before it left to hide;
/// and what is left to hide of the words after it.
fn clean_word(word: &str, hide: Option<Hide>) -> (String, Option<Hide>) {
    match hide {
        // After a scheme, a plain short word is no secret (`token expired`).
        Some(Hide::Scheme) if plain_word(word) => return (word.to_owned(), None),
        // After a secret key's empty value, a word that says what is wrong;
        // not one that opens a value going on (`"ok two words"`).
        Some(Hide::Value) if benign(word) && !matches!(opened(word), Some(Err(_))) => return (word.to_owned(), None),
        // The rest of a secret's value, to where its quote or bracket
        // closes; what follows there is a word of its own.
        Some(Hide::Open(mut open)) => {
            // A new word: an apostrophe that starts it opens a quote.
            open.in_word = false;
            return match open.close(word) {
                None => (HIDDEN.to_owned(), Some(Hide::Open(open))),
                Some(end) => {
                    let closing = word[..end].chars().next_back().map(String::from).unwrap_or_default();
                    let (tail, next) = clean_tail(&word[end..]);
                    (format!("{HIDDEN}{closing}{tail}"), next)
                }
            };
        }
        Some(hide) => {
            return match opened(word) {
                // `"two words"`: its first word, then the rest to its close.
                Some(Err(open)) => {
                    let quote = word.chars().next().filter(|c| matches!(c, '"' | '\'')).map(String::from).unwrap_or_default();
                    (format!("{quote}{HIDDEN}"), Some(Hide::Open(open)))
                }
                Some(Ok(end)) => {
                    let (tail, next) = clean_tail(&word[end..]);
                    // `Authorization: "Bearer" x`: a scheme's word, quoted,
                    // still has its value next, unless the field ended
                    // there (`{"Authorization": "Bearer"} done`).
                    let next = next.or_else(|| (!word[end..].starts_with([',', '}', ']']) && scheme_word(&word[..end])).then_some(hide));
                    (format!("{HIDDEN}{tail}"), next)
                }
                // `Authorization: Bearer x`: the scheme's word, then its
                // value, however short, as a secret key's.
                None => (HIDDEN.to_owned(), scheme_word(word).then_some(hide)),
            };
        }
        None => {}
    }
    let keyed = key_value(word);
    // Quoted keys, as JSON writes them: `{"token":"…"}`; not a word that
    // starts with a secret key of its own (`token="…","user":…`), whose
    // whole value is hidden below.
    let unquoted_secret = keyed.is_some_and(|(key, _, _)| !key.contains('"') && secret_key(key));
    if !unquoted_secret && let Some(cleaned) = clean_quoted(word) {
        return cleaned;
    }
    // A secret key before a scheme: `token: x` hides `x`, however short.
    if let Some((key, sep, value)) = keyed
        && secret_key(key)
    {
        let bare = value.trim_matches(|c: char| !c.is_alphanumeric());
        if bare.is_empty() && opened(value).is_none() {
            return (word.to_owned(), Some(Hide::Value));
        }
        if benign(value) && !matches!(opened(value), Some(Err(_))) {
            return (word.to_owned(), None);
        }
        let next = match opened(value) {
            // `secret="two words"`: the rest of it, to its close.
            Some(Err(open)) => Some(Hide::Open(open)),
            // `Authorization:Bearer x`: its value is a scheme's word, and
            // the scheme's value comes next.
            _ if scheme_word(value) => Some(Hide::Value),
            _ => None,
        };
        return (format!("{key}{sep}{HIDDEN}"), next);
    }
    if scheme_word(word) {
        return (word.to_owned(), Some(Hide::Scheme));
    }
    if addressed(word) {
        return (clean_address(word), None);
    }
    if secret_like(word) {
        return (HIDDEN.to_owned(), None);
    }
    // Strings with no key, in a word with none (`["ok","…"]`, `"a","…"]}`):
    // each piece between quotes judged as a value, whichever side of a
    // quote it is on.
    if word.contains('"') {
        return (word.split('"').map(|piece| quoted_value(false, piece)).collect::<Vec<_>>().join("\""), None);
    }
    (word.to_owned(), None)
}

/// What follows a hidden value in its word, cleaned as a word of its own
/// and said only when it goes on with the structure (`}`,
/// `,"user":"dana"}`); anything glued to the value (`"abc"def`) is hidden
/// with it. What it leaves to hide of the next words is kept either way.
fn clean_tail(tail: &str) -> (String, Option<Hide>) {
    if tail.is_empty() {
        return (String::new(), None);
    }
    let (said, next) = clean_word(tail, None);
    (if tail.starts_with([',', '}', ']']) { said } else { String::new() }, next)
}

const HIDDEN: &str = "[hidden]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hide {
    /// The value after a scheme (`Bearer x`).
    Scheme,
    /// A secret key's value, still to come (`token: x`).
    Value,
    /// The rest of a secret's value that opened a quote or a bracket its
    /// word did not close: hidden to the word that closes it.
    Open(Open),
}

/// Where a value that opened quotes and brackets is: how many brackets are
/// open, and the quote it is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Open {
    depth: usize,
    quote: Option<char>,
    escaped: bool,
    /// The last character read was a letter or a digit: an apostrophe
    /// after one is in a word (`don't`), and opens no quote.
    in_word: bool,
}

impl Open {
    /// Read `text` on from here: just past where all that is open closes,
    /// or None when it is still open at its end. Read from nothing open,
    /// `text` is to start with a quote or a bracket.
    fn close(&mut self, text: &str) -> Option<usize> {
        for (i, c) in text.char_indices() {
            match self.quote {
                Some(_) if self.escaped => self.escaped = false,
                Some(_) if c == '\\' => self.escaped = true,
                Some(quote) if c == quote => self.quote = None,
                Some(_) => {}
                None => match c {
                    '"' => self.quote = Some('"'),
                    '\'' if !self.in_word => self.quote = Some('\''),
                    '{' | '[' => self.depth += 1,
                    '}' | ']' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                },
            }
            self.in_word = c.is_alphanumeric();
            if self.depth == 0 && self.quote.is_none() {
                return Some(i + c.len_utf8());
            }
        }
        None
    }
}

/// A value that starts with a quote or a bracket: Ok with where it closes
/// in it (just past), or Err with what is still open at its end. None for
/// one that starts with neither.
fn opened(value: &str) -> Option<Result<usize, Open>> {
    if !value.starts_with(['"', '\'', '{', '[']) {
        return None;
    }
    let mut open = Open::default();
    Some(open.close(value).ok_or(open))
}

/// A short word of lower-case letters (`expired`, `is`): never a secret.
fn plain_word(word: &str) -> bool {
    let core = word.trim_end_matches(|c: char| c.is_ascii_punctuation());
    !core.is_empty() && core.len() <= 12 && core.chars().all(|c| c.is_ascii_lowercase())
}

/// A word that says what is wrong with a secret rather than being one:
/// `token=missing`, `auth: failed`.
fn benign(value: &str) -> bool {
    const SAYS: [&str; 24] = [
        "missing", "failed", "invalid", "expired", "required", "rejected", "denied", "revoked", "absent", "empty", "unset", "none", "null", "nil", "undefined",
        "unknown", "error", "wrong", "incorrect", "bad", "ok", "true", "false", "present",
    ];
    let core = value.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase();
    SAYS.contains(&core.as_str())
}

/// `Bearer`, `Basic` or `Token`, as a word of its own.
fn scheme_word(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    ["bearer", "basic", "token"].iter().any(|scheme| word.eq_ignore_ascii_case(scheme))
}

/// A word that is `key=value` or `key:value` (the value may be empty): the
/// key as written (quotes and brackets before it included), the separator
/// and the value.
fn key_value(word: &str) -> Option<(&str, char, &str)> {
    let at = word.find(['=', ':'])?;
    let key = word[..at].trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end_matches(['"', '\'']);
    if key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return None;
    }
    let sep = word[at..].chars().next()?;
    Some((&word[..at], sep, &word[at + 1..]))
}

/// Whether a key names something secret.
fn secret_key(key: &str) -> bool {
    let key = key.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    const KEYS: [&str; 15] =
        ["token", "secret", "password", "passwd", "pwd", "apikey", "api_key", "api-key", "auth", "authorization", "cookie", "session", "credential", "private", "key"];
    KEYS.iter().any(|name| if *name == "key" || *name == "pwd" { key == *name || key.ends_with(&format!("_{name}")) || key.ends_with(&format!("-{name}")) } else { key.contains(name) })
}

/// A word with quoted keys (`"token":"…"`, compact JSON): each secret key's
/// value hidden (an object or list under one whole), a quoted value that
/// looks like a token hidden, objects and lists under other keys looked
/// into, and a string with no key in them (a list's) cleaned as a value.
/// Said too, what the next words are: a secret key's value still to come
/// ([`Hide::Value`]), or the rest of a secret's value whose quote or bracket
/// this word does not close ([`Hide::Open`]). None for a word with no
/// quoted key.
fn clean_quoted(word: &str) -> Option<(String, Option<Hide>)> {
    if !word.contains("\":") {
        return None;
    }
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    let mut hides = None;
    while let Some(at) = rest.find("\":") {
        // The key, from its opening quote; what is before it has no key.
        let open = rest[..at].rfind('"');
        let key = open.map_or(&rest[..at], |open| &rest[open + 1..at]);
        let start = open.unwrap_or(0);
        out.push_str(&keyless(&rest[..start]));
        out.push_str(&rest[start..at + 2]);
        rest = &rest[at + 2..];
        let secret = secret_key(key);
        if rest.is_empty() {
            hides = secret.then_some(Hide::Value);
            break;
        }
        if let Some(quoted) = rest.strip_prefix('"') {
            // A string value, to its closing quote (an escaped one passed over).
            let mut open = Open { quote: Some('"'), ..Open::default() };
            let closed = open.close(quoted);
            let end = closed.map_or(quoted.len(), |end| end - 1);
            out.push('"');
            // A secret's string that goes on past this word is hidden whole,
            // a status word it starts with too (`"bad two words"`).
            out.push_str(&if secret && closed.is_none() { HIDDEN.to_owned() } else { quoted_value(secret, &quoted[..end]) });
            if closed.is_none() {
                // `{"Authorization":"Bearer abc"}`: the value goes on in
                // the next words.
                hides = secret.then_some(Hide::Open(open));
                rest = "";
                break;
            }
            out.push('"');
            rest = &quoted[end + 1..];
        } else if rest.starts_with(['{', '[']) {
            if secret {
                // An object or a list under a secret key: hidden whole, and
                // the words after it too while it is open.
                let mut open = Open::default();
                out.push_str(HIDDEN);
                match open.close(rest) {
                    Some(end) => rest = &rest[end..],
                    None => {
                        hides = Some(Hide::Open(open));
                        rest = "";
                        break;
                    }
                }
            }
            // Under any other key, its own keys and strings are looked at
            // in turn.
        } else {
            // A bare value, to the next `,`, `}` or `]`.
            let end = rest.find([',', '}', ']']).unwrap_or(rest.len());
            out.push_str(&quoted_value(secret, &rest[..end]));
            rest = &rest[end..];
        }
    }
    out.push_str(&keyless(rest));
    Some((out, hides))
}

/// Text with no key in it (`["…","…"]`, `,"…"]}`): each string in it
/// cleaned as a value under a key that is not secret ([`quoted_value`]).
fn keyless(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('"') {
        out.push_str(&rest[..=at]);
        let quoted = &rest[at + 1..];
        let mut open = Open { quote: Some('"'), ..Open::default() };
        let end = open.close(quoted).map_or(quoted.len(), |end| end - 1);
        out.push_str(&quoted_value(false, &quoted[..end]));
        rest = &quoted[end..];
        if let Some(after) = rest.strip_prefix('"') {
            out.push('"');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// A value under a quoted key, as it is said: a secret key's hidden (unless
/// it says what is wrong); any other's cleaned as a word is.
fn quoted_value(secret: bool, value: &str) -> String {
    if secret {
        return if value.is_empty() || benign(value) { value.to_owned() } else { HIDDEN.to_owned() };
    }
    if addressed(value) {
        clean_address(value)
    } else if secret_like(value) {
        HIDDEN.to_owned()
    } else {
        value.to_owned()
    }
}

/// Whether a word is an address or a path to clean part by part: one with
/// a scheme (`https://…`), a path (`host/path`, `/a/b`), or a query or
/// fragment with values (`host?token=…`, `#access_token=…`).
fn addressed(word: &str) -> bool {
    let after = |mark: char| word.find(mark).is_some_and(|at| word[at..].contains('='));
    word.contains("://") || word.contains('/') || after('?') || after('#')
}

/// An address or a path with what is secret in it hidden: its user (and
/// password), its query's and fragment's values, a query or fragment with
/// no value that looks like a token, and its path parts that look like
/// tokens (`/bot123:…/`, a webhook's last part). With no scheme, a path
/// that starts as a path (`/`, `~/`, `./`, `../`) hides only the parts
/// that look like tokens and hold letters and digits (a long name of a
/// folder is kept); any other word (`host/path`, `a/b`) is hidden whole
/// when a part of its path looks like a token, as it may be one token.
fn clean_address(word: &str) -> String {
    let (scheme, rest) = match word.find("://") {
        Some(at) => word.split_at(at + 3),
        None => ("", word),
    };
    let rooted = scheme.is_empty() && ["/", "~/", "./", "../"].iter().any(|start| rest.starts_with(start));
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let (place, tail) = rest.split_at(end);
    // With no scheme and no path start, a word whose parts are not all
    // names is judged whole: it may be one token with a `/` in it (base64).
    if scheme.is_empty() && !rooted && !place.split('/').all(name_like) && secret_like(place) {
        return HIDDEN.to_owned();
    }
    // The user and password before the host, of an address with a scheme.
    let (user, place) = match place.find('/').map_or(place, |slash| &place[..slash]).rfind('@') {
        Some(at) if !scheme.is_empty() => (format!("{HIDDEN}@"), &place[at + 1..]),
        _ => (String::new(), place),
    };
    let mut hid_part = false;
    let parts: Vec<String> = place
        .split('/')
        .enumerate()
        .map(|(n, part)| {
            // The host, of an address with a scheme, is kept.
            let host = n == 0 && !scheme.is_empty();
            let token = !host && part.split([':', '@', ';', ',']).any(|piece| secret_like(piece) && (!rooted || (piece.chars().any(|c| c.is_ascii_digit()) && piece.chars().any(|c| c.is_ascii_alphabetic()))));
            hid_part |= token;
            if token { HIDDEN.to_owned() } else { part.to_owned() }
        })
        .collect();
    if hid_part && scheme.is_empty() && !rooted {
        return HIDDEN.to_owned();
    }
    let mut cleaned = format!("{scheme}{user}{}", parts.join("/"));
    // Its query, then its fragment: each value hidden.
    let (query, fragment) = match tail.strip_prefix('?') {
        Some(query) => match query.split_once('#') {
            Some((query, fragment)) => (Some(query), Some(fragment)),
            None => (Some(query), None),
        },
        None => (None, tail.strip_prefix('#')),
    };
    let values = |text: &str| -> String {
        text.split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, _)) => format!("{key}={HIDDEN}"),
                None if secret_like(pair) => HIDDEN.to_owned(),
                None => pair.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("&")
    };
    if let Some(query) = query {
        cleaned.push('?');
        cleaned.push_str(&values(query));
    }
    if let Some(fragment) = fragment {
        cleaned.push('#');
        cleaned.push_str(&values(fragment));
    }
    cleaned
}

/// A part of a path that is a name: lower-case letters, digits, `.`, `_`
/// and `-` (an empty one too).
fn name_like(part: &str) -> bool {
    part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

/// A long word of token characters, not a path, a UUID or a lower-case
/// name (`api-eu-west-1.example.com`, `report-2024-01-01.tar.gz`).
fn secret_like(word: &str) -> bool {
    let core = word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '=' | '~' | '.')));
    let core = core.trim_end_matches('.');
    if core.len() < 24 || !core.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | '/' | '~')) {
        return false;
    }
    if ["/", "~/", "./", "../"].iter().any(|start| core.starts_with(start)) || uuid(core) {
        return false;
    }
    let named = core.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.')) && core.contains(['-', '.']) && !core.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    !named
}

/// `8-4-4-4-12` hex digits.
fn uuid(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(part, len)| part.len() == len && part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Whether what a tool said means it wants to be signed in again. Only its
/// first meaningful lines are looked at ([`said_first`]).
pub fn signs_in(said: &str) -> bool {
    let said = said.to_lowercase();
    const SAYS: [&str; 10] = [
        "not logged in",
        "not authenticated",
        "sign in",
        "sign-in",
        "login required",
        "log in again",
        "unauthorized",
        "unauthenticated",
        "token expired",
        "authentication required",
    ];
    if SAYS.iter().any(|says| said.contains(says)) {
        return true;
    }
    // `401` as a number of its own, not inside a longer one.
    said.match_indices("401").any(|(at, _)| {
        let before = said[..at].chars().next_back();
        let after = said[at + 3..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// The first meaningful lines of what a probe wrote, stderr first: at most
/// [`SIGN_IN_LINES`] lines and [`SIGN_IN_BYTES`] bytes, a telemetry notice
/// before them left out ([`said_lines`]). A report of named checks on stdout
/// ([`failing_checks`]: `bsk doctor --json`) says its failing checks first,
/// never the passing ones it opens with.
pub(crate) fn said_first(err: &str, out: &str) -> String {
    said_first_of(err, out, &str::to_owned)
}

/// Why a probe failed, in its own words ([`said_first`]), fit to be shown
/// ([`clean`]) and with nothing `scrub` knows in it: scrubbed as a screen
/// shows it ([`shown_scrubbed`]), and a report's JSON once it is read, before
/// any of it is cut short here; and again as it is said. Where the reading of
/// `err` or `out` was itself cut short, the caller first drops the piece of a
/// secret that may have left at its end.
pub(crate) fn said_scrubbed(err: &str, out: &str, scrub: &dyn Fn(&str) -> String) -> String {
    clean_shown(&said_first_of(&shown_scrubbed(err, scrub), &shown_scrubbed(out, scrub), scrub), scrub)
}

/// [`said_first`], what a report's checks say scrubbed by `scrub`.
fn said_first_of(err: &str, out: &str, scrub: &dyn Fn(&str) -> String) -> String {
    let failing = failing_checks(out, scrub);
    // After failing checks, a notice alone on stderr adds nothing.
    let (lead, lines) = match &failing {
        Some(failing) => (failing.as_str(), past_notice(err)),
        None => ("", said_lines(err, out)),
    };
    let mut kept = String::new();
    for line in lead.lines().chain(lines.iter().map(String::as_str)).take(SIGN_IN_LINES) {
        if kept.len() + line.len() + 1 > SIGN_IN_BYTES {
            let room = SIGN_IN_BYTES.saturating_sub(kept.len());
            let cut = (0..=room.min(line.len())).rev().find(|at| line.is_char_boundary(*at)).unwrap_or(0);
            kept.push_str(&line[..cut]);
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

/// The failing checks of a report a probe printed whole as JSON: an array
/// of checks, or an object's `checks`, each `{"name", "ok", "status",
/// "detail", "hint"}` (`bsk doctor --json`), one failing where `ok` is
/// false or `status` is `fail`. Each said on a line of its own, its name,
/// detail and hint, each as a screen shows it, put through `scrub` and
/// [`clean`]. None where the output is no such report, or none fails.
fn failing_checks(out: &str, scrub: &dyn Fn(&str) -> String) -> Option<String> {
    let report: Value = serde_json::from_str(out.trim()).ok()?;
    let checks = match &report {
        Value::Array(checks) => checks,
        Value::Object(report) => report.get("checks")?.as_array()?,
        _ => return None,
    };
    let text = |check: &serde_json::Map<String, Value>, key: &str| check.get(key).and_then(Value::as_str).map(shown_line).filter(|text| !text.is_empty());
    let failing: Vec<String> = checks
        .iter()
        .filter_map(Value::as_object)
        .filter(|check| check.get("ok") == Some(&Value::Bool(false)) || check.get("status").and_then(Value::as_str) == Some("fail"))
        .filter_map(|check| {
            let name = text(check, "name")?;
            let rest: Vec<String> = ["detail", "hint"].iter().filter_map(|key| text(check, key)).collect();
            // Read again after the JSON is parsed: what an escape hid from
            // the scrub before is hidden here.
            Some(clean_scrubbed(&if rest.is_empty() { name } else { format!("{name}: {}", rest.join("; ")) }, scrub))
        })
        .collect();
    (!failing.is_empty()).then(|| failing.join("\n"))
}

/// The first line worth saying of what a probe wrote: stderr first, past a
/// telemetry notice ([`said_lines`]).
pub(crate) fn first_line(err: &str, out: &str) -> Option<String> {
    said_lines(err, out).into_iter().next()
}

/// The meaningful lines of what a probe wrote, stderr first, as a screen
/// shows them: no escapes, no box borders. The telemetry notice a CLI opens
/// with on its first run (`The Sanity CLI now collects telemetry data …`) is
/// left out, so it never hides why the probe failed; where nothing else was
/// said, it is kept.
fn said_lines(err: &str, out: &str) -> Vec<String> {
    let past = [past_notice(err), past_notice(out)].concat();
    if past.is_empty() { [err, out].map(|text| meaningful(&shown_lines(text))).concat() } else { past }
}

/// The meaningful lines of `text` past the telemetry notice it opens with:
/// none where it is a notice alone.
fn past_notice(text: &str) -> Vec<String> {
    let lines = shown_lines(text);
    meaningful(&lines[notice_lines(&lines)..])
}

/// The lines with words in them, without the borders of a box.
fn meaningful(lines: &[String]) -> Vec<String> {
    lines.iter().map(|line| line.trim_matches(|c| box_drawing(c) || c.is_whitespace())).filter(|line| has_words(line)).map(str::to_owned).collect()
}

fn has_words(line: &str) -> bool {
    line.chars().any(char::is_alphanumeric)
}

/// Each line of `text` that shows something ([`shown_line`]).
fn shown_lines(text: &str) -> Vec<String> {
    text.lines().map(shown_line).filter(|line| !line.is_empty()).collect()
}

/// A line as a screen shows it ([`unescaped`]), trimmed.
fn shown_line(line: &str) -> String {
    unescaped(line).trim().to_owned()
}

/// A line without its terminal escapes. Its bidi controls are dropped and its
/// other control characters made spaces, as [`clean`] does, so no two words
/// are joined.
fn unescaped(line: &str) -> String {
    let line: String = line.chars().filter(|&c| !bidi_control(c)).map(|c| if c.is_control() && !matches!(c, '\u{1b}' | '\u{7}') { ' ' } else { c }).collect();
    pill_proto::integrations_exec::strip_ansi(&line)
}

fn box_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{257F}')
}

/// How many of `lines` ([`shown_line`]), from the first, are a telemetry
/// notice: a box that discloses telemetry, or a line that does, and the lines
/// that go on with it; the rules drawn around them too (`────`, `+---+`). A
/// line or a box that says something failed is never one.
fn notice_lines(lines: &[String]) -> usize {
    let mut at = 0;
    let mut saw_notice = false;
    while let Some(line) = lines.get(at) {
        if !has_words(line) {
            at += 1;
            continue;
        }
        let boxed = box_lines(&lines[at..]);
        let block = &lines[at..at + boxed.max(1)];
        let told = block.iter().any(|line| discloses_telemetry(line)) || (boxed == 0 && saw_notice && goes_on_with_notice(line));
        if !told || block.iter().any(|line| says_failure(line)) {
            break;
        }
        saw_notice = true;
        at += block.len();
    }
    at
}

/// How many of `lines`, from the first, are one drawn box: up to its bottom
/// border, so a box right under it is another.
fn box_lines(lines: &[String]) -> usize {
    let drawn = lines.iter().take_while(|line| line.starts_with(box_drawing)).count();
    lines[..drawn].iter().position(|line| line.starts_with(['╰', '└', '╚', '┗'])).map_or(drawn, |bottom| bottom + 1)
}

/// Whether a line tells of the telemetry a CLI collects, or how to turn it
/// off. Analytics count only as collected usage: a service's own error may
/// name them ("Google Analytics Admin API is disabled. Enable it …").
fn discloses_telemetry(line: &str) -> bool {
    let line = line.to_lowercase();
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| says_words(&line, phrase));
    let collects = has(&["collect", "collects", "collected", "collecting", "collection"]);
    (has(&["telemetry"]) && (collects || says_more(&line) || has(&OPTS) || has(&["telemetry enable", "telemetry disable", "telemetry --disable", "disable telemetry", "turn off telemetry"])))
        || (has(&["analytics", "usage data", "usage statistics"]) && collects && has(&["anonymous", "usage"]))
}

/// Whether a line right after a telemetry notice's is more of it: what the
/// data is for, where to read more, or an address alone.
fn goes_on_with_notice(line: &str) -> bool {
    let line = line.to_lowercase();
    let address = from_words(&line);
    (address.starts_with("https://") && !address.contains(char::is_whitespace))
        || says_more(&line)
        || ["helps us", "help us", "help improve", "prioritize features"].iter().chain(&OPTS).any(|phrase| says_words(&line, phrase))
}

/// How a notice says its telemetry is the reader's choice.
const OPTS: [&str; 4] = ["opt out", "opt-out", "opt in", "opt-in"];

/// Whether a lower-case line opens by pointing to more to read. Later in a
/// line, it may follow an error ("You are not signed in. Learn more: …").
fn says_more(line: &str) -> bool {
    let start = from_words(line);
    let start = ["to ", "you can "].iter().find_map(|lead| start.strip_prefix(lead)).unwrap_or(start);
    ["learn more", "read more"].iter().any(|more| start.starts_with(more))
}

/// Whether a lower-case line has `phrase` as whole words (`collect`, not
/// `collector`), and not within a path (`/opt in …`): one that the word it is
/// in opens before it, never what `phrase` itself opens with. The line is
/// walked once, however often it has `phrase`: a probe may print 128 KiB of it.
fn says_words(line: &str, phrase: &str) -> bool {
    let in_word = |c: char| c.is_alphanumeric() || c == '_';
    // Where the word at `word` opens, past its quotes.
    let opens = |word: usize| line.len() - line[word..].trim_start_matches(['"', '\'', '`', '(']).len();
    // Where the word `phrase` was last found in opens, and up to where the
    // line was looked through for the start of a later one.
    let (mut open, mut seen) = (opens(0), 0);
    line.match_indices(phrase).any(|(at, _)| {
        if let Some((gap, space)) = line[seen..at].char_indices().rfind(|(_, c)| c.is_whitespace()) {
            open = opens(seen + gap + space.len_utf8());
        }
        seen = at;
        let path = open < at && line[open..].starts_with(['/', '~', '.']);
        !path && !line[..at].ends_with(in_word) && !line[at + phrase.len()..].starts_with(in_word)
    })
}

/// A line from its first letter or digit.
fn from_words(line: &str) -> &str {
    line.trim_start_matches(|c: char| !c.is_alphanumeric())
}

/// Whether a line says something failed. `errors` alone does not: a notice
/// tells of the "usage and errors" it collects. Its words only keep a line
/// from being left out as a notice, so they are more than the hub reads as a
/// sign-in that ended (`AUTH_ENDED`): `revoked` and `not authorized` are none
/// of the hub's.
fn says_failure(line: &str) -> bool {
    let line = line.to_lowercase();
    const SAYS: [&str; 24] = [
        "error:",
        "error[",
        "exception",
        "fail",
        "denied",
        "invalid",
        "expired",
        "forbidden",
        "refused",
        "revoked",
        "timed out",
        "could not",
        "unable to",
        "not found",
        "not allowed",
        "not authorized",
        "not signed in",
        "signed out",
        "no credentials",
        "not running",
        "unreachable",
        "unavailable",
        "missing",
        "403",
    ];
    signs_in(&line)
        || says_words(&line, "error")
        || ["fatal", "panic", "cannot ", "can't "].iter().any(|word| from_words(&line).starts_with(word))
        || SAYS.iter().any(|word| line.contains(word))
}

/// Read up to [`OUTPUT_MOST`] bytes, and the rest to nowhere, so the
/// process is never stuck writing.
pub(crate) async fn drain<R: AsyncRead + Unpin>(mut from: R, most: usize) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match from.read(&mut buf).await {
            Ok(0) | Err(_) => return kept,
            Ok(n) => {
                let room = most.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
}

/// End a process group: what a probe started, all of it.
#[cfg(unix)]
pub(crate) fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid.and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 0) {
        // SAFETY: killpg takes a group id and a signal and touches no memory.
        unsafe {
            libc::killpg(pid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn kill_group(_pid: Option<u32>) {}

/// Run a health probe: its own program, its arguments, no shell, no input.
async fn probe(walls: &DataWalls, path: &Path, args: &[String], wait: Duration, what: &str) -> (ConnectionCheckOutcome, Option<String>) {
    let mut command = match walls.probe(path, args) {
        Ok(command) => command,
        Err(why) => return broken(why),
    };
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match crate::process::with_spawn_lock(|| command.spawn()) {
        Ok(child) => child,
        Err(err) => return broken(format!("{what} could not start: {err}")),
    };
    let pid = child.id();
    // Whatever way this ends, nothing the probe started is left running.
    let mut ends = Ends::new(pid);
    let out = AbortOnDrop::new(tokio::spawn(drain(child.stdout.take().expect("piped"), OUTPUT_MOST)));
    let err = AbortOnDrop::new(tokio::spawn(drain(child.stderr.take().expect("piped"), OUTPUT_MOST)));
    let status = match tokio::time::timeout(wait, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(why)) => return failing(format!("{what} could not be waited for: {why}")),
        Err(_) => {
            // Its group, then its leader, waited on a bounded time: a probe
            // stuck in the kernel (a mount that hangs) holds up no check
            // past [`REAP`]. What reads its pipes goes as this returns.
            ends.fire();
            kill_within(&mut child, REAP).await;
            return failing(format!("{what} timed out after {}s", wait.as_secs()));
        }
    };
    // Ended: what it left behind in its group goes too, so its pipes close.
    ends.fire();
    let read = |task: AbortOnDrop<Vec<u8>>| async move { task.finish(DRAIN_GRACE).await.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default() };
    let (out, err) = (read(out).await, read(err).await);
    if status.success() {
        return (ConnectionCheckOutcome::Ok, None);
    }
    let code = status.code().map(|code| format!("exited with {code}")).unwrap_or_else(|| "was stopped by a signal".to_owned());
    let line = first_line(&err, &out);
    let reason = match &line {
        Some(line) => format!("{what} {code}: {line}"),
        None => format!("{what} {code}"),
    };
    let outcome = if signs_in(&said_first(&err, &out)) { ConnectionCheckOutcome::SignIn } else { ConnectionCheckOutcome::Failing };
    (outcome, Some(reason))
}

/// Ends a process group when dropped, or at once with [`Ends::fire`].
///
/// Holds the pid of a group's leader: one spawned with `process_group(0)`
/// (its pid is its group's id), or none. The group is killed once at most:
/// after [`Ends::fire`] the drop does nothing, so a group whose leader has
/// been reaped and whose members were killed is never signalled again (its
/// id may by then be another group's). Nor is it signalled the first time
/// where that id is another process's by then ([`os::now_anothers`]): a
/// leader reaped a while before the guard fires.
pub(crate) struct Ends {
    leader: Option<u32>,
    /// When the leader started ([`os::start_time`]).
    start: Option<u64>,
}

impl Ends {
    /// Guards the group `pid` leads (spawned with `process_group(0)`).
    /// Made before the leader is waited for, while its id is still its own.
    /// Bound, never dropped at once: unbound, it kills the group there.
    #[must_use = "dropped at once, it kills the group there"]
    pub(crate) fn new(pid: Option<u32>) -> Self {
        Self { leader: pid, start: pid.and_then(os::start_time) }
    }

    /// Kills the group now, where its id is not another's, and disarms the
    /// guard.
    pub(crate) fn fire(&mut self) {
        kill_group(self.leader.take().filter(|leader| !os::now_anothers(*leader, self.start)));
    }

    /// The leader it guards (its group's id), while armed.
    pub(crate) fn pid(&self) -> Option<u32> {
        self.leader
    }

    /// Disarms the guard without killing: the group is left running (a
    /// service started to stay).
    pub(crate) fn let_go(&mut self) {
        self.leader = None;
    }
}

impl Drop for Ends {
    fn drop(&mut self) {
        self.fire();
    }
}

/// What an MCP server answered.
#[derive(Debug)]
enum Mcp {
    /// It answered `initialize`; the tools it lists, when asked.
    Ready { tools: Option<Vec<String>> },
    SignIn(String),
    Failed(String),
}

pub(crate) fn initialize(id: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "pill-node", "version": crate::update::version() },
        },
    })
}

pub(crate) fn initialized() -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
}

pub(crate) fn tools_list(id: u64, cursor: Option<&str>) -> Value {
    match cursor {
        Some(cursor) => json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": { "cursor": cursor } }),
        None => json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list" }),
    }
}

/// The result of a JSON-RPC answer, or what its error said.
pub(crate) fn result_of(answer: &Value, asked: &str) -> Result<Value, String> {
    if let Some(error) = answer.get("error") {
        let message = error.get("message").and_then(Value::as_str).unwrap_or("an error");
        return Err(format!("answered {asked} with an error: {}", message.trim()));
    }
    answer.get("result").cloned().ok_or_else(|| format!("answered {asked} with no result"))
}

/// The tools a `tools/list` result names, and the cursor of its next page.
fn tools_of(result: &Value) -> (Vec<String>, Option<String>) {
    let names = result.get("tools").and_then(Value::as_array).map(|tools| tools.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str)).map(str::to_owned).collect()).unwrap_or_default();
    let next = result.get("nextCursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty()).map(str::to_owned);
    (names, next)
}

/// An MCP server started as a command: `initialize` over its stdin and
/// stdout, then `tools/list` when a tool is to be found. It is ended after.
async fn mcp_stdio(walls: &DataWalls, path: &Path, args: &[String], env: &BTreeMap<String, String>, health_tool: Option<&str>, most: usize) -> Mcp {
    let mut command = match walls.probe(path, args) {
        Ok(command) => command,
        Err(why) => return Mcp::Failed(why),
    };
    command.envs(env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match crate::process::with_spawn_lock(|| command.spawn()) {
        Ok(child) => child,
        Err(err) => return Mcp::Failed(format!("could not start: {err}")),
    };
    let pid = child.id();
    let _ends = Ends::new(pid);
    let errors = tokio::spawn(drain(child.stderr.take().expect("piped"), OUTPUT_MOST));
    let mut input = child.stdin.take().expect("piped");
    let mut output = BufReader::new(child.stdout.take().expect("piped")).take(most as u64);
    let said = async {
        send_line(&mut input, &initialize(1)).await?;
        let answer = answer_line(&mut output, 1).await?;
        result_of(&answer, "initialize")?;
        let Some(_) = health_tool else { return Ok(None) };
        send_line(&mut input, &initialized()).await?;
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for page in 0..TOOL_PAGES as u64 {
            let id = 2 + page;
            send_line(&mut input, &tools_list(id, cursor.as_deref())).await?;
            let answer = answer_line(&mut output, id).await?;
            let (names, next) = tools_of(&result_of(&answer, "tools/list")?);
            tools.extend(names);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok::<_, String>(Some(tools))
    }
    .await;
    drop(input);
    let _ = child.start_kill();
    match said {
        Ok(tools) => Mcp::Ready { tools },
        Err(why) => {
            let stderr = match tokio::time::timeout(DRAIN_GRACE, errors).await {
                Ok(Ok(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
                _ => String::new(),
            };
            match first_line(&stderr, "") {
                Some(line) => Mcp::Failed(format!("{why} ({line})")),
                None => Mcp::Failed(why),
            }
        }
    }
}

pub(crate) async fn send_line<W: tokio::io::AsyncWrite + Unpin>(to: &mut W, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    to.write_all(line.as_bytes()).await.map_err(|_| "closed its input before answering".to_owned())?;
    to.flush().await.map_err(|_| "closed its input before answering".to_owned())
}

/// Lines from the server until the answer under `id`; others (its
/// notifications, its requests, lines that are no JSON) are passed over.
pub(crate) async fn answer_line<R: tokio::io::AsyncBufRead + Unpin>(from: &mut R, id: u64) -> Result<Value, String> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = from.read_line(&mut line).await.map_err(|err| format!("could not be read: {err}"))?;
        if read == 0 {
            return Err("exited before answering".into());
        }
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if message.get("id").and_then(Value::as_u64) == Some(id) && (message.get("result").is_some() || message.get("error").is_some()) {
            return Ok(message);
        }
    }
}

/// An MCP server at an address: `initialize` posted, then `tools/list`
/// when a tool is to be found. 401 or 403 means it wants signing in.
async fn mcp_http(url: reqwest::Url, health_tool: Option<&str>, most: usize) -> Mcp {
    let client = match reqwest::Client::builder()
        .no_proxy()
        .user_agent(concat!("pill-node/", env!("PILL_STAMPED_VERSION"), " connection-check"))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let same = attempt.previous().first().is_some_and(|first| first.origin() == attempt.url().origin());
            if attempt.previous().len() > 5 || !same { attempt.stop() } else { attempt.follow() }
        }))
        .build()
    {
        Ok(client) => client,
        Err(err) => return Mcp::Failed(format!("could not be reached: {}", err.without_url())),
    };
    let mut session: Option<String> = None;
    let mut version: Option<String> = None;
    let said = async {
        let answer = post(&client, &url, &initialize(1), 1, &mut session, version.as_deref(), most).await?;
        let result = result_of(&answer, "initialize").map_err(Said::Failed)?;
        version = result.get("protocolVersion").and_then(Value::as_str).map(str::to_owned);
        let Some(_) = health_tool else { return Ok(None) };
        post_notice(&client, &url, &initialized(), session.as_deref(), version.as_deref()).await?;
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for page in 0..TOOL_PAGES as u64 {
            let id = 2 + page;
            let answer = post(&client, &url, &tools_list(id, cursor.as_deref()), id, &mut session, version.as_deref(), most).await?;
            let (names, next) = tools_of(&result_of(&answer, "tools/list").map_err(Said::Failed)?);
            tools.extend(names);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok::<_, Said>(Some(tools))
    }
    .await;
    if let Some(session) = session {
        // Best effort, on its own: the session is let go.
        let mut goodbye = client.delete(url).header(SESSION_HEADER, session).timeout(Duration::from_secs(2));
        if let Some(version) = version {
            goodbye = goodbye.header(VERSION_HEADER, version);
        }
        tokio::spawn(async move {
            let _ = goodbye.send().await;
        });
    }
    match said {
        Ok(tools) => Mcp::Ready { tools },
        Err(Said::SignIn(why)) => Mcp::SignIn(why),
        Err(Said::Failed(why)) => Mcp::Failed(why),
    }
}

enum Said {
    SignIn(String),
    Failed(String),
}

fn request(client: &reqwest::Client, url: &reqwest::Url, message: &Value, session: Option<&str>, version: Option<&str>) -> reqwest::RequestBuilder {
    let mut request = client
        .post(url.clone())
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::ACCEPT, "application/json, text/event-stream")
        .body(message.to_string());
    if let Some(session) = session {
        request = request.header(SESSION_HEADER, session);
    }
    if let Some(version) = version {
        request = request.header(VERSION_HEADER, version);
    }
    request
}

fn status_said(status: reqwest::StatusCode) -> Result<(), Said> {
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(Said::SignIn(format!("HTTP {}", status.as_u16())));
    }
    if !status.is_success() {
        return Err(Said::Failed(format!("answered HTTP {}", status.as_u16())));
    }
    Ok(())
}

async fn post_notice(client: &reqwest::Client, url: &reqwest::Url, message: &Value, session: Option<&str>, version: Option<&str>) -> Result<(), Said> {
    let response = request(client, url, message, session, version).send().await.map_err(|err| Said::Failed(format!("could not be reached: {}", err.without_url())))?;
    status_said(response.status())
}

/// Post one request and read its answer, as JSON or as an event stream.
/// At most `most` bytes of it are read, stream or not.
async fn post(client: &reqwest::Client, url: &reqwest::Url, message: &Value, id: u64, session: &mut Option<String>, version: Option<&str>, most: usize) -> Result<Value, Said> {
    let mut response = request(client, url, message, session.as_deref(), version)
        .send()
        .await
        .map_err(|err| Said::Failed(format!("could not be reached: {}", err.without_url())))?;
    status_said(response.status())?;
    if let Some(named) = response.headers().get(SESSION_HEADER).and_then(|value| value.to_str().ok()) {
        *session = Some(named.to_owned());
    }
    let stream = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.to_ascii_lowercase().starts_with("text/event-stream"));
    let ours = |message: &Value| message.get("id").and_then(Value::as_u64) == Some(id) && (message.get("result").is_some() || message.get("error").is_some());
    let mut events = crate::mcp_http::Sse::default();
    let mut body = Vec::new();
    let mut read = 0usize;
    loop {
        let chunk = response.chunk().await.map_err(|err| Said::Failed(format!("broke off its answer: {}", err.without_url())))?;
        let Some(chunk) = chunk else { break };
        read += chunk.len();
        if read > most {
            return Err(Said::Failed("answered with too much".into()));
        }
        if stream {
            for data in events.feed(&chunk).map_err(Said::Failed)? {
                if let Ok(message) = serde_json::from_str::<Value>(&data)
                    && let Some(found) = find_answer(&message, &ours)
                {
                    return Ok(found);
                }
            }
        } else {
            body.extend_from_slice(&chunk);
        }
    }
    if stream {
        if let Some(data) = events.finish()
            && let Some(found) = serde_json::from_str::<Value>(&data).ok().and_then(|message| find_answer(&message, &ours))
        {
            return Ok(found);
        }
        return Err(Said::Failed("ended its stream without answering".into()));
    }
    let message: Value = serde_json::from_slice(&body).map_err(|_| Said::Failed("answered with something that is not JSON-RPC".into()))?;
    find_answer(&message, &ours).ok_or_else(|| Said::Failed("answered, but not the request it was asked".into()))
}

/// The answer in a message, or in a batch of them.
fn find_answer(message: &Value, ours: &impl Fn(&Value) -> bool) -> Option<Value> {
    match message {
        Value::Array(batch) => batch.iter().find(|one| ours(one)).cloned(),
        one if ours(one) => Some(one.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::ids::ConnectionId;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    /// Fired, the guard kills its group once and is disarmed: its drop never
    /// signals the group again (whose id may by then be another's).
    /// Let go, it kills nothing.
    #[cfg(unix)]
    #[test]
    fn a_fired_group_guard_kills_its_group_once() {
        use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let mut ends = Ends::new(Some(child.id()));
        ends.fire();
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert_eq!(ends.pid(), None, "disarmed: dropped, it kills nothing");
        drop(ends);
        // Dropped unfired, it kills its group.
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        drop(Ends::new(Some(child.id())));
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
        // Let go, it kills nothing: the group runs on.
        let mut child = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        let mut ends = Ends::new(Some(child.id()));
        ends.let_go();
        drop(ends);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(child.try_wait().unwrap(), None, "a group let go runs on");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// A group is not killed where its leader's id is by then that of a
    /// process started at another time: that one is not ours. With its
    /// leader only reaped, what it left in the group is still killed.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_group_guard_spares_a_number_given_out_again() {
        use std::io::BufRead as _;
        use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};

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
        // Fired, then dropped unfired: neither touches another's.
        for fired in [true, false] {
            let mut ends = Ends::new(Some(pid));
            assert!(ends.start.is_some());
            ends.start = ends.start.map(|at| at + 1);
            if fired {
                ends.fire();
                assert_eq!(ends.pid(), None, "disarmed all the same");
            }
            drop(ends);
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(child.0.try_wait().unwrap(), None, "another's, fired: {fired}");
        }
        Ends::new(Some(pid)).fire();
        assert_eq!(child.0.wait().unwrap().signal(), Some(libc::SIGKILL), "its own");

        // The helper holds the pipe open: its end is the pipe's.
        let mut sh = Held(std::process::Command::new("sh").arg("-c").arg("sleep 60 & echo up; read -r _").process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
        let mut ends = Ends::new(Some(sh.0.id()));
        let mut out = std::io::BufReader::new(sh.0.stdout.take().unwrap());
        let mut said = String::new();
        out.read_line(&mut said).unwrap();
        drop(sh.0.stdin.take());
        sh.0.wait().unwrap();
        assert_eq!(os::start_time(sh.0.id()), None, "reaped");
        let before = std::time::Instant::now();
        ends.fire();
        said.clear();
        assert_eq!(out.read_line(&mut said).unwrap(), 0);
        assert!(before.elapsed() < Duration::from_secs(30), "what it left");
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!("pill-conn-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        #[cfg(unix)]
        fn script(&self, name: &str, body: &str) -> PathBuf {
            let path = self.0.join(name);
            crate::test_files::write_executable(&path, format!("#!/bin/sh\n{body}\n"));
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn checker(scratch: &Scratch, servers: Vec<Server>) -> Checker {
        Checker {
            path: scratch.0.as_os_str().to_owned(),
            home: scratch.0.clone(),
            servers,
            cli_wait: Duration::from_secs(5),
            mcp_wait: Duration::from_secs(5),
            mcp_most: MCP_MOST,
            walls: DataWalls::default(),
        }
    }

    fn order(backend: ConnectionBackend, projects: Option<Vec<ProjectId>>) -> ConnectionCheckOrder {
        ConnectionCheckOrder { id: "c".into(), connection: ConnectionId::parse("con_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), version: 1, backend, projects }
    }

    #[cfg(unix)]
    fn cli(program: &str, health: &[&str]) -> ConnectionBackend {
        ConnectionBackend::Cli { program: program.into(), health_cmd: health.iter().map(|arg| (*arg).to_owned()).collect(), skill: None }
    }

    fn mcp(server: &str, tool: Option<&str>) -> ConnectionBackend {
        ConnectionBackend::Mcp { server: server.into(), health_tool: tool.map(str::to_owned) }
    }

    async fn checked(checker: &Checker, backend: ConnectionBackend, _: &str) -> ConnectionCheckFrame {
        checker.check(&order(backend, None)).await
    }

    #[cfg(unix)]
    async fn checked_for(checker: &Checker, backend: ConnectionBackend, projects: &[&ProjectId]) -> ConnectionCheckFrame {
        checker.check(&order(backend, Some(projects.iter().map(|p| (*p).clone()).collect()))).await
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cli_on_the_path_with_no_probe_is_ok_and_one_missing_is_broken() {
        let scratch = Scratch::new("cli-found");
        scratch.script("sample-tool", "exit 0");
        let checker = checker(&scratch, Vec::new());
        let found = checked(&checker, cli("sample-tool", &[]), "").await;
        assert_eq!((found.id.as_str(), found.outcome, found.reason), ("c", ConnectionCheckOutcome::Ok, None));
        let missing = checked(&checker, cli("absent-tool", &[]), "").await;
        assert_eq!(missing.outcome, ConnectionCheckOutcome::Broken);
        assert_eq!(missing.reason.as_deref(), Some("absent-tool is not installed on this machine"));
        // A file that is not runnable is not the program.
        std::fs::write(scratch.0.join("plain-file"), "x").unwrap();
        assert_eq!(checked(&checker, cli("plain-file", &[]), "").await.outcome, ConnectionCheckOutcome::Broken);
        // By its absolute path, and from the home folder.
        let absolute = scratch.0.join("sample-tool");
        assert_eq!(checked(&checker, cli(absolute.to_str().unwrap(), &[]), "").await.outcome, ConnectionCheckOutcome::Ok);
        assert_eq!(checked(&checker, cli("~/sample-tool", &[]), "").await.outcome, ConnectionCheckOutcome::Ok);
        // A relative path is never looked up.
        assert_eq!(checked(&checker, cli("./sample-tool", &[]), "").await.outcome, ConnectionCheckOutcome::Broken);
        // A relative folder on PATH is passed over.
        let relative = Checker { path: OsString::from("."), ..checker.clone() };
        assert_eq!(checked(&relative, cli("sample-tool", &[]), "").await.outcome, ConnectionCheckOutcome::Broken);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cli_probe_passes_fails_or_asks_to_sign_in_by_what_it_says() {
        let scratch = Scratch::new("cli-probe");
        scratch.script(
            "sample-tool",
            r#"case "$1" in
  ok) echo fine; exit 0 ;;
  broken) echo "  " >&2; echo "the service is down for maintenance" >&2; exit 3 ;;
  auth) echo "Error: not logged in. Run sample-tool login" >&2; exit 1 ;;
  coded) echo "request failed: HTTP 401" ; exit 1 ;;
  number) echo "request 14012 failed" >&2; exit 1 ;;
  secret) echo "bad token abcdEFGH1234ijklMNOP5678qrst" >&2; exit 2 ;;
  args) [ "$2" = "a b" ] && [ "$3" = '$HOME' ] && exit 0; exit 9 ;;
  slow) sleep 30 ;;
esac
exit 7"#,
        );
        let checker = Checker { cli_wait: Duration::from_millis(700), ..checker(&scratch, Vec::new()) };
        assert_eq!(checked(&checker, cli("sample-tool", &["sample-tool", "ok"]), "").await.outcome, ConnectionCheckOutcome::Ok);
        let failing = checked(&checker, cli("sample-tool", &["sample-tool", "broken"]), "").await;
        assert_eq!(failing.outcome, ConnectionCheckOutcome::Failing);
        assert_eq!(failing.reason.as_deref(), Some("sample-tool's health probe exited with 3: the service is down for maintenance"));
        let auth = checked(&checker, cli("sample-tool", &["sample-tool", "auth"]), "").await;
        assert_eq!(auth.outcome, ConnectionCheckOutcome::SignIn);
        assert!(auth.reason.unwrap().contains("not logged in"));
        assert_eq!(checked(&checker, cli("sample-tool", &["sample-tool", "coded"]), "").await.outcome, ConnectionCheckOutcome::SignIn);
        assert_eq!(checked(&checker, cli("sample-tool", &["sample-tool", "number"]), "").await.outcome, ConnectionCheckOutcome::Failing);
        let secret = checked(&checker, cli("sample-tool", &["sample-tool", "secret"]), "").await;
        assert!(!secret.reason.as_deref().unwrap().contains("abcdEFGH1234"), "{secret:?}");
        // Arguments are passed as they are, never through a shell.
        assert_eq!(checked(&checker, cli("sample-tool", &["sample-tool", "args", "a b", "$HOME"]), "").await.outcome, ConnectionCheckOutcome::Ok);
        let started = std::time::Instant::now();
        let slow = checked(&checker, cli("sample-tool", &["sample-tool", "slow"]), "").await;
        assert_eq!(slow.outcome, ConnectionCheckOutcome::Failing);
        assert!(slow.reason.unwrap().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
        // A probe that runs something else is refused before anything runs.
        let other = checked(&checker, cli("sample-tool", &["sh", "-c", "exit 0"]), "").await;
        assert_eq!(other.outcome, ConnectionCheckOutcome::Broken);
        assert_eq!(other.reason.as_deref(), Some("health probe must run the declared program directly"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_reader_is_never_run_here() {
        let scratch = Scratch::new("reader");
        let ran = scratch.0.join("ran");
        let reader = scratch.script("reader-good", &format!("touch {}; exit 0", ran.display()));
        let checker = checker(&scratch, Vec::new());
        for blob in [reader.to_str().unwrap(), "blob:reader-1"] {
            let frame = checked(&checker, ConnectionBackend::Reader, blob).await;
            assert_eq!(frame.outcome, ConnectionCheckOutcome::Broken);
            assert_eq!(frame.reason.as_deref(), Some("reader checks are not supported yet"));
        }
        assert!(!ran.exists(), "nothing is run for a reader");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_probe_leaves_nothing_running_and_a_flood_of_output_is_read_bounded() {
        let scratch = Scratch::new("cli-group");
        let left = scratch.0.join("left.pid");
        scratch.script("sample-tool", &format!(
            r#"case "$1" in
  leave) sleep 60 & echo $! > {left}; exit 0 ;;
  flood) yes 'flooding output line' | head -c 300000; echo "the real trouble" >&2; exit 2 ;;
esac"#,
            left = left.display()
        ));
        let checker = checker(&scratch, Vec::new());
        assert_eq!(checked(&checker, cli("sample-tool", &["sample-tool", "leave"]), "").await.outcome, ConnectionCheckOutcome::Ok);
        let pid: i32 = std::fs::read_to_string(&left).unwrap().trim().parse().unwrap();
        assert!(crate::test_files::ends(pid), "the probe's own child {pid} is ended with it");
        let started = std::time::Instant::now();
        let flood = checked(&checker, cli("sample-tool", &["sample-tool", "flood"]), "").await;
        assert_eq!(flood.outcome, ConnectionCheckOutcome::Failing);
        assert!(flood.reason.as_deref().unwrap().ends_with("the real trouble"), "{flood:?}");
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn the_path_is_given_the_usual_bin_folders_after_its_own() {
        let home = PathBuf::from("/home/someone");
        let path = path_with_more(std::env::join_paths(["/usr/bin", "/usr/local/bin"]).unwrap(), &home);
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(
            dirs,
            ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/home/someone/.local/bin", "/home/someone/.cargo/bin"].map(PathBuf::from).to_vec()
        );
    }

    #[cfg(unix)]
    const FAKE_MCP: &str = r#"while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'; echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"1"}}}' ;;
    *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"search","inputSchema":{"type":"object"}}]}}' ;;
    *'"tools/call"'*) echo called > "$CALLED_AT" ;;
  esac
done"#;

    #[cfg(unix)]
    fn stdio(name: &str, command: &str, on: bool, env: &[(&str, &str)]) -> Server {
        Server {
            name: name.into(),
            on,
            target: parse_target(command),
            env: env.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
            projects: Vec::new(),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_mcp_server_over_stdio_answers_and_lists_its_tool() {
        let scratch = Scratch::new("mcp-stdio");
        scratch.script("fake-mcp", FAKE_MCP);
        scratch.script("mute-mcp", "exec sleep 30");
        scratch.script("gone-mcp", "echo 'cannot open config' >&2; exit 1");
        let called = scratch.0.join("called");
        let servers = vec![
            stdio("docs", "fake-mcp --flag", true, &[("CALLED_AT", called.to_str().unwrap())]),
            stdio("off", "fake-mcp", false, &[]),
            stdio("mute", "mute-mcp", true, &[]),
            stdio("gone", "gone-mcp", true, &[]),
            stdio("absent", "absent-mcp", true, &[]),
        ];
        let checker = Checker { mcp_wait: Duration::from_millis(800), ..checker(&scratch, servers) };
        assert_eq!(checked(&checker, mcp("docs", None), "").await.outcome, ConnectionCheckOutcome::Ok);
        assert_eq!(checked(&checker, mcp("docs", Some("search")), "").await.outcome, ConnectionCheckOutcome::Ok);
        assert_eq!(checked(&checker, mcp("DOCS", None), "").await.outcome, ConnectionCheckOutcome::Broken, "names match exactly");
        let lacking = checked(&checker, mcp("docs", Some("write")), "").await;
        assert_eq!(lacking.outcome, ConnectionCheckOutcome::Broken);
        assert_eq!(lacking.reason.as_deref(), Some("MCP server 'docs' does not expose tool 'write'"));
        assert!(!called.exists(), "no tool is ever called");
        for name in ["off", "unknown"] {
            let missing = checked(&checker, mcp(name, None), "").await;
            assert_eq!(missing.outcome, ConnectionCheckOutcome::Broken);
            assert_eq!(missing.reason, Some(format!("MCP server '{name}' is not configured or enabled on this machine")));
        }
        let absent = checked(&checker, mcp("absent", None), "").await;
        assert_eq!(absent.outcome, ConnectionCheckOutcome::Broken);
        let mute = checked(&checker, mcp("mute", None), "").await;
        assert_eq!(mute.outcome, ConnectionCheckOutcome::Failing);
        assert!(mute.reason.unwrap().contains("did not answer"));
        let gone = checked(&checker, mcp("gone", None), "").await;
        assert_eq!(gone.outcome, ConnectionCheckOutcome::Failing);
        assert!(gone.reason.unwrap().contains("cannot open config"));
    }

    /// A small HTTP server: each request is answered by `answer` with a
    /// status, a content type and a body, and its connection closed.
    async fn http(answer: fn(&Value) -> (u16, &'static str, String)) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut read = Vec::new();
                    let mut buf = [0u8; 4096];
                    let body = loop {
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        read.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&read).into_owned();
                        let Some(end) = text.find("\r\n\r\n") else { continue };
                        let length = text[..end]
                            .lines()
                            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if read.len() >= end + 4 + length {
                            break String::from_utf8_lossy(&read[end + 4..end + 4 + length]).into_owned();
                        }
                    };
                    let message: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                    log.lock().unwrap().push(message.clone());
                    let (status, kind, body) = answer(&message);
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\nmcp-session-id: s-1\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (url, seen)
    }

    fn address(name: &str, url: &str) -> Server {
        Server { name: name.into(), on: true, target: parse_target(url), env: BTreeMap::new(), projects: Vec::new() }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_project_s_mcp_server_is_checked_only_for_that_project() {
        let scratch = Scratch::new("mcp-projects");
        scratch.script("fake-mcp", FAKE_MCP);
        let a = ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FA1").unwrap();
        let b = ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FA2").unwrap();
        let only_a = Server { projects: vec![a.clone()], ..stdio("a-docs", "fake-mcp", true, &[]) };
        let shared = stdio("shared", "fake-mcp", true, &[]);
        let checker = checker(&scratch, vec![only_a, shared]);
        assert_eq!(checked_for(&checker, mcp("a-docs", None), &[&a]).await.outcome, ConnectionCheckOutcome::Ok);
        for projects in [vec![&b], vec![&a, &b], vec![]] {
            let other = checked_for(&checker, mcp("a-docs", None), &projects).await;
            assert_eq!(other.outcome, ConnectionCheckOutcome::Broken, "{projects:?}");
            assert_eq!(other.reason.as_deref(), Some("MCP server 'a-docs' is not configured or enabled on this machine"));
        }
        // Serving more than named projects: only every thread's servers.
        assert_eq!(checked(&checker, mcp("a-docs", None), "").await.outcome, ConnectionCheckOutcome::Broken);
        for projects in [vec![&a], vec![&b]] {
            assert_eq!(checked_for(&checker, mcp("shared", None), &projects).await.outcome, ConnectionCheckOutcome::Ok);
        }
        assert_eq!(checked(&checker, mcp("shared", None), "").await.outcome, ConnectionCheckOutcome::Ok);
    }

    #[tokio::test]
    async fn an_mcp_server_at_an_address_answers_or_asks_to_sign_in() {
        let scratch = Scratch::new("mcp-http");
        let (good, seen) = http(|message| match message.get("method").and_then(Value::as_str) {
            Some("initialize") => (200, "application/json", json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": "2025-06-18", "capabilities": {} } }).to_string()),
            Some("notifications/initialized") => (202, "application/json", String::new()),
            // The list, as an event stream, in two pages.
            Some("tools/list") if message["params"]["cursor"].is_null() => (
                200,
                "text/event-stream",
                format!("event: message\ndata: {}\n\n", json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "tools": [{ "name": "first" }], "nextCursor": "p2" } })),
            ),
            Some("tools/list") => (200, "text/event-stream", format!("data: {}\n\n", json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "tools": [{ "name": "search" }] } }))),
            _ => (400, "application/json", String::new()),
        })
        .await;
        let (locked, _) = http(|_| (401, "application/json", "{}".into())).await;
        let (refusing, _) = http(|_| (500, "text/plain", "no".into())).await;
        // A stream that never answers, larger than what is read.
        let (endless, _) = http(|_| (200, "text/event-stream", ": keeping the line open\n".repeat(20_000))).await;
        let servers = vec![
            address("remote", &good),
            address("locked", &locked),
            address("refusing", &refusing),
            address("nothing", "http://127.0.0.1:9/mcp"),
            address("endless", &endless),
        ];
        let checker = Checker { mcp_most: 64 << 10, ..checker(&scratch, servers) };
        let endless = checked(&checker, mcp("endless", None), "").await;
        assert_eq!((endless.outcome, endless.reason.as_deref()), (ConnectionCheckOutcome::Failing, Some("MCP server 'endless' answered with too much")));
        assert_eq!(checked(&checker, mcp("remote", None), "").await.outcome, ConnectionCheckOutcome::Ok);
        assert_eq!(checked(&checker, mcp("remote", Some("search")), "").await.outcome, ConnectionCheckOutcome::Ok);
        assert_eq!(checked(&checker, mcp("remote", Some("absent")), "").await.outcome, ConnectionCheckOutcome::Broken);
        let methods: Vec<String> = seen.lock().unwrap().iter().filter_map(|m| m.get("method").and_then(Value::as_str).map(str::to_owned)).collect();
        assert!(methods.iter().all(|method| method != "tools/call"), "{methods:?}");
        let signs = checked(&checker, mcp("locked", None), "").await;
        assert_eq!(signs.outcome, ConnectionCheckOutcome::SignIn);
        assert_eq!(signs.reason.as_deref(), Some("MCP server 'locked' asks to be signed in: HTTP 401"));
        let refused = checked(&checker, mcp("refusing", None), "").await;
        assert_eq!((refused.outcome, refused.reason.as_deref()), (ConnectionCheckOutcome::Failing, Some("MCP server 'refusing' answered HTTP 500")));
        assert_eq!(checked(&checker, mcp("nothing", None), "").await.outcome, ConnectionCheckOutcome::Failing);
    }

    #[test]
    fn secrets_in_addresses_quoted_keys_and_short_values_are_hidden() {
        let cases = [
            // Path parts of an address that look like tokens: a bot's, a webhook's.
            (
                "POST https://api.chat.example/bot123456:ABCdefGHIjklMNOpqrSTUvwxYZ012/sendMessage failed",
                "POST https://api.chat.example/[hidden]/sendMessage failed",
            ),
            ("hook https://hooks.example.com/services/T0000/B0000/AbCdEfGhIjKlMnOpQrStUvWx12 gone", "hook https://hooks.example.com/services/T0000/B0000/[hidden] gone"),
            // A fragment's values, and one that looks like a token.
            ("back at https://app.example.com/cb#access_token=abcdEFGH1234ijklMNOP5678&state=x", "back at https://app.example.com/cb#access_token=[hidden]&state=[hidden]"),
            ("at https://app.example.com/cb#AbCdEfGhIjKlMnOpQrStUvWx12", "at https://app.example.com/cb#[hidden]"),
            ("got #access_token=abcdEFGH1234ijklMNOP5678", "got #access_token=[hidden]"),
            // A query part with no value that looks like a token.
            ("at https://app.example.com/x?AbCdEfGhIjKlMnOpQrStUvWx12", "at https://app.example.com/x?[hidden]"),
            // Compact JSON: kept whole before, as the quotes defeated both checks.
            (r#"body {"token":"abc123"} rejected"#, r#"body {"token":"[hidden]"} rejected"#),
            (r#"{"user":"dana","password":"hunter2"}"#, r#"{"user":"dana","password":"[hidden]"}"#),
            (r#"{"expires_in":3600,"access_token":abcdef}"#, r#"{"expires_in":3600,"access_token":[hidden]}"#),
            (r#"{"id":"abcdEFGH1234ijklMNOP5678qrst"}"#, r#"{"id":"[hidden]"}"#),
            (r#"{"url":"https://dana:pw@host.example/x?sig=abc"}"#, r#"{"url":"https://[hidden]@host.example/x?sig=[hidden]"}"#),
            (r#"{"token": "abc123"}"#, r#"{"token": [hidden]}"#),
            (r#"{"error":"token missing","code":7}"#, r#"{"error":"token missing","code":7}"#),
            // With no scheme: `host/path?token=…`, and `host?token=…`.
            ("fetch api.example.com/v1/items?token=abc123&page=2 failed", "fetch api.example.com/v1/items?token=[hidden]&page=[hidden] failed"),
            ("fetch localhost?key=abc123", "fetch localhost?key=[hidden]"),
            ("hook hooks.example.com/services/AbCdEfGhIjKlMnOpQrStUvWx12 gone", "hook [hidden] gone"),
            // A path from its root: only the parts that look like tokens.
            ("POST /bot123456:ABCdefGHIjklMNOpqrSTUvwxYZ012/sendMessage", "POST /[hidden]/sendMessage"),
            // A secret key comes before a scheme: `token: x` hides x however short.
            ("token: hunter", "token: [hidden]"),
            ("Token: abc", "Token: [hidden]"),
            ("TOKEN=abc", "TOKEN=[hidden]"),
            ("'token':'abc'", "'token':[hidden]"),
            ("Authorization: Bearer abc", "Authorization: [hidden] [hidden]"),
        ];
        for (said, kept) in cases {
            assert_eq!(clean(said), kept, "{said}");
        }
    }

    #[test]
    fn a_token_with_a_slash_and_secrets_in_nested_or_split_values_are_hidden() {
        let cases = [
            // Base64 with `/` (an AWS-style secret key): judged whole, bare,
            // quoted, or as a path part with no scheme.
            ("denied for Xk9fQ2mWz7LpR4tY/vN8bC3hJ6sD1/gE5uA0iO2qK", "denied for [hidden]"),
            ("got AbCdEfGhIjKlMnOpQrSt/UvWxYz0123456789ab", "got [hidden]"),
            (r#"key "Zm9vYmFyYmF6cXV4/Zm9vYmFy+YmF6cXV4/eQ==" rejected"#, "key [hidden] rejected"),
            ("fetch api.example.com/v1/AbCdEfGhIjKlMnOp/QrStUvWx0123456789", "fetch [hidden]"),
            // A secret key of its own before quoted keys: its whole value.
            (r#"token="abc123","user":"dana""#, "token=[hidden]"),
            // Nested compact JSON: looked into, or hidden whole under a secret key.
            (r#"{"data":{"token":"abc123"}}"#, r#"{"data":{"token":"[hidden]"}}"#),
            (r#"401 {"error":{"api_key":"sk-abc123"}}"#, r#"401 {"error":{"api_key":"[hidden]"}}"#),
            (r#"{"a":{"b":1},"token":"x1"}"#, r#"{"a":{"b":1},"token":"[hidden]"}"#),
            (r#"{"auth":{"user":"dana","pass":"x1"},"ok":true}"#, r#"{"auth":[hidden],"ok":true}"#),
            // A secret's quoted value split by a space: every word of it.
            (r#"{"Authorization":"Bearer abc123"}"#, r#"{"Authorization":"[hidden] [hidden]"}"#),
            (r#"{"password":"two words here","user":"dana"}"#, r#"{"password":"[hidden] [hidden] [hidden]","user":"dana"}"#),
            // A scheme with no space after its key.
            ("Authorization:Bearer abc123", "Authorization:[hidden] [hidden]"),
        ];
        for (said, kept) in cases {
            assert_eq!(clean(said), kept, "{said}");
        }
        // Words whose `/` parts are all names are still paths.
        assert_eq!(clean("in foo/bar/some-long-folder-name-2024/x"), "in foo/bar/some-long-folder-name-2024/x");
        assert_eq!(clean("fetch api.example.com/v1/items?token=x"), "fetch api.example.com/v1/items?token=[hidden]");
        assert_eq!(clean("and/or"), "and/or");
    }

    #[test]
    fn a_secret_that_opens_a_quote_or_bracket_is_hidden_to_where_it_closes_and_no_further() {
        let token = "AbCdEfGhIjKlMnOpQrStUvWx12";
        let cases = [
            // A value that goes on past its word: every word to its close.
            (r#"{"password": "two words"}"#, r#"{"password": "[hidden] [hidden]"}"#),
            (r#"secret="two words" rejected"#, r#"secret=[hidden] [hidden]" rejected"#),
            (r#"{"auth":{"user": "dana"}} denied"#, r#"{"auth":[hidden] [hidden]}} denied"#),
            (r#"{"auth":{"user": "dana", "role": {"x": "y"}}} denied"#, r#"{"auth":[hidden] [hidden] [hidden] [hidden] [hidden]}} denied"#),
            (r#"auth={"user": "dana"} then"#, r#"auth=[hidden] [hidden]} then"#),
            (r#"{"Authorization": "Bearer abc123"} sent"#, r#"{"Authorization": "[hidden] [hidden]"} sent"#),
            ("password: 'two words' here", "password: '[hidden] [hidden]' here"),
            // As Python says a dict.
            ("{'password': 'two words', 'user': 'dana'}", "{'password': '[hidden] [hidden]', 'user': 'dana'}"),
            // What follows the close in its word is said, and cleaned.
            (r#"{"password":"a b","user":"dana"}"#, r#"{"password":"[hidden] [hidden]","user":"dana"}"#),
            (r#"{"password":"a b","token":"c"}"#, r#"{"password":"[hidden] [hidden]","token":"[hidden]"}"#),
            (r#"{"password":"a b","token":"c d"} end"#, r#"{"password":"[hidden] [hidden]","token":"[hidden] [hidden]"} end"#),
            (r#"{"password": "a b",token=c} end"#, r#"{"password": "[hidden] [hidden]",token=[hidden] end"#),
            // An escaped quote does not close it.
            (r#"{"password":"a \"b c\" d","user":"dana"}"#, r#"{"password":"[hidden] [hidden] [hidden] [hidden]","user":"dana"}"#),
            (r#"{"password": "x\" y"} ok"#, r#"{"password": "[hidden] [hidden]"} ok"#),
            // An apostrophe in a word opens no quote.
            (r#"{"auth":{"note": don't stop}} done"#, r#"{"auth":[hidden] [hidden] [hidden]}} done"#),
            // Closed in its word: nothing after it is hidden.
            (r#"{"token": "abc"} done"#, r#"{"token": [hidden]} done"#),
            (r#"password="" user=dana"#, "password=[hidden] user=dana"),
            // Never closed: hidden to the end, failing closed.
            (r#"{"password":"never closed and more"#, r#"{"password":"[hidden] [hidden] [hidden] [hidden]"#),
            (r#"auth={"user": "dana" and on"#, "auth=[hidden] [hidden] [hidden] [hidden]"),
        ];
        for (said, kept) in cases {
            assert_eq!(clean(said), kept, "{said}");
        }
        // Nothing but a secret value opens a run: other values, quoted or
        // bracketed, never hide the words after them.
        let open = [r#"{"error": "bad thing happened"} for dana"#, r#"{"data": {"user": "dana"}} ok"#, r#"said "it isn't" here"#, "list [a b c] here"];
        for said in open {
            assert_eq!(clean(said), said, "{said}");
        }
        // Strings in a list under a key that is not secret are looked at.
        let listed = [
            (format!(r#"{{"data":["{token}"]}}"#), r#"{"data":["[hidden]"]}"#.to_owned()),
            (format!(r#"{{"data":["ok","{token}",7],"n":1}}"#), r#"{"data":["ok","[hidden]",7],"n":1}"#.to_owned()),
            (format!(r#"{{"ids":["a","b"],"next":["{token}"]}}"#), r#"{"ids":["a","b"],"next":["[hidden]"]}"#.to_owned()),
            (format!(r#"{{"urls":["https://dana:pw@host.example/x?sig={token}"]}}"#), r#"{"urls":["https://[hidden]@host.example/x?sig=[hidden]"]}"#.to_owned()),
            (format!(r#"{{"data":[{{"token":"x"}},"{token}"]}}"#), r#"{"data":[{"token":"[hidden]"},"[hidden]"]}"#.to_owned()),
            (r#"{"data":["two words",["nested"]]}"#.to_owned(), r#"{"data":["two words",["nested"]]}"#.to_owned()),
            (r#"{"tags":["a\"b","c"]}"#.to_owned(), r#"{"tags":["a\"b","c"]}"#.to_owned()),
        ];
        for (said, kept) in listed {
            assert_eq!(clean(&said), kept, "{said}");
        }
    }

    #[test]
    fn text_glued_to_a_hidden_value_status_words_that_open_one_and_lone_list_strings_are_hidden() {
        let token = "AbCdEfGhIjKlMnOpQrStUvWx12";
        let cases = [
            // Glued to a value's close: hidden with it, as one word.
            (r#"token: "abc"def done"#, "token: [hidden] done"),
            (r#"Bearer "abc"def done"#, "Bearer [hidden] done"),
            ("token: [x]def done", "token: [hidden] done"),
            (r#"{"password": "a"b} done"#, r#"{"password": [hidden] done"#),
            (r#"{"password":"a b"SEKRIT} done"#, r#"{"password":"[hidden] [hidden]" done"#),
            (r#"{"password":"say "SEKRIT" now"}"#, r#"{"password":"[hidden] [hidden]" now"}"#),
            // What goes on with the structure is still said.
            (r#"{"password": "a b","user":"dana"}"#, r#"{"password": "[hidden] [hidden]","user":"dana"}"#),
            (r#"{"token": "abc"} done"#, r#"{"token": [hidden]} done"#),
            // A quoted scheme's word still hides the value after it.
            (r#"Authorization: "Bearer" abc123 sent"#, "Authorization: [hidden] [hidden] sent"),
            ("auth: 'Basic' dXNlcjpwYXNz sent", "auth: [hidden] [hidden] sent"),
            // Unless the field ended there.
            (r#"{"Authorization": "Bearer"} done"#, r#"{"Authorization": [hidden]} done"#),
            (r#"{"Authorization": "Bearer", "user": "dana"}"#, r#"{"Authorization": [hidden], "user": "dana"}"#),
            // A status word that opens a value going on is part of it.
            (r#"{"password": "ok SEKRIT"} done"#, r#"{"password": "[hidden] [hidden]"} done"#),
            (r#"password="bad SEKRIT 123" done"#, r#"password=[hidden] [hidden] [hidden]" done"#),
            (r#"password: "none SEKRIT pass" done"#, r#"password: "[hidden] [hidden] [hidden]" done"#),
            ("token='empty SEKRIT' done", "token=[hidden] [hidden]' done"),
            (r#"{"password": {"ok": "secret"}} done"#, r#"{"password": [hidden] [hidden]}} done"#),
            (r#"{"password":"bad SEKRIT 123"} done"#, r#"{"password":"[hidden] [hidden] [hidden]"} done"#),
        ];
        for (said, kept) in cases {
            assert_eq!(clean(said), kept, "{said}");
        }
        // A status word that is the whole value is kept.
        for said in [r#"{"password": "ok"}"#, r#"{"password":"bad"}"#, "password: none", r#"token="expired""#] {
            assert_eq!(clean(said), said, "{said}");
        }
        // Strings in a list, in a word with no key.
        let listed = [
            (format!(r#"{{"data":["a b","{token}"]}}"#), r#"{"data":["a b","[hidden]"]}"#.to_owned()),
            (format!(r#"{{"data": ["ok","{token}"]}}"#), r#"{"data": ["ok","[hidden]"]}"#.to_owned()),
            (format!(r#"["ok","{token}"]"#), r#"["ok","[hidden]"]"#.to_owned()),
            (format!(r#"ids ["{token}","x"] failed"#), r#"ids ["[hidden]","x"] failed"#.to_owned()),
        ];
        for (said, kept) in listed {
            assert_eq!(clean(&said), kept, "{said}");
        }
        // A quoted word with nothing secret is kept, and an address keeps its quotes.
        for said in [r#"said "it isn't" here"#, r#"["ok","x"]"#, r#"see "https://example.com/a" now"#] {
            assert_eq!(clean(said), said, "{said}");
        }
    }

    #[test]
    fn names_paths_and_words_that_say_what_is_wrong_are_kept() {
        let kept = [
            // Relative paths whose parts are names, however long.
            "in foo/bar/some-long-folder-name-2024/x",
            "wrote build/output/another-long-file-name-here.log",
            "see docs/guide",
            // A long name of a folder in a path from its root.
            "/Applications/com.example.SomethingQuiteLongName/x",
            "~/Library/Caches/com.example.AnotherLongNameHere",
            // Words that say what is wrong, after a secret key or as its value.
            "token=missing",
            "auth=failed",
            "token: missing",
            "auth: failed",
            "password: required",
            "api_key=invalid,",
            r#"{"token":"expired"}"#,
            // A scheme's plain word, as before.
            "Error: token expired",
            "Bearer missing",
            // Addresses with nothing secret.
            "https://api.example.com/v1/some-long-resource-name-2024/items",
            "and/or",
        ];
        for said in kept {
            assert_eq!(clean(said), said, "{said}");
        }
        // But a word that is not one of them is a value.
        assert_eq!(clean("token=hunter"), "token=[hidden]");
        assert_eq!(clean("auth: letmein"), "auth: [hidden]");
    }

    #[test]
    fn reasons_drop_bidi_controls_and_keep_prose() {
        let bidi = ['\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'];
        for c in bidi {
            assert!(bidi_control(c), "{:04X}", c as u32);
            let said = format!("access{c} denied");
            assert_eq!(clean(&said), "access denied", "{:04X}", c as u32);
        }
        // Next to them, but not bidi controls: zero-width space and joiners,
        // unassigned neighbours, the paragraph separator, an Arabic number sign.
        for c in ['\u{200B}', '\u{200C}', '\u{200D}', '\u{2065}', '\u{206A}', '\u{2029}', '\u{0600}'] {
            assert!(!bidi_control(c), "{:04X}", c as u32);
        }
        // Trojan Source: an override and isolates that would make the line read otherwise.
        assert_eq!(clean("ok \u{202E}deliaf\u{202C} \u{2066}x\u{2069}"), "ok deliaf x");
        // With control characters around them, both go.
        assert_eq!(clean("a\u{202E}\nb\t\u{2067}c\u{2069}\r\u{0007}d"), "a b c d");
        // A bidi control inside a secret's key or value does not let the secret through.
        assert_eq!(clean("tok\u{202E}en=hunter2"), "token=[hidden]");
        assert_eq!(clean("password=hun\u{2066}ter2 rest"), "password=[hidden] rest");
        assert_eq!(clean("Authorization: Bearer abc\u{200F}.def"), "Authorization: [hidden] [hidden]");
        // Right-to-left and CJK prose is kept as it is.
        for said in ["الخادم لا يستجيب", "השרת אינו מגיב", "服务器没有响应", "サーバーが応答しません", "서버가 응답하지 않습니다", "Fehler: Größe überschritten"] {
            assert_eq!(clean(said), said, "{said}");
        }
        // Only the marks go from mixed prose.
        assert_eq!(clean("\u{200F}خطأ\u{200E} 404"), "خطأ 404");
    }

    #[test]
    fn reasons_are_one_short_line_with_no_secret() {
        assert_eq!(clean("a\nb\tc"), "a b c");
        assert_eq!(clean("token=abcd1234efgh5678ijkl9012mnop"), "token=[hidden]");
        assert_eq!(clean("/usr/local/lib/some-long-folder-name-2024/x"), "/usr/local/lib/some-long-folder-name-2024/x");
        let cases = [
            ("fetch https://user:pa55@host.example/x?api_key=abc&mode=fast#frag failed", "fetch https://[hidden]@host.example/x?api_key=[hidden]&mode=[hidden]#frag failed"),
            ("Authorization: Bearer abc.def", "Authorization: [hidden] [hidden]"),
            ("sent Basic dXNlcjpwYXNz==", "sent Basic [hidden]"),
            ("header: Bearer x1", "header: Bearer [hidden]"),
            ("password=hunter2 user=dana", "password=[hidden] user=dana"),
            ("PASSWD: hunter2", "PASSWD: [hidden]"),
            ("password: hunter", "password: [hidden]"),
            ("db_pwd=x session_id=s3 X-API-KEY=k", "db_pwd=[hidden] session_id=[hidden] X-API-KEY=[hidden]"),
            ("key Ab3dEfGh/iJkLmNoPq+RsTuVwXyZ0123456789ab== rejected", "key [hidden] rejected"),
            ("in ./build/some-long-folder-name/output-2024.log", "in ./build/some-long-folder-name/output-2024.log"),
            ("request 123e4567-e89b-12d3-a456-426614174000 failed", "request 123e4567-e89b-12d3-a456-426614174000 failed"),
            ("request 123E4567-E89B-12D3-A456-426614174000 failed", "request 123E4567-E89B-12D3-A456-426614174000 failed"),
            ("host api-eu-west-1.example.com down", "host api-eu-west-1.example.com down"),
            ("wrote report-2024-01-01-final.tar.gz", "wrote report-2024-01-01-final.tar.gz"),
            ("Error: token expired", "Error: token expired"),
            ("id 012345678901234567890123456789", "id [hidden]"),
            ("sha 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b", "sha [hidden]"),
        ];
        for (said, kept) in cases {
            assert_eq!(clean(said), kept, "{said}");
        }
        assert!(clean(&"word ".repeat(200)).chars().count() <= REASON_MOST);
        assert!(signs_in("Error 401: who are you"));
        assert!(signs_in("Token expired at noon"));
        assert!(!signs_in("port 14010 busy"));
        assert!(!signs_in("connection refused"));
        // Only the first meaningful lines are looked at.
        let usage = format!("unknown flag --bogus\n{}  login   Sign in to the service\n", "  options:\n".repeat(12));
        assert!(!signs_in(&said_first(&usage, "")));
        assert!(signs_in(&said_first("\n  \nnot logged in\n", "")));
        assert!(said_first(&"x".repeat(5000), "").len() <= SIGN_IN_BYTES);
        // A report of checks (`bsk doctor --json`) says its failing check,
        // never the passing ones it opens with.
        let doctor = r#"[
  { "name": "bsk home writable", "ok": true, "status": "ok", "detail": "/home/me/.bsk", "hint": null },
  { "name": "auto-update", "ok": true, "status": "warn", "detail": "off", "hint": "turn it on" },
  { "name": "daemon running", "ok": true, "status": "ok", "detail": "pid 42", "hint": null },
  { "name": "extension connected", "ok": false, "status": "fail", "detail": "no browser has connected", "hint": "Add the extension, then turn on its connection." }
]"#;
        let said = said_first("", doctor);
        assert!(said.starts_with("extension connected: no browser has connected; Add the extension"), "{said}");
        assert!(!said.contains("bsk home writable") && !said.contains("daemon running"), "{said}");
        assert!(said_first("bsk: warning\n", doctor).starts_with("extension connected"), "the failing check leads stderr too");
        let escaped = r#"[{"name":"api","ok":false,"detail":"token=abcd1234efgh5678ijkl9012mnop"}]"#;
        assert_eq!(said_first("", escaped), "api: token=[hidden]\n", "a value the JSON held is hidden once read");
                let object = r#"{"checks":[{"name":"a","ok":true},{"name":"b","status":"fail"}]}"#;
        assert_eq!(said_first("", object), "b\n");
        // Not such a report, or none failing: the lines as they come.
        for out in ["[1, 2]", r#"[{"name":"a","ok":true}]"#, r#"{"ok":false}"#, "{ not json", r#"[{"ok":false}]"#] {
            assert_eq!(said_first("", out), format!("{out}\n"), "{out}");
        }

    }

    /// What `@sanity/cli@8.40.1` `sanity whoami` wrote to stderr in a fresh
    /// profile with a token that is not valid (exit 1, nothing on stdout).
    fn sanity_whoami(coloured: bool) -> String {
        let side = if coloured { "\u{1b}[33m│\u{1b}[39m" } else { "│" };
        let (yellow, red, cyan, end) = if coloured { ("\u{1b}[33m", "\u{1b}[31m", "\u{1b}[36m", "\u{1b}[39m") } else { ("", "", "", "") };
        let rule = "─".repeat(77);
        let row = |text: &str, wide: usize| format!("{side}   {text}{}{side}\n", " ".repeat(74 - wide));
        let blank = row("", 0);
        let opt = format!("To opt in/out, run {cyan}npx sanity telemetry enable/disable{end}.");
        [
            format!("\n{yellow}╭{rule}╮{end}\n"),
            blank.clone(),
            row("The Sanity CLI now collects telemetry data on general usage and errors.", 71),
            row("This helps us improve Sanity and prioritize features.", 53),
            blank.clone(),
            row(&opt, 55),
            blank.clone(),
            row("Learn more here:", 16),
            row("https://www.sanity.io/telemetry", 31),
            blank,
            format!("{yellow}╰{rule}╯{end}\n\n"),
            format!(" {red}›{end}   Error: Authentication failed using SANITY_AUTH_TOKEN.\n"),
            format!(" {red}›{end}   Unset it to use your saved login, or replace it with a valid token.\n"),
        ]
        .concat()
    }

    #[test]
    fn a_telemetry_notice_never_hides_why_a_probe_failed() {
        for coloured in [false, true] {
            let err = sanity_whoami(coloured);
            assert_eq!(
                clean(&said_first(&err, "")),
                "› Error: Authentication failed using SANITY_AUTH_TOKEN. › Unset it to use your saved login, or replace it with a valid token."
            );
            assert_eq!(first_line(&err, "").as_deref(), Some("›   Error: Authentication failed using SANITY_AUTH_TOKEN."));
        }
        // Boxed or not, on either stream, the failure is what is said.
        let failed = "Error: 401 Unauthorized";
        let notices = [
            "\u{1b}[1m┌─ Notice ─┐\u{1b}[0m\n\u{1b}[1m│\u{1b}[0m Acme collects anonymous telemetry. │\n│ Set ACME_QUIET=1 to hide this. │\n└──────────┘\n",
            "Attention: Next.js now collects completely anonymous telemetry regarding usage.\nThis information is used to shape Next.js' roadmap and prioritize features.\nYou can learn more, including how to opt-out if you'd not like to participate in this anonymous program, by visiting the following URL:\nhttps://nextjs.org/telemetry\n\n",
            "Gatsby collects anonymous usage analytics\nto help improve Gatsby for all users.\n\nIf you'd like to opt-out, you can use `gatsby telemetry --disable`\nTo learn more, checkout https://gatsby.dev/telemetry\n",
        ];
        for notice in notices {
            let together = format!("{notice}{failed}\n");
            for (err, out) in [(together.as_str(), ""), ("", together.as_str()), (notice, failed)] {
                assert_eq!(said_first(err, out), format!("{failed}\n"), "{err}{out}");
                assert_eq!(first_line(err, out).as_deref(), Some(failed), "{err}{out}");
                assert!(signs_in(&said_first(err, out)));
            }
        }
        // A box right under the notice's is not part of it.
        let two = "╭────╮\n│ Acme collects telemetry. │\n╰────╯\n╭────╮\n│ Session ended: run acme login │\n╰────╯\n";
        assert_eq!(said_first(two, ""), "Session ended: run acme login\n");
        // A report's failing checks still lead.
        assert_eq!(said_first(notices[2], r#"[{"name":"api","ok":false}]"#).lines().next(), Some("api"));
        // Past a notice, still only the first lines are looked at.
        let usage = format!("{}unknown flag --bogus\n{}  login   Sign in to the service\n", notices[0], "  options:\n".repeat(12));
        assert!(!signs_in(&said_first(&usage, "")));
    }

    #[test]
    fn only_a_telemetry_notice_is_left_out_and_never_all_that_was_said() {
        // Nothing but the notice: it is what was said.
        let notice = "\u{1b}[33m╭────╮\u{1b}[39m\n│ Acme collects telemetry. │\n│ Learn more: https://acme.example.com/telemetry │\n╰────╯\n";
        assert_eq!(said_first(notice, ""), "Acme collects telemetry.\nLearn more: https://acme.example.com/telemetry\n");
        assert_eq!(said_first("", notice), said_first(notice, ""));
        assert_eq!(first_line(notice, "\n").as_deref(), Some("Acme collects telemetry."));
        assert_eq!(first_line("\u{1b}[33m────\u{1b}[39m\n", ""), None);
        // A failure that names telemetry, and lines like a notice's with none
        // before them, are kept.
        for said in [
            "Error: telemetry endpoint returned 403",
            "Failed to collect telemetry: disk full",
            "Unable to disable telemetry",
            "telemetry opt-out token expired",
            "Google Analytics Admin API is disabled. Enable it, then try again.",
            "Turn on telemetry for this project first",
            "│ Error: could not enable telemetry │",
            "Learn more: https://acme.example.com/errors",
            "https://acme.example.com/login",
        ] {
            let kept = said.trim_matches(['│', ' ']);
            assert_eq!(said_first(&format!("{said}\nmore\n"), ""), format!("{kept}\nmore\n"));
            assert_eq!(first_line(&format!("{said}\nmore\n"), "").as_deref(), Some(kept));
        }
        // One right after a notice is too.
        assert_eq!(said_first("Acme collects telemetry.\nError: telemetry endpoint returned 403\n", ""), "Error: telemetry endpoint returned 403\n");
        assert_eq!(said_first("Acme collects telemetry.\nAnonymous access is off\n", ""), "Anonymous access is off\n");
        // An escape or a carriage return joins no words, and splits no secret
        // from its key.
        assert_eq!(clean(&said_first("wait\rError:\u{1b}[31m token=\u{1b}[1mabcd1234\u{1b}[0m\n", "")), "wait Error: token=[hidden]");
    }

    #[test]
    fn an_error_that_reads_like_a_telemetry_notice_is_kept() {
        // None of these is a notice: each is what is said first.
        for said in [
            "[ERROR] telemetry collector is down",
            "2026-12-26 10:00:00 - acme - ERROR - telemetry collector is not running",
            "OpenTelemetry collector at localhost:4317 is unreachable",
            "OpenTelemetry collector at localhost:4317 did not answer",
            "The telemetry collector did not answer",
            "Telemetry endpoint did not answer. Learn more: https://acme.example.com/docs",
        ] {
            assert_eq!(first_line(&format!("{said}\nExiting.\n"), "").as_deref(), Some(said));
            assert_eq!(said_first(&format!("{said}\nExiting.\n"), ""), format!("{said}\nExiting.\n"));
        }
        // Nor are these, right after one.
        for said in [
            "You are not signed in. Learn more: https://acme.example.com/login",
            "No credentials found. Read more at https://acme.example.com/auth",
            "Your session ended. Learn more: https://acme.example.com/login",
            "Your key was revoked, opt in again",
            "Run acme help users",
            "No config under /opt in this container",
            "No config under /var/opt in this container",
        ] {
            let err = format!("Acme collects anonymous telemetry.\nLearn more: https://acme.example.com/telemetry\n{said}\nExiting.\n");
            assert_eq!(first_line(&err, "").as_deref(), Some(said));
            assert_eq!(said_first(&err, ""), format!("{said}\nExiting.\n"));
        }
    }

    #[test]
    fn a_word_is_known_out_of_a_path_however_often_a_long_line_has_it() {
        for (line, has) in [
            ("opt in", true),
            ("run it to opt in/out", true),
            ("(opt in)", true),
            ("no config under /opt in here", false),
            ("see \"~/opt in\" or `./opt in`", false),
            ("/opt in here, or opt in", true),
            ("opt in under /opt in", true),
            ("adopt in", false),
            ("opt into it", false),
            ("/var/opt in /opt in ../opt in", false),
        ] {
            assert_eq!(says_words(line, "opt in"), has, "{line}");
        }
        // What the word opens with counts, never what the phrase does.
        for (line, phrase, has) in [
            ("/opt in here", "/opt in", true),
            ("see /opt in", "/opt in", true),
            ("see (./opt in)", "(./opt in)", true),
            ("see ~/opt in", "/opt in", false),
            ("see \"/var/opt in\"", "/opt in", false),
            ("see: /opt in", " /opt in", true),
        ] {
            assert_eq!(says_words(line, phrase), has, "{line}: {phrase}");
        }
        // As much as a probe may print, one word that is a path.
        let long = format!("/{}", "opt-in:".repeat(OUTPUT_MOST.max(128 << 10) / 7));
        let started = std::time::Instant::now();
        assert!(!says_words(&long, "opt-in"));
        assert!(started.elapsed() < Duration::from_secs(2), "walked once: {:?}", started.elapsed());
    }

    #[test]
    fn what_a_probe_said_is_scrubbed_as_it_shows_and_before_it_is_cut() {
        let scrub = |text: &str| text.replace("hunter2hunter2", "[REDACTED]");
        let said = |err: &str, out: &str| said_scrubbed(err, out, &scrub);
        // Split by a colour, a title, a bidi mark; on either stream.
        for split in ["hunter2\u{1b}[1mhunter2", "hunter\u{1b}]0;x\u{7}2hunter2", "hunter2\u{200e}hunter2", "hunter2hunter2"] {
            let line = format!("bad key {split} given\n");
            assert_eq!(said(&line, ""), "bad key [REDACTED] given", "{split:?}");
            assert_eq!(said("", &line), "bad key [REDACTED] given", "{split:?}");
        }
        // Hidden by a report's JSON until it is read.
        for split in [r"hunter2\u001b[1mhunter2", r"hunter\u0032hunter2", r"hunter2\u200ehunter2"] {
            let report = format!(r#"[{{"name":"login","ok":false,"detail":"bad {split}"}}]"#);
            assert_eq!(said("", &report), "login: bad [REDACTED]", "{split}");
        }
        // Across each cut (what a reason holds, and what is read of a line),
        // no piece of it is left.
        for most in [REASON_MOST, SIGN_IN_BYTES] {
            for back in 1..16 {
                // To the second cut by a value that is hidden, so that what
                // is there is still said.
                let start = if most == REASON_MOST { "ab ".repeat(most / 3 + 1)[..most - back].to_owned() } else { format!("token={} ", "x".repeat(most - back - 7)) };
                let line = format!("{start}hunter2\u{1b}[0mhunter2 end");
                let report = format!(r#"[{{"name":"{start}hunter2\u001b[0mhunter2","ok":false}}]"#);
                for said in [said(&line, ""), said("", &report)] {
                    assert!(!said.contains("hun"), "{most} {back}: {said}");
                }
            }
        }
    }

    #[test]
    fn a_cut_end_loses_the_piece_of_a_secret_there_and_nothing_before_it() {
        let forms = ["sk-9f3s77".to_owned(), "horse battery".to_owned(), "dyn-key-1".to_owned()];
        let told = std::cell::Cell::new(0);
        let end = |text: &str| {
            cut_end_scrubbed(text, &forms, &|text, at_cut| {
                told.set(told.get() + usize::from(at_cut));
                forms.iter().fold(text.to_owned(), |text, form| text.replace(form, "[REDACTED]"))
            })
        };
        // Split, and ending as the secret itself starts.
        for piece in ["sk-9f3s", "sk-\u{1b}[1m9f3s", "sk\u{200e}-9f3", "sk-9\u{1b}[", "horse \u{1b}[0m b", "horse\u{1b}[2J", "horse \t bat"] {
            assert_eq!(end(&format!("Error: failed\nbad {piece}")), "Error: failed\nbad ", "{piece:?}");
        }
        // Each line before the cut one, and each word before the piece, is
        // whole: neither `failed` nor `bad` ends in the start of a secret.
        for (text, left) in [("Error: failed\n\n\n", "Error: failed\n\n\n"), ("Error: failed\nsk-9", "Error: failed\n"), ("too bad sk-9", "too bad "), ("too bad \u{1b}[0m", "too bad ")] {
            assert_eq!(end(text), left, "{text:?}");
        }
        told.set(0);
        end("bad sk-9f3s77 given");
        assert_eq!(told.get(), 1, "a card's piece at the cut is dropped once");
    }

    #[test]
    fn a_secret_with_a_space_is_scrubbed_however_its_words_are_parted() {
        let scrub = |text: &str| text.replace("horse battery", "[REDACTED]");
        for split in ["horse battery", "horse   battery", "horse\u{1b}[2Jbattery", "horse \u{1b}cbattery", "horse\t\u{200e}battery", "hor\u{1b}[1mse\nbattery"] {
            let line = format!("bad {split} given");
            assert_eq!(clean_scrubbed(&line, &scrub), "bad [REDACTED] given", "{split:?}");
            assert_eq!(said_scrubbed(&line, "", &scrub), "bad [REDACTED] given", "{split:?}");
            for back in 1..16 {
                let line = format!("{}{split} given", &"ab ".repeat(REASON_MOST)[..REASON_MOST - back]);
                for said in [clean_scrubbed(&line, &scrub), said_scrubbed(&line, "", &scrub)] {
                    assert!(!said.contains(['h', 't']), "{split:?} {back}: {said}");
                }
            }
        }
        // Across what is read of a line, too.
        for back in 1..16 {
            let line = format!("token={} horse\u{1b}[2J battery end", "x".repeat(SIGN_IN_BYTES - back - 7));
            let said = said_scrubbed(&line, "", &scrub);
            assert!(!said.contains("ho") && !said.contains("ba"), "{back}: {said}");
        }
        // One that holds more than a space is still known as it is.
        let scrub = |text: &str| text.replace("horse  \tbattery", "[REDACTED]");
        assert_eq!(clean_scrubbed("bad horse  \tbattery given", &scrub), "bad [REDACTED] given");
    }

    #[test]
    fn a_telemetry_notice_is_known_between_rules_and_adds_nothing_to_failing_checks() {
        let failed = "Error: 401 Unauthorized";
        for rule in ["────────", "--------", "+------+", "========"] {
            for err in [
                format!("{rule}\nAcme collects telemetry.\n{rule}\n{failed}\n"),
                format!("Acme collects telemetry.\n{rule}\nLearn more: https://acme.example.com/telemetry\n{failed}\n"),
            ] {
                assert_eq!(first_line(&err, "").as_deref(), Some(failed), "{err}");
                assert_eq!(said_first(&err, ""), format!("{failed}\n"), "{err}");
            }
            // A rule alone is no notice: what follows it does not go on with one.
            let more = "Learn more: https://acme.example.com/errors";
            assert_eq!(first_line(&format!("{rule}\n{more}\n{failed}\n"), "").as_deref(), Some(more));
        }
        let checks = r#"[{"name":"api","ok":false}]"#;
        let notice = "╭────╮\n│ Acme collects telemetry. │\n╰────╯\n";
        assert_eq!(said_first(notice, checks), "api\n");
        assert_eq!(said_first(&format!("{notice}port busy\n"), checks), "api\nport busy\n");
    }
}
