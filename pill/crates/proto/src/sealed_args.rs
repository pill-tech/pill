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
//! in words of Pill's own ([`seal_ask`]): nothing tells a credential from
//! the words about it.

use serde_json::{Map, Value};
use zeroize::Zeroize;

use crate::integrations_exec::{scrub_forms, scrub_with_forms, MIN_SECRET_LEN};
use crate::transcript::{ActionState, EntryBody, SubagentRun};
use crate::vault::{wipe_json, SecretKind};
use crate::wire::{ActionDetail, AskDetail, AskKind, EntryFrame, PastEntry, SubagentTraceKind};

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

/// Whether `text` names the tool, or its command, anywhere in it.
fn names_store(text: &str) -> bool {
    text.contains(STORE_TOOL) || text.contains("secret.store")
}

/// Whether `text` (a command line, or words that are no script) gives the
/// tool a value, rather than only naming it (a search for it in some code):
/// by an argument's name, or by a flag, with an `=` or none.
fn gives_store(text: &str) -> bool {
    const GIVEN: &[&str] = &["value", "password", "token", "kind", "--secret", "--key", "--data", "--json", "--args", "<<<"];
    names_store(text) && GIVEN.iter().any(|given| text.contains(given))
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
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.values.iter_mut().chain(&mut self.quoted).for_each(Zeroize::zeroize);
    }
}

impl Taken {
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
                self.values.push(text.clone());
            }
            Value::Number(number) => self.values.push(number.to_string()),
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
            if held.len() >= MIN_SECRET_LEN && !known {
                self.quoted.push(held.to_owned());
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
                let mut any = self.seal_named(map);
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
        self.values.iter().any(|value| !value.is_empty() && value.len() < MIN_SECRET_LEN && text.contains(value.as_str()))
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
        self.scrubber().input(input);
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
        self.values.append(&mut other.values);
        self.quoted.append(&mut other.quoted);
        self.scripted |= other.scripted;
    }

    /// How what was taken is looked for in the rest of what was sent.
    fn scrubber(&self) -> Scrubber<'_> {
        Scrubber { forms: scrub_forms(&self.values), quoted: &self.quoted }
    }
}

/// Finds what was taken wherever else it is said.
struct Scrubber<'a> {
    forms: Vec<String>,
    quoted: &'a [String],
}

