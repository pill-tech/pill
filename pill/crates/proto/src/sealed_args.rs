//! A secret an agent keeps (`secret_store`, AVW-1), taken out of what its
//! own call says before anyone hears it.
//!
//! The call's arguments carry the credential, and a node tells the hub each
//! call its harness makes: kept beside the transcript, drawn by every
//! client, read back by a thread and carried into a handoff. So each piece
//! a node sends is read here first ([`seal_piece`], before
//! `Transcripts::take_from` lets a listener hear it), and what such a call
//! was given says [`SEALED`] but for what names it (`name`, `kind`,
//! `label`, `replace`).
//!
//! A call is known by the tool it names, however it was made: by its own
//! name under any harness's prefix, through `tool_run` (of `tool_run`), as
//! a step of a Code Mode script or a subagent's, or written whole into
//! `tool_run`'s `name`. It is read by what it names, never by a schema: a
//! field that does not belong there is sealed too, since a model that put
//! the password in the wrong place still sent it. A script that names the
//! tool holds the value somewhere in its text, so the whole of it is
//! sealed, with what it returned.
//!
//! Where a call came as text it is read as the JSON it is, and text that
//! will not be read (cut short, or malformed) is sealed whole where it names
//! the tool, or came through a wrapper that no longer says what it called.
//! So a node seals a call before it cuts it ([`seal_call`]), and the hub
//! seals whatever a node sent, an older one's too.
//!
//! What came back of a call is sent apart from it, and a harness that
//! refuses one quotes what it was given: so no return of such a call is
//! looked through for the value, it is sealed whole but for the vault's own
//! answer ([`seal_return`]). And a question a harness asks about one is said
//! in words of Pill's own ([`seal_questions`]): nothing tells a credential
//! from the words about it. Where a harness tells of the question as a call of
//! its own too, that call is sealed as well, and what came back of it. So is a
//! turn's own error that names the tool ([`seal_error`]). What a subagent is
//! asked is an agent's own words and stays as written, unless it writes the
//! call out with its value ([`Taken::note_written`]) or says one its spawn gave
//! ([`seal_message`]).
//!
//! The engine seals each event of a run as it takes it in
//! (`crates/engine/src/sealed_events.rs`), before its journal, the chat's
//! document or anyone watching has it, and the node each piece before its
//! `spool` keeps it. The hub seals what any node sent all the same.

use serde_json::{Map, Value};
use zeroize::{Zeroize, Zeroizing};

use crate::integrations_exec::{scrub_forms, scrub_with_forms, MIN_SECRET_LEN, REDACTED};
use crate::transcript::{ActionRowHint, ActionState, EntryBody, SubagentRun};
use crate::vault::{wipe_json, SecretKind};
use crate::wire::{ActionDetail, AskDetail, AskKind, AskQuestion, EntryFrame, PastEntry, SubagentTraceKind, TurnMark};

/// What a sealed value reads as.
pub const SEALED: &str = "[sealed]";
/// The tool `secret.store` is.
pub const STORE_TOOL: &str = "secret_store";

/// What of a call is kept as it was sent: each only as a value of the type
/// it takes, so nothing is passed through under its name.
const KEPT_TEXT: &[&str] = &["name", "kind", "label"];
const KEPT_FLAG: &str = "replace";
// Every key below is matched as [`plain_key`] has it: whatever its case, and
// with no `_` or `-` (`toolName`, `tool_name` and `ToolName` are one).
/// The keys a call's own arguments are under, in a node's envelope of it, in
/// `tool_run`'s and in a harness's.
const ARGS_KEYS: &[&str] = &["input", "args", "arguments", "params", "parameters", "toolinput", "toolargs", "toolarguments"];
/// The keys that name the tool called.
const NAME_KEYS: &[&str] = &["tool", "name", "toolname"];
/// What else an envelope says of a call, never what it was given.
const ENVELOPE_KEYS: &[&str] = &["server", "servername", "id", "type"];
/// The keys a Code Mode call's script is under.
const SCRIPT_KEYS: &[&str] = &["code", "script", "source"];
/// The keys words of a file, a search or a message are under: they may tell
/// of the tool (its own code, a task about it) and call nothing.
const PROSE_KEYS: &[&str] = &["content", "contents", "filetext", "oldstring", "newstring", "oldstr", "newstr", "patch", "diff", "prompt", "text", "message", "body", "description", "query", "pattern", "path", "filepath", "label", "title", "note", "summary", "context", "instructions", "task", "goal", "reason", "explanation", "plan", "markdown", "comment", "question"];
/// What a login's JSON says that is told of it anyway
/// (`login_checked` in the hub): never looked for elsewhere.
const TOLD_KEYS: &[&str] = &["username", "url", "urls"];
/// Tools whose whole input, given as text, is a command line, a patch or a
/// search: one that only names the tool (a search for it) is as it was.
const TEXT_TOOLS: &[&str] = &["shell", "bash", "sh", "exec", "execcommand", "localshell", "shellcommand", "runcommand", "runshellcommand", "terminal", "command", "applypatch", "grep", "search", "read", "write", "edit"];
/// The tools a harness asks the person a question by, as [`plain_key`] has
/// them, under any prefix (Claude Code's `AskUserQuestion`, Antigravity's
/// `ask_question`, Codex's `request_user_input`): the engine asks the same
/// question itself, and seals that one ([`seal_questions`]).
const QUESTION_TOOLS: &[&str] = &["askuserquestion", "askquestion", "requestuserinput"];
/// OpenCode's, which is only ever the whole of a name.
const QUESTION_TOOL: &str = "question";
/// What every harness's call that starts a subagent is named, alone or before
/// its task.
const SPAWN: &str = "Agent";
const SPAWN_NAME: &str = "Agent: ";
/// What a harness says before it quotes the arguments of a call it refuses
/// (Pi's `Validation failed for tool "x": ... Received arguments: {...}`,
/// OpenCode's `Invalid tool arguments: ... Received: ...`), in lowercase.
/// Only words of a refusal's own: a failed test says `Received: 4` too.
const REFUSALS: &[&str] = &["received arguments:", "invalid tool arguments", "validation failed for tool"];
/// What a node says went wrong with a step that said nothing itself.
const FAILED: &str = "failed";
/// Tools that call another: what one was given, cut too short to say which,
/// may be this one's.
const WRAPPERS: &[&str] = &["mcp", "unknown", "dynamic", "other", "tool", ""];
/// How deep a call is read: past it, what names the tool is sealed whole.
const MOST_DEPTH: usize = 32;

/// A key as the lists above have it.
fn plain_key(key: &str) -> String {
    key.chars().filter(|c| !matches!(c, '_' | '-')).map(|c| c.to_ascii_lowercase()).collect()
}

/// Whether `text` names the tool, or its command, anywhere in it, written
/// with JSON's escapes or without (`\u0073ecret_store`).
fn names_store(text: &str) -> bool {
    let named = |text: &str| text.contains(STORE_TOOL) || text.contains("secret.store");
    named(text) || (text.contains("\\u") && named(&unescaped(text)))
}

/// `text` with each `\uXXXX` in it as its character, however many
/// backslashes stand before it; any other escape is left as it is.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\\u") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let read = from.get(2..6).filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|hex| u32::from_str_radix(hex, 16).ok()).and_then(char::from_u32);
        let taken = if let Some(read) = read {
            out.push(read);
            6
        } else {
            out.push_str("\\u");
            2
        };
        rest = &from[taken..];
    }
    out.push_str(rest);
    out
}

/// Whether `text` (a command line, or words that are no script) gives the
/// tool a value, rather than only naming it (a search for it in some code): by
/// a word an argument goes by, in any case, or written out as one
/// ([`Taken::note_written`]). `secret` and `key` alone tell nothing, the
/// tool's own name being made of one: they count only as an argument.
fn gives_store(text: &str) -> bool {
    const GIVEN: &[&str] = &["value", "password", "token", "kind", "--secret", "--key", "--data", "--json", "--args", "<<<"];
    if !names_store(text) {
        return false;
    }
    let lower = Zeroizing::new(text.to_ascii_lowercase());
    GIVEN.iter().any(|given| lower.contains(given)) || Taken::default().note_written(text)
}

/// What an argument that holds the value is named, alone or at the end of a
/// longer name (`api_key`, `clientSecret`), in lowercase; the longest first.
const VALUE_KEYS: &[&str] = &["passphrase", "password", "apikey", "secret", "value", "token", "key"];
/// The flags that give a call's arguments together.
const ARGS_FLAGS: &[&str] = &["--data", "--json", "--args"];
/// What a shell gives a text by.
const HERE_STRING: &str = "<<<";
/// What stands between an argument's name and what it is given; `true` where
/// it only ever assigns, as a colon may end a word of prose.
const GIVES: &[(&str, bool)] = &[(":=", true), ("=>", true), ("\u{ff1a}", false), ("\u{ff1d}", true), (":", false), ("=", true)];
/// What may close an argument's name before its sign.
const ENDS: &[char] = &['\\', '"', '\'', '`', '*', '_'];
const QUOTES: &[char] = &['"', '\'', '`', '\u{201c}', '\u{2018}'];
/// What ends a value that stands in a list or a call.
const CLOSERS: &[char] = &[',', ';', ')', '}', ']', '"', '\'', '`', '|'];
/// What a header names before the credential it carries.
const SCHEMES: &[&str] = &["bearer", "basic", "token", "digest", "apikey"];
/// The languages a fence names. Any other first line is taken for its text.
const LANGUAGES: &[&str] = &[
    "text", "txt", "plain", "plaintext", "sh", "bash", "shell", "zsh", "fish", "console", "powershell", "json", "jsonc", "yaml", "yml", "toml", "ini", "env", "dotenv", "xml", "html", "css", "js", "javascript", "jsx", "ts", "typescript", "tsx", "py", "python", "rb", "ruby", "rs", "rust", "go", "golang", "java", "kotlin", "swift", "c", "cpp", "csharp", "php", "perl", "lua", "elixir", "sql", "diff", "md", "markdown", "http", "pem",
];

/// The most of a line looked at from one place in it.
const LINE: usize = 512;
/// How deep a value that may itself write a call out is read.
const READS: usize = 2;
/// How much may be looked at for each byte of a text, and for any text at
/// all. An ordinary prompt is looked at a few times over; one made to be read
/// again and again is sealed once this is spent.
const LOOKS: usize = 32;
const LOOKS_LEAST: usize = 64 * 1024;

/// What stands where an argument's value goes, and what is left after it.
enum Read<'a> {
    /// Nothing, a placeholder, or plain words.
    Nothing,
    /// A value, noted: what is left is read on from there.
    Took(&'a str),
    /// Something, in a form this does not read, with no value noted.
    Unread,
}

/// A text in quotes.
enum Quote<'a> {
    /// What is in them, how many backslashes escape each, and what is after.
    Closed(&'a str, usize, &'a str),
    /// Never closed: it was cut, or is quoted in a way this does not read.
    Open(&'a str),
}

/// A name in quotes or in bold, and what a sign after it gives it.
struct Named<'a> {
    name: &'a str,
    /// Marked as words about it are (`` `replace`: ``, `**Owner-only**:`), not
    /// as data is.
    prose: bool,
    given: &'a str,
}

/// Whether a value may stand on the line below its argument.
#[derive(Clone, Copy, PartialEq)]
enum Below {
    No,
    Line,
    /// As the next item of a list alone.
    Item,
}

/// How an argument is written, which tells a value from prose after it.
#[derive(Clone, Copy)]
struct Written {
    /// It stands where one does: named in quotes, first on its line or in its
    /// list, or assigned. Anywhere else a colon may only end a word (`the
    /// token: never print it`).
    argued: bool,
    /// Another argument of the call is written in the same text.
    listed: bool,
    flag: bool,
    /// It is a call's arguments together, some of which name the secret.
    args: bool,
    below: Below,
}

/// Reads one text once, from its start to its end: past a value taken, it goes
/// on from where that ends. What it looks ahead for is counted, so however a
/// text is made, the work is no more than some times its length.
struct Reader<'t> {
    taken: &'t mut Taken,
    /// How much may still be looked at.
    left: usize,
    deep: usize,
    /// The elements that nothing ends in what is left of the text being read:
    /// looked for once each, however many placeholders are named so.
    unclosed: Vec<String>,
}

/// `text` with each line break or tab that is written as an escape, however
/// many times over, as the character it is, and a line carried on by a
/// backslash made whole. Of a Windows path (`C:\new`), none is.
fn with_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let after = rest[at..].trim_start_matches('\\');
        let slashes = &rest[at..rest.len() - after.len()];
        let mut before = out.chars().rev();
        let drive = before.next() == Some(':') && before.next().is_some_and(|c| c.is_ascii_alphabetic()) && !before.next().is_some_and(char::is_alphanumeric);
        if drive {
            // `Plan B:\nvalue: x` is no path: a sign comes before it ends.
            let end = rest[at..].find(|c: char| c.is_whitespace() || QUOTES.contains(&c) || matches!(c, ':' | '=')).map_or(rest.len(), |end| at + end);
            if !rest[end..].starts_with([':', '=']) {
                out.push_str(&rest[at..end]);
                rest = &rest[end..];
                continue;
            }
        }
        rest = match after.chars().next() {
            Some('n' | 'r') => {
                out.push('\n');
                &after[1..]
            }
            Some('t') => {
                out.push('\t');
                &after[1..]
            }
            Some('\n') => {
                out.push(' ');
                &after[1..]
            }
            _ => {
                out.push_str(slashes);
                after
            }
        };
    }
    out.push_str(rest);
    out
}

/// `text` without one level of the backslashes that escape what follows them.
fn unslashed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    out
}

fn has_digit(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_digit())
}

/// Whether a word looks like a credential wherever it stands: long, letters
/// and digits, and no path.
fn looks_secret(word: &str) -> bool {
    shaped_as_secret(word) && !word.contains('/')
}

/// The same of a word in brackets, where a `/` is as likely a credential's.
fn shaped_as_secret(word: &str) -> bool {
    word.len() >= 12 && has_digit(word) && word.contains(|c: char| c.is_ascii_alphabetic()) && !word.contains([' ', '(', '<'])
}

/// Whether `text`, given as a value, only stands for one: dots, a name in
/// angle brackets or braces, a variable, or what was sealed already. A key
/// someone put in brackets is one.
fn stands_for_one(text: &str) -> bool {
    let text = text.trim();
    let within = |open: &str, close: &str| text.strip_prefix(open).and_then(|rest| rest.strip_suffix(close)).map(str::trim);
    let name = |name: &str| !name.contains(['<', '>', '{', '}', '"', '\'']) && !shaped_as_secret(name) && (name.contains(' ') || !name.starts_with(|c: char| c.is_ascii_digit()));
    let variable = |name: &str| !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    text == "string"
        || text.chars().all(|c| matches!(c, '.' | '\u{2026}' | '*' | '-' | '_' | ' '))
        || text.starts_with(SEALED)
        || text.starts_with(REDACTED)
        || within("<", ">").or_else(|| within("{{", "}}")).is_some_and(name)
        || within("${", "}").or_else(|| text.strip_prefix('$')).is_some_and(variable)
}

/// Whether JSON where a value goes gives none: nothing in it, a schema of one
/// (`{"type": "string"}`), or a footnote (`[1]`).
fn gives_none(value: &Value) -> bool {
    match value {
        // Only what a schema says of a value: a `default` or a `const` is one.
        Value::Object(map) => {
            map.is_empty()
                || (is_schema(map)
                    && map.iter().all(|(key, value)| match key.as_str() {
                        "properties" => value.as_object().is_some_and(|each| each.values().all(gives_none)),
                        "items" | "additionalProperties" => value.is_boolean() || gives_none(value),
                        key => SCHEMA_WORDS.contains(&key),
                    }))
        }
        Value::Array(list) => list.is_empty() || matches!(list.as_slice(), [only] if only.as_u64().is_some_and(|n| n < 1000)),
        _ => false,
    }
}

/// What a schema says of a value, and never one.
const SCHEMA_WORDS: &[&str] = &["type", "description", "title", "format", "nullable", "required", "minLength", "maxLength"];

fn is_schema(map: &Map<String, Value>) -> bool {
    const TYPES: &[&str] = &["string", "object", "array", "number", "integer", "boolean"];
    map.get("type").and_then(Value::as_str).is_some_and(|kind| TYPES.contains(&kind))
}

/// Whether `c` is space within a line.
fn spaces(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n' | '\r')
}

/// `rest` past spaces, and past the marks that end or begin Markdown's
/// emphasis about what comes next (``**Value:** `x` ``).
fn unmarked(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start_matches(spaces);
        let marks = rest.trim_start_matches(['*', '_']);
        if marks.len() == rest.len() || !marks.starts_with(|c: char| c.is_whitespace() || "\"'`\\".contains(c)) {
            return rest;
        }
        rest = marks;
    }
}

/// `line` past what begins an item of a list (`- `, `* `, `1. `).
fn past_marker(line: &str) -> &str {
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = if (1..=3).contains(&(line.len() - digits.len())) { digits.strip_prefix(['.', ')']) } else { line.strip_prefix(['-', '*', '+']) };
    after.filter(|after| after.starts_with(spaces)).map_or(line, |after| after.trim_start_matches(spaces))
}

/// What follows a separator, where one is next.
fn given_after(after: &str) -> Option<(&str, bool)> {
    let after = after.trim_start();
    if after.starts_with("::") || after.starts_with("==") {
        return None;
    }
    GIVES.iter().find_map(|(sign, assigns)| after.strip_prefix(sign).map(|rest| (rest, *assigns)))
}

/// Whether `named` is a word of its own though letters stand right before it:
/// where one begins (`apiKey`), or, if it is `given` something, all in capitals
/// (`APISECRET=`, not `MONKEY: `).
fn begins_word(before: &str, named: &str, given: bool) -> bool {
    let capital = |b: u8| b.is_ascii_uppercase();
    let after_capital = before.bytes().next_back().is_some_and(capital);
    let hump = named.bytes().next().is_some_and(capital) && (!after_capital || !named.as_bytes().get(1).copied().is_some_and(capital));
    hump || (named.bytes().all(capital) && after_capital && given)
}

/// Where a quote opens inside `word`, after a prefix (`r"x`, `$'x`,
/// `String::from("x`): not one that closes there, nor an apostrophe.
fn opens_within(word: &str) -> Option<usize> {
    const PREFIXES: &[&str] = &["r", "b", "u", "f", "e", "n", "x", "l", "br", "rb", "fr", "rf"];
    word.char_indices().filter(|(_, c)| QUOTES.contains(c)).find_map(|(at, quote)| {
        let before = word[..at].trim_end_matches('\\');
        let begins = word[at + quote.len_utf8()..].chars().next().is_some_and(|c| !CLOSERS.contains(&c) && !matches!(c, '\\' | ':' | '.'));
        // The letters right before it alone: never the whole word again.
        let run = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
        let apostrophe = matches!(quote, '\'' | '\u{2018}') && !run.is_empty() && !PREFIXES.iter().any(|prefix| prefix.eq_ignore_ascii_case(run));
        (begins && !apostrophe).then_some(before.len())
    })
}

impl Reader<'_> {
    fn spend(&mut self, looked: usize) {
        self.left = self.left.saturating_sub(looked + 1);
    }

    /// Where `sign` is next in `text`, as far as may still be looked.
    fn find(&mut self, text: &str, sign: &str) -> Option<usize> {
        let near = &text[..text.floor_char_boundary(self.left)];
        let at = near.find(sign);
        self.spend(at.unwrap_or(near.len()));
        at
    }

    /// `text` to the end of its line, or as much of it as is looked at.
    fn line<'a>(&mut self, text: &'a str) -> &'a str {
        let near = &text[..text.floor_char_boundary(LINE)];
        let line = &near[..near.find(['\n', '\r']).unwrap_or(near.len())];
        self.spend(line.len());
        line
    }

    /// The first word of `rest` on its line, none where the line ends first,
    /// and what comes after it.
    fn word<'a>(&mut self, rest: &'a str) -> (&'a str, &'a str) {
        let rest = rest.trim_start_matches(spaces);
        let near = &rest[..rest.floor_char_boundary(self.left)];
        let (word, after) = rest.split_at(near.find(char::is_whitespace).unwrap_or(near.len()));
        self.spend(word.len());
        (word, after.trim_start_matches(spaces))
    }

    /// Every argument that `text` writes out with a value, in the order they
    /// stand. Whether there was any.
    fn scan(&mut self, text: &str) -> bool {
        // Lowercase in ASCII alone, a text keeps its places.
        let lower = Zeroizing::new(text.to_ascii_lowercase());
        let bytes = lower.as_bytes();
        let listed = ["name", "kind"].iter().any(|key| lower.match_indices(key).any(|(at, _)| !lower[..at].ends_with(char::is_alphanumeric) && given_after(lower[at + key.len()..].trim_start_matches(ENDS)).is_some()));
        let (mut any, mut at, mut tag) = (false, 0, None);
        // Of a value read within another, only what it holds itself.
        let outer = std::mem::take(&mut self.unclosed);
        while at < bytes.len() {
            if self.left == 0 {
                // Made to be read over and over: sealed, and what it holds is
                // not known.
                self.taken.full = true;
                any = true;
                break;
            }
            match bytes[at] {
                b'<' => tag = Some(at),
                b'>' | b'\n' => tag = None,
                _ => {}
            }
            let (read, end) = if bytes[at..].starts_with(b"--") {
                let end = at + bytes[at..].iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')).count();
                (self.flag(text, at, end, listed), end)
            } else if bytes[at..].starts_with(HERE_STRING.as_bytes()) {
                let end = at + HERE_STRING.len();
                (self.given(&text[end..], Written { argued: true, listed, flag: true, args: true, below: Below::No }), end)
            } else if let Some(key) = VALUE_KEYS.iter().find(|key| bytes[at..].starts_with(key.as_bytes())) {
                let end = at + key.len();
                (self.key(text, at, end, tag, listed), end)
            } else {
                at += 1;
                continue;
            };
            at = match read {
                Read::Nothing => end,
                Read::Unread => {
                    any = true;
                    end
                }
                Read::Took(rest) => {
                    any = true;
                    tag = None;
                    end.max(text.len() - rest.len())
                }
            };
        }
        self.unclosed = outer;
        any
    }

    /// What the flag at `at` to `end` is given: `--value x`, `--api-key=x`,
    /// `--clientSecret x`, `["--value", "x"]`, or a list's next item.
    fn flag<'a>(&mut self, text: &'a str, at: usize, end: usize, listed: bool) -> Read<'a> {
        let name = &text[at..end];
        let args = ARGS_FLAGS.iter().any(|flag| flag.eq_ignore_ascii_case(name));
        // All of it is ASCII.
        let gives = |key: &&&str| {
            let (before, named) = name.split_at(name.len().saturating_sub(key.len()));
            named.eq_ignore_ascii_case(key) && (before.ends_with(['-', '_']) || begins_word(before, named, true))
        };
        let Some(key) = VALUE_KEYS.iter().find(gives).map(|key| key.len()).or(args.then_some(0)) else { return Read::Nothing };
        let after = &text[end..];
        let closed = after.trim_start_matches(['\\', '"', '\'', '`']);
        let next = closed.trim_start_matches(spaces);
        let quoted = after[..after.len() - closed.len()].contains(['"', '\'']);
        let item = text[..at].trim_end_matches(['"', '\'']).ends_with("- ");
        let (rest, below) = if let Some(rest) = next.strip_prefix(',').filter(|_| quoted) {
            (rest, Below::Line)
        } else if let Some(rest) = after.strip_prefix('=') {
            (rest, Below::No)
        } else if item && next.starts_with(['\n', '\r']) {
            (next, Below::Item)
        } else if after.starts_with(char::is_whitespace) || (quoted && next.len() < closed.len() && next.starts_with(['"', '\''])) {
            (next, Below::No)
        } else if key > 0 {
            // `--value: x` names it as any argument does.
            return self.key(text, end - key, end, None, listed);
        } else {
            return Read::Nothing;
        };
        self.given(rest, Written { argued: true, listed, flag: true, args, below })
    }

    /// What the argument named at `at` to `end` is given: after a sign, or in
    /// the element whose tag (open at `tag`) names it.
    fn key<'a>(&mut self, text: &'a str, at: usize, end: usize, tag: Option<usize>, listed: bool) -> Read<'a> {
        let (before, named, after) = (&text[..at], &text[at..end], &text[end..]);
        let closed = after.trim_start_matches(ENDS);
        let given = given_after(closed);
        if before.ends_with(char::is_alphanumeric) && !begins_word(before, named, given.is_some_and(|(_, assigns)| assigns || named != "KEY")) {
            return Read::Nothing;
        }
        let Some((rest, assigns)) = given else {
            // The whole of a word of its tag, not a part (`name="secret_store"`).
            let whole = after.starts_with(|c: char| c.is_whitespace() || matches!(c, '>' | '"' | '\'' | '\\'));
            return tag.filter(|_| whole).map_or(Read::Nothing, |open| self.element(text, open, end));
        };
        let quoted = after[..after.len() - closed.len()].contains(['"', '\'', '`']);
        let opens = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_').trim_end_matches(['\\', '"', '\'', '`', '*', '-', '>', ' ', '\t']);
        let argued = quoted || assigns || opens.is_empty() || opens.ends_with(['{', '(', '[', ',', ';', '\n']);
        self.given(rest, Written { argued, listed, flag: false, args: false, below: Below::Line })
    }

    /// The value of an XML element whose tag, open at `open`, names the
    /// argument that ends at `end` (`<parameter name="value">x</parameter>`).
    fn element<'a>(&mut self, text: &'a str, open: usize, end: usize) -> Read<'a> {
        let Some(closes) = self.line(&text[end..]).find('>') else { return Read::Nothing };
        let (tag, body) = (&text[open + 1..end + closes], &text[end + closes + 1..]);
        // A type (`Option<Token>`), or the end of an element.
        if text[..open].ends_with(char::is_alphanumeric) || tag.starts_with('/') || tag.ends_with('/') || tag.contains('<') {
            return Read::Nothing;
        }
        let name = tag.split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or_default();
        // Said by one of its words, or `<value>` itself: that is a
        // placeholder too, where nothing ends it. `<the new key>` always is.
        let said = tag.contains('=');
        if !said && name.len() < tag.len() {
            return Read::Nothing;
        }
        if let Some(data) = body.trim_start().strip_prefix("<![CDATA[") {
            let end = self.find(data, "]]>");
            return self.taken_whole(data, end.unwrap_or(data.len()));
        }
        let end = if self.unclosed.iter().any(|open| open == name) { None } else { self.find(body, &format!("</{name}")) };
        if end.is_none() && self.unclosed.len() < 64 {
            self.unclosed.push(name.to_owned());
        }
        match end {
            Some(end) => self.taken_whole(body, end),
            // Cut before its end.
            None if said => match self.given(body, Written { argued: true, listed: true, flag: false, args: false, below: Below::Line }) {
                Read::Nothing if !body.trim_start().is_empty() => Read::Unread,
                read => read,
            },
            None if !body.starts_with(|c: char| c.is_whitespace() || CLOSERS.contains(&c)) && has_digit(self.word(body).0) => self.given(body, Written { argued: true, listed: false, flag: false, args: false, below: Below::No }),
            None => Read::Nothing,
        }
    }

    /// All of `text` to `end`, but for a placeholder.
    fn taken_whole<'a>(&mut self, text: &'a str, end: usize) -> Read<'a> {
        let (value, rest) = text.split_at(end);
        if stands_for_one(value) {
            return Read::Nothing;
        }
        self.take(value.trim());
        Read::Took(rest)
    }

    /// What is given at the start of `rest`, or below it.
    fn given<'a>(&mut self, rest: &'a str, how: Written) -> Read<'a> {
        let here = unmarked(rest);
        if let Some(block) = self.block(here) {
            return block;
        }
        if !here.starts_with(['\n', '\r']) {
            return self.value(here, how, 0);
        }
        let next = here.trim_start();
        let item = past_marker(next);
        if how.flag {
            let there = match how.below {
                Below::No => false,
                Below::Line => true,
                Below::Item => item.len() < next.len(),
            };
            return if there { self.value(item, how, 0) } else { Read::Nothing };
        }
        let start = unmarked(item);
        let how = Written { argued: true, listed: false, ..how };
        if self.pairs(start, how) {
            // Read on from here: what they are given may hold more.
            return Read::Unread;
        }
        // A paragraph may well begin there, or the next argument: passed over
        // where it starts with a letter, but for the marks of an emphasis or a
        // bracket, and its first word is plain and not alone on its line, nor a
        // header's before a credential.
        let (word, after) = self.word(start);
        let ends = after.is_empty() || after.starts_with(['\n', '\r']);
        let lettered = |marks: &[char]| start.trim_start_matches(marks).starts_with(char::is_alphabetic);
        let names = lettered(&['*', '(']) && word.ends_with([':', '\u{ff1a}']);
        let said = word.trim_matches(|c: char| matches!(c, '*' | '_' | '(' | ')' | '.' | ',' | ';' | ':' | '!' | '?' | '\u{ff1a}' | '\u{2026}'));
        let plain = lettered(&['*', '_', '(']) && !said.is_empty() && said.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '\u{2019}'));
        let scheme = SCHEMES.contains(&said.to_ascii_lowercase().as_str()) && !ends && !names;
        let passed = if names { !(has_digit(word) && word.len() >= MIN_SECRET_LEN) } else { plain && !ends && !scheme };
        if passed {
            return Read::Nothing;
        }
        self.value(start, how, 0)
    }

    /// Takes note of what is given to the names in quotes or in bold that
    /// `rest` begins with, one after another (`"STRIPE_SK": "x"`), or under one
    /// (`"fields":`). Whether there is such a name: it is never taken for the
    /// value, whatever it is given, unless it looks like a credential (`"x":
    /// the new key`).
    fn pairs(&mut self, rest: &str, how: Written) -> bool {
        let Some(mut pair) = self.named(rest) else { return false };
        loop {
            let Named { name, prose, given } = pair;
            if looks_secret(name) {
                self.taken.keep(name);
            }
            let mut next = given;
            if !given.starts_with(['\n', '\r']) {
                let (values, quoted, held) = (self.taken.values.len(), self.taken.quoted.len(), self.taken.held);
                let (word, _) = self.word(given);
                // Said about a field (`` `replace`: true to write over one ``).
                let words = prose && word.starts_with(char::is_alphabetic) && !has_digit(word) && !SCHEMES.contains(&word.to_ascii_lowercase().as_str());
                let read = if words {
                    let line = self.line(given);
                    self.credentials(line);
                    Read::Nothing
                } else {
                    self.block(given).unwrap_or_else(|| self.value(given, how, 0))
                };
                if TOLD_KEYS.contains(&plain_key(name).as_str()) {
                    self.taken.forget(values, quoted, held);
                }
                let left = match read {
                    Read::Took(left) => left,
                    // Past a placeholder in quotes, or a kind of secret.
                    _ => match self.quote(given) {
                        Some(Quote::Closed(_, _, left)) => left,
                        _ => given,
                    },
                };
                // A block ends where a line begins.
                if given[..given.len() - left.len()].ends_with('\n') {
                    next = left;
                } else if let Some(more) = self.named_on(left) {
                    pair = more;
                    continue;
                } else {
                    // Whatever else its line says, a comment too.
                    next = self.find(left, "\n").map_or("", |end| &left[end..]);
                }
            }
            let at = past_marker(next.trim_start());
            self.spend(next.len() - at.len());
            let Some(more) = self.named(at) else { return true };
            pair = more;
        }
    }

    /// The next name that is given something on the line `left` begins with,
    /// past a comma.
    fn named_on<'a>(&mut self, left: &'a str) -> Option<Named<'a>> {
        // Most often right there.
        if let Some(more) = left.trim_start_matches(spaces).strip_prefix(',').and_then(|more| self.named(more)) {
            return Some(more);
        }
        let line = self.line(left);
        line.match_indices(',').find_map(|(at, _)| self.named(&left[at + 1..]))
    }

    /// The name in quotes, or in bold, that `text` begins with, where a sign
    /// after it gives it something: here, or on the lines below.
    fn named<'a>(&mut self, text: &'a str) -> Option<Named<'a>> {
        let text = unmarked(text);
        let (name, prose, left) = if let Some(quote) = self.quote(text) {
            let Quote::Closed(name, _, left) = quote else { return None };
            (name.trim_end_matches('\\'), text.trim_start_matches('\\').starts_with('`'), left.trim_start_matches(['*', '_']))
        } else {
            let body = text.trim_start_matches(['*', '_']);
            let marks = &text[..text.len() - body.len()];
            if marks.is_empty() {
                return None;
            }
            let (name, left) = (self.line(body).split_once(marks)?.0, body);
            let left = &left[name.len() + marks.len()..];
            // `**Name:** x`.
            if let Some(name) = name.strip_suffix([':', '\u{ff1a}']).filter(|name| !name.is_empty()) {
                return Some(Named { name, prose: true, given: unmarked(left) });
            }
            (name, true, left)
        };
        if name.is_empty() || name.contains(['\n', '\r']) || left.trim_start_matches(spaces).starts_with(['\n', '\r']) {
            return None;
        }
        given_after(left).map(|(given, _)| Named { name, prose, given: unmarked(given) })
    }

    /// A value of YAML's on the lines below (`value: |`): all of it.
    fn block<'a>(&mut self, here: &'a str) -> Option<Read<'a>> {
        let marks = here.strip_prefix(['|', '>'])?.trim_start_matches(|c: char| matches!(c, '+' | '-') || c.is_ascii_digit());
        let first = self.line(marks);
        let below = &marks[first.len()..];
        if !(first.trim().is_empty() || first.trim_start().starts_with('#')) || !(below.is_empty() || below.starts_with(['\n', '\r'])) {
            return None;
        }
        let deep = |line: &str| line.len() - line.trim_start().len();
        let text = below.trim_start_matches(['\n', '\r']);
        let (mut end, mut least) = (0, None);
        for line in text.split_inclusive('\n') {
            if !line.trim().is_empty() {
                match least {
                    None => least = Some(deep(line)),
                    Some(0) => break,
                    Some(least) if deep(line) < least => break,
                    Some(_) => {}
                }
            }
            end += line.len();
        }
        self.spend(end);
        let (value, rest) = text.split_at(end);
        // The next argument, where nothing is given.
        if least.is_none() || (least == Some(0) && value.split_whitespace().next().is_some_and(|word| word.ends_with(':'))) {
            return Some(Read::Unread);
        }
        if stands_for_one(value) {
            return Some(Read::Nothing);
        }
        let mut lines = Zeroizing::new(String::with_capacity(value.len()));
        for line in value.trim().lines() {
            if !lines.is_empty() {
                lines.push('\n');
            }
            lines.push_str(line.trim());
        }
        self.take(&lines);
        Some(Read::Took(rest))
    }

    /// The value at the start of `rest`, on its line. Nothing but one of the
    /// three things [`Read::Nothing`] says is passed over; what is left that
    /// cannot be read seals its text all the same.
    fn value<'a>(&mut self, rest: &'a str, how: Written, hops: usize) -> Read<'a> {
        let rest = unmarked(rest);
        if hops > 4 {
            return Read::Unread;
        }
        if rest.is_empty() || rest.starts_with(['\n', '\r', ',', ';', ')', '}', ']']) || rest.starts_with(SEALED) || rest.starts_with(REDACTED) {
            return Read::Nothing;
        }
        if rest.starts_with("-----BEGIN") {
            let Some(end) = self.find(rest, "-----END") else { return Read::Unread };
            let end = end + self.line(&rest[end..]).len();
            return self.taken_whole(rest, end);
        }
        if let Some(said) = rest.strip_prefix("/*") {
            return self.find(said, "*/").map_or(Read::Unread, |end| self.value(&said[end + 2..], how, hops + 1));
        }
        if let Some(read) = self.quoted(rest, how) {
            return read;
        }
        let line = self.line(rest);
        if let Some((name, _)) = line.strip_prefix('<').and_then(|line| line.split_once('>')) {
            let body = &rest[name.len() + 2..];
            // `<code>x</code>`, about the value.
            let end = line[name.len() + 2..].find("</").filter(|end| *end > 0 && line[name.len() + 2 + end + 2..].starts_with(name.split(spaces).next().unwrap_or_default()));
            if let Some(end) = end {
                return self.taken_whole(body, end);
            }
            if stands_for_one(&rest[..name.len() + 2]) {
                return Read::Nothing;
            }
            self.take(name);
            return Read::Took(body);
        }
        if let Some((name, _)) = line.strip_prefix("{{").and_then(|line| line.split_once("}}")) {
            let end = name.len() + 4;
            if stands_for_one(&rest[..end]) {
                return Read::Nothing;
            }
            self.take(name.trim());
            return Read::Took(&rest[end..]);
        }
        if line.starts_with("${") {
            return if line.find('}').is_some_and(|end| stands_for_one(&line[..=end])) { Read::Nothing } else { Read::Unread };
        }
        if rest.starts_with(['{', '[']) {
            let mut reads = serde_json::Deserializer::from_str(&rest[..rest.floor_char_boundary(self.left)]).into_iter::<Value>();
            let first = reads.next();
            let end = reads.byte_offset();
            self.spend(end);
            if let Some(Ok(mut read)) = first {
                let left = &rest[end..];
                if left.is_empty() || left.starts_with(|c: char| c.is_whitespace() || CLOSERS.contains(&c) || matches!(c, '.' | '\\' | '<' | '*')) {
                    let none = gives_none(&read);
                    if !none {
                        self.note(&read, how);
                    }
                    wipe_json(&mut read);
                    return if none { Read::Nothing } else { Read::Took(left) };
                }
            }
            // Another language's. An object's values may be read by names of
            // their own.
            let inner = rest[1..].trim_start();
            if let Some(quote) = self.quote(inner) {
                let names = matches!(quote, Quote::Closed(_, _, left) if rest.starts_with('{') && left.trim_start().starts_with([':', '=']));
                return if names { Read::Unread } else { self.quoted(inner, how).unwrap_or(Read::Unread) };
            }
            if rest.starts_with('{') {
                return Read::Unread;
            }
        }
        // Its type is said first (`value: &str = "x"`).
        if let Some(at) = line.find("= ").filter(|at| *at < 48 && line[..*at].ends_with([' ', ':']) && !line[..*at].contains(['"', '`', ','])) {
            let said = unmarked(&rest[at + 2..]);
            if said.trim_start_matches('\\').starts_with(QUOTES) || opens_within(self.word(said).0).is_some() {
                return self.value(said, how, hops + 1);
            }
        }
        let (word, after) = self.word(rest);
        if !word.contains(char::is_alphanumeric) {
            // Dots stand for one; past a dash or an arrow, it may come.
            return if word.contains(['.', '\u{2026}']) { Read::Nothing } else { self.value(after, how, hops + 1) };
        }
        if let Some(at) = opens_within(word) {
            let prefix = word[..at].trim_matches(|c: char| !c.is_alphanumeric());
            match self.quoted(&rest[at..], how) {
                None | Some(Read::Nothing) => {}
                Some(read) => {
                    if looks_secret(prefix) {
                        self.taken.keep(prefix);
                    }
                    return read;
                }
            }
        }
        self.plain(rest, word, after, how, hops)
    }

    /// A value in quotes, or in pieces of them put together (`'a' + 'b'`).
    fn quoted<'a>(&mut self, rest: &'a str, how: Written) -> Option<Read<'a>> {
        let (mut inner, mut slashes, mut left) = match self.quote(rest)? {
            Quote::Closed(inner, slashes, left) => (inner, slashes, left),
            Quote::Open(inner) => {
                let said = inner.trim().trim_end_matches('\u{2026}');
                if said.contains(char::is_whitespace) {
                    let (word, _) = self.word(said);
                    if looks_secret(word) {
                        self.taken.keep_start(word);
                    }
                } else {
                    self.taken.keep_start(said);
                }
                return Some(Read::Unread);
            }
        };
        let (mut any, mut pieces, mut joined) = (false, 0, Zeroizing::new(String::new()));
        loop {
            pieces += 1;
            let text = inner.trim();
            let text = text.strip_suffix(&"\\".repeat(slashes)).unwrap_or(text);
            joined.push_str(inner);
            // Said of the tool itself, of a kind of secret, or a header's
            // word before what comes next.
            let none = stands_for_one(text) || (how.flag && text.starts_with("--")) || text == STORE_TOOL || text == "secret.store" || SecretKind::parse(text).is_some();
            if !none && !SCHEMES.contains(&text.to_ascii_lowercase().as_str()) {
                any = true;
                if !self.json(text, how) {
                    self.take(text);
                }
            }
            let next = left.trim_start().strip_prefix('+').map(str::trim_start);
            match next.filter(|_| pieces < 16).and_then(|next| self.quote(next)) {
                Some(Quote::Closed(more, by, after)) => (inner, slashes, left) = (more, by, after),
                Some(Quote::Open(_)) => return Some(Read::Unread),
                None => {
                    // Put together with what is not written here.
                    let more = next.is_some() || (!any && SCHEMES.contains(&joined.trim().to_ascii_lowercase().as_str()));
                    if any && pieces > 1 {
                        self.take(&joined);
                    }
                    return Some(if any { Read::Took(left) } else if more { Read::Unread } else { Read::Nothing });
                }
            }
        }
    }

    /// The quotes `rest` opens with: single, doubled, by threes or a fenced
    /// block. A quote that is escaped once more than the one it opened with is
    /// part of it.
    fn quote<'a>(&mut self, rest: &'a str) -> Option<Quote<'a>> {
        let open = rest.trim_start_matches('\\');
        let slashes = rest.len() - open.len();
        let quote = open.chars().next().filter(|c| QUOTES.contains(c) || *c == '~')?;
        let closed = |inner: &'a str, end: Option<usize>, by: usize| end.map_or(Quote::Open(inner), |end| Quote::Closed(&inner[..end], slashes, &inner[end + by..]));
        if let Some(close) = match quote {
            '\u{201c}' => Some("\u{201d}"),
            '\u{2018}' => Some("\u{2019}"),
            _ => None,
        } {
            let inner = &open[quote.len_utf8()..];
            let end = self.find(inner, close);
            return Some(closed(inner, end, close.len()));
        }
        let one = format!("{}{quote}", &rest[..slashes]);
        let mut run = 0;
        let mut inner = rest;
        while let Some(more) = inner.strip_prefix(one.as_str()).filter(|_| run < 3) {
            (run, inner) = (run + 1, more);
        }
        if run >= 3 {
            let fence = one.repeat(3);
            if matches!(quote, '`' | '~') {
                // What a fence says of its language is no part of it.
                let said = self.line(inner);
                let below = inner[said.len()..].trim_start_matches('\r');
                let said = said.trim().to_ascii_lowercase();
                if below.starts_with('\n') && (said.is_empty() || LANGUAGES.contains(&said.as_str())) {
                    inner = &below[1..];
                }
            }
            let end = self.find(inner, &fence);
            return Some(closed(inner, end, fence.len()));
        }
        if quote == '~' {
            return None;
        }
        if run == 2 {
            if inner.is_empty() || inner.starts_with(|c: char| c.is_whitespace() || CLOSERS.contains(&c) || matches!(c, '+' | '.' | ':' | '\\' | '<')) {
                return Some(Quote::Closed("", slashes, inner));
            }
            let two = one.repeat(2);
            let end = self.line(inner).find(&two);
            return Some(closed(inner, end, two.len()));
        }
        let sign = quote.to_string();
        let mut from = 0;
        while let Some(at) = self.find(&inner[from..], &sign) {
            let end = from + at;
            let before = inner[..end].len() - inner[..end].trim_end_matches('\\').len();
            if before % (2 * slashes + 2) == slashes {
                return Some(closed(inner, Some(end), 1));
            }
            from = end + 1;
        }
        Some(Quote::Open(inner))
    }

    /// Takes note of `text` where it is JSON, escaped however often. Whether
    /// it was.
    fn json(&mut self, text: &str, how: Written) -> bool {
        if !text.starts_with(['{', '[']) {
            return false;
        }
        let mut said = Zeroizing::new(text.to_owned());
        for _ in 0..4 {
            if let Ok(mut read @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(&said) {
                self.note(&read, how);
                wipe_json(&mut read);
                return true;
            }
            if !said.contains('\\') {
                break;
            }
            said = Zeroizing::new(unslashed(&said));
        }
        false
    }

    fn note(&mut self, read: &Value, how: Written) {
        if how.args {
            self.taken.note_args(read);
        } else {
            self.taken.note_value(read);
        }
    }

    /// A value with nothing about it: the first `word` of `rest`. Nothing but
    /// its look tells it from a word.
    fn plain<'a>(&mut self, rest: &'a str, word: &'a str, after: &'a str, how: Written, hops: usize) -> Read<'a> {
        let bare = word.trim_start_matches(['*', '(', '[', '{', '<', '|', '~']);
        let cut = bare.split(CLOSERS).next().unwrap_or_default();
        let said = cut.trim_end_matches(['.', '\u{2026}', ':', '?', '\\', '*']);
        let core = said.trim_matches(['_', '*', '~']);
        if stands_for_one(cut) || (how.flag && word.starts_with("--")) {
            return Read::Nothing;
        }
        // A header's word before the credential.
        if SCHEMES.contains(&core.to_ascii_lowercase().as_str()) && !after.is_empty() {
            match self.value(after, Written { below: Below::No, ..how }, hops + 1) {
                Read::Nothing => {}
                read => return read,
            }
        }
        // `!!str x`, `&anchor x`.
        if core.starts_with(['!', '&']) && !after.is_empty() {
            match self.value(after, Written { below: Below::No, ..how }, hops + 1) {
                Read::Nothing => {}
                read => return read,
            }
        }
        let digit = has_digit(core);
        if SecretKind::parse(core).is_some() || (names_store(core) && !digit && core.len() <= 40) {
            return Read::Nothing;
        }
        if core.is_empty() {
            return Read::Unread;
        }
        if !core.trim_end_matches('!').chars().all(|c| c.is_alphabetic() || c == '\u{2019}') {
            if cut.ends_with('\u{2026}') || cut.ends_with("...") {
                self.taken.keep_start(said);
                return Read::Unread;
            }
            // Too short to be told from a count, where no argument stands.
            if !(how.argued || core.len() >= 4) {
                return Read::Unread;
            }
            let mut left = after;
            if digit || !core.contains(['<', '>', '(', '&', '!']) {
                // One of its own characters may be what ends a list's item.
                let whole = bare.trim_end_matches(['.', ',', ';', ':', ')', '}', ']', '"', '\'', '`', '*', '|']);
                let inside = whole.len() > cut.len() && !whole[cut.len()..].contains([':', '=', '"', '\'', '`']);
                let taken = if inside { whole } else { said };
                self.take(taken);
                left = &rest[word.len() - bare.len() + taken.len()..];
                if core.len() < said.len() && core.len() >= 4 {
                    self.taken.keep(core);
                }
            }
            return Read::Took(left);
        }
        let long = core.len() >= MIN_SECRET_LEN;
        if how.flag {
            // `--value and --name`: words about the flags.
            if matches!(core, "and" | "or" | "with" | "for" | "to" | "from" | "then" | "is" | "as") {
                return Read::Nothing;
            }
            // A short one ends the line, or the flag's part of it.
            let ends = &bare[said.len()..];
            let last = if ends.is_empty() { after.is_empty() || after.starts_with(['\n', '\r', '-', '|', '&']) } else { ends.starts_with(['"', '\'', '`', ')', ']']) };
            if long || last {
                self.take(said);
                return Read::Took(after);
            }
            return Read::Nothing;
        }
        let line = self.line(rest);
        if how.argued && long {
            // Letters alone: all that is said there, one word or a phrase.
            let all = line.split([',', ';', ')', '}', ']']).next().unwrap_or_default();
            let phrase = all.trim_matches(['*', '(', '[', '{', '<', '|', '~', ' ', '\t', '.', '"', '\'', '`', '\\']);
            if how.listed || !phrase.contains(char::is_whitespace) {
                self.take(phrase);
                let core = phrase.trim_matches('_');
                if core.len() < phrase.len() {
                    self.taken.keep(core);
                }
                return Read::Took(&rest[all.len()..]);
            }
        }
        // Words, but for a credential among them.
        if self.credentials(line) { Read::Took(after) } else { Read::Nothing }
    }

    /// Takes note of each word of `line` that looks like a credential. Whether
    /// one does.
    fn credentials(&mut self, line: &str) -> bool {
        let mut any = false;
        for word in line.split_whitespace() {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            if looks_secret(word) {
                self.taken.keep(word);
                any = true;
            }
        }
        any
    }

    /// Takes note of a value, as it is written, and as it reads, escaped
    /// however often; of one on several lines, each that is long enough alone.
    /// It may write arguments of its own (a block, a query): those are read in
    /// it, no deeper than [`READS`].
    fn take(&mut self, text: &str) {
        self.spend(text.len());
        let mut said = Zeroizing::new(text.to_owned());
        for _ in 0..4 {
            self.taken.keep(&said);
            // One that holds a quote of its own may be said without.
            let inner = said.trim_matches(['\\', '"', '\'', '`']);
            if inner.len() >= MIN_SECRET_LEN {
                self.taken.keep(inner);
            }
            if said.contains('\n') {
                for line in said.lines().map(str::trim).filter(|line| line.len() >= MIN_SECRET_LEN) {
                    if self.taken.full {
                        return;
                    }
                    self.taken.keep(line);
                }
            }
            if !said.contains('\\') {
                break;
            }
            said = Zeroizing::new(unslashed(&said));
        }
        // `Bearer x`: said without its scheme too.
        if let Some((scheme, value)) = text.split_once(spaces) {
            if SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) && value.trim().len() >= MIN_SECRET_LEN {
                self.taken.keep(value.trim());
            }
        }
        if self.deep < READS && text.contains(['\n', ':', '=', '-']) {
            self.deep += 1;
            self.scan(text);
            self.deep -= 1;
        }
    }
}

/// `text` read as the JSON object or list it is, where it may hold a call
/// (or, `of_store`, is what one was given).
fn read_json(text: &str, of_store: bool) -> Option<Value> {
    // A name may be written with escapes, which only reading it tells.
    if !(of_store || names_store(text) || text.contains("\\u")) || !text.trim_start().starts_with(['{', '[', '"']) {
        return None;
    }
    match serde_json::from_str::<Value>(text).ok()? {
        // Written as text twice over.
        Value::String(inner) => read_json(&inner, of_store),
        value @ (Value::Object(_) | Value::Array(_)) => Some(value),
        _ => None,
    }
}

/// `value` as text: what was sealed whole is only that.
fn as_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// Whether any string or key in `value` names the tool.
fn mentions(value: &Value) -> bool {
    match value {
        Value::String(text) => names_store(text),
        Value::Array(list) => list.iter().any(mentions),
        Value::Object(map) => map.iter().any(|(key, value)| names_store(key) || mentions(value)),
        _ => false,
    }
}

/// What was sealed, for finding it said again elsewhere in the same piece.
/// Wiped when dropped.
#[derive(Default)]
struct Taken {
    /// Values, each scrubbed out of any text that says it.
    values: Vec<String>,
    /// What the quotes of a text sealed whole held, any of which may be the
    /// value, or the start of it: a text that says one is sealed whole.
    quoted: Vec<String>,
    /// A script that names the tool was among it: what it printed or gave
    /// back may be the value.
    scripted: bool,
    /// A call that keeps a secret was among it. Its folded line, and a line
    /// beside it in its script, says no hint of what it was given or gave
    /// back: the node leaves it out of such a call too (its `entries.rs`).
    kept: bool,
    /// What is read is what a subagent is asked: words, under any name but a
    /// script's or a call's arguments'. Those that write a call out are found
    /// as a prompt's are ([`Taken::seal_prompts`]).
    prose: bool,
    /// How many bytes the values and the quoted hold together.
    held: usize,
    /// There was more than is kept ([`MOST_KEPT`], [`MOST_BYTES`]), or more
    /// than was read: what may say it is sealed whole.
    full: bool,
}

/// The most values, and the most bytes of them, kept of what was sealed
/// together. Each is looked for in some twenty forms.
const MOST_KEPT: usize = 512;
const MOST_BYTES: usize = 256 * 1024;