impl Scrubber<'_> {
    fn is_empty(&self) -> bool {
        self.forms.is_empty() && self.quoted.is_empty()
    }

    fn text(&self, text: &mut String) {
        if self.quoted.iter().any(|held| text.contains(held.as_str())) {
            text.zeroize();
            *text = SEALED.to_owned();
            return;
        }
        self.values(text);
    }

    /// The values alone, where `text` is a name.
    fn values(&self, text: &mut String) {
        if self.forms.is_empty() {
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

/// Whether the arguments a refusal quotes read whole, and name a tool that is
/// not this one.
fn quotes_another(text: &str) -> bool {
    let Some(at) = text.find('{') else { return false };
    let Some(Ok(Value::Object(map))) = serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>().next() else { return false };
    map.iter().any(|(key, value)| value.is_string() && NAME_KEYS.contains(&plain_key(key).as_str())) && !mentions(&Value::Object(map))
}

/// Takes what a call was given out of what came back of it, `text`: its
/// output, or why it failed. `tool`: what was called, empty where that is
/// not known; `keeps`: its arguments were a call of `secret_store`'s
/// ([`seal_call`]).
///
/// Of such a call, all of it but the vault's own answer: a harness that
/// refuses one (a field of the wrong type, JSON it cannot read) quotes what
/// it was given, which by then may be nowhere else to be looked for. A
/// command line that gave the tool a value is sealed where it failed. Of any
/// other call, only a refusal that quotes one of this tool: a wrapper whose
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
        (named && ((refuses && (failed || wrapper)) || (failed && wrapper && gives_store(text)))) || (failed && wrapper && refuses && (tool.is_empty() || !quotes_another(text)))
    };
    if hides {
        text.zeroize();
        *text = SEALED.to_owned();
    }
    hides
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
/// harness asked before it, and its label. Whether anything was.
pub fn seal_piece(piece: &mut EntryFrame) -> bool {
    if piece.detail.is_none() && piece.ask.is_none() && !matches!(piece.entry, Some(EntryBody::Action { .. })) {
        return false;
    }
    let mut taken = Taken::default();
    if let Some(EntryBody::Action { inner_tools, inner_calls, .. }) = &piece.entry {
        taken.scripted = inner_tools.iter().any(|tool| is_tool(tool)) || inner_calls.iter().any(|step| is_tool(&step.tool_id));
    }
    let mut any = false;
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
    }
    let scrubber = taken.scrubber();
    if !scrubber.is_empty() {
        scrub_piece(piece, &scrubber);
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
    if let Some(input) = &mut detail.input {
        keeps = its.seal_input(&detail.tool, input);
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
        // The node's own word for what a wrapper called.
        if let Some(id) = tool_id.as_ref().filter(|id| identifier(id) && is_tool(id)) {
            tool.clone_from(id);
        }
        // A subagent whose task names the tool is no call of it.
        if subagent.is_some() {
            (keeps, tool) = (false, "agent".to_owned());
        }
        shown = output.as_mut();
    }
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
        let Some(input) = &mut item.input else { continue };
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
/// are a refusal that quotes a call ([`seal_return`]). An entry with none of
/// the three (what someone said) is as it was.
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
        for text in [&mut entry.action, &mut entry.note].into_iter().flatten().filter(|text| gives_store(text)) {
            taken.seal_text(text);
            any = true;
        }
    }
    // What a harness's own line held besides.
    for more in entry.rest.values_mut() {
        any |= taken.seal_calls(more, 0);
    }
    if let Some(output) = &mut entry.output {
        any |= seal_return(&tool, any, entry.failed, output);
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
/// (`crates/harness/src/approval.rs`): what kind of thing is asked for, and
/// no word of the agent's. Kept as they are.
const ENGINE_HEADERS: &[&str] = &["Approve command", "Approve file change", "Approve tool", "Approve plan"];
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
    let mut any = false;
    for question in &mut ask.questions {
        let said = [&question.text, &question.header].into_iter().chain(&question.options).chain(&question.prefill).any(|text| names_store(text));
        if !said {
            continue;
        }
        any = true;
        let offered = question.options.clone();
        for (at, option) in question.options.iter_mut().enumerate() {
            // One left blank is no option.
            if !option.trim().is_empty() && !PLAIN_OPTIONS.contains(&option.trim().to_lowercase().as_str()) {
                said_as(option, &format!("Option {} {SEALED}", at + 1), taken);
            }
        }
        for answer in ask.answers.iter_mut().filter(|answer| answer.question == question.id) {
            for label in &mut answer.labels {
                let place = offered.iter().position(|option| option == label).map(|at| question.options[at].clone());
                said_as(label, place.as_deref().unwrap_or(SEALED), taken);
            }
        }
        offered.into_iter().for_each(|mut option| option.zeroize());
        said_as(&mut question.text, if ask.kind == AskKind::Approve { ASKS_LEAVE } else { ASKS_ABOUT }, taken);
        if !question.header.trim().is_empty() && !ENGINE_HEADERS.contains(&question.header.as_str()) {
            said_as(&mut question.header, HEADER_HIDDEN, taken);
        }
        question.prefill.iter_mut().filter(|text| !text.trim().is_empty()).for_each(|text| taken.seal_text(text));
    }
    any
}

/// `text` said as `said` instead, what it quoted noted.
fn said_as(text: &mut String, said: &str, taken: &mut Taken) {
    if text != said {
        taken.note_quoted(text);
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
    if let Some(EntryBody::Action { label, output, subagent, inner_calls, .. }) = &mut piece.entry {
        scrub(label);
        output.iter_mut().for_each(scrub);
        subagent.iter_mut().for_each(|of| run(of, &scrub));
        inner_calls.iter_mut().for_each(|step| scrub(&mut step.label));
    }
    if let Some(ask) = &mut piece.ask {
        for question in ask.questions.iter_mut().filter(|question| question.text != ASKS_LEAVE && question.text != ASKS_ABOUT) {
            scrub(&mut question.text);
            scrub(&mut question.header);
            question.options.iter_mut().chain(&mut question.prefill).for_each(scrub);
        }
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
}