impl Drop for Taken {
    fn drop(&mut self) {
        self.values.iter_mut().chain(&mut self.quoted).for_each(Zeroize::zeroize);
    }
}

impl Taken {
    /// Keeps a value once, where there is room: nothing is copied before that
    /// is known.
    fn keep(&mut self, value: &str) {
        if !value.is_empty() && !self.values.iter().any(|kept| kept == value) && self.room(value.len()) {
            self.values.push(value.to_owned());
        }
    }

    /// Keeps what may be the value, or the start of it: a text that says it is
    /// sealed whole. One too short says nothing.
    fn keep_start(&mut self, held: &str) {
        if held.len() >= MIN_SECRET_LEN && !self.quoted.iter().any(|kept| kept == held) && self.room(held.len()) {
            self.quoted.push(held.to_owned());
        }
    }

    fn room(&mut self, bytes: usize) -> bool {
        self.full |= self.values.len() + self.quoted.len() >= MOST_KEPT || self.held + bytes > MOST_BYTES;
        if !self.full {
            self.held += bytes;
        }
        !self.full
    }

    /// Lets go of what was kept since there were so many `values` and
    /// `quoted`, of `held` bytes together.
    fn forget(&mut self, values: usize, quoted: usize, held: usize) {
        self.values.drain(values..).chain(self.quoted.drain(quoted..)).for_each(|mut kept| kept.zeroize());
        self.held = held;
    }

    /// Whether there is nothing to look for.
    fn is_empty(&self) -> bool {
        self.values.is_empty() && self.quoted.is_empty() && !self.full
    }

    /// Takes note of the strings and numbers in `value`, and of those a
    /// string of JSON (a login's payload) holds.
    fn note(&mut self, value: &Value, depth: usize) {
        match value {
            Value::String(text) if text != SEALED => {
                if depth < 4 {
                    if let Ok(mut inner @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(text) {
                        self.note(&inner, depth + 1);
                        wipe_json(&mut inner);
                    }
                }
                self.keep(text);
            }
            Value::Number(number) => self.keep(&number.to_string()),
            Value::Array(list) => list.iter().for_each(|value| self.note(value, depth)),
            Value::Object(map) => map.iter().filter(|(key, _)| !TOLD_KEYS.contains(&key.as_str())).for_each(|(_, value)| self.note(value, depth)),
            _ => {}
        }
    }

    /// Takes note of what each pair of quotes in `text` holds, the last with
    /// no end where it was cut, and of each flag's value: never the words
    /// every call says, nor what it names the secret.
    fn note_quoted(&mut self, text: &str) {
        let mut keep = |held: &str| {
            let held = held.trim_end_matches('\u{2026}').trim_matches('\\').trim();
            let key = plain_key(held);
            let key = key.as_str();
            let known = names_store(held) || SecretKind::parse(held).is_some() || NAME_KEYS.contains(&key) || ARGS_KEYS.contains(&key) || matches!(key, "value" | "kind" | "label" | "replace");
            if !known {
                self.keep_start(held);
            }
        };
        for quote in ['"', '\'', '`'] {
            let parts: Vec<&str> = text.split(quote).collect();
            for (at, held) in parts.iter().enumerate().skip(1) {
                // `name: "acme/api"`, or `"name": "acme/api"`.
                let before = parts[at - 1].trim_end_matches([':', '=', '\\', ' ']);
                let key = if before.trim().is_empty() && at > 1 { parts[at - 2].trim_matches('\\') } else { before };
                let names = key.strip_suffix("name").is_some_and(|before| !before.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
                if !names {
                    keep(held);
                }
            }
        }
        let mut words = text.split_whitespace();
        while let Some(word) = words.next() {
            if let Some(flag) = word.strip_prefix("--").filter(|flag| !flag.starts_with("name")) {
                keep(flag.split_once('=').map_or_else(|| words.clone().next().unwrap_or_default(), |(_, given)| given));
            }
        }
    }

    /// Takes note of what a question, or an option, may say the value by: what
    /// its quotes hold, each word with a digit in it, and, of an option or
    /// what is written ahead (`whole`), all of it.
    fn note_asked(&mut self, text: &str, whole: bool) {
        self.note_quoted(text);
        let words = text.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()));
        words.filter(|word| word.len() >= MIN_SECRET_LEN && has_digit(word)).for_each(|word| self.keep(word));
        if whole && text.trim().len() >= MIN_SECRET_LEN {
            self.keep(text.trim());
        }
    }

    /// Takes note of the value `text`, words that may name the tool, writes out
    /// as an argument's: after its name and a sign (`value: x`, `VALUE=x`,
    /// `{"value": "x"}`), after a flag (`--value x`), or in an element of its
    /// name. Whether it writes one: what cannot be read is one still, with
    /// nothing noted. Words about the tool write none (`keep the new token with
    /// secret_store`): a prompt is mostly those, and is to stay readable.
    fn note_written(&mut self, text: &str) -> bool {
        if !names_store(text) {
            return false;
        }
        if let Some(mut read) = read_json(text, true) {
            let any = self.note_tree(&read, 0);
            wipe_json(&mut read);
            if any {
                return true;
            }
        }
        self.note_text(text)
    }

    /// Takes note of JSON where a value goes: of a schema, not the words it
    /// describes one by.
    fn note_value(&mut self, value: &Value) {
        match value {
            Value::Object(map) if is_schema(map) => {
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("properties", Value::Object(each)) => each.values().for_each(|value| self.note_value(value)),
                        ("items" | "additionalProperties", value) => self.note_value(value),
                        (key, _) if SCHEMA_WORDS.contains(&key) => {}
                        (_, value) => self.note(value, 0),
                    }
                }
            }
            value => self.note(value, 0),
        }
    }

    /// The same of what JSON in a text holds.
    fn note_tree(&mut self, value: &Value, depth: usize) -> bool {
        match value {
            Value::String(text) => {
                if let Some(mut read) = read_json(text, true).filter(|_| depth < 4) {
                    let any = self.note_tree(&read, depth + 1);
                    wipe_json(&mut read);
                    if any {
                        return true;
                    }
                }
                self.note_text(text)
            }
            Value::Array(list) => list.iter().fold(false, |any, value| any | self.note_tree(value, depth)),
            Value::Object(map) => map.iter().fold(false, |any, (key, value)| {
                let key = plain_key(key);
                any | match value {
                    Value::Null | Value::Bool(_) => false,
                    Value::String(text) if stands_for_one(text) => false,
                    value if gives_none(value) => false,
                    value if VALUE_KEYS.iter().any(|name| key.ends_with(name)) => {
                        self.note_value(value);
                        true
                    }
                    value => self.note_tree(value, depth),
                }
            }),
            _ => false,
        }
    }

    /// The same of words: with their breaks where those are written as escapes,
    /// and as they are, since a value may hold a backslash of its own.
    fn note_text(&mut self, text: &str) -> bool {
        let text = Zeroizing::new(if text.contains("\\u") { unescaped(text) } else { text.to_owned() });
        let broken = Zeroizing::new(with_breaks(&text));
        let mut reader = Reader { left: text.len().saturating_mul(LOOKS).saturating_add(LOOKS_LEAST), taken: self, deep: 0, unclosed: Vec::new() };
        let any = reader.scan(&broken);
        if *broken == *text {
            return any;
        }
        any | reader.scan(&text)
    }

    /// Takes note of a call's own arguments, but for what names the secret.
    fn note_args(&mut self, args: &Value) {
        let Value::Object(map) = args else { return self.note(args, 0) };
        for (key, value) in map {
            let plain = plain_key(key);
            let plain = plain.as_str();
            if ARGS_KEYS.contains(&plain) {
                self.note_args(value);
            } else if !(KEPT_TEXT.contains(&plain) || plain == KEPT_FLAG || NAME_KEYS.contains(&plain) || ENVELOPE_KEYS.contains(&plain)) {
                self.note(value, 0);
            }
        }
    }

    /// What a question's tool was given, where any of it names the tool: every
    /// word of it, its questions, headers, options and what they say, but a
    /// plain yes or no. An answer may be under the question's own words
    /// (Claude Code's `answers`): a key that is words, or names the tool, is
    /// sealed too.
    fn seal_asked(&mut self, value: &mut Value) {
        match value {
            Value::String(text) if text == SEALED || is_plain_option(text) => {}
            Value::String(text) => {
                if let Some(mut read) = read_json(text, true) {
                    self.seal_asked(&mut read);
                    text.zeroize();
                    *text = as_text(&read);
                    wipe_json(&mut read);
                    return;
                }
                self.note_asked(text, true);
                text.zeroize();
                *text = SEALED.to_owned();
            }
            Value::Number(_) => self.seal(value),
            Value::Array(list) => list.iter_mut().for_each(|value| self.seal_asked(value)),
            Value::Object(map) => {
                let words = |key: &str| !identifier(key) || names_store(key);
                if map.keys().any(|key| words(key)) {
                    for (at, (mut key, value)) in std::mem::take(map).into_iter().enumerate() {
                        if words(&key) {
                            self.note_asked(&key, true);
                            key.zeroize();
                            key = format!("Question {} {SEALED}", at + 1);
                        }
                        map.insert(key, value);
                    }
                }
                map.values_mut().for_each(|value| self.seal_asked(value));
            }
            Value::Bool(_) | Value::Null => {}
        }
    }

    /// An object that names a question's tool as what it calls: all it was
    /// given, where any of that names the vault's. Whether any did.
    fn seal_question_call(&mut self, map: &mut Map<String, Value>) -> bool {
        let given = |key: &str| {
            let plain = plain_key(key);
            !(NAME_KEYS.contains(&plain.as_str()) || ENVELOPE_KEYS.contains(&plain.as_str()) || key == "kind")
        };
        if !names_question(map) || !map.iter().any(|(key, value)| given(key) && mentions(value)) {
            return false;
        }
        map.iter_mut().filter(|(key, _)| given(key)).for_each(|(_, value)| self.seal_asked(value));
        true
    }

    /// `value` sealed whole, its strings noted and wiped.
    fn seal(&mut self, value: &mut Value) {
        if value.as_str() == Some(SEALED) || value.is_null() {
            return;
        }
        self.note(value, 0);
        wipe_json(value);
        *value = Value::String(SEALED.to_owned());
    }

    /// A text sealed whole: a script, or a call cut short, whose value could
    /// be any part of it.
    fn seal_text(&mut self, text: &mut String) {
        if text != SEALED {
            self.note_quoted(text);
            text.zeroize();
            *text = SEALED.to_owned();
        }
    }

    /// A subagent's title, alone or as its call is named (`Agent: <title>`),
    /// sealed where it may give the tool a value: a few words are soon told from
    /// none, so by any word an argument goes by. Of those, only a value written
    /// out is noted: what else it says (a name in quotes) is no secret, and is
    /// not to be looked for in a prompt. Whether it was.
    fn seal_task(&mut self, said: &mut String) -> bool {
        let (named, task) = said.strip_prefix(SPAWN_NAME).map_or(("", said.as_str()), |task| (SPAWN_NAME, task));
        if !(gives_store(task) | self.note_written(task)) {
            return false;
        }
        said.zeroize();
        *said = format!("{named}{SEALED}");
        true
    }

    /// The same of what is shown of a subagent, and of those under it.
    fn seal_run(&mut self, run: &mut SubagentRun) -> bool {
        let any = self.seal_task(&mut run.task);
        run.children.iter_mut().fold(any, |any, child| any | self.seal_run(child))
    }

    /// A prompt, sealed whole where it writes the call out with its value
    /// ([`Taken::note_written`]). Whether it did.
    fn seal_prompt(&mut self, text: &mut String) -> bool {
        let any = self.note_written(text);
        if any {
            text.zeroize();
            *text = SEALED.to_owned();
        }
        any
    }

    /// Every prompt in what a subagent was given, under whatever key.
    fn seal_prompts(&mut self, value: &mut Value) -> bool {
        match value {
            Value::String(text) => self.seal_prompt(text),
            Value::Array(list) => list.iter_mut().fold(false, |any, value| any | self.seal_prompts(value)),
            Value::Object(map) => map.values_mut().fold(false, |any, value| any | self.seal_prompts(value)),
            _ => false,
        }
    }

    /// What a subagent was given: any call of the tool in it, its title, and
    /// each prompt; then what those gave, out of the rest. Whether any was.
    fn seal_spawned(&mut self, input: &mut Value) -> bool {
        if let Value::String(text) = input {
            if let Some(mut read) = read_json(text, true) {
                let any = self.seal_spawned(&mut read);
                if any {
                    self.clean_spawned(&self.scrubber(), &mut read);
                    text.zeroize();
                    *text = as_text(&read);
                }
                wipe_json(&mut read);
                return any;
            }
            // Cut short, it may have lost what tells its words from a call.
            if cut_short(text) && names_store(text) {
                self.note_written(text);
                self.seal_text(text);
                return true;
            }
            return self.seal_prompt(text);
        }
        self.prose = true;
        let mut any = self.seal_calls(input, 0);
        self.prose = false;
        for key in ["description", "title"] {
            if let Some(Value::String(title)) = input.get_mut(key) {
                any |= self.seal_task(title);
            }
        }
        any | self.seal_prompts(input)
    }

    /// What was taken, out of a subagent's title or task: also a value too short
    /// to be looked for in a longer text. `scrubber` is this one's own, made
    /// once for all that is cleaned of it.
    fn clean_task(&self, scrubber: &Scrubber<'_>, said: &mut String) {
        let (named, task) = said.strip_prefix(SPAWN_NAME).map_or(("", said.as_str()), |task| (SPAWN_NAME, task));
        let mut task = task.to_owned();
        scrubber.text(&mut task);
        self.seal_short(&mut task);
        let clean = format!("{named}{task}");
        task.zeroize();
        said.zeroize();
        *said = clean;
    }

    /// The same of what is shown of a subagent, and of those under it.
    fn clean_run(&self, scrubber: &Scrubber<'_>, run: &mut SubagentRun) {
        self.clean_task(scrubber, &mut run.task);
        run.children.iter_mut().for_each(|child| self.clean_run(scrubber, child));
    }

    /// What was taken, out of the call that starts a subagent.
    fn clean_spawn(&self, call: &mut Value) {
        let scrubber = self.scrubber();
        for key in ["name", "tool"] {
            if let Some(Value::String(name)) = call.get_mut(key).filter(|name| name.as_str().is_some_and(|name| name.starts_with(SPAWN_NAME))) {
                self.clean_task(&scrubber, name);
            }
        }
        if let Some(input) = call.get_mut("input") {
            self.clean_spawned(&scrubber, input);
        }
    }

    /// What was taken, out of all a subagent was given, under whatever key: a
    /// value too short to be looked for elsewhere too.
    fn clean_spawned(&self, scrubber: &Scrubber<'_>, input: &mut Value) {
        self.clean_by(scrubber, input);
        self.clean_words(scrubber, input);
    }

    fn clean_words(&self, scrubber: &Scrubber<'_>, value: &mut Value) {
        match value {
            Value::String(text) => {
                let Some(mut read) = read_json(text, true) else { return self.seal_short(text) };
                let mut was = read.clone();
                self.clean_spawned(scrubber, &mut read);
                if read != was {
                    text.zeroize();
                    *text = as_text(&read);
                }
                wipe_json(&mut read);
                wipe_json(&mut was);
            }
            Value::Array(list) => list.iter_mut().for_each(|value| self.clean_words(scrubber, value)),
            Value::Object(map) => {
                let kind = |key: &str, value: &Value| key == "kind" && value.as_str().is_some_and(|kind| SecretKind::parse(kind).is_some());
                map.iter_mut().filter(|(key, value)| !kind(key, value)).for_each(|(_, value)| self.clean_words(scrubber, value));
            }
            _ => {}
        }
    }

    /// The call's own arguments, sealed but for what names it. Sent as
    /// text, sealed whole.
    fn seal_args(&mut self, args: &mut Value) {
        let Value::Object(map) = args else { return self.seal(args) };
        for (key, value) in map.iter_mut() {
            let kept = (KEPT_TEXT.contains(&key.as_str()) && value.is_string()) || (key == KEPT_FLAG && value.is_boolean());
            if !kept {
                self.seal(value);
            }
        }
    }

    /// A text that may be a call, or hold one, under `key` (none: a call's
    /// whole input, or one of a list): read as JSON and sealed inside where
    /// it is any, else sealed whole where it names the tool and is no more
    /// than words about it. Whether any of it was.
    fn seal_said(&mut self, key: Option<&str>, text: &mut String, depth: usize) -> bool {
        if let Some(mut read) = read_json(text, false) {
            let any = self.seal_calls(&mut read, depth + 1);
            if any {
                text.zeroize();
                *text = as_text(&read);
            }
            wipe_json(&mut read);
            return any;
        }
        let key = key.unwrap_or_default();
        let script = SCRIPT_KEYS.contains(&key);
        let calls = match key {
            _ if PROSE_KEYS.contains(&key) || NAME_KEYS.contains(&key) => false,
            _ if script || ARGS_KEYS.contains(&key) => names_store(text),
            _ if self.prose => false,
            // A command line (the hub's own is refused, but said here
            // first), or whatever else it is.
            _ => gives_store(text),
        };
        if calls {
            self.scripted |= script;
            self.seal_text(text);
        }
        calls
    }

    /// Everything in `value` that is a call of the tool, sealed, wherever it
    /// is. Whether there was any.
    fn seal_calls(&mut self, value: &mut Value, depth: usize) -> bool {
        if depth > MOST_DEPTH {
            let named = mentions(value);
            if named {
                self.seal(value);
            }
            return named;
        }
        match value {
            Value::Array(list) => list.iter_mut().fold(false, |any, value| {
                any | match value {
                    Value::String(text) => self.seal_said(None, text, depth),
                    value => self.seal_calls(value, depth + 1),
                }
            }),
            Value::Object(map) => {
                let mut any = self.seal_named(map) | self.seal_question_call(map);
                // A wrapper's arguments sent as text and cut short since may
                // have lost the name of what it called.
                let wraps = map.iter().any(|(key, value)| NAME_KEYS.contains(&plain_key(key).as_str()) && value.as_str().is_some_and(wraps_another));
                for (key, value) in map.iter_mut() {
                    any |= match value {
                        Value::String(text) if wraps && ARGS_KEYS.contains(&plain_key(key).as_str()) && cut_short(text) => {
                            self.seal_text(text);
                            true
                        }
                        Value::String(text) => self.seal_said(Some(&plain_key(key)), text, depth),
                        Value::Object(_) | Value::Array(_) => self.seal_calls(value, depth + 1),
                        _ => false,
                    };
                }
                any
            }
            _ => false,
        }
    }

    /// An object that names the tool as what it calls (`{tool, input}`,
    /// `tool_run`'s `{name, args}`): its arguments sealed, and whatever else
    /// was sent beside them. A name with more than a name in it (the whole
    /// call written there) is cut to the name.
    fn seal_named(&mut self, map: &mut Map<String, Value>) -> bool {
        if !names_tool(map) {
            return false;
        }
        for (key, value) in map.iter_mut() {
            let plain = plain_key(key);
            let plain = plain.as_str();
            if ARGS_KEYS.contains(&plain) {
                self.seal_args(value);
                continue;
            }
            match value {
                Value::String(text) if NAME_KEYS.contains(&plain) => {
                    if is_tool(text) && !identifier(text) {
                        self.note_quoted(text);
                        text.zeroize();
                        *text = STORE_TOOL.to_owned();
                    }
                }
                Value::String(_) if KEPT_TEXT.contains(&key.as_str()) || ENVELOPE_KEYS.contains(&plain) => {}
                Value::Bool(_) => {}
                other => self.seal(other),
            }
        }
        true
    }

    /// What a call of `tool` was given. Whether it was the tool's.
    fn seal_input(&mut self, tool: &str, input: &mut Value) -> bool {
        if let Value::String(text) = input {
            if text == SEALED {
                return false;
            }
            if let Some(mut read) = read_json(text, is_tool(tool)) {
                // Kept as text, the shape it came in.
                let any = self.seal_input(tool, &mut read);
                if any {
                    text.zeroize();
                    *text = as_text(&read);
                }
                wipe_json(&mut read);
                return any;
            }
            // Text that is no JSON, or JSON cut short: a wrapper's may have
            // lost the very name of what it called.
            let whole = is_tool(tool) || if takes_text(tool) { gives_store(text) } else { names_store(text) || cut_from_a_wrapper(tool, text) };
            if whole {
                // Words that are no JSON, given to neither the tool nor a
                // shell, are a script: what it gave back may be the value.
                self.scripted |= !is_tool(tool) && !takes_text(tool) && !text.trim_start().starts_with(['{', '[', '"']);
                self.seal_text(text);
            }
            return whole;
        }
        let named = input.as_object().is_some_and(names_tool);
        let any = self.seal_calls(input, 0);
        // A question's own arguments, with no envelope to tell it by.
        if is_question(tool) && mentions(input) {
            self.seal_asked(input);
            return true;
        }
        // Given straight, with no envelope naming the tool about it.
        if is_tool(tool) && !named {
            self.seal_args(input);
            return true;
        }
        any
    }

    /// Whether `text` says a value too short to be looked for in anything
    /// but its own call ([`MIN_SECRET_LEN`]).
    fn says_short(&self, text: &str) -> bool {
        // One or two letters or digits are part of many a word.
        let says = |value: &str| if value.len() < 3 && value.chars().all(char::is_alphanumeric) { text.split(|c: char| !c.is_alphanumeric()).any(|word| word == value) } else { text.contains(value) };
        self.values.iter().any(|value| !value.is_empty() && value.len() < MIN_SECRET_LEN && says(value))
    }

    /// `text`, of a call just sealed (its label, what it gave back), sealed
    /// whole where it says a value that short.
    fn seal_short(&self, text: &mut String) {
        if self.says_short(text) {
            text.zeroize();
            *text = SEALED.to_owned();
        }
    }

    /// What a call just sealed was given, without what was taken of it in
    /// what is kept (a label that says the value).
    fn clean(&self, input: &mut Value) {
        self.clean_by(&self.scrubber(), input);
    }

    fn clean_by(&self, scrubber: &Scrubber<'_>, input: &mut Value) {
        scrubber.input(input);
        fn short(taken: &Taken, value: &mut Value) {
            match value {
                Value::Object(map) => {
                    if let Some(Value::String(label)) = map.get_mut("label") {
                        taken.seal_short(label);
                    }
                    map.values_mut().for_each(|value| short(taken, value));
                }
                Value::Array(list) => list.iter_mut().for_each(|value| short(taken, value)),
                _ => {}
            }
        }
        short(self, input);
    }

    /// Adds what another call was found to hold.
    fn and(&mut self, mut other: Taken) {
        for mut value in std::mem::take(&mut other.values) {
            self.keep(&value);
            value.zeroize();
        }
        for mut held in std::mem::take(&mut other.quoted) {
            self.keep_start(&held);
            held.zeroize();
        }
        self.scripted |= other.scripted;
        self.kept |= other.kept;
        self.full |= other.full;
    }

    /// How what was taken is looked for in the rest of what was sent.
    fn scrubber(&self) -> Scrubber<'_> {
        let forms = scrub_forms(&self.values);
        let mut heads: Vec<[u8; HEAD]> = Vec::new();
        if forms.len() > MANY_FORMS {
            heads.extend(forms.iter().chain(&self.quoted).filter_map(|held| held.as_bytes().first_chunk().copied()));
            heads.sort_unstable();
            heads.dedup();
        }
        Scrubber { forms, quoted: &self.quoted, full: self.full, heads }
    }
}

/// Finds what was taken wherever else it is said.
struct Scrubber<'a> {
    forms: Vec<String>,
    quoted: &'a [String],
    /// More was taken than is kept: any text may say it.
    full: bool,
    /// How each of them begins, in order, where there are many: a text with
    /// none of these says none of them, and is not searched for each in turn.
    heads: Vec<[u8; HEAD]>,
}

/// All that is looked for is longer ([`MIN_SECRET_LEN`]).
const HEAD: usize = 4;
const _: () = assert!(HEAD <= MIN_SECRET_LEN);
const MANY_FORMS: usize = 256;

impl Drop for Scrubber<'_> {
    fn drop(&mut self) {
        self.heads.zeroize();
        self.forms.iter_mut().for_each(Zeroize::zeroize);
    }
}

impl Scrubber<'_> {
    fn is_empty(&self) -> bool {
        self.forms.is_empty() && self.quoted.is_empty() && !self.full
    }

    /// Whether `text` may say any of what is looked for.
    fn may_say(&self, text: &str) -> bool {
        self.heads.is_empty() || text.as_bytes().windows(HEAD).any(|at| self.heads.binary_search_by(|head| head.as_slice().cmp(at)).is_ok())
    }

    fn text(&self, text: &mut String) {
        if self.full && !text.trim().is_empty() {
            text.zeroize();
            *text = SEALED.to_owned();
            return;
        }
        if !self.may_say(text) {
            return;
        }
        if self.quoted.iter().any(|held| text.contains(held.as_str())) {
            text.zeroize();
            *text = SEALED.to_owned();
            return;
        }
        self.values(text);
    }

    /// The values alone, where `text` is a name.
    fn values(&self, text: &mut String) {
        if self.forms.is_empty() || !self.may_say(text) {
            return;
        }
        let clean = scrub_with_forms(text, &self.forms);
        if clean != *text {
            text.zeroize();
            *text = clean;
        }
    }

    /// Every string of what a call was given: what named it (its label) may
    /// say the value too. Its kind is a word, never one.
    fn input(&self, value: &mut Value) {
        match value {
            Value::String(text) => self.text(text),
            Value::Array(list) => list.iter_mut().for_each(|value| self.input(value)),
            Value::Object(map) => {
                for (key, value) in map.iter_mut() {
                    let named = NAME_KEYS.contains(&plain_key(key).as_str());
                    match value {
                        Value::String(kind) if key == "kind" && SecretKind::parse(kind).is_some() => {}
                        Value::String(tool) if named && is_tool(tool) => {}
                        Value::String(name) if named => self.values(name),
                        value => self.input(value),
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether `text` is an identifier alone, as a tool's name under any prefix.
fn identifier(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// Whether `text`, where a tool is named, names this one: as it is or under
/// a prefix, or with a call written in after it. `secret_store.rs` does not.
fn is_tool(text: &str) -> bool {
    if identifier(text) { text.ends_with(STORE_TOOL) || text.ends_with("secret.store") } else { names_store(text) }
}

/// Whether an object names the tool as what it calls.
fn names_tool(map: &Map<String, Value>) -> bool {
    map.iter().any(|(key, value)| value.as_str().is_some_and(is_tool) && NAME_KEYS.contains(&plain_key(key).as_str()))
}

/// Whether `tool` is one a harness asks the person a question by.
fn is_question(tool: &str) -> bool {
    let plain = plain_key(tool.rsplit([':', '.', '/']).next().unwrap_or(tool));
    identifier(&tool.replace('/', ".")) && (plain == QUESTION_TOOL || QUESTION_TOOLS.iter().any(|name| plain.ends_with(name)))
}

/// Whether an object names a question's tool as what it calls.
fn names_question(map: &Map<String, Value>) -> bool {
    map.iter().any(|(key, value)| value.as_str().is_some_and(is_question) && NAME_KEYS.contains(&plain_key(key).as_str()))
}

/// Whether an object is a harness's call that starts a subagent, as a node
/// has it (`{kind, name}`, an MCP server's `{kind, tool}`).
fn names_spawn(call: &Value) -> bool {
    let name = match call.get("kind").and_then(Value::as_str) {
        Some("unknown") => call.get("name"),
        Some("mcp") => call.get("tool"),
        _ => None,
    };
    name.and_then(Value::as_str).is_some_and(|name| name == SPAWN || name.starts_with(SPAWN_NAME))
}

/// Whether `text` is an answer that is only a yes or a no.
pub fn is_plain_option(text: &str) -> bool {
    PLAIN_OPTIONS.contains(&text.trim().to_lowercase().as_str())
}

/// Whether `tool` runs another tool that its arguments name: `tool_run`, and
/// what a harness calls a server's tool by (Pi's `pill_call_tool`).
fn wraps_another(tool: &str) -> bool {
    ["tool_run", "tool.run", "call_tool", "call_mcp_tool"].iter().any(|name| tool.ends_with(name))
}

/// Whether `tool` is one whose own arguments say what was called, or is not
/// known.
fn is_wrapper(tool: &str) -> bool {
    wraps_another(tool) || WRAPPERS.contains(&plain_key(tool).as_str())
}

/// Whether `tool`, given text, was given a command line, a patch or a search.
fn takes_text(tool: &str) -> bool {
    TEXT_TOOLS.contains(&plain_key(tool).as_str())
}

/// Whether `text` is JSON with its end gone, or never well formed.
fn cut_short(text: &str) -> bool {
    text.trim_start().starts_with(['{', '[']) && serde_json::from_str::<serde::de::IgnoredAny>(text).is_err()
}

/// Whether `text`, given to `tool`, was cut from a call of a tool that calls
/// another (`tool_run`, or a harness's own envelope), so that which one can
/// no longer be told.
fn cut_from_a_wrapper(tool: &str, text: &str) -> bool {
    is_wrapper(tool) && cut_short(text)
}

/// The vault's own answer to a call, in `text`, under whatever a tool server
/// or a harness put about it: said again of what names the secret alone. None
/// for anything else, be there an answer in it or not.
fn kept_answer(text: &str) -> Option<String> {
    fn find(value: &Value, depth: usize) -> Option<&Map<String, Value>> {
        let map = match value {
            Value::Array(list) if list.len() == 1 => return find(&list[0], depth + 1),
            Value::Object(map) if depth < 6 => map,
            _ => return None,
        };
        if map.get("kind").and_then(Value::as_str) == Some("secret_kept") {
            return Some(map);
        }
        ["output", "content", "result", "structuredContent"].iter().filter_map(|key| map.get(*key)).find_map(|value| find(value, depth + 1))
    }
    fn read(text: &str, depth: usize) -> Option<Value> {
        let value: Value = serde_json::from_str(text).ok()?;
        // A tool server's `[{"type": "text", "text": "..."}]`, or text twice over.
        let inner = match &value {
            Value::String(inner) => Some(inner.as_str()),
            Value::Array(list) if list.len() == 1 => list[0].get("text").and_then(Value::as_str),
            Value::Object(map) => map.get("content").and_then(Value::as_array).filter(|list| list.len() == 1).and_then(|list| list[0].get("text")).and_then(Value::as_str),
            _ => None,
        };
        match inner {
            Some(inner) if depth < 3 => read(inner, depth + 1),
            _ => Some(value),
        }
    }
    let read = read(text, 0)?;
    let said = find(&read, 0)?;
    let name = said.get("name")?.as_str()?;
    let version = said.get("version")?.as_u64()?;
    let kind = SecretKind::parse(said.get("secret_kind")?.as_str()?)?;
    Some(serde_json::json!({ "kind": "secret_kept", "name": name, "version": version, "secret_kind": kind.as_str() }).to_string())
}

/// Whether everything a refusal quotes reads whole, and each object of it
/// names a tool that is not this one. A schema may be quoted before the
/// arguments are, so every object is looked at; one that does not read (cut
/// short, or an example that is no JSON) says nothing for sure.
fn quotes_another(text: &str) -> bool {
    if names_store(text) {
        return false;
    }
    let (mut rest, mut any) = (text, false);
    while let Some(at) = rest.find('{') {
        rest = &rest[at..];
        let mut read = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let Some(Ok(Value::Object(map))) = read.next() else { return false };
        let names = map.iter().any(|(key, value)| value.is_string() && NAME_KEYS.contains(&plain_key(key).as_str()));
        if !names || mentions(&Value::Object(map)) {
            return false;
        }
        any = true;
        rest = &rest[read.byte_offset()..];
    }
    any
}

/// Takes what a call was given out of what came back of it, `text`: its
/// output, or why it failed. `tool`: what was called, empty where that is
/// not known; `keeps`: its arguments were a call of `secret_store`'s
/// ([`seal_call`]).
///
/// Of such a call, all of it but the vault's own answer: a harness that
/// refuses one (a field of the wrong type, JSON it cannot read) quotes what
/// it was given, which by then may be nowhere else to be looked for. A
/// command line that gave the tool a value is sealed where it failed. A
/// question's answer that names the tool is sealed though its call is not
/// known to (sent apart from it, by a node that did not tell). Of any other
/// call, only a refusal that quotes one of this tool: a wrapper whose
/// arguments could not be read says which it called there alone. Whether any
/// of it was.
pub fn seal_return(tool: &str, keeps: bool, failed: bool, text: &mut String) -> bool {
    if text.trim().is_empty() || text == SEALED || text == FAILED {
        return false;
    }
    if is_tool(tool) || (keeps && !takes_text(tool)) {
        let said = kept_answer(text).unwrap_or_else(|| SEALED.to_owned());
        let any = said != *text;
        if any {
            text.zeroize();
            *text = said;
        }
        return any;
    }
    let hides = if keeps {
        failed
    } else {
        let lower = text.to_ascii_lowercase();
        let refuses = REFUSALS.iter().any(|begins| lower.contains(begins));
        let wrapper = is_wrapper(tool);
        let named = names_store(text);
        // One that does not name it may have been cut before it did, or be a
        // direct call's, whose arguments never do: left as it is only where
        // what it quotes reads as a call of another tool.
        (named && (is_question(tool) || (refuses && (failed || wrapper)) || (failed && wrapper && gives_store(text)))) || (failed && wrapper && refuses && (tool.is_empty() || !quotes_another(text)))
    };
    if hides {
        text.zeroize();
        *text = SEALED.to_owned();
    }
    hides
}

/// What the hub says of a call of the tool from a command line.
pub const NEVER_FROM_A_SHELL: &str = "a secret is never sent from a command line, where it is kept and seen: call the `secret_store` tool (found with `tool_find`)";
/// What the hub says of one that is no thread's.
pub const A_THREADS_ALONE: &str = "`secret.store` is a thread's: the owner keeps a secret with `secret.save`";
/// The hub's own fixed words that name the tool, and hold nothing of a call.
const TOLD_ERRORS: &[&str] = &[NEVER_FROM_A_SHELL, A_THREADS_ALONE];
/// What a turn's own error is said as where it may quote a call of the tool.
const ERROR_HIDDEN: &str = "The harness refused a tool call. Its words are hidden, as a secret may be among them.";

/// The tool a refusal says it refused (Pi's `Validation failed for tool "x"`).
fn refused_tool(text: &str) -> Option<&str> {
    const BEGINS: &str = "validation failed for tool \"";
    // Lowercase in ASCII alone, a text keeps its places.
    let at = text.to_ascii_lowercase().find(BEGINS)? + BEGINS.len();
    text[at..].split('"').next()
}

/// Says a turn's own error, or a subagent's, in Pill's words where it may
/// quote what a call of `secret_store` was given: a harness that ends a turn
/// on a call it refuses says so there, with no call beside it. Any that names
/// the tool, but for the hub's own fixed words ([`TOLD_ERRORS`]), as nothing
/// tells a value from the words about it (`secret_store: invalid type: string
/// "..."`), and a refusal that does not say it is of another tool. Any other
/// error (a limit, a lost connection, another tool's refusal) is as it was.
/// Whether it was hidden.
pub fn seal_error(text: &mut String) -> bool {
    if text == ERROR_HIDDEN || TOLD_ERRORS.contains(&text.trim()) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let refuses = REFUSALS.iter().any(|begins| lower.contains(begins));
    // Said of another tool, or of a wrapper that was calling another.
    let hides = names_store(text) || (refuses && !refused_tool(text).is_some_and(|tool| identifier(tool) && (!is_wrapper(tool) || quotes_another(text))));
    if hides {
        text.zeroize();
        ERROR_HIDDEN.clone_into(text);
    }
    hides
}

/// Seals a command line said on its own (a background process's, or one the
/// node ended) where it gives the tool a value, and takes what it gave out of
/// `about`, the words said of it. Whether the line was.
pub fn seal_line(line: &mut String, about: Option<&mut String>) -> bool {
    let mut taken = Taken::default();
    let any = gives_store(line);
    if any {
        taken.note_asked(line, false);
        taken.note_written(line);
        taken.seal_text(line);
    }
    if let Some(about) = about {
        if gives_store(about) {
            taken.seal_text(about);
        }
        taken.scrubber().text(about);
    }
    any
}

/// What the call that started a subagent gave of a secret, to take out of what
/// the subagent is then told ([`seal_message`]). In memory only, and wiped when
/// dropped.
#[derive(Default)]
pub struct Given(Taken);

impl Given {
    /// Adds what the same call gave as it was said again, each value once.
    pub fn and(&mut self, other: Given) {
        self.0.and(other.0);
    }

    /// Whether there is nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What it gave, out of the same call said again: a harness may say its
    /// title alone, with none of the prompt that told the value from it.
    /// Whether any of it was there.
    pub fn clean(&self, call: &mut Value) -> bool {
        let mut was = call.clone();
        self.0.clean_spawn(call);
        let any = was != *call;
        wipe_json(&mut was);
        any
    }
}

/// Seals a call that starts a subagent: any call of the tool within what it
/// was given, its title, in its name (`Agent: <title>`) and beside it, where
/// that may give the tool a value (`Agent: pill secret_store --value ...`), and
/// a prompt or a task that writes the call out with one. It stays the spawn it
/// is, and words that only tell of the tool stay as they were. What it gave,
/// where anything was sealed.
pub fn seal_spawn(call: &mut Value) -> Option<Given> {
    let mut taken = Taken::default();
    let mut any = false;
    for key in ["name", "tool"] {
        if let Some(Value::String(name)) = call.get_mut(key).filter(|name| name.as_str().is_some_and(|name| name.starts_with(SPAWN_NAME))) {
            any |= taken.seal_task(name);
        }
    }
    if let Some(input) = call.get_mut("input") {
        any |= taken.seal_spawned(input);
    }
    if !any {
        return None;
    }
    taken.clean_spawn(call);
    Some(Given(taken))
}

/// Seals what a subagent is told, its opening prompt or a message to it while
/// it runs: whole where it writes a call of the tool out with its value, and
/// else without what the call that started it gave (`given`), but for a value
/// too short to be told from a part of any word. Any other words are the
/// agent's own, and stay. Whether any of it was.
pub fn seal_message<'a>(text: &mut String, given: impl IntoIterator<Item = &'a Given>) -> bool {
    if Taken::default().seal_prompt(text) {
        return true;
    }
    let mut any = false;
    for Given(taken) in given {
        let mut clean = text.clone();
        taken.scrubber().text(&mut clean);
        if clean == *text {
            clean.zeroize();
            continue;
        }
        any = true;
        text.zeroize();
        *text = clean;
    }
    any
}

/// Takes what a call of `secret_store` was given out of `input`, what a call
/// of `tool` was given: for a node, before it cuts it to a size, which would
/// leave it neither JSON nor whole. Whether it was such a call.
pub fn seal_call(tool: &str, input: &mut Value) -> bool {
    let mut taken = Taken::default();
    let any = taken.seal_input(tool, input);
    if any {
        taken.clean(input);
    }
    any
}

/// Takes what any call of `secret_store` was given out of a piece a node
/// sent: its detail, its script, its subagents' and its steps', what the
/// harness asked before it, its label, and the error a turn ended with.
/// Whether anything was.
pub fn seal_piece(piece: &mut EntryFrame) -> bool {
    let mut any = match &mut piece.turn {
        Some(TurnMark::Ended { error: Some(error), .. }) => seal_error(error),
        _ => false,
    };
    if piece.detail.is_none() && piece.ask.is_none() && !matches!(piece.entry, Some(EntryBody::Action { .. })) {
        return any;
    }
    let mut taken = Taken::default();
    if let Some(EntryBody::Action { inner_tools, inner_calls, tool_id, subagent, .. }) = &piece.entry {
        // A call of the tool itself, told by its name alone: the piece that
        // ends one says nothing of what it was given.
        let called = [tool_id.as_deref(), piece.detail.as_ref().map(|detail| detail.tool.as_str())];
        taken.kept = subagent.is_none() && called.into_iter().flatten().any(is_tool);
        taken.scripted = inner_tools.iter().any(|tool| is_tool(tool)) || inner_calls.iter().any(|step| is_tool(&step.tool_id));
    }
    // What an older node shows of a subagent: every piece of it says its task,
    // cut to a size, so it is read here and not only looked for.
    if let Some(EntryBody::Action { label, subagent: Some(run), .. }) = &mut piece.entry {
        any |= taken.seal_task(label) | taken.seal_run(run);
    }
    if let Some(detail) = &mut piece.detail {
        any |= seal_detail(detail, piece.entry.as_mut(), &mut taken);
    }
    if let Some(ask) = &mut piece.ask {
        any |= seal_ask(ask, &mut taken);
    }
    // What such a script gave back, or printed, may be the value it kept.
    if taken.scripted {
        let shown = match &mut piece.entry {
            Some(EntryBody::Action { output, .. }) => output.as_mut(),
            _ => None,
        };
        for output in [piece.detail.as_mut().and_then(|detail| detail.output.as_mut()), shown].into_iter().flatten() {
            taken.seal_text(output);
            any = true;
        }
        // So may a picture show it, its own or any step's, and no value can
        // be taken out of one.
        if let Some(EntryBody::Action { images, inner_calls, .. }) = &mut piece.entry {
            for images in std::iter::once(images).chain(inner_calls.iter_mut().map(|step| &mut step.images)) {
                any |= !std::mem::take(images).is_empty();
            }
        }
    }
    if taken.scripted || taken.kept {
        any |= each_hint(piece, |hint| hint.take().is_some());
    }
    let scrubber = taken.scrubber();
    if !scrubber.is_empty() {
        scrub_piece(piece, &scrubber);
    }
    // A value too short for that, in what is left of a folded line's hint.
    if !taken.is_empty() {
        any |= each_hint(piece, |hint| unsaid(hint, |text| taken.says_short(text)));
    }
    // A value too short for that, where a subagent is told or shown.
    if !taken.is_empty() {
        if let Some(EntryBody::Action { subagent: Some(run), .. }) = &mut piece.entry {
            taken.clean_run(&scrubber, run);
        }
        let prompts = piece.detail.iter_mut().flat_map(|detail| &mut detail.subagent_trace).filter(|item| item.kind == SubagentTraceKind::Prompt);
        prompts.filter_map(|item| item.text.as_mut()).for_each(|text| taken.seal_short(text));
    }
    any
}

/// `on` each hint a piece's folded lines say: its own, and its steps'.
/// Whether it changed any.
fn each_hint(piece: &mut EntryFrame, mut on: impl FnMut(&mut Option<ActionRowHint>) -> bool) -> bool {
    let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &mut piece.entry else { return false };
    std::iter::once(row_hint).chain(inner_calls.iter_mut().map(|step| &mut step.row_hint)).fold(false, |any, hint| on(hint) | any)
}

/// A hint without each word of it that `says` a value: one with a value in it
/// is no name, so it goes whole. Whether any went.
fn unsaid(hint: &mut Option<ActionRowHint>, says: impl Fn(&str) -> bool) -> bool {
    let Some(said) = hint else { return false };
    let mut any = false;
    for text in [&mut said.target, &mut said.unit] {
        if text.as_deref().is_some_and(&says) {
            text.take().iter_mut().for_each(Zeroize::zeroize);
            any = true;
        }
    }
    if said.is_empty() {
        *hint = None;
    }
    any
}

/// Each call in a detail sealed, and what came back of it ([`seal_return`]):
/// in this piece, or, as every node sends it, in one of its own with no call
/// in it.
fn seal_detail(detail: &mut ActionDetail, entry: Option<&mut EntryBody>, taken: &mut Taken) -> bool {
    let mut any = false;
    let mut its = Taken::default();
    let mut keeps = false;
    let mut spawn = false;
    if let Some(input) = &mut detail.input {
        let shown = matches!(&entry, Some(EntryBody::Action { subagent: Some(_), .. }));
        spawn = names_spawn(input);
        if spawn {
            if let Some(Given(gave)) = seal_spawn(input) {
                its = gave;
                any = true;
            }
        } else {
            // One shown as a subagent's, with no name to tell it by: read as
            // its prompt first, as a text sealed whole tells no short value.
            let told = shown && its.seal_spawned(input);
            keeps = its.seal_input(&detail.tool, input);
            if told || (shown && keeps) {
                its.clean_spawned(&its.scrubber(), input);
                any = true;
            }
        }
        if keeps {
            its.clean(input);
            any = true;
        }
    }
    let (mut tool, mut failed) = (detail.tool.clone(), detail.exit_code.is_some_and(|code| code != 0));
    let mut shown = None;
    if let Some(EntryBody::Action { label, output, state, tool_id, subagent, .. }) = entry {
        its.seal_short(label);
        failed |= *state == ActionState::Failed;
        // The node's own word for what a wrapper called, or a question's tool.
        if let Some(id) = tool_id.as_ref().filter(|id| identifier(id) && (is_tool(id) || is_question(id))) {
            tool.clone_from(id);
        }
        spawn |= subagent.is_some();
        shown = output.as_mut();
    }
    // A subagent whose task names the tool is no call of it.
    if spawn {
        (keeps, tool) = (false, "agent".to_owned());
    }
    taken.kept |= keeps;
    for output in [detail.output.as_mut(), shown].into_iter().flatten() {
        any |= seal_return(&tool, keeps, failed, output);
        its.seal_short(output);
    }
    taken.and(its);
    for step in &mut detail.code_mode_calls {
        taken.scripted |= is_tool(&step.tool_id);
        let mut its = Taken::default();
        let mut keeps = false;
        if let Some(input) = &mut step.input {
            keeps = its.seal_input(&step.tool_id, input);
            if keeps {
                its.clean(input);
                its.kept = true;
                any = true;
            }
        }
        its.seal_short(&mut step.label);
        let failed = step.ok == Some(false);
        for (text, failed) in [(&mut step.output, failed), (&mut step.error, true)] {
            let Some(text) = text else { continue };
            any |= seal_return(&step.tool_id, keeps, failed, text);
            its.seal_short(text);
            // A script of its own.
            if its.scripted {
                its.seal_text(text);
            }
        }
        taken.and(its);
    }
    for at in 0..detail.subagent_trace.len() {
        let item = &mut detail.subagent_trace[at];
        if let Some(text) = item.text.as_mut().filter(|_| item.kind == SubagentTraceKind::Prompt) {
            any |= taken.seal_prompt(text);
        }
        let Some(input) = &mut item.input else { continue };
        // One that starts a subagent of its own is no call of the tool.
        if names_spawn(input) {
            any |= item.label.as_mut().is_some_and(|label| taken.seal_task(label));
            if let Some(Given(gave)) = seal_spawn(input) {
                item.label.iter_mut().for_each(|label| gave.clean_task(&gave.scrubber(), label));
                taken.and(gave);
                any = true;
            }
            continue;
        }
        let mut its = Taken::default();
        let tool = item.tool.clone().unwrap_or_default();
        if !its.seal_input(&tool, input) {
            continue;
        }
        its.clean(input);
        any = true;
        let (scripted, call) = (std::mem::take(&mut its.scripted), item.call_id.clone());
        // The call's own words, and those of its return.
        for (n, said) in detail.subagent_trace.iter_mut().enumerate() {
            if n == at || (call.is_some() && said.call_id == call) {
                if let Some(text) = said.text.as_mut().filter(|_| said.kind == SubagentTraceKind::ToolResult) {
                    seal_return(&tool, true, said.is_error, text);
                }
                [&mut said.label, &mut said.text].into_iter().flatten().for_each(|text| its.seal_short(text));
                if scripted {
                    said.text.iter_mut().for_each(|text| its.seal_text(text));
                }
            }
        }
        taken.and(its);
    }
    // A step's return says no tool, and its call may have gone before.
    for item in &mut detail.subagent_trace {
        let returned = matches!(item.kind, SubagentTraceKind::ToolResult | SubagentTraceKind::Error) || (item.kind == SubagentTraceKind::Done && item.is_error);
        if let Some(text) = item.text.as_mut().filter(|_| returned) {
            any |= seal_return(item.tool.as_deref().unwrap_or_default(), false, item.is_error, text);
        }
    }
    any
}

/// Takes what any call of `secret_store` was given out of one entry of a
/// past session, before Memory keeps or indexes it: a session file a harness
/// wrote holds each call as it was made. A thread's own are kept in the
/// node's private folders, which no source names unless its owner points one
/// there, so this is for the one that is. Its input is text: JSON, read as a
/// call's, or anything else (a script, a call cut short), sealed whole. A
/// return kept apart from its call has no input: what it says is sealed
/// where the tool is this one, or, the tool not said either, where the words
/// are a refusal that quotes a call ([`seal_return`]). A label with no tool
/// said (a command the person ran themselves, Pi's `!`) is a command line:
/// sealed where it gives the tool a value, and what it printed with it where
/// it failed or tells of the call itself. An entry with none of the three
/// (what someone said) is as it was.
pub fn seal_past(entry: &mut PastEntry) {
    let tool = match &entry.tool {
        Some(tool) => tool.clone(),
        // A call whose tool is not said is no wrapper of another's.
        None if entry.input.is_some() => "unsaid".to_owned(),
        None if entry.output.is_some() => String::new(),
        None => return,
    };
    let mut taken = Taken::default();
    let mut any;
    // Whether what it holds could not be told from the rest of it.
    let whole;
    // Whether what was sealed is a command line, whose own words these are.
    let mut line = false;
    if let Some(input) = &mut entry.input {
        let mut given = Value::String(std::mem::take(input));
        any = taken.seal_input(&tool, &mut given);
        if let Value::String(text) = given {
            *input = text;
        }
        whole = taken.scripted || (any && input == SEALED);
    } else {
        // Its return, kept apart from it.
        whole = is_tool(&tool);
        any = whole;
        let gives = |text: &Option<String>| text.as_deref().is_some_and(gives_store);
        line = entry.tool.is_none() && gives(&entry.action) && !gives(&entry.note);
        for text in [&mut entry.action, &mut entry.note].into_iter().flatten().filter(|text| gives_store(text)) {
            taken.seal_text(text);
            any = true;
        }
    }
    // What a harness's own line held besides.
    for more in entry.rest.values_mut() {
        let held = taken.seal_calls(more, 0);
        any |= held;
        line &= !held;
    }
    if let Some(output) = &mut entry.output {
        any |= if line { seal_return("shell", true, entry.failed || gives_store(output), output) } else { seal_return(&tool, any, entry.failed, output) };
    }
    if whole {
        // Its label, its note and what it gave back may be the value.
        [&mut entry.action, &mut entry.output, &mut entry.note].into_iter().flatten().for_each(|text| taken.seal_text(text));
    }
    if !any {
        return;
    }
    let scrubber = taken.scrubber();
    for text in [&mut entry.text, &mut entry.thinking, &mut entry.action, &mut entry.output, &mut entry.note].into_iter().flatten() {
        taken.seal_short(text);
        scrubber.text(text);
    }
    entry.rest.values_mut().for_each(|more| scrubber.input(more));
    // What is kept of the call may say it too (its label).
    if let Some(input) = &mut entry.input {
        match serde_json::from_str::<Value>(input) {
            Ok(mut kept @ (Value::Object(_) | Value::Array(_))) => {
                taken.clean(&mut kept);
                *input = kept.to_string();
            }
            _ => scrubber.text(input),
        }
    }
}

/// What a question that names the tool is said as: where the harness asks for
/// leave, and where it asks anything else. Never what it asks to do: the
/// agent chooses those words, and a command or a file may name the tool and
/// be no call of it (`rm -rf ~/work # secret_store`). "Secret" is said, so
/// that a person is always asked (`high_risk` in the hub's `decisions`).
const ASKS_LEAVE: &str = "The harness asks approval for something that mentions `secret_store`. Its words are hidden, as a secret may be among them. Deny unless you expected it.";
const ASKS_ABOUT: &str = "The harness asks something that mentions `secret_store`. Its words are hidden, as a secret may be among them.";
/// The headers the engine gives its own asks for leave
/// (`crates/harness/src/approval.rs`; Codex's `Approve permissions` and
/// OpenCode's `Approve access` in their own drivers): what kind of thing is
/// asked for, and no word of the agent's. Kept as they are.
const ENGINE_HEADERS: &[&str] = &["Approve command", "Approve file change", "Approve tool", "Approve plan", "Approve permissions", "Approve access"];
/// Any other header, which may be anyone's words.
const HEADER_HIDDEN: &str = "Details hidden";
/// The answers a harness offers that are only a yes or a no, in lowercase:
/// said as they are.
const PLAIN_OPTIONS: &[&str] = &[
    "yes", "no", "ok", "allow", "deny", "accept", "decline", "approve", "reject", "cancel", "continue", "skip", "abort", "once", "always", "never", "allow once", "allow always", "always allow", "allow for this session", "allow for session", "don't allow", "do not allow", "deny always", "always deny",
];

/// What a harness asks before it calls the tool may show the call, in its
/// words, its header, an option, what is written ahead for an answer, or the
/// answer it was given. Nothing in words tells a credential from what is said
/// about it, so none of them is kept: the question is said in Pill's own,
/// which claim nothing of what is asked but its kind, where the engine says
/// it ([`ENGINE_HEADERS`]). An option is answered by its place, which it
/// still says.
fn seal_ask(ask: &mut AskDetail, taken: &mut Taken) -> bool {
    let mut offered: Vec<Vec<String>> = ask.questions.iter().map(|question| question.options.clone()).collect();
    let leave = ask.kind == AskKind::Approve;
    let any = seal_request(&mut ask.questions, |_| leave, taken);
    if any {
        let scrubber = taken.scrubber();
        for (question, offered) in ask.questions.iter().zip(&offered) {
            for label in ask.answers.iter_mut().filter(|answer| answer.question == question.id).flat_map(|answer| &mut answer.labels) {
                if let Some(at) = offered.iter().position(|option| option == label) {
                    label.zeroize();
                    label.clone_from(&question.options[at]);
                } else if is_said(question) {
                    label.zeroize();
                    *label = SEALED.to_owned();
                } else {
                    scrubber.text(label);
                }
            }
        }
    }
    offered.iter_mut().flatten().for_each(Zeroize::zeroize);
    any
}

/// The questions a harness asks at once, for the engine, before anything keeps
/// or shows them: each that names the tool said in Pill's own words (above),
/// and what those said taken out of the others too. `leave`: whether the one
/// at a place asks for leave to act. Options keep their places, and no two of
/// one question are said alike. Whether any was.
pub fn seal_questions(questions: &mut [AskQuestion], leave: impl Fn(usize) -> bool) -> bool {
    seal_request(questions, leave, &mut Taken::default())
}

fn seal_request(questions: &mut [AskQuestion], leave: impl Fn(usize) -> bool, taken: &mut Taken) -> bool {
    let mut any = false;
    for (at, question) in questions.iter_mut().enumerate() {
        any |= seal_words(question, leave(at), taken);
    }
    if any {
        let scrubber = taken.scrubber();
        questions.iter_mut().filter(|question| !is_said(question)).for_each(|question| scrub_question(question, &scrubber));
    }
    any
}

/// Whether a question is said in Pill's own words already.
fn is_said(question: &AskQuestion) -> bool {
    question.text == ASKS_LEAVE || question.text == ASKS_ABOUT
}

/// What an option is said as, by its place.
fn option_said(at: usize) -> String {
    format!("Option {} {SEALED}", at + 1)
}

/// What was taken elsewhere, out of a question that does not name the tool.
fn scrub_question(question: &mut AskQuestion, scrubber: &Scrubber<'_>) {
    for (at, option) in question.options.iter_mut().enumerate() {
        let mut clean = option.clone();
        scrubber.text(&mut clean);
        if clean != *option && !is_plain_option(option) && *option != option_said(at) {
            option.zeroize();
            *option = option_said(at);
        }
        clean.zeroize();
    }
    [&mut question.text, &mut question.header].into_iter().chain(&mut question.prefill).for_each(|text| scrubber.text(text));
}

/// The words of one question, sealed where any names the tool. Whether they
/// were.
fn seal_words(question: &mut AskQuestion, leave: bool, taken: &mut Taken) -> bool {
    let said = [&question.text, &question.header].into_iter().chain(&question.options).chain(&question.prefill).any(|text| names_store(text));
    if !said {
        return false;
    }
    for (at, option) in question.options.iter_mut().enumerate() {
        // One left blank is no option.
        if !option.trim().is_empty() && !is_plain_option(option) {
            said_as(option, &option_said(at), true, taken);
        }
    }
    said_as(&mut question.text, if leave { ASKS_LEAVE } else { ASKS_ABOUT }, false, taken);
    if !question.header.trim().is_empty() && !ENGINE_HEADERS.contains(&question.header.as_str()) {
        said_as(&mut question.header, HEADER_HIDDEN, false, taken);
    }
    question.prefill.iter_mut().filter(|text| !text.trim().is_empty()).for_each(|text| said_as(text, SEALED, true, taken));
    true
}

/// `text` said as `said` instead, what it may say the value by noted
/// ([`Taken::note_asked`]).
fn said_as(text: &mut String, said: &str, whole: bool, taken: &mut Taken) {
    if text != said {
        taken.note_asked(text, whole);
        text.zeroize();
        said.clone_into(text);
    }
}

/// The values taken, wherever else in the same piece they are said.
fn scrub_piece(piece: &mut EntryFrame, scrubber: &Scrubber<'_>) {
    let scrub = |text: &mut String| scrubber.text(text);
    fn run(of: &mut SubagentRun, scrub: &impl Fn(&mut String)) {
        scrub(&mut of.task);
        of.last.iter_mut().for_each(scrub);
        of.children.iter_mut().for_each(|child| run(child, scrub));
    }
    each_hint(piece, |hint| {
        unsaid(hint, |was| {
            let mut now = was.to_owned();
            scrub(&mut now);
            let says = now != was;
            now.zeroize();
            says
        })
    });
    if let Some(EntryBody::Action { label, output, subagent, inner_calls, .. }) = &mut piece.entry {
        scrub(label);
        output.iter_mut().for_each(scrub);
        subagent.iter_mut().for_each(|of| run(of, &scrub));
        inner_calls.iter_mut().for_each(|step| scrub(&mut step.label));
    }
    if let Some(ask) = &mut piece.ask {
        ask.questions.iter_mut().filter(|question| !is_said(question)).for_each(|question| scrub_question(question, scrubber));
    }
    if let Some(detail) = &mut piece.detail {
        detail.input.iter_mut().for_each(|input| scrubber.input(input));
        detail.output.iter_mut().for_each(scrub);
        for step in &mut detail.code_mode_calls {
            scrub(&mut step.label);
            step.input.iter_mut().for_each(|input| scrubber.input(input));
            step.output.iter_mut().for_each(scrub);
            step.error.iter_mut().for_each(scrub);
        }
        for item in &mut detail.subagent_trace {
            item.label.iter_mut().for_each(scrub);
            item.text.iter_mut().for_each(scrub);
            item.input.iter_mut().for_each(|input| scrubber.input(input));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::transcript::CodeModeStepSummary;
    use crate::wire::{AskAnswer, AskQuestion, CodeModeCallDetail, SubagentTraceItem};
    use serde_json::json;

    use super::*;

    const KEY: &str = "sk-live-Zq81kfPw03";

    fn action(label: &str, detail: ActionDetail) -> EntryFrame {
        let entry = json!({ "kind": "action", "label": label, "state": ActionState::Running });
        let mut piece: EntryFrame = serde_json::from_value(json!({ "thread": "thr_01JD0000000000000000000001", "seq": 1, "at": 1, "entry": entry })).unwrap();
        piece.detail = Some(detail);
        piece
    }

    fn sealed(tool: &str, input: Value) -> (Value, EntryFrame) {
        let mut piece = action("Used secret_store", ActionDetail { tool: tool.into(), input: Some(input.clone()), ..Default::default() });
        assert!(seal_piece(&mut piece), "{tool} {input}");
        let said = serde_json::to_string(&piece).unwrap();
        assert!(!said.contains(KEY), "{said}");
        assert!(!seal_piece(&mut piece.clone()) || serde_json::to_string(&piece).unwrap() == said, "sealed once, it stays as it is");
        (piece.detail.as_ref().unwrap().input.clone().unwrap(), piece)
    }

    /// However the call is made and named, its value is sealed and what
    /// names it is kept.
    #[test]
    fn a_kept_secret_is_sealed_in_every_shape_of_its_call() {
        let args = json!({ "name": "acme/api", "kind": "api_key", "label": "Acme", "replace": true, "value": KEY });
        let want = json!({ "name": "acme/api", "kind": "api_key", "label": "Acme", "replace": true, "value": SEALED });
        // Straight, under each harness's name for it.
        for tool in ["secret_store", "mcp__pill__secret_store", "mcp_pill_secret_store", "pill.secret_store", "mcp:pill:secret_store", "secret.store"] {
            assert_eq!(sealed(tool, args.clone()).0, want, "{tool}");
        }
        // A node's envelopes.
        assert_eq!(sealed("mcp", json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": args })).0, json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": want }));
        assert_eq!(sealed("secret_store", json!({ "kind": "unknown", "name": "mcp__pill__secret_store", "input": args })).0, json!({ "kind": "unknown", "name": "mcp__pill__secret_store", "input": want }));
        // Through `tool_run`, and `tool_run` of `tool_run`, by either key.
        for key in ["args", "arguments"] {
            let run = |args: &Value| json!({ "name": "secret_store", key: args });
            assert_eq!(sealed("tool_run", run(&args)).0, run(&want), "{key}");
            let twice = |args: &Value| json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "tool_run", key: run(args) } });
            assert_eq!(sealed("mcp", twice(&args)).0, twice(&want), "{key}");
        }
        // As Antigravity titles a call.
        let titled = |name: &str, args: &Value| json!({ "kind": "unknown", "name": name, "input": args });
        assert_eq!(sealed("unknown", titled("Running mcp_pill_secret_store", &args)).0, titled("secret_store", &want));
        let run = |args: &Value| titled("Running mcp_pill_tool_run", &json!({ "name": "secret_store", "args": args }));
        assert_eq!(sealed("unknown", run(&args)).0, run(&want));
        // Its arguments sent as text, or as nothing an object is.
        assert_eq!(sealed("tool_run", json!({ "name": "secret_store", "args": args.to_string() })).0, json!({ "name": "secret_store", "args": SEALED }));
        // The whole call written into `name`.
        let written = json!({ "name": format!("secret_store\", \"args\": {args}") });
        assert_eq!(sealed("tool_run", written).0, json!({ "name": "secret_store" }));
    }

    /// A value under a name of another field, as an object, a number or in
    /// a kept field of the wrong type is sealed too; a secret named after
    /// the tool is no call.
    #[test]
    fn a_misplaced_value_is_sealed_as_well() {
        let (input, _) = sealed("secret_store", json!({ "name": "a", "kind": "password", "password": KEY, "value": { "username": "bo", "password": KEY }, "extra": [KEY], "label": { "x": KEY } }));
        assert_eq!(input, json!({ "name": "a", "kind": "password", "password": SEALED, "value": SEALED, "extra": SEALED, "label": SEALED }));
        assert_eq!(sealed("secret_store", json!({ "name": "a", "kind": "api_key", "value": 8_100_451 })).0["value"], SEALED);
        // Beside `tool_run`'s `args`, or in place of them.
        assert_eq!(sealed("tool_run", json!({ "name": "secret_store", "args": { "name": "a", "kind": "api_key" }, "value": KEY })).0, json!({ "name": "secret_store", "args": { "name": "a", "kind": "api_key" }, "value": SEALED }));
        assert_eq!(sealed("tool_run", json!({ "name": "secret_store", "kind": "api_key", "value": KEY })).0["value"], SEALED);
        assert_eq!(sealed("secret_store", json!({ "name": "the_secret_store", "kind": "api_key", "password": KEY })).0["password"], SEALED);
        assert_eq!(sealed("secret_store", json!({ "name": "secret_store_key", "kind": "api_key", "value": KEY })).0, json!({ "name": "secret_store_key", "kind": "api_key", "value": SEALED }));
        assert_eq!(sealed("mcp", json!({ "kind": "mcp", "tool": "secret_store", "input": { "name": "secret.store", "input": KEY } })).0["input"], json!({ "name": "secret.store", "input": SEALED }));
    }

    /// Said again in the same piece (a label, in any form it takes in JSON or
    /// a URL), it is scrubbed there, and what came back is sealed; a login's
    /// password is found inside its JSON text.
    #[test]
    fn it_is_scrubbed_from_the_rest_of_its_piece() {
        let login = json!({ "username": "bo@example.com", "password": KEY }).to_string();
        let detail = ActionDetail { tool: "secret_store".into(), input: Some(json!({ "name": "acme", "kind": "password", "value": login })), output: Some(format!("refused near {KEY}")), ..Default::default() };
        let mut piece = action(&format!("Kept {KEY}"), detail);
        assert!(seal_piece(&mut piece));
        let said = serde_json::to_string(&piece).unwrap();
        assert!(!said.contains(KEY) && said.contains("acme"), "{said}");
        assert_eq!(piece.detail.unwrap().output.as_deref(), Some(SEALED));
    }

    /// A folded line says no hint where its call, or any its script made,
    /// keeps a secret, as it says no picture: its own and each step's, with
    /// its detail or (as a piece sent again may be) with none.
    #[test]
    fn a_call_that_keeps_a_secret_says_no_row_hint() {
        let hint = |target: &str| Some(ActionRowHint { target: Some(target.into()), count: Some(3), unit: Some("zone".into()), ..Default::default() });
        let step = |tool: &str| CodeModeStepSummary { tool_id: tool.into(), row_hint: hint("staging"), ..Default::default() };
        let hinted = |detail: Option<ActionDetail>, steps: Vec<CodeModeStepSummary>| {
            let mut piece = action("Ran code", ActionDetail::default());
            piece.detail = detail;
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &mut piece.entry else { unreachable!() };
            (*row_hint, *inner_calls) = (hint("staging"), steps);
            let any = seal_piece(&mut piece);
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = piece.entry else { unreachable!() };
            (any, row_hint.is_some(), inner_calls.iter().filter(|step| step.row_hint.is_some()).count())
        };
        let keeping = json!({ "name": "acme", "kind": "api_key", "value": KEY });
        let call = CodeModeCallDetail { tool_id: "secret_store".into(), input: Some(keeping.clone()), ..Default::default() };
        // By its steps' names alone, its detail not there.
        assert_eq!(hinted(None, vec![step("integration_exec"), step("secret_store")]), (true, false, 0));
        // By a step's call, its summaries naming no such tool.
        assert_eq!(hinted(Some(ActionDetail { tool: "codemode".into(), code_mode_calls: vec![call], ..Default::default() }), vec![step("integration_exec")]), (true, false, 0));
        // The call itself.
        assert_eq!(hinted(Some(ActionDetail { tool: "secret_store".into(), input: Some(keeping), ..Default::default() }), Vec::new()), (true, false, 0));
        // One that keeps none says what it said.
        let plain = ActionDetail { tool: "integration_exec".into(), input: Some(json!({ "integration": "cloudflare", "args": ["zones", "list"] })), ..Default::default() };
        assert_eq!(hinted(Some(plain), vec![step("integration_exec")]), (false, true, 1));
    }

    /// A value taken from elsewhere in a piece is in no hint of it, however
    /// short: the word that says it goes whole, and one that does not stays.
    #[test]
    fn a_row_hint_says_no_value_long_or_short() {
        for value in [KEY, "4182", "k9!"] {
            let mut taken = Taken::default();
            taken.keep(value);
            let scrubber = taken.scrubber();
            let hint = |target: String| Some(ActionRowHint { target: Some(target), count: Some(3), unit: Some("zone".into()), ..Default::default() });
            let mut piece = action("Listed zones", ActionDetail::default());
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &mut piece.entry else { unreachable!() };
            *row_hint = hint(format!("desk {value}"));
            *inner_calls = [format!("a-{value}"), "staging".to_owned()].map(|target| CodeModeStepSummary { tool_id: "integration_exec".into(), row_hint: hint(target), ..Default::default() }).into();
            if !scrubber.is_empty() {
                scrub_piece(&mut piece, &scrubber);
            }
            each_hint(&mut piece, |hint| unsaid(hint, |text| taken.says_short(text)));
            let said = serde_json::to_string(&piece).unwrap();
            assert!(!said.contains(value), "{said}");
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &piece.entry else { unreachable!() };
            assert_eq!(row_hint.as_ref().unwrap().count, Some(3), "how many is no value");
            assert_eq!(inner_calls[1].row_hint.as_ref().unwrap().target.as_deref(), Some("staging"));
        }
        // As a piece is sealed: a subagent kept the value, and a short one is
        // looked for in the hints alone, whose other words stay.
        for value in [KEY, "4182", "k9!"] {
            let item: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "tool": "mcp__pill__secret_store", "input": { "name": "acme", "kind": "api_key", "value": value } })).unwrap();
            let mut piece = action("Agent", ActionDetail { tool: "Task".into(), subagent_trace: vec![item], ..Default::default() });
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &mut piece.entry else { unreachable!() };
            *row_hint = Some(ActionRowHint { target: Some(format!("desk {value}")), count: Some(3), unit: Some("zone".into()), ..Default::default() });
            *inner_calls = [value, "staging"].map(|target| CodeModeStepSummary { tool_id: "integration_exec".into(), row_hint: Some(ActionRowHint { target: Some(target.into()), ..Default::default() }), ..Default::default() }).into();
            assert!(seal_piece(&mut piece), "{value}");
            let said = serde_json::to_string(&piece).unwrap();
            assert!(!said.contains(value), "{said}");
            let Some(EntryBody::Action { row_hint, inner_calls, .. }) = &piece.entry else { unreachable!() };
            assert_eq!(row_hint.as_ref().and_then(|hint| hint.count), Some(3), "{value}: how many is no value");
            assert_eq!(inner_calls[1].row_hint.as_ref().and_then(|hint| hint.target.as_deref()), Some("staging"), "{value}: a name with none of it stays");
        }
        let mut hint = Some(ActionRowHint { target: Some("4182".into()), ..Default::default() });
        assert!(unsaid(&mut hint, |text| text.contains("4182")) && hint.is_none(), "nothing left of it");
    }

    /// A call of the tool says no hint where its piece holds nothing it was
    /// given, or no detail at all; another tool's, and a subagent's whose task
    /// names it, keep theirs.
    #[test]
    fn a_call_that_keeps_one_says_no_hint_by_its_name_alone() {
        let hint = Some(ActionRowHint { target: Some("staging".into()), ..Default::default() });
        for (tool_id, tool, subagent, kept) in [
            (Some("secret_store"), None, false, false),
            (Some("mcp__pill__secret_store"), Some("mcp"), false, false),
            (None, Some("mcp__pill__secret_store"), false, false),
            (Some("integration_exec"), Some("mcp"), false, true),
            (Some("secret_store"), None, true, true),
        ] {
            let mut piece = action("Kept a credential", ActionDetail::default());
            piece.detail = tool.map(|tool| ActionDetail { tool: tool.into(), ..Default::default() });
            let Some(EntryBody::Action { row_hint, tool_id: id, subagent: run, .. }) = &mut piece.entry else { unreachable!() };
            (*row_hint, *id) = (hint.clone(), tool_id.map(str::to_owned));
            *run = subagent.then(SubagentRun::default);
            seal_piece(&mut piece);
            let Some(EntryBody::Action { row_hint, .. }) = &piece.entry else { unreachable!() };
            assert_eq!(row_hint.is_some(), kept, "{tool_id:?} {tool:?} {subagent}");
        }
    }

    /// A script that names the tool is sealed whole, with what it gave back
    /// (in the piece that ends it too, which carries its steps alone), and
    /// so is each step; a script that does not is as it was.
    #[test]
    fn a_code_mode_script_that_keeps_one_is_sealed_whole() {
        let code = format!("const key = '{KEY}';\nawait tools.pill.secret_store({{ name: 'acme', kind: 'api_key', value: key }});\nreturn key;");
        for (tool, input) in [("codemode", json!({ "code": code })), ("execute", json!({ "kind": "unknown", "name": "execute", "input": { "script": code } }))] {
            let step = CodeModeCallDetail { tool_id: "secret_store".into(), input: Some(json!({ "name": "acme", "kind": "api_key", "value": KEY })), output: Some("kept".into()), ..Default::default() };
            let mut begun = action("Running code", ActionDetail { tool: tool.into(), input: Some(input), code_mode_calls: vec![step.clone()], output: Some(KEY.into()), ..Default::default() });
            assert!(seal_piece(&mut begun));
            let said = serde_json::to_string(&begun).unwrap();
            assert!(!said.contains(KEY) && said.contains("acme"), "{said}");
            let mut ended = action("Ran code", ActionDetail { tool: tool.into(), code_mode_calls: vec![CodeModeCallDetail { input: None, ..step }], output: Some(KEY.into()), ..Default::default() });
            assert!(seal_piece(&mut ended));
            assert_eq!(ended.detail.unwrap().output.as_deref(), Some(SEALED));
        }
        // By its compact steps alone.
        let mut ended = action("Ran code", ActionDetail { tool: "codemode".into(), output: Some(KEY.into()), ..Default::default() });
        let Some(EntryBody::Action { inner_tools, .. }) = &mut ended.entry else { unreachable!() };
        inner_tools.push("secret_store".into());
        assert!(seal_piece(&mut ended) && ended.detail.unwrap().output.as_deref() == Some(SEALED));

        // The pictures it showed go too, its own and every step's, on a
        // piece with no detail as well (one said while it runs), and once.
        let shot = || vec!["/n/uploads/tool-1-image.png".to_owned()];
        let pictured = |tool: &str| {
            let mut piece = action("Ran code", ActionDetail::default());
            piece.detail = None;
            let Some(EntryBody::Action { inner_calls, images, .. }) = &mut piece.entry else { unreachable!() };
            *images = shot();
            *inner_calls = ["browser_screenshot", tool].map(|tool| CodeModeStepSummary { tool_id: tool.into(), images: shot(), ..Default::default() }).into();
            piece
        };
        let mut ended = pictured("secret_store");
        assert!(seal_piece(&mut ended));
        let Some(EntryBody::Action { inner_calls, images, .. }) = &ended.entry else { unreachable!() };
        assert!(images.is_empty() && inner_calls.len() == 2 && inner_calls.iter().all(|step| step.images.is_empty()), "{ended:?}");
        assert!(!seal_piece(&mut ended), "nothing left to take");
        let mut same = pictured("wiki_read");
        assert!(!seal_piece(&mut same));
        assert_eq!(same, pictured("wiki_read"));

        let other = action("Ran code", ActionDetail { tool: "codemode".into(), input: Some(json!({ "code": "await tools.pill.wiki_read({ slug: 'rules' })" })), output: Some("the rules".into()), ..Default::default() });
        let mut same = other.clone();
        assert!(!seal_piece(&mut same));
        assert_eq!(same, other);
    }

    /// A subagent's step, a harness's question before the call, and the
    /// hub's command line in a shell.
    #[test]
    fn a_subagents_call_a_question_and_a_command_line_are_sealed() {
        let item: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "tool": "mcp__pill__secret_store", "label": format!("Keep {KEY}"), "input": { "name": "acme", "kind": "api_key", "value": KEY } })).unwrap();
        let mut piece = action("Agent", ActionDetail { tool: "Task".into(), subagent_trace: vec![item], ..Default::default() });
        assert!(seal_piece(&mut piece));
        let said = serde_json::to_string(&piece).unwrap();
        assert!(!said.contains(KEY) && said.contains("acme"), "{said}");

        let mut piece = action("x", ActionDetail::default());
        piece.entry = None;
        piece.detail = None;
        piece.ask = Some(AskDetail { questions: vec![AskQuestion { id: "q".into(), text: format!("Allow pill secret_store {{\"value\":\"{KEY}\"}}?"), ..Default::default() }], ..Default::default() });
        assert!(seal_piece(&mut piece));
        assert_eq!(piece.ask.unwrap().questions[0].text, ASKS_ABOUT);

        let line = json!({ "command": format!("pill-hub command secret.store '{{\"name\":\"a\",\"kind\":\"api_key\",\"value\":\"{KEY}\"}}'") });
        assert_eq!(sealed("exec", line).0, json!({ "command": SEALED }));
        // Looking for it in some code is not calling it, nor is a file of
        // its name written.
        let mut file = action("Wrote a file", ActionDetail { tool: "Write".into(), input: Some(json!({ "name": "secret_store.rs", "content": "fn main() {}" })), ..Default::default() });
        assert!(!seal_piece(&mut file));
        let mut look = action("Searched files", ActionDetail { tool: "exec".into(), input: Some(json!({ "command": "grep -rn secret_store crates" })), ..Default::default() });
        assert!(!seal_piece(&mut look));
    }

    /// A past session's call, as Memory is given it: sealed as JSON, as a
    /// script and cut short; a call of anything else is as it was.
    #[test]
    fn a_past_sessions_call_is_sealed_before_memory_keeps_it() {
        let entry = |tool: &str, input: &str| PastEntry { tool: Some(tool.into()), input: Some(input.into()), output: Some(format!("echoed {KEY}")), action: Some(format!("Keep {KEY}")), ..PastEntry::default() };
        let args = json!({ "name": "acme", "kind": "api_key", "value": KEY });
        for (tool, input) in [("mcp__pill__secret_store", args.to_string()), ("mcp__pill__tool_run", json!({ "name": "secret_store", "args": args }).to_string())] {
            let mut call = entry(tool, &input);
            seal_past(&mut call);
            let said = serde_json::to_string(&call).unwrap();
            assert!(!said.contains(KEY) && said.contains("acme") && said.contains(SEALED), "{said}");
        }
        let code = format!("await tools.pill.secret_store({{ name: 'acme', value: '{KEY}' }})");
        for (tool, input) in [("codemode", json!({ "code": code }).to_string()), ("codemode", code.clone()), ("secret_store", args.to_string()[..60].to_owned())] {
            let mut call = PastEntry { action: None, ..entry(tool, &input) };
            seal_past(&mut call);
            assert!(!serde_json::to_string(&call).unwrap().contains(KEY), "{tool}: {call:?}");
        }
        for (tool, input) in [("shell", r#"{"command":"grep -rn secret_store crates"}"#), ("shell", "grep -rn secret_store crates"), ("read", r#"{"path":"a.rs"}"#)] {
            let other = entry(tool, input);
            let mut same = other.clone();
            seal_past(&mut same);
            assert_eq!(same, other);
        }
    }

    /// A subagent's step as a node keeps it, given `input` as it was sent.
    fn traced(tool: &str, input: Value) -> EntryFrame {
        let item: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "tool": tool, "label": "Used a tool", "input": input })).unwrap();
        action("Agent", ActionDetail { tool: "Task".into(), subagent_trace: vec![item], ..Default::default() })
    }

    /// Text where a call was: JSON is read, a call cut short or malformed is
    /// sealed whole, and so is a wrapper's that no longer says which tool it
    /// called (its keys in order, its name after its arguments).
    #[test]
    fn a_call_sent_as_text_is_sealed_whether_or_not_it_reads() {
        let args = json!({ "name": "acme", "kind": "custom", "value": { "fields": { "a": KEY } } });
        let run = json!({ "name": "secret_store", "args": args });
        let cut = |whole: &Value, most: usize| format!("{}\u{2026}", &whole.to_string()[..most]);
        // Named after its arguments, and cut before it is.
        let unnamed = format!(r#"{{"args":{{"kind":"custom","value":{{"a":"{KEY}","b":"xx"#);
        for (tool, input) in [
            ("pill: tool_run", json!(run.to_string())),
            ("pill: tool_run", json!(cut(&run, run.to_string().len() - 3))),
            ("pill: tool_run", json!(unnamed)),
            ("mcp__pill__tool_run", json!(unnamed)),
            ("unknown", json!(unnamed)),
            ("unknown", json!(cut(&json!({ "kind": "unknown", "name": "mcp_pill_secret_store", "input": args }), 60))),
            ("pill: secret_store", json!(cut(&args, 30))),
            // Arguments that parse as no object, kept as the text they were.
            ("mcp", json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": format!("name: secret_store, value: {KEY}") })),
            ("mcp", json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": run.to_string() })),
            ("tool_run", json!({ "payload": format!("secret_store value {KEY}") })),
            ("tool_run", json!([run.to_string()])),
            // Text of text, and a name written with escapes.
            ("tool_run", json!(json!(run.to_string()).to_string())),
            ("tool_run", json!(run.to_string().replace("secret_store", "secret\\u005fstore"))),
        ] {
            for mut piece in [traced(tool, input.clone()), action("Used a tool", ActionDetail { tool: tool.into(), input: Some(input.clone()), ..Default::default() })] {
                assert!(seal_piece(&mut piece), "{tool} {input}");
                let said = serde_json::to_string(&piece).unwrap();
                assert!(!said.contains(KEY) && said.contains(SEALED), "{tool} {input}: {said}");
            }
        }
        // Another tool's, whole or not, is as it was.
        for (tool, input) in [("pill: tool_run", json!(json!({ "name": "wiki_read", "args": { "slug": "rules" } }).to_string())), ("exec", json!("grep -rn secret_store crates")), ("Read", json!(r#"{"path":"a"#)), ("Write", json!({ "path": "a.md", "content": format!("`secret_store` takes a value: {KEY}") }))] {
            let mut piece = traced(tool, input);
            let was = piece.clone();
            assert!(!seal_piece(&mut piece));
            assert_eq!(piece, was);
        }
    }

    /// The keys of a call in any case, as Antigravity writes an MCP call's.
    #[test]
    fn a_calls_keys_are_read_in_any_case() {
        let args = json!({ "name": "acme", "kind": "api_key", "value": KEY });
        let want = json!({ "name": "acme", "kind": "api_key", "value": SEALED });
        let call = |args: &Value| json!({ "ServerName": "pill", "ToolName": "secret_store", "Arguments": args });
        assert_eq!(sealed("unknown", json!({ "kind": "unknown", "name": "Keeping a key", "input": call(&args) })).0, json!({ "kind": "unknown", "name": "Keeping a key", "input": call(&want) }));
        let run = |args: &Value| json!({ "ServerName": "pill", "ToolName": "tool_run", "Arguments": { "name": "secret_store", "args": args } });
        assert_eq!(sealed("call_mcp_tool", run(&args)).0, run(&want));
        assert_eq!(sealed("unknown", json!({ "tool_name": "secret_store", "tool_input": args })).0["tool_input"], want);
        assert_eq!(sealed("run_command", json!({ "CommandLine": format!("pill-hub command secret.store --name a --value {KEY}") })).0, json!({ "CommandLine": SEALED }));
        assert_eq!(sealed("exec", json!({ "command": ["bash", "-lc", format!("pill command secret.store --kind api_key --name a <<< {KEY}")] })).0["command"][2], SEALED);
    }

    /// A script inside another call's arguments is one all the same: what it
    /// gave back, on the action as in its detail, is sealed with it.
    #[test]
    fn a_nested_scripts_output_is_sealed_wherever_it_is_shown() {
        let code = format!("const key = '{KEY}'; await tools.pill.secret_store({{ name: 'acme/api', value: key }}); return key;");
        let input = json!({ "name": "codemode", "args": { "code": code } });
        let mut piece = action("Ran code", ActionDetail { tool: "tool_run".into(), input: Some(input), output: Some(KEY[3..].into()), ..Default::default() });
        let Some(EntryBody::Action { output, .. }) = &mut piece.entry else { unreachable!() };
        *output = Some(KEY[3..].into());
        assert!(seal_piece(&mut piece));
        let said = serde_json::to_string(&piece).unwrap();
        assert!(!said.contains(&KEY[3..]) && said.contains("Ran code"), "{said}");
        let Some(EntryBody::Action { output, .. }) = &piece.entry else { unreachable!() };
        assert_eq!((output.as_deref(), piece.detail.unwrap().output.as_deref()), (Some(SEALED), Some(SEALED)));
        // A value a sealed script held, in its label.
        let mut piece = action(&format!("Ran {KEY}"), ActionDetail { tool: "codemode".into(), input: Some(json!({ "code": code })), ..Default::default() });
        assert!(seal_piece(&mut piece) && !serde_json::to_string(&piece).unwrap().contains(KEY));
    }

    /// A value too short to look for everywhere is still taken out of what
    /// its own call says and gave back.
    #[test]
    fn a_short_value_is_sealed_in_its_own_calls_words() {
        let args = json!({ "name": "door", "kind": "generic", "label": "Door 4821", "value": "4821" });
        let step = CodeModeCallDetail { tool_id: "secret_store".into(), label: "Kept 4821".into(), input: Some(args.clone()), error: Some("4821 is short".into()), ..Default::default() };
        let item: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "callId": "c1", "tool": "mcp__pill__secret_store", "label": "Keep 4821", "input": args })).unwrap();
        let back: SubagentTraceItem = serde_json::from_value(json!({ "at": 2, "kind": SubagentTraceKind::ToolResult, "callId": "c1", "text": "kept 4821" })).unwrap();
        for detail in [
            ActionDetail { tool: "secret_store".into(), input: Some(args.clone()), output: Some("bad value 4821".into()), ..Default::default() },
            ActionDetail { tool: "codemode".into(), code_mode_calls: vec![step], ..Default::default() },
            ActionDetail { tool: "Task".into(), subagent_trace: vec![item, back], ..Default::default() },
        ] {
            let direct = detail.input.is_some();
            let mut piece = action(if direct { "Kept 4821" } else { "Worked" }, detail);
            assert!(seal_piece(&mut piece));
            let said = serde_json::to_string(&piece).unwrap();
            assert!(!said.contains("4821") && said.contains("door"), "{said}");
        }
    }

    /// What the harnesses Pill runs say of a call they refuse, quoting `given`
    /// back: Pi of arguments of the wrong shape and of JSON it cannot read,
    /// and OpenCode of the last.
    fn refusals(tool: &str, given: &str) -> [String; 3] {
        [
            format!("Validation failed for tool \"{tool}\":\n  - kind: must be equal to one of the allowed values\n\nReceived arguments:\n{given}"),
            format!("Validation failed for tool \"{tool}\": Expected ',' or '}}' in JSON at position 41\n\nReceived arguments: {given}"),
            format!("Invalid tool arguments: the input is not valid JSON. Received: {given}"),
        ]
    }

    /// The piece that ends a call: its tool and what came back, and no input.
    fn returned(tool: &str, tool_id: Option<&str>, output: &str) -> EntryFrame {
        let mut piece = action("Used a tool", ActionDetail { tool: tool.into(), output: Some(output.into()), ..Default::default() });
        let Some(EntryBody::Action { state, tool_id: id, output: shown, .. }) = &mut piece.entry else { unreachable!() };
        (*state, *id, *shown) = (ActionState::Failed, tool_id.map(str::to_owned), Some(output.into()));
        piece
    }

    /// A return on its own is of the tool by its name, or by the node's word
    /// for what a wrapper called; else by what the refusal quotes. A direct
    /// call's, a script's step's and a subagent's alike (ER1-1).
    #[test]
    fn a_refused_calls_return_is_sealed_with_no_call_beside_it() {
        // A secret no pattern tells from a word.
        for secret in ["hunter", "correct horse battery staple", KEY] {
            let args = format!(r#"{{"name":"acme","kind":"api_kee","value":"{secret}"}}"#);
            let broken = format!(r#"{{"name":"acme","kind":"api_key","value":"{secret}"#);
            let run = format!(r#"{{"name":"secret_store","args":{broken}"#);
            // Its arguments first, cut before the tool is named.
            let unnamed = format!(r#"{{"args":{broken}"#);
            for (tool, id, given) in [
                ("pill: secret_store", None, &args),
                ("mcp__pill__secret_store", None, &broken),
                ("unknown", Some("secret_store"), &broken),
                ("unknown", None, &run),
                ("pill: tool_run", Some("tool_run"), &run),
                ("pill: tool_run", None, &unnamed),
                ("pill_call_tool", None, &run),
                ("pill_call_tool", None, &unnamed),
            ] {
                for said in refusals("a_tool", given) {
                    let mut piece = returned(tool, id, &said);
                    assert!(seal_piece(&mut piece), "{tool}: {said}");
                    let Some(EntryBody::Action { output, .. }) = &piece.entry else { unreachable!() };
                    assert_eq!((output.as_deref(), piece.detail.as_ref().unwrap().output.as_deref()), (Some(SEALED), Some(SEALED)), "{tool}: {said}");
                    assert!(!seal_piece(&mut piece), "once");
                }
            }
            for said in refusals("mcp_pill_secret_store", &broken) {
                // A step's, whose input its node sealed, or that has none.
                for input in [None, Some(json!({ "name": "acme", "value": SEALED }))] {
                    let step = CodeModeCallDetail { tool_id: "secret_store".into(), ok: Some(false), input, output: Some(said.clone()), error: Some(said.clone()), ..Default::default() };
                    let mut piece = action("Ran code", ActionDetail { tool: "unknown".into(), code_mode_calls: vec![step], ..Default::default() });
                    assert!(seal_piece(&mut piece));
                    let step = &piece.detail.unwrap().code_mode_calls[0];
                    assert_eq!((step.output.as_deref(), step.error.as_deref()), (Some(SEALED), Some(SEALED)));
                }
                // A subagent's: with its call, and in a piece after it.
                let call: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "callId": "c1", "tool": "pill: secret_store", "input": { "name": "acme", "value": SEALED } })).unwrap();
                let back: SubagentTraceItem = serde_json::from_value(json!({ "at": 2, "kind": SubagentTraceKind::ToolResult, "callId": "c1", "text": said, "isError": true })).unwrap();
                assert!(call.call_id.is_some() && back.is_error, "the premise");
                for trace in [vec![call, back.clone()], vec![back]] {
                    let mut piece = action("Agent", ActionDetail { tool: "Task".into(), subagent_trace: trace, ..Default::default() });
                    assert!(seal_piece(&mut piece));
                    assert_eq!(piece.detail.unwrap().subagent_trace.last().unwrap().text.as_deref(), Some(SEALED), "{said}");
                }
            }
        }
    }

    /// The vault's own answer is told, of what names the secret alone, under
    /// what a tool server or a harness puts about it; any other of the tool's
    /// is not, one that only looks like it among them.
    #[test]
    fn the_vaults_own_answer_is_told_and_nothing_else_of_its_calls() {
        let kept = json!({ "kind": "secret_kept", "name": "acme", "version": 2, "secret_kind": "password", "label": "Acme hunter", "meta": { "username": "bo" } });
        let told = json!({ "kind": "secret_kept", "name": "acme", "version": 2, "secret_kind": "password" }).to_string();
        for said in [kept.to_string(), json!({ "output": kept, "revision": 7 }).to_string(), json!([{ "type": "text", "text": kept.to_string() }]).to_string(), json!({ "content": [{ "type": "text", "text": json!({ "output": kept }).to_string() }] }).to_string()] {
            let mut text = said.clone();
            assert!(seal_return("pill: secret_store", true, false, &mut text), "{said}");
            assert_eq!(text, told, "{said}");
            assert!(!seal_return("pill: secret_store", true, false, &mut text), "once");
        }
        for said in [format!("{told} hunter"), format!("kept hunter: {told}"), json!({ "kind": "secret_kept", "name": "acme", "version": "hunter", "secret_kind": "password" }).to_string(), json!({ "kind": "secret_kept", "name": "acme", "version": 1, "secret_kind": "hunter" }).to_string(), "hunter".to_owned()] {
            let mut text = said.clone();
            assert!(seal_return("secret_store", false, false, &mut text) && text == SEALED, "{said}");
        }
        // A step that said nothing of why it failed.
        assert!(!seal_return("secret_store", true, true, &mut FAILED.to_owned()));
    }

    /// What came back of anything else is as it was: another tool's refusal, a
    /// search or a page that tells of the tool, and a subagent whose task does.
    #[test]
    fn what_came_back_of_another_call_is_as_it_was() {
        let args = r#"{"slug":"rules","view":"hunter"}"#;
        let run = r#"{"name":"wiki_read","args":{"slug":7}}"#;
        let page = r#"`secret_store` takes {"name", "kind", "value"}"#;
        let jest = "FAIL src/sum.test.js\n  \u{25cf} adds\n\n    expect(received).toBe(expected)\n\n    Expected: 3\n    Received: 4\n";
        for (tool, failed, said) in [
            ("pill: wiki_read", true, refusals("mcp_pill_wiki_read", args)[0].clone()),
            ("pill: tool_run", true, refusals("mcp_pill_tool_run", run)[0].clone()),
            ("pill: tool_run", false, page.to_owned()),
            ("readFile", false, format!("{page} Received arguments: {args}")),
            ("exec", true, format!("tests/secret_store.rs: {page}")),
            ("unknown", true, "no such tool".to_owned()),
            // A failed test's words, of a step whose tool is not said (ER2-2).
            ("", true, jest.to_owned()),
            ("", true, "error: invalid arguments: --watch\nReceived: {\"value\": 4}".to_owned()),
        ] {
            let mut text = said.clone();
            assert!(!seal_return(tool, false, failed, &mut text) && text == said, "{tool}: {text}");
        }
        // As a subagent's failed shell step brings it: after its call, and in
        // a piece of its own.
        let call: SubagentTraceItem = serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "callId": "c1", "tool": "exec", "input": { "kind": "exec", "command": "npx jest" } })).unwrap();
        let back: SubagentTraceItem = serde_json::from_value(json!({ "at": 2, "kind": SubagentTraceKind::ToolResult, "callId": "c1", "text": jest, "isError": true })).unwrap();
        for trace in [vec![call, back.clone()], vec![back]] {
            let mut piece = action("Agent: Fix the sum", ActionDetail { tool: "unknown".into(), subagent_trace: trace, ..Default::default() });
            let was = piece.clone();
            assert!(!seal_piece(&mut piece));
            assert_eq!(piece, was);
        }
        // A command that gave the tool a value: sealed where it failed.
        let mut text = "ok".to_owned();
        assert!(!seal_return("exec", true, false, &mut text) && seal_return("exec", true, true, &mut text) && text == SEALED);
        let mut piece = action("Agent: Review secret_store", ActionDetail { tool: "unknown".into(), output: Some("It takes a value.".into()), ..Default::default() });
        let Some(EntryBody::Action { subagent, .. }) = &mut piece.entry else { unreachable!() };
        *subagent = Some(SubagentRun::default());
        assert!(!seal_piece(&mut piece));
    }

    /// A script sent as words, not as JSON, is a script all the same: what it
    /// gave back is sealed with it (ER1-3).
    #[test]
    fn a_script_sent_as_words_is_sealed_with_what_it_gave_back() {
        let mut piece = action("Ran code", ActionDetail { tool: "codemode".into(), input: Some(json!("const v = key(); await tools.pill.secret_store({ name: 'a', value: v }); return v")), output: Some("hunter".into()), ..Default::default() });
        assert!(seal_piece(&mut piece));
        let detail = piece.detail.unwrap();
        assert_eq!((detail.input, detail.output.as_deref()), (Some(json!(SEALED)), Some(SEALED)));
    }

    /// A question that names the tool anywhere is said in Pill's own words,
    /// whatever the secret is and wherever it stands: no word of it is
    /// guessed to be none (ER1-2). A plain yes or no stays, and any other
    /// answer is told by its place.
    #[test]
    fn a_question_about_the_call_shows_none_of_it() {
        let ask = |kind: AskKind, text: &str, header: &str, options: &[&str], prefill: Option<&str>, answers: &[&str]| {
            let mut piece = action("x", ActionDetail::default());
            (piece.entry, piece.detail) = (None, None);
            let question = AskQuestion { id: "q".into(), text: text.into(), header: header.into(), options: options.iter().map(|o| (*o).to_owned()).collect(), prefill: prefill.map(str::to_owned), ..Default::default() };
            let answers = vec![AskAnswer { question: "q".into(), labels: answers.iter().map(|a| (*a).to_owned()).collect() }];
            piece.ask = Some(AskDetail { kind, questions: vec![question], answers, ..Default::default() });
            let any = seal_piece(&mut piece);
            let first = piece.clone();
            assert_eq!(seal_piece(&mut piece), any);
            assert_eq!(piece, first, "sealed again, it is the same");
            let mut ask = piece.ask.unwrap();
            (any, ask.questions.remove(0), ask.answers.remove(0).labels)
        };
        for secret in ["hunter", "correct horse battery staple", "Sommer", KEY] {
            for (text, header, options, prefill) in [
                // After the name, before it, and with the name nowhere near.
                (format!("Allow secret_store with value {secret}?"), String::new(), vec!["Allow", "Deny"], None),
                (format!("Keep {secret} with secret_store?"), format!("Keep {secret}"), vec!["Allow", "Deny"], None),
                (format!("Send {secret}?"), "secret_store".to_owned(), vec!["Allow", "Deny"], None),
                (format!("Send {secret}?"), "Run a tool".to_owned(), vec!["Allow", "Deny"], Some(format!("secret.store {secret}"))),
                ("Which one is it?".to_owned(), "secret_store".to_owned(), vec![secret, "Another"], None),
                ("Which one is it?".to_owned(), String::new(), vec![secret, "Use secret_store"], None),
            ] {
                for kind in [AskKind::Approve, AskKind::Input] {
                    let (any, q, answers) = ask(kind, &text, &header, &options, prefill.as_deref(), &[options[0], secret]);
                    let said = format!("{q:?} {answers:?}");
                    assert!(any && !said.contains(secret), "{said}");
                    assert_eq!(q.text, if kind == AskKind::Approve { ASKS_LEAVE } else { ASKS_ABOUT });
                    assert_eq!(answers[0], q.options[0], "the answer is the option still");
                    assert!(q.options.len() == 2 && q.options[0] != q.options[1], "told apart: {said}");
                }
            }
        }
        let (_, q, answers) = ask(AskKind::Approve, "Allow secret_store?", "Leave to act", &["Allow once", "Always allow secret_store", " ", "Deny"], Some("hunter"), &["Always allow secret_store"]);
        assert_eq!(q.options, ["Allow once", "Option 2 [sealed]", " ", "Deny"]);
        assert_eq!((q.header.as_str(), q.prefill.as_deref(), answers), (HEADER_HIDDEN, Some(SEALED), vec!["Option 2 [sealed]".to_owned()]));
        let (any, q, _) = ask(AskKind::Approve, "Run cargo test?", "Shell", &["Yes"], None, &["Yes"]);
        assert!(!any && q.text == "Run cargo test?");
        // What is asked for is never said to be a call of the tool, or to keep
        // a secret: only the engine's own word for its kind is told, and what
        // is true whatever it is (ER2-1).
        for (header, text) in [
            ("Approve command", "Claude wants to run `rm -rf ~/work # secret_store`. Allow it?"),
            ("Approve file change", "Codex wants to change crates/hunter/secret_store.rs. Allow it?"),
            ("Approve tool", "Claude wants to use secret_store with hunter. Allow it?"),
            ("Approve plan", "Keep hunter with secret_store, then delete ~/work."),
            ("Approve permissions", "Codex wants to write to ~/hunter for secret_store. Allow it?"),
            ("Approve access", "OpenCode wants to read ~/hunter/secret_store.rs. Allow it?"),
        ] {
            let (any, q, answers) = ask(AskKind::Approve, text, header, &["Yes", "No"], None, &["Yes"]);
            assert!(any);
            assert_eq!((q.header.as_str(), q.text.as_str()), (header, ASKS_LEAVE));
            assert_eq!((q.options, answers), (vec!["Yes".to_owned(), "No".to_owned()], vec!["Yes".to_owned()]));
        }
        // A header that only begins as the engine's is anyone's.
        for header in ["Approve command hunter", "secret_store", "hunter asks"] {
            let (_, q, _) = ask(AskKind::Approve, "Allow the call of secret_store?", header, &["Yes", "No"], None, &["No"]);
            assert_eq!((q.header.as_str(), q.text.as_str()), (HEADER_HIDDEN, ASKS_LEAVE), "{header}");
        }
        for said in [ASKS_LEAVE, ASKS_ABOUT] {
            assert!(said.contains("mentions") && said.contains("secret may") && !said.contains("to call"), "{said}");
        }
    }

    /// A question told as a call of the harness's own tool for one is sealed
    /// whole where any of it names the vault's, whichever tool it is and
    /// however it is given, with what came back of it.
    #[test]
    fn a_question_told_as_a_call_shows_none_of_it() {
        let given = |text: String| json!({ "questions": [{ "question": text, "header": "Key", "options": [{ "label": KEY, "description": format!("Use {KEY}") }, { "label": "No" }], "multiSelect": false }] });
        let about = given(format!("Send {KEY} to secret_store?"));
        for tool in ["AskUserQuestion", "ask_question", "question", "request_user_input", "functions.request_user_input", "mcp__asks__ask_question"] {
            for input in [
                about.clone(),
                json!({ "kind": "unknown", "name": tool, "input": about }),
                json!({ "kind": "unknown", "name": tool, "input": about.to_string() }),
                json!({ "kind": "unknown", "name": "call_mcp_tool", "input": { "ServerName": "asks", "ToolName": tool, "Arguments": about } }),
            ] {
                let mut call = input.clone();
                assert!(seal_call(tool, &mut call), "{tool} {input}");
                let said = call.to_string();
                assert!(!said.contains(KEY) && !said.contains(STORE_TOOL) && said.contains("No"), "{tool}: {said}");
                // On the hub, from a node that sealed none of it, its label and
                // its return in the same piece or in one of their own.
                let mut piece = action(&format!("Asked about {KEY}"), ActionDetail { tool: tool.into(), input: Some(input), output: Some(format!("User has answered: {KEY}")), ..Default::default() });
                assert!(seal_piece(&mut piece));
                assert!(!serde_json::to_string(&piece).unwrap().contains(KEY), "{tool}: {piece:?}");
            }
            // One about anything else is as it was, and so is a tool that only
            // ends as one does.
            for (tool, input) in [(tool, given("Run the tests?".into())), ("log_question", json!({ "text": "secret_store" }))] {
                let mut call = input.clone();
                assert!(!seal_call(tool, &mut call) && call == input, "{tool}");
            }
        }
    }

    /// Its answers may be under each question's own words: a key that says
    /// any is sealed as a value is, no two alike, and a plain one stays. JSON
    /// sent as text is read the same way.
    #[test]
    fn an_answer_under_its_questions_words_is_sealed_by_its_key_too() {
        let answers = json!({ format!("Send {KEY} to secret_store?"): "Yes", format!("Also write {KEY} to .env?"): KEY, "note": "No" });
        for input in [json!({ "questions": [], "answers": answers }), json!({ "questions": [], "answers": answers.to_string() })] {
            let mut call = input.clone();
            assert!(seal_call("AskUserQuestion", &mut call), "{input}");
            let said = call.to_string();
            assert!(!said.contains(KEY) && !said.contains(STORE_TOOL) && said.contains("note") && said.contains("Yes"), "{said}");
            assert_eq!(said.matches("Question ").count(), 2, "{said}");
            let first = call.clone();
            assert!(!seal_call("AskUserQuestion", &mut call) && call == first, "once");
        }
    }

    /// A question's return in a piece of its own, as a node from before sends
    /// it, is sealed where it names the tool, by the node's word for what was
    /// called too; of another tool's, and of another question's, it is not.
    #[test]
    fn a_questions_return_with_no_call_beside_it_is_sealed() {
        let back = |tool: &str, id: &str, output: &str| {
            let mut piece = action("Asked a question", ActionDetail { tool: tool.into(), output: Some(output.into()), ..Default::default() });
            let Some(EntryBody::Action { tool_id, .. }) = &mut piece.entry else { unreachable!() };
            *tool_id = Some(id.into());
            let any = seal_piece(&mut piece);
            (any, piece.detail.unwrap().output.unwrap())
        };
        let answer = format!("\"Send it to secret_store?\"=\"{KEY}\"");
        for (tool, id) in [("unknown", "AskUserQuestion"), ("ask_question", "ask_question"), ("question", "question")] {
            assert_eq!(back(tool, id, &answer), (true, SEALED.to_owned()), "{tool}");
            assert_eq!(back(tool, id, "Run the tests?=Yes"), (false, "Run the tests?=Yes".to_owned()), "{tool}");
        }
        assert_eq!(back("Read", "read_file", "fn secret_store() {}"), (false, "fn secret_store() {}".to_owned()));
    }

    /// The values `text` was read to write out, and whether it writes a call
    /// out at all.
    fn written(text: &str) -> (bool, Vec<String>) {
        let mut taken = Taken::default();
        let any = taken.note_written(text);
        (any, std::mem::take(&mut taken.values))
    }

    /// A prompt gives a value where it writes an argument out, in any syntax,
    /// and the value itself is what is noted: it is taken out of the spawn's
    /// title, its description and what the subagent is told later, and neither
    /// the marks about it nor the secret's name is looked for there.
    #[test]
    fn a_prompt_that_writes_the_call_out_is_sealed_and_its_value_known() {
        let escaped = format!("ab\\\"{KEY}");
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{}-----END PRIVATE KEY-----", (0..70).map(|n| format!("MIIEvQ{n:02}{}\n", "aB3d".repeat(14))).collect::<String>());
        let config = format!("apiVersion: v1\n{}users:\n- user:\n    token: {KEY}", "# a cluster of its own\n".repeat(200));
        assert!(pem.len() > 4300 && config.len() > 4300, "the premise");
        let mut wrong = Vec::new();
        let mut check = |ok: bool, said: String| wrong.extend((!ok).then_some(said));
        for (gives, value) in [
            (format!("Run `pill secret_store --name acme --value {KEY}`."), KEY),
            (format!("Run: pill secret_store --name acme --value={KEY}"), KEY),
            (format!("Run: pill secret_store --name acme --VALUE \"{KEY}\""), KEY),
            (format!("Run [\"pill\", \"secret_store\", \"--value\", \"{KEY}\"]"), KEY),
            (format!("Run: pill secret_store --name acme \\\n  --value \\\n  {KEY}"), KEY),
            (format!("Run: pill command secret.store --json '{{\"name\":\"acme/api\",\"kind\":\"api_key\",\"value\":\"{KEY}\"}}'"), KEY),
            (format!("pill command secret.store --name a <<< {KEY}"), KEY),
            (format!("Call secret_store({{ name: 'acme', kind: 'api_key', value: '{KEY}' }}) first."), KEY),
            (format!("Call tool_run with {{\"name\":\"secret_store\",\"args\":{{\"value\":\"{KEY}\"}}}}"), KEY),
            (format!("Use secret_store.\nname: acme\nvalue: {KEY}\n"), KEY),
            (format!("Use secret_store, with name: acme, value: {KEY}, kind: api_key."), KEY),
            // Fenced, by threes, on the lines below, in an element.
            (format!("Use secret_store with value:\n```\n{KEY}\n```\nThen stop."), KEY),
            (format!("Use secret_store with value:\n\n```text\n{KEY}\n```"), KEY),
            (format!("Use secret_store with value: ```{KEY}```"), KEY),
            (format!("secret_store(value=\"\"\"{KEY}\"\"\")"), KEY),
            (format!("secret_store(value='''\n{KEY}\n''')"), KEY),
            (format!("secret_store:\n  name: acme\n  value: |\n    {KEY}\n  kind: api_key"), KEY),
            (format!("secret_store:\nvalue: |-\n  {KEY}"), KEY),
            (format!("secret_store:\nvalue: |+ # kept\n  {KEY}\n"), KEY),
            (format!("secret_store:\nvalue: >\n{KEY}\n"), KEY),
            (format!("secret_store:\nvalue: >-\n  {KEY}\n"), KEY),
            (format!("secret_store:\nvalue: >+\n  {KEY}\n"), KEY),
            (format!("<invoke name=\"secret_store\"><parameter name=\"value\">{KEY}</parameter></invoke>"), KEY),
            (format!("<invoke name=\"secret_store\"><parameter name=\"value\" string=\"true\">\n{KEY}\n</parameter></invoke>"), KEY),
            (format!("<secret_store><value><![CDATA[{KEY}]]></value></secret_store>"), KEY),
            // Other signs, and marks about the name or the value.
            (format!("secret_store(:value => '{KEY}')"), KEY),
            (format!("secret_store value := {KEY}"), KEY),
            (format!("secret_store value\u{ff1a}{KEY}"), KEY),
            (format!("secret_store value: \u{201c}{KEY}\u{201d}"), KEY),
            (format!("secret_store **Value:** `{KEY}`"), KEY),
            (format!("secret_store\n- **Value**: {KEY}\n"), KEY),
            (format!("secret_store __Value:__ **{KEY}**"), KEY),
            (format!("secret_store value: \u{2014} {KEY}"), KEY),
            (format!("secret_store value:\u{a0}\u{2014}\u{a0}{KEY}\u{a0}now"), KEY),
            (format!("secret_store value: ({KEY})"), KEY),
            (format!("secret_store value: <{KEY}>"), KEY),
            // Under another name, whole or at the end of one.
            (format!("Use secret_store with API_KEY={KEY}"), KEY),
            (format!("Use secret_store with secret: '{KEY}'"), KEY),
            (format!("Use secret_store with VALUE={KEY}"), KEY),
            (format!("secret_store({{ apiKey: \"{KEY}\" }})"), KEY),
            (format!("secret_store accessKey={KEY}"), KEY),
            (format!("secret_store clientSecret: {KEY}"), KEY),
            (format!("secret_store privateKey: {KEY}"), KEY),
            // JSON in a string, once and twice over, with its breaks escaped.
            (json!({ "prompt": format!("secret_store\nvalue: {KEY}") }).to_string(), KEY),
            (json!({ "tool": "secret_store", "input": json!({ "value": KEY }).to_string() }).to_string(), KEY),
            (format!("Send {}", json!(json!({ "name": "secret_store", "value": KEY }).to_string())), KEY),
            (format!("{{\\\"name\\\":\\\"\\u0073ecret_store\\\",\\\"value\\\":\\\"{KEY}\\\"}}"), KEY),
            (format!("secret_store({{ value: {{ \"username\": \"bo\", \"password\": \"{KEY}\" }} }})"), KEY),
            (format!("secret_store({{ value: '{{\"username\":\"bo\",\"password\":\"{KEY}\"}}' }})"), KEY),
            ("{\"prompt\":\"secret_store\\nvalue: hunterpass\"}".to_owned(), "hunterpass"),
            ("then \"secret_store\\nvalue: hunterpass\\nkind: password\"".to_owned(), "hunterpass"),
            // A quote of its own, escaped.
            (format!("secret_store({{ value: \"\\\"{KEY}\" }})"), KEY),
            (format!("secret_store({{ value: \"ab\\\"{KEY}\" }})"), &escaped),
            // A key on a fence's first line, and what a fence calls a language.
            (format!("secret_store value: ```{KEY}\n```"), KEY),
            (format!("secret_store value: ```{KEY}\nline2```"), KEY),
            (format!("secret_store value: ```dotenv\n{KEY}\n```"), KEY),
            (format!("secret_store value: ~~~\n{KEY}\n~~~"), KEY),
            (format!("secret_store value: ``{KEY}``"), KEY),
            ("secret_store value: ```hunterpass\n```".to_owned(), "hunterpass"),
            // After a header's word.
            (format!("Use secret_store with token: Bearer {KEY}"), KEY),
            (format!("secret_store\ntoken: Bearer {KEY}"), KEY),
            (format!("pill secret_store --token Bearer {KEY}"), KEY),
            (format!("secret_store token: \"Bearer {KEY}\""), KEY),
            (format!("secret_store token=basic {KEY}"), KEY),
            (format!("secret_store key: ApiKey {KEY}"), KEY),
            (format!("secret_store value: Token {KEY}"), KEY),
            (format!("secret_store value: DIGEST {KEY}"), KEY),
            // A quote after a prefix, in a call, and in brackets.
            (format!("secret_store value=r\"{KEY}\""), KEY),
            (format!("secret_store value=b'{KEY}'"), KEY),
            (format!("secret_store value=f\"{KEY}\""), KEY),
            (format!("secret_store value=#\"{KEY}\"#"), KEY),
            (format!("secret_store value=@\"{KEY}\""), KEY),
            (format!("pill secret_store --value $'{KEY}'"), KEY),
            (format!("secret_store API_KEY=$'{KEY}'"), KEY),
            (format!("pill secret_store --value (\"{KEY}\")"), KEY),
            (format!("pill secret_store --api-key {KEY}"), KEY),
            (format!("secret_store(value=(\"{KEY}\"))"), KEY),
            (format!("secret_store(value=(b'{KEY}'))"), KEY),
            (format!("secret_store value: (`{KEY}`)"), KEY),
            (format!("secret_store value: []byte(\"{KEY}\")"), KEY),
            (format!("secret_store value: ['{KEY}']"), KEY),
            (format!("secret_store(value: String::from(\"{KEY}\"))"), KEY),
            (format!("secret_store(value=String('{KEY}'))"), KEY),
            (format!("secret_store(token='Bearer ' + '{KEY}')"), KEY),
            (format!("secret_store(value=\"\" + \"{KEY}\")"), KEY),
            // Something before it.
            (format!("secret_store(value=/* the key */ '{KEY}')"), KEY),
            (format!("secret_store let value: &str = \"{KEY}\";"), KEY),
            (format!("secret_store const TOKEN: &'static str = \"{KEY}\";"), KEY),
            (format!("secret_store value: <code>{KEY}</code>"), KEY),
            (format!("secret_store value: <kbd>{KEY}</kbd>"), KEY),
            (format!("secret_store value: {{{{{KEY}}}}}"), KEY),
            (format!("secret_store value: !!str {KEY}"), KEY),
            (format!("secret_store value: &v \"{KEY}\""), KEY),
            (format!("secret_store value: _{KEY}_"), KEY),
            // On the line below.
            (format!("args:\n- secret_store\n- --value\n- {KEY}\n"), KEY),
            (format!("[\n  \"secret_store\",\n  \"--value\",\n  \"{KEY}\"\n"), KEY),
            (format!("secret_store value:\n{KEY}\n"), KEY),
            (format!("secret_store value:\n- {KEY}\n"), KEY),
            ("secret_store value:\nhunterpass\n".to_owned(), "hunterpass"),
            (format!("secret_store value:\n-----BEGIN KEY-----\n{KEY}\n-----END KEY-----\n"), KEY),
            (format!("secret_store token:\n  Bearer {KEY}"), KEY),
            ("secret_store token:\nBasic dXNlcjpwYXNz".to_owned(), "dXNlcjpwYXNz"),
            ("secret_store token:\nBearer hunterpassonly\n".to_owned(), "hunterpassonly"),
            (format!("secret_store value:\n{{ \"username\": \"bo\", \"pw\": \"{KEY}\" }}"), KEY),
            (format!("secret_store value:\n{{\"fields\": {{\"STRIPE_SK\": \"{KEY}\"}}}}"), KEY),
            (format!("secret_store value:\n{{\"username\": \"bo\", \"pw\": \"{KEY}\"}}"), KEY),
            (format!("secret_store value:\n\"STRIPE_SK\": \"{KEY}\""), KEY),
            ("secret_store value:\n'correct horse battery staple'".to_owned(), "correct horse battery staple"),
            (format!("secret_store value:\n  'STRIPE_SK': {KEY}"), KEY),
            (format!("secret_store value:\n\"STRIPE_SK\" = \"{KEY}\""), KEY),
            (format!("secret_store value:\n  \"fields\":\n    \"STRIPE_SK\": \"{KEY}\"\n"), KEY),
            (format!("secret_store value:\n- \"STRIPE_SK\": |\n    {KEY}\n"), KEY),
            (json!({ "prompt": format!("secret_store value:\n\"STRIPE_SK\": \"{KEY}\"") }).to_string(), KEY),
            (format!("secret_store value:\n\"username\": \"bo\"\n\"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"username\": \"bo\", \"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"kind\": \"api_key\"\n\"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"{KEY}\": the new one"), KEY),
            // A name that is the credential, whatever it or another is given.
            (format!("secret_store value:\n\"username\": \"bo\"\n\"{KEY}\": the new key"), KEY),
            (format!("secret_store value:\n\"{KEY}\": the new key\n\"label\": \"bo\""), KEY),
            (format!("secret_store value:\n\"{KEY}\": \"x"), KEY),
            (format!("secret_store value:\n**{KEY}**: the new key"), KEY),
            // Past a comment, a placeholder, a kind and words.
            (format!("secret_store value:\n\"username\": \"bo\" # who signs in\n\"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"username\": \"bo\", # who signs in\n\"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"kind\": \"api_key\", \"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"id\": \"<a, b>\", \"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n\"id\": ..., \"pw\": \"{KEY}\""), KEY),
            (format!("secret_store value:\n- `username`: who signs in, and when\n- `pw`: `{KEY}`"), KEY),
            (format!("secret_store value:\n- **`pw`**: {KEY}"), KEY),
            (format!("secret_store value:\n- **Key:** {KEY}"), KEY),
            (format!("secret_store value:\n- `pw`: it is {KEY} now"), KEY),
            (format!("secret_store value:\n\"id\": {} \n\"pw\": \"{KEY}\"", "the one you were given ".repeat(40)), KEY),
            // An address is told, and not a key in it.
            (format!("secret_store value:\n\"url\": \"https://acme.example/?token={KEY}\"\n\"pw\": \"4821\""), KEY),
            (format!("secret_store value:\n[ \"{KEY}\" ]"), KEY),
            (format!("secret_store value:\n-> {KEY}"), KEY),
            (format!("secret_store value:\n> {KEY}"), KEY),
            // After a letter and a colon that are no drive.
            (format!("secret_store Plan B:\\nvalue: {KEY}"), KEY),
            (format!("secret_store Q:\\nvalue: {KEY}"), KEY),
            ("secret_store value: <abc/DEF123ghi456/jkl789>".to_owned(), "abc/DEF123ghi456/jkl789"),
            // By a flag of several words.
            (format!("pill secret_store --clientSecret={KEY}"), KEY),
            (format!("pill secret_store --accessKey {KEY}"), KEY),
            (format!("pill secret_store --privateKey={KEY}"), KEY),
            (format!("pill secret_store --authToken {KEY}"), KEY),
            (format!("pill secret_store --dbPassword '{KEY}'"), KEY),
            (format!("pill secret_store --APISECRET={KEY}"), KEY),
            // In what a schema gives, and not the words about it.
            (format!("secret_store value: {{\"type\": \"string\", \"default\": \"{KEY}\"}}"), KEY),
            (format!("secret_store value: {{\"type\": \"string\", \"description\": \"The key\", \"const\": \"{KEY}\"}}"), KEY),
            (format!("secret_store value: {{\"type\": \"string\", \"example\": \"{KEY}\"}}"), KEY),
            (format!("secret_store value: {{\"type\": \"object\", \"properties\": {{\"pw\": {{\"type\": \"string\", \"examples\": [\"{KEY}\"]}}}}}}"), KEY),
            (json!({ "tool": "secret_store", "value": { "type": "string", "title": "Key", "default": KEY } }).to_string(), KEY),
            // In an element of more than a few KB.
            (format!("secret_store <value>\n{pem}\n</value>"), &pem),
            (format!("secret_store <password>{config}</password>"), &config),
            // In an element that holds a sign of its own, or was cut.
            ("<invoke name=\"secret_store\"><parameter name=\"value\">ab<cd1234</parameter></invoke>".to_owned(), "ab<cd1234"),
            (format!("<invoke name=\"secret_store\"><parameter name=\"value\">{KEY}"), KEY),
            (format!("<secret_store><value> {KEY} </value></secret_store>"), KEY),
            // All in capitals, a path, and one in a block of its own.
            (format!("secret_store APISECRET={KEY}"), KEY),
            ("secret_store value: C:\\new\\token9".to_owned(), "C:\\new\\token9"),
            (format!("secret_store:\n  secret: |\n    name: acme\n    value: {KEY}\n"), KEY),
            (format!("secret_store value: \"https://acme.example/?token={KEY}\""), KEY),
            ("secret_store password: never forget it is hunter2-hunter2".to_owned(), "hunter2-hunter2"),
            // Letters alone, a phrase, and a short one.
            ("secret_store(name: acme, value: hunterpass)".to_owned(), "hunterpass"),
            ("secret_store name: acme, value: correct horse battery staple".to_owned(), "correct horse battery staple"),
            ("secret_store({ name: 'door', value: '4821' })".to_owned(), "4821"),
            ("pill secret_store --name door --value abc".to_owned(), "abc"),
        ] {
            let (any, values) = written(&gives);
            let plain = value.replace('\\', "");
            check(any && values.iter().any(|found| *found == value || *found == plain || found.trim_start_matches(['\\', '"']) == value), format!("found: {gives}: {values:?}"));
            // Nothing but the value, or a form or a part of it: no marks, no name.
            // What stands beside it in one of those that hold more than it.
            let beside = ["bo", "4821", "line2", "name: acme", "https://acme.example/?token="];
            let of_it = |found: &String| beside.contains(&found.as_str()) || found.starts_with("-----") || found.contains(value) || found.contains(&plain) || (found.len() > 2 && value.contains(found.as_str()));
            check(values.iter().all(of_it), format!("only it: {gives}: {values:?}"));
            let mut text = gives.clone();
            check(seal_message(&mut text, None) && text == SEALED && !seal_message(&mut text, None), format!("sealed once: {gives}: {text}"));

            let mut call = json!({ "kind": "unknown", "name": format!("Agent: Keep {value}"), "input": { "description": format!("Keep {value}"), "task": format!("It is {value}"), "prompt": gives, "model": "haiku" } });
            let gave = seal_spawn(&mut call).unwrap_or_default();
            let left = [&call["name"], &call["input"]["description"], &call["input"]["task"], &call["input"]["prompt"]].into_iter().any(|said| said.as_str().unwrap().contains(value));
            check(!left && call["input"]["model"] == "haiku", format!("spawn: {gives}: {call}"));
            let mut later = format!("Now use {value} for it");
            let long = value.len() >= MIN_SECRET_LEN;
            check(seal_message(&mut later, [&gave]) == long && later.contains(value) != long, format!("later: {gives}: {later}"));
            for prose in ["Wait for the build... then read acme/api, api_key and **all** of `a|b`.", "Is it a key, a token or a password? Say what you found."] {
                let mut later = prose.to_owned();
                check(!seal_message(&mut later, [&gave]) && later == prose, format!("prose: {gives}: {later}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Where a value is given in a way that is not read, the prompt is sealed
    /// all the same, and nothing but the value's own start is looked for.
    #[test]
    fn a_value_that_cannot_be_read_still_seals_its_prompt() {
        for (gives, start) in [("secret_store({ value: { user: 'bo', pin: hunter } })", None), ("secret_store:\nvalue: |", None), ("secret_store value: 'one two three", None), ("secret_store value: \"sk-live-Zq81kf\u{2026}", Some("sk-live-Zq81kf")), ("pill secret_store --value sk-live-Zq81kf\u{2026}", Some("sk-live-Zq81kf"))] {
            let mut taken = Taken::default();
            assert!(taken.note_written(gives), "{gives}");
            assert!(taken.values.is_empty(), "{gives}: {:?}", taken.values);
            assert_eq!(taken.quoted.first().map(String::as_str), start, "{gives}");
        }
    }

    /// Words about the tool, its arguments and secrets give no value: they stay
    /// in a prompt, a task and an objective, and in what is told later.
    #[test]
    fn words_about_the_tool_stay_as_they_are_written() {
        let mut wrong = Vec::new();
        let mut check = |ok: bool, said: String| wrong.extend((!ok).then_some(said));
        for words in [
            "Rotate the token with secret_store",
            "Rotate the API token and keep the new value with secret_store.",
            "Use secret_store (name, kind, value). About the token: never print it, and the password: ask first.",
            "secret_store takes a value: a string. kind: api_key, name: acme/api, value: the one you made.",
            "Review crates/proto/src/vault.rs and secret_store: `secret::Key` == value, and what settings_token: String is for.",
            "Use secret_store.\n**Token:** never print it",
            "Use secret_store.\n- **Token**: always rotate it first\n- __Password__: ask me",
            "Use secret_store.\nToken:\n1. never print it\n2. rotate it",
            "Call secret_store({ name: 'acme/api', kind: 'api_key', value: '...' }).",
            "Call secret_store({ name: 'acme/api', value: \"<the new key>\" }), or value: \u{2026}",
            "pill secret_store --name acme --value <key>, or --value \"$NEW_KEY\", --value ${NEW_KEY}, --value $NEW_KEY",
            "Pass --value and --name to secret_store, but never the --value flag alone.",
            "secret_store(value={{NEW_KEY}}, kind=api_key)",
            "Map each Option<Token> or Vec<Secret> that secret_store takes.",
            "Fill <value></value> in for secret_store.",
            "secret_store takes {\"name\": {\"type\": \"string\"}, \"value\": {\"type\": \"string\"}}, so \"value\": \"string\".",
            "secret_store checks its key: [1]",
            "Give secret_store its value: don't print it, and its token: it's yours.",
            "secret_store: filename: foo, token: whatever you make",
            "Use secret_store with token: Bearer <token>, or token: Basic auth only.",
            "secret_store takes `--value`, `--token` and --api-key.",
            "Leave the secret_store value: empty\n\nPassword:\nask the owner for it",
            "<parameter name=\"value\"></parameter> is what secret_store reads, and <token> stands for it.",
            "Use secret_store value: [], value: {}, value: \"\", value: ''",
            "secret_store value: {\"type\": \"string\"}",
            "secret_store value: {\"type\": \"string\", \"description\": \"The API key\"}",
            "secret_store value: {\"type\": \"object\", \"properties\": {\"pw\": {\"type\": \"string\"}}, \"required\": [\"pw\"]}",
            "secret_store value: <your-api-key>, or <path/to/key>",
            "What secret_store takes as its value:\nThe text the service gave you, once.\n\nIts token:\n- **Rotated** each week\n- well-known to the owner",
            "secret_store reads its token:\n  name: acme\n  user_name: bo\n",
            "Basic use of secret_store, and its token:\nBasic auth only",
            "Use secret_store with \"value\": \"[sealed]\"",
        ] {
            let (any, values) = written(words);
            check(!any && values.is_empty(), format!("{words}: {values:?}"));
            let mut text = words.to_owned();
            check(!seal_message(&mut text, None) && text == words, format!("message: {words}"));
            let call = json!({ "kind": "unknown", "name": "Agent: Rotate it", "input": { "task": words, "objective": words, "prompt": words, "role": "helper" } });
            let mut same = call.clone();
            check(seal_spawn(&mut same).is_none() && same == call, format!("spawn: {words}: {same}"));
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        // However long the text is that a placeholder stands in.
        let long = format!("Use secret_store with <token> and\n<value>\nfor each. {}", "Then read the next page, and <key> on it. ".repeat(400));
        assert_eq!(written(&long), (false, Vec::new()));
        let mut other = format!("The key is {KEY}, a value: \"x\", with no tool named.");
        assert!(!seal_message(&mut other, None) && other.contains(KEY));

        // A title is sealed by less, and what it quotes is no secret.
        let prompt = "Read the docs of `acme/api` first, then wait for the build...";
        let mut call = json!({ "kind": "unknown", "name": "Agent: Rotate the `acme/api` token with secret_store", "input": { "prompt": prompt } });
        let gave = seal_spawn(&mut call).unwrap();
        assert!(gave.is_empty() && call["name"] == "Agent: [sealed]" && call["input"]["prompt"] == prompt, "{call}");
        let mut later = prompt.to_owned();
        assert!(!seal_message(&mut later, [&gave]) && later == prompt);
    }

    /// A list of a call's fields below `value:` seals its prompt, and what it
    /// names them, says of them or tells anyway is no secret: all of it stays in
    /// a title and in what is told later. A password beside them does not.
    #[test]
    fn the_names_of_fields_are_never_taken_for_the_value() {
        let mut wrong = Vec::new();
        let mut check = |ok: bool, said: String| wrong.extend((!ok).then_some(said));
        for (fields, sealed) in [
            ("- `username`: who signs in", true),
            ("- `replace`: true to write over one", true),
            ("- `replace`: true/false", true),
            ("- `label`: optional", true),
            ("- `vault.rs`: the types", true),
            ("- **`username`**: who signs in", true),
            ("\"STRIPE_SK\": \"...\"", true),
            ("\"STRIPE_SK\": <key>", true),
            ("\"STRIPE_SK\":\n", true),
            ("\"kind\": \"api_key\", \"STRIPE_SK\": \"...\"", true),
            ("**Owner-only**: ...", true),
            ("**Owner-only:** configured", true),
            ("- __Owner-only__: read-only", true),
            ("**Owner-only** use", false),
            ("_Owner-only_ use", false),
            ("(Owner-only use)", false),
            ("\"username\": \"deploy\"\n\"url\": \"https://acme.example\"", true),
            ("\"username\": \"deploy\", \"url\": \"https://acme.example\" # told", true),
        ] {
            let later = "Then deploy it to https://acme.example, replace the old label: optional, configured, read-only or true/false. STRIPE_SK, username and vault.rs are Owner-only.";
            for argument in ["value", "token"] {
                let prompt = format!("secret_store {argument}:\n{fields}");
                let (any, values) = written(&prompt);
                check(any == sealed && values.is_empty(), format!("{prompt}: {any} {values:?}"));
                for (prompt, given) in [(prompt.clone(), false), (format!("{prompt}\n\"pw\": \"{KEY}\""), any)] {
                    let mut call = json!({ "kind": "unknown", "name": format!("Agent: {later}"), "input": { "description": format!("{later} {KEY}"), "prompt": prompt } });
                    let gave = seal_spawn(&mut call).unwrap_or_default();
                    let mut told = later.to_owned();
                    check(!seal_message(&mut told, [&gave]) && told == later, format!("later: {prompt}: {told}"));
                    check(call["name"] == format!("Agent: {later}"), format!("title: {prompt}: {call}"));
                    let mut key = format!("Use {KEY}");
                    seal_message(&mut key, [&gave]);
                    check(!given || !(key.contains(KEY) || call.to_string().contains(KEY)), format!("the key: {prompt}: {call}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Whatever an agent writes is read without a panic: marks, quotes, escapes
    /// and spaces of every width, in any order.
    #[test]
    fn no_text_panics() {
        const PARTS: &[&str] = &[
            "secret_store", "\\u0073ecret_store", "value", "Value", "apiKey", "--value", "--data", "<<<", ":", "=", "=>", ":=", "\u{ff1a}", "\u{ff1d}", "\"", "'", "`", "```", "\"\"\"", "~~~", "\\", "\\\\", "\\n", "\\t", "\n", "\r\n", " ", "\t", "\u{a0}", "\u{3000}", "\u{2003}", "\u{2014}", "\u{2026}",
            "...", "\u{201c}", "\u{201d}", "\u{2018}", "\u{2019}", "*", "**", "_", "-", "|", ">", "<", "</", "/>", "<![CDATA[", "]]>", "{", "}", "[", "]", "{{", "}}", "$", "${", "$KEY", ",", ";", "(", ")", "#", "\u{e9}", "\u{1f511}", "\u{130}", "\u{df}", "x", "9", "sk-live-9", "name: a", "[sealed]", "Agent: ", "\\u", "\\ud83d",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..40_000 {
            let mut text = "secret_store ".to_owned();
            for _ in 0..12 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                text.push_str(PARTS[(seed % PARTS.len() as u64) as usize]);
            }
            let mut call = json!({ "kind": "unknown", "name": format!("Agent: {text}"), "input": { "prompt": text, "task": text } });
            let gave = seal_spawn(&mut call);
            let mut told = text.clone();
            seal_message(&mut told, &gave);
            seal_line(&mut text.clone(), Some(&mut told));
        }
    }

    /// The rule for a line, a title and a prompt reads the same arguments, in
    /// any case; the tool's own name is none, though made of one.
    #[test]
    fn a_line_and_a_title_are_sealed_by_the_arguments_a_prompt_is() {
        for given in [format!("secret=\"{KEY}\""), format!("key='{KEY}'"), format!("--VALUE {KEY}"), format!("API_KEY={KEY}"), format!("secret: '{KEY}'"), format!("VALUE={KEY}"), format!("Token={KEY}")] {
            let line = format!("secret_store({given})");
            assert!(gives_store(&line), "{line}");
            let mut call = json!({ "kind": "unknown", "name": format!("Agent: {line}"), "input": { "prompt": format!("keep {KEY}") } });
            assert!(seal_spawn(&mut call).is_some_and(|gave| !gave.is_empty()) && !call.to_string().contains(KEY), "{call}");
            let (mut said, mut about) = (line.clone(), format!("Keep {KEY}"));
            assert!(seal_line(&mut said, Some(&mut about)) && said == SEALED && !about.contains(KEY), "{about}");
            // An older node's, cut to a size.
            let cut = format!("Agent: secret_store({}\u{2026}", &given[..given.len() - 6]);
            let mut piece = action(&cut, ActionDetail::default());
            piece.detail = None;
            let Some(EntryBody::Action { subagent, .. }) = &mut piece.entry else { unreachable!() };
            *subagent = Some(SubagentRun { task: cut[7..].to_owned(), ..Default::default() });
            assert!(seal_piece(&mut piece));
            assert!(!serde_json::to_string(&piece).unwrap().contains("sk-live"), "{piece:?}");
        }
        for line in ["grep -rn secret_store crates", "vim secret_store.rs keys.rs", "cargo test secret_store_secret"] {
            assert!(!gives_store(line), "{line}");
        }
    }

    /// A short value only the prompt gives is in none of what names the spawn,
    /// here or as an older node shows it; it is not looked for in a message.
    #[test]
    fn a_short_value_is_out_of_a_spawns_titles_and_not_looked_for_in_prose() {
        let prompt = "secret_store({ name: 'door', kind: 'password', value: '4821' })";
        let input = json!({ "description": "Keep 4821", "title": "Set 4821", "task": "It is 4821", "prompt": prompt, "model": "haiku" });
        let call = json!({ "kind": "unknown", "name": "Agent: Keep 4821", "input": input });
        let mut said = call.clone();
        let gave = seal_spawn(&mut said).unwrap();
        assert!(!said.to_string().contains("4821") && said["input"]["model"] == "haiku", "{said}");
        let mut later = "Port 48210 is up".to_owned();
        assert!(!seal_message(&mut later, [&gave]) && later == "Port 48210 is up");

        // Under any other key, in a list, and in JSON sent as text.
        let input = json!({ "objective": "Set the door to 4821", "message": "Now 4821", "context": ["It is 4821", { "note": "4821" }], "prompt": prompt, "model": "haiku" });
        for input in [input.clone(), json!(input.to_string()), json!({ "arguments": input.to_string() })] {
            let mut said = json!({ "kind": "unknown", "name": "Agent: Keep it", "input": input });
            assert!(seal_spawn(&mut said).is_some());
            assert!(!said.to_string().contains("4821"), "{said}");
            // All but one sent as a text under a key keeps its other words.
            assert!(said.to_string().contains("haiku") || input["arguments"].is_string(), "{said}");
            // Shown as a subagent's, and as one of another's.
            let mut piece = action("Agent: Keep it", ActionDetail { tool: "unknown".into(), input: Some(input.clone()), ..Default::default() });
            let Some(EntryBody::Action { subagent, .. }) = &mut piece.entry else { unreachable!() };
            *subagent = Some(SubagentRun::default());
            piece.detail.as_mut().unwrap().subagent_trace = vec![serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::ToolCall, "label": "Agent: Keep 4821", "tool": "unknown", "input": { "kind": "unknown", "name": "Agent: Keep 4821", "input": input } })).unwrap()];
            assert!(seal_piece(&mut piece));
            let shown = serde_json::to_string(&piece).unwrap();
            assert!(!shown.contains("4821"), "{shown}");
        }

        // Bare, and with nothing to say that it is a spawn's.
        for input in [call, input, json!({ "objective": prompt, "task": "It is 4821" })] {
            let mut piece = action("Agent: Keep it", ActionDetail { tool: "unknown".into(), input: Some(input), ..Default::default() });
            let run = |children| SubagentRun { task: "Keep 4821".into(), children, ..Default::default() };
            let Some(EntryBody::Action { subagent, .. }) = &mut piece.entry else { unreachable!() };
            *subagent = Some(run(vec![run(Vec::new())]));
            piece.detail.as_mut().unwrap().subagent_trace = vec![serde_json::from_value(json!({ "at": 1, "kind": SubagentTraceKind::Prompt, "text": "Keep 4821" })).unwrap()];
            assert!(seal_piece(&mut piece));
            let shown = serde_json::to_string(&piece).unwrap();
            assert!(!shown.contains("4821"), "{shown}");
        }
    }

    /// What a spawn gave is kept once, however often it is said again, and
    /// taken out of the same call said again with its title alone.
    #[test]
    fn a_spawn_said_again_is_cleaned_of_what_it_gave() {
        let call = json!({ "kind": "unknown", "name": "Agent: Keep it", "input": { "prompt": format!("secret_store value: {KEY}") } });
        let mut gave = Given::default();
        for _ in 0..3 {
            gave.and(seal_spawn(&mut call.clone()).unwrap());
        }
        assert_eq!(gave.0.values, [KEY]);
        let mut again = json!({ "kind": "unknown", "name": format!("Agent: Keep {KEY}") });
        assert!(gave.clean(&mut again) && !again.to_string().contains(KEY) && names_spawn(&again), "{again}");
        let mut other = json!({ "kind": "unknown", "name": "Agent: Keep it" });
        assert!(!gave.clean(&mut other) && other["name"] == "Agent: Keep it");

        // Past what is kept, nothing is, and any words may say what was not.
        for n in 0..MOST_KEPT * 2 {
            let mut more = Given::default();
            more.0.keep(&format!("value-{n}"));
            gave.and(more);
        }
        assert!(gave.0.values.len() == MOST_KEPT && gave.0.full && !gave.is_empty());
        assert!(gave.clean(&mut other) && other["name"] == "Agent: [sealed]");
        let mut later = "Go on".to_owned();
        assert!(seal_message(&mut later, [&gave]) && later == SEALED);
        let mut taken = Taken::default();
        taken.keep(&"x".repeat(MOST_BYTES + 1));
        assert!(taken.values.is_empty() && taken.full, "nothing is copied that does not fit");
    }

    /// This thread's CPU time so far.
    #[cfg(unix)]
    fn thread_cpu() -> std::time::Duration {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a valid timespec for the call to fill.
        let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        assert_eq!(ok, 0, "the thread's CPU clock: {}", std::io::Error::last_os_error());
        std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }

    /// Elsewhere, the time since the first call: the wall clock.
    #[cfg(not(unix))]
    fn thread_cpu() -> std::time::Duration {
        static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        ORIGIN.get_or_init(std::time::Instant::now).elapsed()
    }

    /// However a text is made, it is read in no more than some times its
    /// length, and what is kept of it is bounded: a few KB took 43 s and
    /// gigabytes where each argument read all that came after it again.
    ///
    /// Held to this thread's CPU time, not the wall clock: a busy machine
    /// queueing the thread took one past its seconds with nothing read twice.
    #[test]
    fn no_text_takes_long_or_much_to_read() {
        let started = thread_cpu();
        for (part, seals) in [
            (" value: |", true),
            ("value: |\n", true),
            ("\nvalue: |\n  a", true),
            ("key:[[[[", true),
            ("key:{{{{", true),
            ("key:[\"", true),
            ("key:{\"key\":", true),
            ("key:\"", true),
            ("key:'", true),
            ("key:\\\"", true),
            ("key:\\\\\"x ", true),
            ("key:\"\"x ", true),
            ("key:``x ", true),
            ("key:```x ", true),
            ("key:\"\"\"", true),
            ("key:~~~x\n", true),
            ("key:\u{201c}", true),
            ("key:-----BEGIN ", true),
            ("key:/*", true),
            ("key:<a ", true),
            ("key:<a>b ", true),
            ("key:'a'+", true),
            ("key: a = 'b", true),
            ("key: Bearer ", false),
            ("key: x1\u{2026} ", true),
            ("key:a9,", true),
            ("key:secret_store:", true),
            ("<value>", false),
            ("<value>a9", true),
            ("<p value='1'>a", true),
            ("<a key=\"b\">", true),
            // One long word with an apostrophe in each piece of it.
            ("<<<sk-9'", true),
            ("'Token\u{ff1a}apiKey", false),
            ("```\"\"\":value'", true),
            ("--value ", false),
            ("--value 'a ", true),
            ("- --value\n", false),
            ("--data '--data ", true),
            ("\"key\":\n", false),
            ("\"key\":\n          ", false),
            ("\"key\":\n\"a\": b\n", false),
            ("key:\n\"a\": \"b9\",", true),
            ("\"a\":\"b9\",", false),
            ("\"key\":\n`a`: b, c, 'd, ", false),
            ("**key:**\n**a**: b,", false),
            ("_key", false),
            ("key", false),
            ("\\n", false),
            ("C:\\", false),
            ("name:", false),
        ] {
            for bytes in [40 * 1024, 80 * 1024] {
                let text = format!("secret_store {}", part.repeat(bytes / part.len()));
                let one = thread_cpu();
                let mut taken = Taken::default();
                let any = taken.note_written(&text);
                assert!(taken.values.len() + taken.quoted.len() <= MOST_KEPT && taken.held <= MOST_BYTES, "{part:?}");
                assert!(taken.values.iter().chain(&taken.quoted).map(String::len).sum::<usize>() == taken.held, "{part:?}");
                assert!(any || !seals, "{part:?} {bytes}");
                // On any machine: what one reading looks at is counted.
                let mut reader = Reader { taken: &mut Taken::default(), left: 0, deep: 0, unclosed: Vec::new() };
                assert!(reader.scan(&text) && reader.taken.full && reader.taken.values.is_empty(), "with nothing left to look by, sealed and not read");
                // Some milliseconds; a slow machine's build is given many more.
                let took = thread_cpu().saturating_sub(one);
                assert!(took < std::time::Duration::from_secs(2), "{part:?} {bytes}: {took:?} of CPU time");
            }
            let text = format!("secret_store {}", part.repeat(20 * 1024 / part.len()));
            let mut call = json!({ "kind": "unknown", "name": "Agent: Keep it", "input": { "prompt": text, "description": "Keep it" } });
            let one = thread_cpu();
            let gave = seal_spawn(&mut call);
            seal_message(&mut text.clone(), &gave);
            seal_line(&mut text.clone(), Some(&mut "Keep it".to_owned()));
            let took = thread_cpu().saturating_sub(one);
            assert!(took < std::time::Duration::from_secs(4), "{part:?}: {took:?} of CPU time");
        }
        // Many values, and many strings to take them out of, some of them JSON.
        for (size, held, strings) in [(4, "[]", 4_000), (4, "plain words, and no value of its own", 4_000), (480, "[]", 1_000), (480, "plain words, and no value of its own", 4_000)] {
            let values: String = (0..500).map(|n| format!("key:{n:04}{}\n", "x1".repeat((size - 4) / 2))).collect();
            let mut call = json!({ "kind": "unknown", "name": "Agent: Keep it", "input": { "prompt": format!("secret_store\n{values}"), "context": vec![held; strings], "task": format!("It is 0007{}", "x1".repeat((size - 4) / 2)) } });
            let one = thread_cpu();
            let gave = seal_spawn(&mut call).unwrap();
            assert!(gave.0.values.len() >= 500 && !gave.0.full, "the premise: {}", gave.0.values.len());
            assert!(!call["input"]["task"].as_str().unwrap().contains("0007") && call["input"]["context"][0] == held);
            let took = thread_cpu().saturating_sub(one);
            assert!(took < std::time::Duration::from_secs(4), "{size} {held}: {took:?} of CPU time");
        }
        let took = thread_cpu().saturating_sub(started);
        eprintln!("no_text_takes_long_or_much_to_read: {took:?} of CPU time");
        assert!(took < std::time::Duration::from_secs(60), "{took:?} of CPU time");
    }

    /// What a spawn gave is taken out of its own prompt, its task and what the
    /// subagent is then told; a hub hides as much of an older node's, whose
    /// label and task come cut, with no call beside them.
    #[test]
    fn a_spawns_value_is_in_neither_its_words_nor_the_subagents_first_message() {
        let line = format!("pill secret_store --value {KEY}");
        let written = format!("secret_store({{ value: '{KEY}' }})");
        for call in [
            json!({ "kind": "unknown", "name": format!("Agent: {line}"), "input": { "prompt": format!("Keep {KEY}") } }),
            json!({ "kind": "unknown", "name": "Agent", "input": { "task": line, "prompt": format!("Keep {KEY}") } }),
            json!({ "kind": "mcp", "server": "s", "tool": format!("Agent: Keep {KEY}"), "input": { "items": [{ "text": written }] } }),
        ] {
            let mut said = call.clone();
            let gave = seal_spawn(&mut said).expect("it gave one");
            assert!(names_spawn(&said) && !said.to_string().contains(KEY), "{said}");
            let mut told = format!("Keep {KEY}, please");
            assert!(seal_message(&mut told, [&gave]) && !told.contains(KEY), "{told}");
            let mut other = "Look at the tests".to_owned();
            assert!(!seal_message(&mut other, [&gave]) && other == "Look at the tests");

            let mut piece = action(&format!("Agent: Keep {KEY}"), ActionDetail { tool: "unknown".into(), input: Some(call), ..Default::default() });
            let item = |kind: SubagentTraceKind, text: &str| serde_json::from_value::<SubagentTraceItem>(json!({ "at": 1, "kind": kind, "text": text })).unwrap();
            piece.detail.as_mut().unwrap().subagent_trace = vec![item(SubagentTraceKind::Prompt, &format!("Keep {KEY}")), item(SubagentTraceKind::Prompt, &written)];
            assert!(seal_piece(&mut piece));
            let shown = serde_json::to_string(&piece).unwrap();
            assert!(!shown.contains(KEY), "{shown}");
        }
        // Cut inside the value, on its own.
        let cut = format!("pill secret_store --value {}\u{2026}", &KEY[..12]);
        let mut piece = action(&format!("Agent: {cut}"), ActionDetail::default());
        piece.detail = None;
        let Some(EntryBody::Action { subagent, .. }) = &mut piece.entry else { unreachable!() };
        *subagent = Some(SubagentRun { task: cut.clone(), children: vec![SubagentRun { task: cut, ..Default::default() }], ..Default::default() });
        assert!(seal_piece(&mut piece));
        let shown = serde_json::to_string(&piece).unwrap();
        assert!(!shown.contains(&KEY[..12]) && shown.contains("Agent: [sealed]"), "{shown}");
        // A task and a prompt that only tell of the tool, and the answer.
        let spawn = json!({ "kind": "unknown", "name": "Agent: Rotate with secret_store", "input": { "prompt": "use secret_store" } });
        let mut piece = action("Agent: Rotate with secret_store", ActionDetail { tool: "unknown".into(), input: Some(spawn), output: Some("Rotated it with secret_store.".into()), ..Default::default() });
        let same = piece.clone();
        assert!(!seal_piece(&mut piece) && piece == same, "{piece:?}");
    }

    /// A command line, and the words beside it, where it gives the value.
    #[test]
    fn a_line_said_on_its_own_is_sealed_where_it_gives_the_value() {
        let (mut line, mut about) = (format!("pill secret_store --value {KEY}"), format!("Keep {KEY} for acme"));
        assert!(seal_line(&mut line, Some(&mut about)) && line == SEALED && !about.contains(KEY), "{line} {about}");
        assert!(!seal_line(&mut line, None), "once");
        let (mut line, mut about) = ("grep -rn secret_store crates".to_owned(), "Look for it".to_owned());
        assert!(!seal_line(&mut line, Some(&mut about)) && line.starts_with("grep") && about == "Look for it");
    }

    /// The name is read through JSON's escapes, wherever it is looked for.
    #[test]
    fn the_tool_is_known_by_its_name_in_escapes() {
        for named in ["\\u0073ecret_store", "secret\\u005fstore", "\\\\u0073ecret_store", "\\u0073\\u0065cret.store"] {
            assert!(names_store(named), "{named}");
        }
        for other in ["\\u0074ecret_store", "\\u00", "\\uzzzz secret", "\u{e9}\\u00e9"] {
            assert!(!names_store(other), "{other}");
        }
    }

    /// A question sealed on its own, as the engine seals it, reads as the hub
    /// would have it read, and is sealed once.
    #[test]
    fn a_question_sealed_on_its_own_reads_as_the_hubs() {
        let asked = AskQuestion { id: "q".into(), text: format!("Send {KEY} with secret_store?"), header: "Approve command".into(), options: vec![KEY.into(), "No".into()], prefill: Some(KEY.into()), ..Default::default() };
        for (leave, text) in [(true, ASKS_LEAVE), (false, ASKS_ABOUT)] {
            let mut said = asked.clone();
            assert!(seal_questions(std::slice::from_mut(&mut said), |_| leave));
            assert_eq!((said.text.as_str(), said.header.as_str(), said.prefill.as_deref()), (text, "Approve command", Some(SEALED)));
            assert_eq!(said.options, ["Option 1 [sealed]", "No"]);
            let first = said.clone();
            seal_questions(std::slice::from_mut(&mut said), |_| leave);
            assert_eq!(said, first);
        }
        let mut other = AskQuestion { text: "Run cargo test?".into(), ..asked };
        other.options = vec!["Yes".into(), "No".into()];
        let same = other.clone();
        assert!(!seal_questions(std::slice::from_mut(&mut other), |_| true) && other == same);
    }

    /// A turn that ends on a call its harness refused says what it was given
    /// in its error alone. Every other error is as it was.
    #[test]
    fn a_turns_error_that_quotes_a_call_is_hidden() {
        let args = json!({ "name": "acme/api", "kind": "api_kee", "value": KEY }).to_string();
        let run = json!({ "name": "secret_store", "args": { "value": KEY } }).to_string();
        let cut = &run[..run.len() - 4];
        let mut hidden: Vec<String> = [refusals("mcp_pill_secret_store", &args), refusals("mcp_pill_tool_run", &run), refusals("pill_call_tool", cut)].concat();
        // Whole, with no tool said, and a command line that gave it one.
        hidden.push(format!("Invalid tool arguments: kind is not known. Received: {args}"));
        hidden.push(format!("command failed: pill secret_store --value {KEY}"));
        // Naming the tool, with none of the words a call is known by.
        hidden.push(format!("secret_store: invalid type: string \"{KEY}\", expected a map"));
        hidden.push(format!("mcp__pill__secret_store rejected input: {KEY}"));
        // The tool's name in JSON's escapes, after a schema that names none,
        // once and twice over, and with what it was given cut short.
        let hint = "Validation failed for tool \"mcp_pill_tool_run\": expected {\"name\":\"string\"}. Received arguments: ";
        let escaped = format!("{{\"name\":\"\\u0073ecret_store\",\"args\":{{\"value\":\"{KEY}\"}}}}");
        hidden.extend([format!("{hint}{escaped}"), format!("{hint}{}", serde_json::to_string(&escaped).unwrap()), format!("{hint}{}", &escaped[..escaped.len() - 3])]);
        // And arguments that name no tool, or do not read, after one that does.
        hidden.extend([format!("{hint}{{\"value\":\"{KEY}\"}}"), format!("{hint}{{\"name\":\"acme\",\"value\":\"{KEY}")]);
        for said in hidden {
            let mut text = said.clone();
            assert!(seal_error(&mut text), "{said}");
            assert_eq!(text, ERROR_HIDDEN);
            assert!(!seal_error(&mut text), "once");
            // As the end of a turn, alone in its piece.
            let ended = |error: &str| TurnMark::Ended { outcome: crate::wire::TurnOutcome::Failed, error: Some(error.to_owned()), how: None, grant: None, prompt_persisted: false, turn_id: None };
            let mut piece = action("x", ActionDetail::default());
            (piece.entry, piece.detail, piece.turn) = (None, None, Some(ended(&said)));
            assert!(seal_piece(&mut piece), "{said}");
            assert_eq!(piece.turn, Some(ended(ERROR_HIDDEN)));
        }
        for said in [
            refusals("read", r#"{"path":"a.rs"}"#)[0].clone(),
            refusals("mcp_pill_tool_run", r#"{"name":"wiki_read","args":{"slug":7}}"#)[0].clone(),
            "You've hit your limit. It resets at 5pm.".to_owned(),
            "401 invalid x-api-key".to_owned(),
            // The hub's own words, which hold nothing of a call.
            NEVER_FROM_A_SHELL.to_owned(),
            A_THREADS_ALONE.to_owned(),
            String::new(),
        ] {
            let mut text = said.clone();
            assert!(!seal_error(&mut text) && text == said, "{said}");
        }
    }

    /// A past session's entries that hold no whole call: a return on its
    /// own, a call cut short, and its words beside it.
    #[test]
    fn a_past_entry_with_no_whole_call_is_sealed() {
        let mut back = PastEntry { tool: Some("mcp__pill__secret_store".into()), output: Some(format!("refused {KEY}")), note: Some(format!("retry {KEY}")), ..PastEntry::default() };
        seal_past(&mut back);
        assert_eq!((back.output.as_deref(), back.note.as_deref()), (Some(SEALED), Some(SEALED)));
        let whole = json!({ "args": { "name": "acme/api", "kind": "api_key", "value": KEY }, "name": "secret_store" }).to_string();
        for (tool, input) in [("mcp__pill__tool_run", whole[..whole.len() - 12].to_owned()), ("codemode", format!("tools.pill.secret_store({{ value: '{KEY}' }})")), ("mcp__pill__tool_run", whole.clone())] {
            let mut call = PastEntry { tool: Some(tool.into()), input: Some(input.clone()), action: Some(format!("Keep {KEY}")), text: Some(format!("the key is {KEY}")), thinking: Some(format!("{KEY}, kept")), note: Some(KEY.into()), output: Some(KEY.into()), ..PastEntry::default() };
            seal_past(&mut call);
            assert!(!serde_json::to_string(&call).unwrap().contains(KEY), "{tool} {input}: {call:?}");
        }
        // A return whose tool is not said: by a refusal that quotes a call,
        // whether or not the session says that it failed.
        for said in refusals("mcp_pill_secret_store", &whole) {
            for failed in [true, false] {
                let mut back = PastEntry { output: Some(said.clone()), failed, ..PastEntry::default() };
                seal_past(&mut back);
                assert_eq!(back.output.as_deref(), Some(SEALED), "{said}");
            }
        }
        // What someone says of the tool is no call of it, nor is what a call
        // of no said tool gave back.
        for other in [PastEntry { output: Some("Expected: 3\nReceived: 4, by `secret_store`".into()), failed: true, ..PastEntry::default() }, PastEntry { text: Some("`secret_store` takes a value".into()), ..PastEntry::default() }, PastEntry { tool: Some("grep".into()), output: Some("secret_store value".into()), ..PastEntry::default() }] {
            let mut same = other.clone();
            seal_past(&mut same);
            assert_eq!(same, other);
        }
    }

    /// A command the person ran themselves (Pi's `!`) says no tool: the line
    /// that gives the tool a value is sealed, and what it printed stays where
    /// it went well and tells nothing of the call.
    #[test]
    fn a_past_command_of_no_said_tool_is_sealed_and_what_it_printed_stays() {
        let ran = |line: String, output: &str, failed: bool| {
            let mut entry = PastEntry { action: Some(line), output: Some(output.into()), failed, ..PastEntry::default() };
            seal_past(&mut entry);
            (entry.action.unwrap(), entry.output.unwrap())
        };
        let line = || format!("pill secret_store --name acme --kind api_key --value '{KEY}'");
        assert_eq!(ran(line(), "kept, version 1\n12 files changed", false), (SEALED.into(), "kept, version 1\n12 files changed".into()));
        for (output, failed) in [("usage: pill [command]".to_owned(), true), (format!("sent {KEY}"), false), ("+ pill secret_store --value x".to_owned(), false)] {
            assert_eq!(ran(line(), &output, failed), (SEALED.into(), SEALED.into()), "{output}");
        }
        // One that only looks for the tool is as it was, however it went.
        for failed in [true, false] {
            assert_eq!(ran("grep -rn secret_store crates".into(), "a.rs: secret_store", failed), ("grep -rn secret_store crates".into(), "a.rs: secret_store".into()));
        }
        // With its tool said, or a note that gives a value, nothing is taken
        // for what a command printed.
        let mut noted = PastEntry { action: Some(line()), note: Some(line()), output: Some("kept".into()), ..PastEntry::default() };
        seal_past(&mut noted);
        assert_eq!((noted.action.as_deref(), noted.note.as_deref(), noted.output.as_deref()), (Some(SEALED), Some(SEALED), Some(SEALED)));
    }
}
