//! What a member reads for a tool call: the node's own narrator.
//!
//! Every harness says a call in its own shape; the engine reduces it to one
//! (`exec`, `readFile`, `mcp`, `unknown`, ...) and the merge
//! ([`crate::entries`]) turns it into an action entry. This module gives that
//! entry its words, in one voice for every model and harness: progressive
//! while the call runs (`Reading blocks.ts`, `Running pill-node tests`),
//! settled past tense once it returned (`Read blocks.ts`, `Ran pill-node
//! tests`), as the desktop actions read (`crate::cua::actions`).
//!
//! - Structured tools (the harness's own file, search and web tools, Pill's
//!   tools, the engine's tools) read from argument-aware templates.
//! - A command reads as what the model said it is for (`description`, an
//!   Antigravity `toolSummary`, a code-mode `// intent` comment) when that is
//!   plain words, else as what a deterministic reading of the command finds
//!   (`git`, tests, builds, a search, a file read, a known CLI), never the
//!   command as typed.
//! - Harness plumbing (a spilled output read back, a tool schema looked up,
//!   a lease renewed, a pure `sleep`) is marked [`ActionVisibility::Internal`]
//!   so a client folds it away.
//!
//! Every label is one line of at most [`MAX_LABEL_CHARS`] characters, with no
//! mid-dot, no raw id (`thr_…`) and no CLI flag.

use pill_proto::cua::{CUA_SERVER, CuaActionKind};
use pill_proto::transcript::{ActionCategory, ActionVisibility};
use serde_json::{Value, json};

use crate::entries::Senders;

/// The longest label said, in characters.
pub const MAX_LABEL_CHARS: usize = 120;

/// The longest argument (a pattern, a query, a title) a label quotes.
const ARG_CHARS: usize = 60;

/// The words for one call: while it runs, once it returned, what kind of
/// thing it did, the canonical id of its tool and whether it is plumbing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NarratedAction {
    pub active: String,
    pub done: String,
    pub category: ActionCategory,
    /// The tool's canonical id (`read_file`, `exec`, `board_read`,
    /// `mcp:betterstack:query`): what a client matches on, never shown.
    pub tool_id: String,
    pub visibility: ActionVisibility,
    /// The integration it used, by its catalog id (`cloudflare`, `github`)
    /// or a custom plugin's (`com.example.desk`): a client shows its icon.
    /// None when it used none or the node cannot tell.
    pub integration: Option<String>,
}

impl NarratedAction {
    /// Harness plumbing, folded away by a client.
    pub fn is_internal(&self) -> bool {
        self.visibility == ActionVisibility::Internal
    }
}

/// What one template says, before it is tidied.
struct Said {
    active: String,
    done: String,
    category: ActionCategory,
    internal: bool,
    /// The integration it used, when the template knows.
    integration: Option<String>,
}

fn said(active: impl Into<String>, done: impl Into<String>, category: ActionCategory) -> Said {
    Said { active: active.into(), done: done.into(), category, internal: false, integration: None }
}

impl Said {
    /// Said of a call through `integration` (a catalog id, or a custom
    /// plugin's): kept only when it is one.
    fn via(mut self, integration: Option<String>) -> Self {
        self.integration = integration;
        self
    }

    fn quiet(mut self) -> Self {
        self.internal = true;
        self
    }

    fn with(mut self, category: ActionCategory) -> Self {
        self.category = category;
        self
    }
}

/// A call's words, and its raw name: the engine's name for the kind of
/// tool, or for a tool a tool server offers, `server: tool` as the harness
/// named them (kept beside the entry as [`pill_proto::wire::ActionDetail::tool`]).
pub fn narrate(call: &Value, who: &dyn Senders) -> (NarratedAction, String) {
    let field = |name: &str| call.get(name).and_then(Value::as_str).unwrap_or_default();
    let kind = field("kind");
    let raw = if kind == "mcp" { format!("{}: {}", field("server"), field("tool")) } else { kind.to_owned() };
    let path = field("path");
    let (said, tool_id) = match kind {
        "exec" => (shell(field("command"), call.get("description").and_then(Value::as_str)), "exec".to_owned()),
        "readFile" => (read_file(path), "read_file".to_owned()),
        "writeFile" => (on_file("Writing", "Wrote", path), "write_file".to_owned()),
        "editFile" => (on_file("Editing", "Edited", path), "edit_file".to_owned()),
        "applyPatch" => (patch(path, call.get("paths")), "apply_patch".to_owned()),
        "search" => (search_for(field("pattern")), "search".to_owned()),
        "glob" => (find_files(field("pattern")), "glob".to_owned()),
        "webFetch" => (fetch(field("url")), "web_fetch".to_owned()),
        "webSearch" => (web_search(field("query")), "web_search".to_owned()),
        "todo" => (said("Updating plan", "Updated plan", ActionCategory::Task), "todo".to_owned()),
        "mcp" => mcp(field("server"), field("tool"), call.get("input").unwrap_or(&Value::Null), who),
        _ => unknown(field("name"), call.get("input").unwrap_or(&Value::Null), who),
    };
    let fallback = if kind.is_empty() { "tool".to_owned() } else { humanize(kind) };
    let active = Some(tidy(&said.active)).filter(|text| !text.is_empty()).unwrap_or_else(|| fallback.clone());
    let done = Some(tidy(&said.done)).filter(|text| !text.is_empty()).unwrap_or_else(|| active.clone());
    let visibility = if said.internal { ActionVisibility::Internal } else { ActionVisibility::Normal };
    let integration = said.integration.and_then(|id| integration_id(&id));
    (NarratedAction { active, done, category: said.category, tool_id, visibility, integration }, raw)
}

/// An integration's id as a client looks its icon up: a built-in's catalog
/// id (`cloudflare`, its manifest's `dev.pill.` taken off, in lowercase),
/// or a custom plugin's own reverse-DNS id. None for anything else.
pub fn integration_id(said: &str) -> Option<String> {
    let id = said.trim();
    let id = id.strip_prefix(pill_proto::integrations_exec::BUILT_IN_ID_PREFIX).unwrap_or(id).to_ascii_lowercase();
    let ok = !id.is_empty()
        && id.len() <= 128
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    ok.then_some(id)
}

/// A label said while its call ran, as it reads once the call returned:
/// its leading verb in the past tense (`Reading x` → `Read x`). Used where
/// only the running words were kept (a subagent's last step).
pub fn settle(active: &str) -> String {
    match split_verb(active) {
        Some((prefix, verb, rest)) if is_progressive(&verb) => format!("{}{}", capitalized(&format!("{prefix}{}", past_of_progressive(&verb))), rest),
        _ => active.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Files, paths, patterns and addresses.

/// Basenames that say nothing alone: their folder is said with them.
const GENERIC_NAMES: &[&str] = &[
    "mod.rs",
    "lib.rs",
    "main.rs",
    "index.ts",
    "index.tsx",
    "index.js",
    "index.html",
    "SKILL.md",
    "package.json",
    "Cargo.toml",
    "README.md",
    "output.txt",
    "__init__.py",
    "main.py",
    "main.ts",
    "tsconfig.json",
    "page.tsx",
    "layout.tsx",
];

/// A path as a member reads it: the file's name, with its folder when the
/// name alone says nothing (`thread/blocks.ts` for `.../thread/index.ts`),
/// never a thread's workspace, a worktree or a home folder.
pub fn short_path(path: &str) -> String {
    let path = path.trim().trim_matches(['"', '\'', '`']).replace('\\', "/");
    let mut rest = path.as_str();
    if let Some(at) = rest.find("/.pill/node/threads/") {
        rest = &rest[at + "/.pill/node/threads/".len()..];
        rest = rest.split_once('/').map_or("", |(_, after)| after);
        rest = rest.strip_prefix("tree/").unwrap_or(rest);
    } else if let Some(on_volume) = rest.find("/Volumes/").and_then(|at| rest[at + "/Volumes/".len()..].split_once('/').map(|(_, inside)| inside)) {
        // A checkout on any mounted volume (`/Volumes/<disk>/pill/...`).
        rest = on_volume;
        if let Some((root, after)) = rest.split_once('/')
            && (root == "pill" || root.starts_with("pill-wt-"))
        {
            rest = after;
        }
    } else if let Some(after) = rest.strip_prefix("~/") {
        rest = after;
    } else if let Some(after) = rest.strip_prefix("/Users/").or_else(|| rest.strip_prefix("/home/")) {
        rest = after.split_once('/').map_or("", |(_, after)| after);
    }
    let segments: Vec<&str> = rest.split('/').filter(|segment| !segment.is_empty() && *segment != ".").collect();
    let Some((base, parents)) = segments.split_last() else {
        return String::new();
    };
    match parents.last() {
        Some(parent) if GENERIC_NAMES.contains(base) && !is_raw_id(parent) => format!("{parent}/{base}"),
        _ => (*base).to_owned(),
    }
}

/// A word that is a raw id (`thr_01M9...`, `itm_...`): a short lower-case
/// prefix, `_`, and an id of at least 20 letters and digits.
pub(crate) fn is_raw_id(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    match word.split_once('_') {
        Some((prefix, id)) => (2..=4).contains(&prefix.len()) && prefix.chars().all(|c| c.is_ascii_lowercase()) && id.len() >= 20 && id.chars().all(|c| c.is_ascii_alphanumeric()),
        None => false,
    }
}

/// Harness plumbing read back as a file: an Antigravity step's spilled
/// output, or a lazily loaded MCP tool's schema.
fn plumbing_read(path: &str) -> Option<Said> {
    let path = path.replace('\\', "/");
    if path.contains("/.system_generated/steps/") && path.ends_with("/output.txt") {
        return Some(said("Reading tool output", "Read tool output", ActionCategory::Read).quiet());
    }
    // A tool's schema is a harness's own cache (`.../brain/.../mcp/x.json`),
    // never a project's own `mcp/` folder, nor anything in a thread's tree.
    let in_thread = path.contains("/.pill/node/threads/");
    let cached = !in_thread && HARNESS_CACHES.iter().any(|cache| path.contains(cache));
    if cached && path.contains("/mcp/") && path.ends_with(".json") {
        return Some(said("Reading tool schema", "Read tool schema", ActionCategory::Read).quiet());
    }
    None
}

/// Where harnesses keep what they cache of a tool server's tools.
const HARNESS_CACHES: &[&str] = &["/.gemini/", "/antigravity", "/brain/", "/.cache/", "/.claude/", "/.codex/", "/.pill/node/homes/"];

fn read_file(path: &str) -> Said {
    if let Some(plumbing) = plumbing_read(path) {
        return plumbing;
    }
    on_file("Reading", "Read", path).with(ActionCategory::Read)
}

/// A patch: on its one file ([`on_file`]), or `<verb> <n> files` when it
/// names several (its `paths`).
fn patch(path: &str, paths: Option<&Value>) -> Said {
    let paths: Vec<&str> = paths.and_then(Value::as_array).map(|paths| paths.iter().filter_map(Value::as_str).filter(|path| !path.trim().is_empty()).collect()).unwrap_or_default();
    match paths.as_slice() {
        [_, _, ..] if path.is_empty() => said(format!("Editing {} files", paths.len()), format!("Edited {} files", paths.len()), ActionCategory::Edit),
        [only] if path.is_empty() => on_file("Editing", "Edited", only),
        _ => on_file("Editing", "Edited", path),
    }
}

/// A call on one file: `<verb> <file>`, or `<verb> file` when it names none.
fn on_file(active: &str, done: &str, path: &str) -> Said {
    let file = short_path(path);
    let file = if file.is_empty() { "file".to_owned() } else { file };
    said(format!("{active} {file}"), format!("{done} {file}"), ActionCategory::Edit)
}

/// An argument quoted in a label: one line, trimmed, held to [`ARG_CHARS`].
fn arg(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line = line.trim_matches(['"', '\'', '`']).trim();
    clip(line, ARG_CHARS)
}

fn search_for(pattern: &str) -> Said {
    let pattern = arg(pattern);
    if pattern.is_empty() {
        return said("Searching files", "Searched files", ActionCategory::Search);
    }
    said(format!("Searching for {pattern}"), format!("Searched for {pattern}"), ActionCategory::Search)
}

fn find_files(pattern: &str) -> Said {
    let pattern = arg(pattern);
    if pattern.is_empty() {
        return said("Finding files", "Found files", ActionCategory::Search);
    }
    said(format!("Finding files matching {pattern}"), format!("Found files matching {pattern}"), ActionCategory::Search)
}

/// The site a web address is on (`docs.rs`), or nothing when it has none to
/// read: never its path or query, which may carry a token.
fn site(url: &str) -> String {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) { host.to_owned() } else { String::new() }
}

fn fetch(url: &str) -> Said {
    let site = site(url);
    if site.is_empty() {
        return said("Fetching a URL", "Fetched a URL", ActionCategory::Web);
    }
    said(format!("Fetching {site}"), format!("Fetched {site}"), ActionCategory::Web)
}

fn web_search(query: &str) -> Said {
    let query = arg(query);
    if query.is_empty() {
        return said("Searching the web", "Searched the web", ActionCategory::Web);
    }
    said(format!("Searching the web for {query}"), format!("Searched the web for {query}"), ActionCategory::Web)
}

// ---------------------------------------------------------------------------
// Commands.

/// A command: what the model said it is for when that is plain words, else
/// what reading the command finds. Its kind is the command's either way.
fn shell(command: &str, description: Option<&str>) -> Said {
    let found = command_said(command);
    match description.and_then(readable_intent) {
        Some(intent) => {
            let (active, done) = tensed(&intent).unwrap_or_else(|| (intent.clone(), intent.clone()));
            Said { active, done, ..found }
        }
        None => found,
    }
}

/// What a model said a call is for, cleaned to one plain phrase: `None` when
/// it is not words a member reads (a command, a shebang, an address, a lint
/// pragma, a snake_case name, an id).
fn readable_intent(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = line.trim_start_matches(['/', '#', '*', '-', ' ']).trim();
    // Its first sentence, without its full stop.
    let line = match line.find(". ") {
        Some(at) => &line[..at],
        None => line,
    };
    let line = line.trim().trim_end_matches(['.', ':', ';']).trim();
    let first = line.chars().next()?;
    if !first.is_alphabetic() || text.trim_start().starts_with("#!") {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    const PRAGMAS: &[&str] = &["eslint", "@ts-", "prettier-ignore", "noqa", "rustfmt::", "biome-ignore", "deno-lint", "istanbul ignore", "type: ignore", "pylint"];
    if lower.contains("://") || PRAGMAS.iter().any(|pragma| lower.contains(pragma)) {
        return None;
    }
    if line.contains("&&") || line.contains("||") || line.contains("$(") || line.contains(['|', '`', '>', '<', ';', '{', '}', '=', '_']) {
        return None;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.iter().any(|word| word.starts_with('-') && word.len() > 1) || words.iter().any(|word| is_raw_id(word)) {
        return None;
    }
    // A command as typed (`git status`, `npm test`), not words about it.
    let head = words.first().copied().unwrap_or_default();
    if head.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '.') && known_program(head) {
        return None;
    }
    Some(capitalized(&clip(line, MAX_LABEL_CHARS)))
}

/// Whether a word is a program the command reader knows.
fn known_program(word: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "git", "cargo", "npm", "npx", "pnpm", "yarn", "bun", "bunx", "deno", "node", "tsc", "vite", "vitest", "jest", "pytest", "python", "python3", "pip", "pip3", "uv", "go", "make", "ls", "cat",
        "head", "tail", "sed", "awk", "grep", "rg", "find", "fd", "curl", "wget", "gh", "cf", "boat", "hcloud", "aws", "docker", "bash", "sh", "zsh", "rm", "cp", "mv", "mkdir", "touch", "chmod",
        "jq", "sqlite3", "echo", "cd", "sleep", "kill", "ps", "which", "sudo", "ssh", "rsync", "tar",
    ];
    PROGRAMS.contains(&word)
}

/// A command that only waits: `sleep 30`.
fn is_pure_sleep(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    matches!(words.as_slice(), ["sleep", time] if time.trim_end_matches(['s', 'm', 'h', 'd']).parse::<f64>().is_ok())
}

/// The pipelines of a command, in order, each split into its parts: split
/// at every newline, `&&`, `||`, `;`, a lone `&` and `|` (and `|&`) outside
/// quotes, a comment left out. The `|` of a `>|` redirect is no pipe, and a
/// lone `&` (a job sent to the background) is never that of `&&`, `&>`,
/// `>&2`, `2>&1`, `<&0` or `|&`.
fn pipelines(command: &str) -> Vec<Vec<String>> {
    let command = without_heredoc_bodies(command);
    let command = command.as_str();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut pipeline: Vec<String> = Vec::new();
    let mut part = String::new();
    let (mut single, mut double) = (false, false);
    // The character before this one when it was an operator's (outside
    // quotes, no `\` before it).
    let mut prev: Option<char> = None;
    let mut chars = command.chars().peekable();
    let end_part = |part: &mut String, pipeline: &mut Vec<String>| {
        let text = part.trim().trim_end_matches('\\').trim().to_owned();
        if !text.is_empty() {
            pipeline.push(text);
        }
        part.clear();
    };
    let end_pipeline = |part: &mut String, pipeline: &mut Vec<String>, out: &mut Vec<Vec<String>>| {
        end_part(part, pipeline);
        if !pipeline.is_empty() {
            out.push(std::mem::take(pipeline));
        }
    };
    while let Some(c) = chars.next() {
        let after = prev.take();
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '\\' if !single => {
                part.push(c);
                if let Some(next) = chars.next() {
                    part.push(next);
                }
                continue;
            }
            _ => {}
        }
        let quoted = single || double || c == '\'' || c == '"';
        if quoted {
            part.push(c);
            continue;
        }
        prev = Some(c);
        match c {
            '\n' | ';' => end_pipeline(&mut part, &mut pipeline, &mut out),
            '&' if chars.peek() == Some(&'&') => {
                chars.next();
                end_pipeline(&mut part, &mut pipeline, &mut out);
            }
            '&' if chars.peek() != Some(&'>') && !matches!(after, Some('<' | '>' | '|')) => end_pipeline(&mut part, &mut pipeline, &mut out),
            // `>|` writes over a file even under `noclobber`: one redirect.
            '|' if after == Some('>') => {
                part.push(c);
                prev = None;
            }
            '|' if chars.peek() == Some(&'|') => {
                chars.next();
                end_pipeline(&mut part, &mut pipeline, &mut out);
            }
            '|' => {
                // `|&` pipes stderr too: a pipe all the same.
                if chars.peek() == Some(&'&') {
                    chars.next();
                }
                end_part(&mut part, &mut pipeline);
            }
            '#' if part.is_empty() || part.ends_with(char::is_whitespace) => {
                while chars.peek().is_some_and(|next| *next != '\n') {
                    chars.next();
                }
            }
            _ => part.push(c),
        }
    }
    end_pipeline(&mut part, &mut pipeline, &mut out);
    out
}

/// A command without the bodies of its heredocs (`cat > f <<EOF` ... `EOF`):
/// a body is text given to a program, never a command, unless what it is
/// given to is a shell (`bash -s <<EOF`, `ssh host <<EOF`), which runs it.
fn without_heredoc_bodies(command: &str) -> String {
    let mut out = String::new();
    let mut lines = command.lines();
    while let Some(line) = lines.next() {
        out.push_str(line);
        out.push('\n');
        let Some(delimiter) = heredoc_delimiter(line) else {
            continue;
        };
        let runs_it = feeds_a_shell(line);
        for body in lines.by_ref() {
            if body.trim() == delimiter {
                break;
            }
            if runs_it {
                out.push_str(body);
                out.push('\n');
            }
        }
    }
    out
}

/// Where a heredoc operator (`<<`, never a here-string's `<<<`) is in a
/// line, outside quotes: `echo "use << to append"` opens none.
fn heredoc_at(line: &str) -> Option<usize> {
    let (mut single, mut double, mut escaped) = (false, false, false);
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if escaped {
            escaped = false;
        } else if c == b'\\' && !single {
            escaped = true;
        } else if c == b'\'' && !double {
            single = !single;
        } else if c == b'"' && !single {
            double = !double;
        } else if c == b'<' && !single && !double && bytes.get(at + 1) == Some(&b'<') {
            if bytes.get(at + 2) != Some(&b'<') {
                return Some(at);
            }
            // A here-string: past all of its `<`.
            while bytes.get(at) == Some(&b'<') {
                at += 1;
            }
            continue;
        }
        at += 1;
    }
    None
}

/// The word that ends a heredoc a line opens (`<<EOF`, `<<-'EOF'`,
/// `<< "END"`); a here-string (`<<<`) or a quoted `<<` opens none.
fn heredoc_delimiter(line: &str) -> Option<String> {
    let after = &line[heredoc_at(line)? + 2..];
    let after = after.strip_prefix('-').unwrap_or(after).trim_start();
    let word: String = after.chars().take_while(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | ')' | '>' | '<')).filter(|c| !matches!(c, '\'' | '"' | '\\')).collect();
    (!word.is_empty()).then_some(word)
}

/// Whether what a line feeds its heredoc to is a shell that runs it: the
/// program it is given to (`bash -s <<EOF`, `timeout 60 bash -s <<EOF`,
/// `sudo -u x bash <<EOF`), or one it is piped on to (`cat <<EOF | bash`).
fn feeds_a_shell(line: &str) -> bool {
    let at = heredoc_at(line).unwrap_or(line.len());
    let (before, after) = line.split_at(at);
    let is_shell = |part: &str| {
        let words: Vec<String> = words_of(part).into_iter().map(|(word, _)| word).collect();
        let program = words.get(past_wrappers(&words)).map(String::as_str).unwrap_or_default();
        matches!(program.rsplit('/').next().unwrap_or_default(), "bash" | "sh" | "zsh" | "dash" | "ksh" | "ssh")
    };
    let last = before.rsplit(['|', ';']).next().unwrap_or_default();
    let last = last.rsplit("&&").next().unwrap_or_default();
    if is_shell(last) {
        return true;
    }
    // Piped on: each part after the heredoc's own, up to the list's end. An
    // `||` ends it too: what runs only if the first fails is never fed it.
    let piped = after.split([';', '&']).next().unwrap_or_default();
    let piped = piped.split("||").next().unwrap_or_default();
    piped.split('|').skip(1).any(|part| !part.trim().is_empty() && is_shell(part))
}

/// What reading a command finds: the first part of it that does something
/// a member cares about (a test run, a search), else the first file it
/// writes, else the first that does something lesser (a folder made), else
/// `Running command`.
fn command_said(command: &str) -> Said {
    command_said_at(command, 0)
}

fn command_said_at(command: &str, depth: usize) -> Said {
    let command = command.trim();
    if is_pure_sleep(command) {
        return said("Waiting", "Waited", ActionCategory::Run).quiet();
    }
    let (mut write, mut lesser): (Option<Said>, Option<Said>) = (None, None);
    for pipeline in pipelines(command) {
        // The first part of a pipeline that is not a builtin says it: the
        // parts after it (`| head`, `| grep x`) only filter what it gives.
        for part in &pipeline {
            match part_said_at(part, depth) {
                Found::Builtin => continue,
                Found::Unknown => break,
                Found::Lesser(found) => {
                    lesser.get_or_insert(found);
                    break;
                }
                Found::Write(found) => {
                    write.get_or_insert(found);
                    break;
                }
                Found::Said(found) => return found,
            }
        }
    }
    write.or(lesser).unwrap_or_else(|| said("Running command", "Ran command", ActionCategory::Run))
}

enum Found {
    /// Shell plumbing (`cd`, `export`, `echo`): look past it.
    Builtin,
    /// A program the reader does not know.
    Unknown,
    /// Something lesser, said only when nothing else is.
    Lesser(Said),
    /// Text written to a file: said over something lesser, never over what
    /// a member cares about.
    Write(Said),
    Said(Said),
}

/// A command's words, as a shell splits them: quotes keep a word whole and
/// are left out of it. Each with whether it began outside quotes and with
/// no `\`, so a quoted `'>'` or an escaped `\>` is never taken for a
/// redirect, while `2>"err.log"` is one.
fn words_of(part: &str) -> Vec<(String, bool)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut single, mut double, mut any, mut bare) = (false, false, false, true);
    let mut chars = part.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' if !double => {
                bare &= any || !word.is_empty();
                single = !single;
                any = true;
            }
            '"' if !single => {
                bare &= any || !word.is_empty();
                double = !double;
                any = true;
            }
            '\\' if !single => {
                bare &= any || !word.is_empty();
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            c if c.is_whitespace() && !single && !double => {
                if !word.is_empty() || any {
                    words.push((std::mem::take(&mut word), bare));
                }
                any = false;
                bare = true;
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() || any {
        words.push((word, bare));
    }
    words
}

/// A command's words without its redirects (`2>/dev/null`, `> out.md`,
/// `2>&1`, `<<EOF`, `< in.txt`), and the file its output is written to
/// when it is written to one.
fn without_redirects(words: Vec<(String, bool)>) -> (Vec<String>, Option<String>) {
    let mut out = Vec::new();
    let mut writes = None;
    let mut iter = words.into_iter();
    while let Some((word, bare)) = iter.next() {
        let found = if bare { redirect(&word).map(|(to_stdout, attached)| (to_stdout, attached.to_owned())) } else { None };
        let Some((to_stdout, attached)) = found else {
            out.push(word);
            continue;
        };
        let target = if attached.is_empty() { iter.next().map(|(next, _)| next).unwrap_or_default() } else { attached };
        if to_stdout && !target.is_empty() && !target.starts_with('&') && target != "/dev/null" {
            writes = Some(target);
        }
    }
    (out, writes)
}

/// A redirect word (`>`, `>>`, `<`, `2>`, `&>`, `2>&1`, `<<EOF`, `<<<`):
/// whether it writes the program's output to a file, and what follows the
/// operator in the same word (its target, when attached).
fn redirect(word: &str) -> Option<(bool, &str)> {
    let digits = word.find(|c: char| !c.is_ascii_digit()).unwrap_or(word.len());
    let (fd, rest) = word.split_at(digits);
    let (all, rest) = match rest.strip_prefix('&') {
        Some(after) if fd.is_empty() && after.starts_with('>') => (true, after),
        _ => (false, rest),
    };
    let (op, target) = if let Some(target) = rest.strip_prefix("<<<") {
        ("<", target)
    } else if let Some(target) = rest.strip_prefix("<<") {
        ("<", target.strip_prefix('-').unwrap_or(target))
    } else if let Some(target) = rest.strip_prefix(">>").or_else(|| rest.strip_prefix(">|")) {
        (">", target)
    } else if let Some(target) = rest.strip_prefix('>') {
        (">", target)
    } else {
        ("<", rest.strip_prefix('<')?)
    };
    let to_stdout = op == ">" && (all || fd.is_empty() || fd == "1");
    Some((to_stdout, target))
}

/// Positional arguments: every word that is not a flag, nor the value of a
/// flag that takes one (`takes`).
fn positionals<'a>(args: &'a [String], takes: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    for word in args {
        if skip {
            skip = false;
            continue;
        }
        if word.starts_with('-') && word.len() > 1 {
            skip = takes.contains(&word.as_str());
            continue;
        }
        out.push(word.as_str());
    }
    out
}

/// How deep a command reads into what it runs (`uv run uv run ...`,
/// `bash -c '...'`) before it is said as a command.
const MAX_COMMAND_DEPTH: usize = 4;

fn part_said_at(part: &str, depth: usize) -> Found {
    // A subshell (`(cd x && cargo test)`) reads as what it runs.
    let part = part.trim().trim_start_matches('(').trim_end_matches(')').trim();
    let (words, writes) = without_redirects(words_of(part));
    let at = past_wrappers(&words);
    let Some(program) = words.get(at) else {
        return Found::Builtin;
    };
    let args = &words[at + 1..];
    let program = program.rsplit('/').next().unwrap_or(program).to_owned();
    program_said(&program, args, writes.as_deref(), depth)
}

/// Where the program is among a command's words: past what runs a program
/// rather than being one (`FOO=1`, `sudo -u x`, `timeout 60`, `env`).
fn past_wrappers(words: &[String]) -> usize {
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let is_assignment = word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        match word.as_str() {
            _ if is_assignment => at += 1,
            "sudo" | "env" | "time" | "nice" | "nohup" | "exec" | "command" | "builtin" | "caffeinate" | "xargs" => {
                at += 1;
                while let Some(flag) = words.get(at).filter(|word| word.starts_with('-')) {
                    at += if matches!(flag.as_str(), "-u" | "-g" | "-p" | "-C" | "-n" | "-I") { 2 } else { 1 };
                }
            }
            "timeout" | "gtimeout" => {
                at += 1;
                // Past its flags, with the value some take (`-s KILL`, `-k 5`),
                // then its duration.
                while let Some(flag) = words.get(at).filter(|word| word.starts_with('-')) {
                    at += if matches!(flag.as_str(), "-s" | "-k" | "--signal" | "--kill-after") { 2 } else { 1 };
                }
                at += 1;
            }
            _ => break,
        }
    }
    at
}

/// What a program reads as, with its arguments (redirects left out) and the
/// file its output is written to, if any.
fn program_said(program: &str, args: &[String], writes: Option<&str>, depth: usize) -> Found {
    use ActionCategory as C;
    let strong = |active: &str, done: &str, category: ActionCategory| Found::Said(said(active, done, category));
    let lesser = |active: &str, done: &str, category: ActionCategory| Found::Lesser(said(active, done, category));
    // What writes text into a file (`cat > f`, `cat <<EOF > f`, `echo x >
    // f`, `tee f`) is a write, never a read: said over a lesser part, but a
    // preamble to the work a command goes on to do (`cat > run.sh <<EOF
    // ...; bash run.sh`).
    match (program, writes) {
        ("cat" | "echo" | "printf", Some(file)) => return Found::Write(on_file("Writing", "Wrote", file)),
        ("tee", _) => {
            return match positionals(args, &[]).first().copied().or(writes) {
                Some(file) => Found::Write(on_file("Writing", "Wrote", file)),
                None => Found::Builtin,
            };
        }
        _ => {}
    }
    if depth >= MAX_COMMAND_DEPTH {
        return strong("Running command", "Ran command", C::Run);
    }
    match program {
        "cd" | "pushd" | "popd" | "export" | "set" | "unset" | "source" | "." | "true" | "false" | ":" | "echo" | "printf" | "EOF" | "fi" | "done" | "then" | "do" | "else" | "esac" | "{" | "}"
        | "(" | ")" | "exit" | "local" | "trap" | "wait" | "if" | "for" | "while" | "until" | "[" | "[[" | "return" | "shift" | "sleep" | "read" | "clear" => Found::Builtin,
        "git" => Found::Said(git(args)),
        "cargo" => Found::Said(cargo(args)),
        "npm" | "pnpm" | "yarn" | "bun" | "deno" => js(program, args),
        "npx" | "bunx" => Found::Said(js_tool(positionals(args, &[]).first().copied().unwrap_or_default(), args)),
        "vitest" | "jest" | "playwright" | "tsc" | "eslint" | "prettier" | "biome" | "vite" => Found::Said(js_tool(program, args)),
        "pytest" => strong("Running Python tests", "Ran Python tests", C::Run),
        "go" => match positionals(args, &[]).first().copied() {
            Some("test") => strong("Running Go tests", "Ran Go tests", C::Run),
            Some("build") => strong("Building Go code", "Built Go code", C::Run),
            _ => strong("Running Go", "Ran Go", C::Run),
        },
        "rustfmt" | "gofmt" | "black" | "ruff" if program != "ruff" || args.iter().any(|arg| arg == "format") => strong("Formatting code", "Formatted code", C::Edit),
        "ruff" | "pylint" | "flake8" | "shellcheck" => strong("Linting code", "Linted code", C::Run),
        "rg" | "grep" | "egrep" | "fgrep" | "ag" | "ack" => {
            let takes = ["-g", "--glob", "-t", "--type", "-T", "-A", "-B", "-C", "-m", "--max-count", "-f", "--max-depth", "-d", "--include", "--exclude", "-M"];
            let pattern = args.iter().position(|arg| arg == "-e").and_then(|at| args.get(at + 1)).map(String::as_str);
            let pattern = pattern.or_else(|| positionals(args, &takes).first().copied()).unwrap_or_default();
            Found::Said(search_for(pattern))
        }
        "find" | "fd" | "mdfind" | "locate" => {
            let name = args.iter().position(|arg| arg == "-name" || arg == "-iname").and_then(|at| args.get(at + 1)).map(String::as_str);
            let name = name.or_else(|| if program == "fd" { positionals(args, &["-e", "-t", "-d", "--type", "--extension"]).first().copied() } else { None });
            Found::Said(find_files(name.unwrap_or_default()))
        }
        "ls" | "tree" | "eza" | "exa" => {
            let place = positionals(args, &["-L", "-I"]).last().map(|dir| short_path(dir)).unwrap_or_default();
            if place.is_empty() { lesser("Listing files", "Listed files", C::Search) } else { Found::Lesser(said(format!("Listing {place}"), format!("Listed {place}"), C::Search)) }
        }
        "cat" | "head" | "tail" | "nl" | "less" | "more" | "bat" | "sed" | "awk" => {
            if program == "sed" && args.iter().any(|arg| arg.starts_with("-i")) {
                let file = positionals(args, &["-e"]).last().copied().unwrap_or_default();
                return Found::Said(on_file("Editing", "Edited", file));
            }
            let takes: &[&str] = match program {
                "head" | "tail" => &["-n", "-c"],
                "sed" => &["-e", "-f"],
                "awk" => &["-F", "-v", "-f"],
                _ => &[],
            };
            let positional = positionals(args, takes);
            // sed's and awk's script comes before the file.
            let files = if matches!(program, "sed" | "awk") && !args.iter().any(|arg| arg == "-e" || arg == "-f") { positional.get(1..).unwrap_or_default() } else { &positional[..] };
            let file = files.iter().rev().find(|word| !word.chars().all(|c| c.is_ascii_digit() || c == '+')).copied().unwrap_or_default();
            // No file: it passes on what it is given (`cat <<EOF | bash`,
            // `... | head`), as plumbing does.
            if file.is_empty() || file == "-" {
                return Found::Builtin;
            }
            if program == "tail" && args.iter().any(|arg| arg == "-f" || arg == "-F") {
                return Found::Said(on_file("Watching", "Watched", file).with(C::Read));
            }
            if let Some(plumbing) = plumbing_read(file) {
                return Found::Said(plumbing);
            }
            Found::Said(on_file("Reading", "Read", file).with(C::Read))
        }
        "wc" => lesser("Counting lines", "Counted lines", C::Read),
        "jq" => lesser("Reading JSON", "Read JSON", C::Read),
        "sqlite3" | "psql" | "mysql" | "duckdb" => strong("Querying a database", "Queried a database", C::Read),
        "diff" | "cmp" => strong("Comparing files", "Compared files", C::Read),
        "curl" | "wget" | "http" | "xh" => {
            let url = args.iter().find(|arg| arg.contains("://") || arg.starts_with("localhost") || arg.starts_with("127.0.0.1")).map(String::as_str).unwrap_or_default();
            Found::Said(fetch(url))
        }
        "gh" => Found::Said(github(args).via(Some("github".into()))),
        "cf" => Found::Said(cli("cloudflare", "Cloudflare", args).via(Some("cloudflare".into()))),
        "boat" => strong("Using a boat.dev sandbox", "Used a boat.dev sandbox", C::Run),
        "hcloud" => Found::Said(cli("hetzner-cloud", "Hetzner Cloud", args).via(Some("hetzner-cloud".into()))),
        "aws" => Found::Said(cli("aws", "AWS", args).via(Some("aws".into()))),
        "fj" => Found::Said(cli("forgejo", "Forgejo", args).via(Some("forgejo".into()))),
        "bucloud" => strong("Using a cloud browser", "Used a cloud browser", C::Browser),
        "agent-browser" => strong("Driving the browser", "Drove the browser", C::Browser),
        "cua-driver" => strong("Driving the desktop", "Drove the desktop", C::Browser),
        "rcsim" => strong("Using a cloud simulator", "Used a cloud simulator", C::Run),
        "pill" => strong("Running a Pill command", "Ran a Pill command", C::Run),
        "docker" | "docker-compose" | "podman" => {
            if args.iter().any(|arg| arg == "up") {
                strong("Starting containers", "Started containers", C::Run)
            } else if args.iter().any(|arg| arg == "build") {
                strong("Building a container", "Built a container", C::Run)
            } else {
                strong("Running Docker", "Ran Docker", C::Run)
            }
        }
        "make" => strong("Running make", "Ran make", C::Run),
        "mkdir" => lesser("Creating a folder", "Created a folder", C::Edit),
        "touch" => lesser("Creating a file", "Created a file", C::Edit),
        "rm" | "rmdir" | "trash" => lesser("Removing files", "Removed files", C::Edit),
        "cp" | "rsync" | "scp" => lesser("Copying files", "Copied files", C::Edit),
        "mv" => lesser("Moving files", "Moved files", C::Edit),
        "ln" => lesser("Linking files", "Linked files", C::Edit),
        "chmod" | "chown" => lesser("Changing file permissions", "Changed file permissions", C::Edit),
        "tar" | "zip" | "gzip" => lesser("Packing files", "Packed files", C::Edit),
        "unzip" | "gunzip" => lesser("Unpacking files", "Unpacked files", C::Edit),
        "kill" | "pkill" | "killall" => strong("Stopping a process", "Stopped a process", C::Run),
        "ps" | "pgrep" | "lsof" | "top" => lesser("Checking processes", "Checked processes", C::Run),
        "which" | "type" | "whereis" => lesser("Checking installed tools", "Checked installed tools", C::Run),
        "du" | "df" => lesser("Checking disk usage", "Checked disk usage", C::Run),
        "date" => lesser("Checking the time", "Checked the time", C::Run),
        "open" => lesser("Opening a file", "Opened a file", C::Run),
        "ssh" => strong("Connecting to a machine", "Connected to a machine", C::Run),
        "osascript" => strong("Running AppleScript", "Ran AppleScript", C::Run),
        "security" => strong("Reading a saved credential", "Read a saved credential", C::Integration),
        "tailscale" | "tailname" => strong("Checking Tailscale", "Checked Tailscale", C::Integration),
        "brew" => strong("Managing Homebrew packages", "Managed Homebrew packages", C::Run),
        "pip" | "pip3" => strong("Installing Python packages", "Installed Python packages", C::Run),
        "xcodebuild" | "swift" => strong("Building the app", "Built the app", C::Run),
        "uv" | "poetry" | "pipx" => match args.split_first() {
            Some((run, rest)) if run == "run" => match rest.first() {
                Some(next) => program_said(next.rsplit('/').next().unwrap_or(next), &rest[1..], writes, depth + 1),
                None => strong("Running Python", "Ran Python", C::Run),
            },
            _ => strong("Managing Python packages", "Managed Python packages", C::Run),
        },
        "python" | "python3" | "node" | "ruby" | "perl" | "tsx" | "ts-node" => interpreter(program, args),
        "bash" | "sh" | "zsh" => shell_program(args, depth),
        _ => personal(program, args).unwrap_or_else(|| {
            if [".sh", ".py", ".ts", ".js", ".mjs", ".rb", ".pl"].iter().any(|ext| program.ends_with(ext)) && program.len() <= 40 {
                Found::Said(said(format!("Running {program}"), format!("Ran {program}"), C::Run))
            } else {
                Found::Unknown
            }
        }),
    }
}

/// `bash -c '...'` reads as what it runs; `bash script.sh` as the script;
/// `bash -s <<EOF` as what follows it.
fn shell_program(args: &[String], depth: usize) -> Found {
    if let Some(at) = args.iter().position(|arg| arg == "-c" || arg == "-lc") {
        return Found::Said(command_said_at(args.get(at + 1).map(String::as_str).unwrap_or_default(), depth + 1));
    }
    match positionals(args, &["-o", "-O"]).first() {
        Some(script) if !script.starts_with('<') => {
            let script = short_path(script);
            Found::Said(said(format!("Running {script}"), format!("Ran {script}"), ActionCategory::Run))
        }
        _ => Found::Builtin,
    }
}

/// `python3 x.py`, `node -e`, `python3 -m pytest`.
fn interpreter(program: &str, args: &[String]) -> Found {
    use ActionCategory as C;
    let python = program.starts_with("python");
    if let Some(at) = args.iter().position(|arg| arg == "-m") {
        let module = args.get(at + 1).map(String::as_str).unwrap_or_default();
        return Found::Said(match module {
            "pytest" | "unittest" => said("Running Python tests", "Ran Python tests", C::Run),
            "pip" => said("Installing Python packages", "Installed Python packages", C::Run),
            "http.server" => said("Starting a file server", "Started a file server", C::Run),
            "json.tool" => said("Reading JSON", "Read JSON", C::Read),
            _ => said("Running a Python module", "Ran a Python module", C::Run),
        });
    }
    if args.iter().any(|arg| arg == "-c" || arg == "-e" || arg == "--eval") {
        return Found::Said(if python { said("Running a Python snippet", "Ran a Python snippet", C::Run) } else { said("Running a script", "Ran a script", C::Run) });
    }
    match positionals(args, &["-W", "-X", "-r", "--require", "--import"]).first() {
        Some(script) if *script != "-" && !script.starts_with('<') => {
            let name = script.rsplit('/').next().unwrap_or(script);
            if let Some(Found::Said(found) | Found::Lesser(found)) = personal(name, &args[1..]) {
                return Found::Said(found);
            }
            let script = short_path(script);
            Found::Said(said(format!("Running {script}"), format!("Ran {script}"), C::Run))
        }
        _ if python => Found::Said(said("Running a Python script", "Ran a Python script", C::Run)),
        _ => Found::Said(said("Running a script", "Ran a script", C::Run)),
    }
}

/// The owner's own command-line tools, by what each is for.
fn personal(program: &str, args: &[String]) -> Option<Found> {
    use ActionCategory as C;
    let has = |words: &[&str]| args.iter().any(|arg| words.contains(&arg.as_str()));
    let found = match program {
        "whoop.py" | "whoop" => said("Checking WHOOP data", "Checked WHOOP data", C::Integration),
        "food.py" => said("Checking the nutrition log", "Checked the nutrition log", C::Integration),
        "hlog.py" => said("Checking the health log", "Checked the health log", C::Integration),
        "cards.py" | "qcard" => said("Building a card", "Built a card", C::Media),
        "pill-card" if has(&["send", "send-file"]) => said("Sending a card", "Sent a card", C::Message),
        "pill-card" | "card-check" => said("Building a card", "Built a card", C::Media),
        "uber" if has(&["book", "request"]) => said("Booking a ride", "Booked a ride", C::Integration),
        "uber" if has(&["cancel"]) => said("Canceling a ride", "Canceled a ride", C::Integration),
        "uber" => said("Checking Uber", "Checked Uber", C::Integration),
        "commerce" if has(&["order", "checkout", "place", "buy"]) => said("Placing an order", "Placed an order", C::Integration),
        "commerce" if has(&["search"]) => said("Searching products", "Searched products", C::Search),
        "commerce" => said("Checking orders", "Checked orders", C::Integration),
        "himalaya" => mail(args).map_or_else(|| said("Checking email", "Checked email", C::Message), |(active, done)| said(active, done, C::Message)),
        "imsg" => imessage(args).map_or_else(|| said("Checking iMessage", "Checked iMessage", C::Message), |(active, done)| said(active, done, C::Message)),
        "wacli" => whatsapp(args).map_or_else(|| said("Checking WhatsApp", "Checked WhatsApp", C::Message), |(active, done)| said(active, done, C::Message)),
        "wa" if has(&["send"]) => said("Sending a WhatsApp message", "Sent a WhatsApp message", C::Message),
        "wa" => said("Checking WhatsApp", "Checked WhatsApp", C::Message),
        "msgs" => said("Searching messages", "Searched messages", C::Search),
        "applecal" if has(&["create", "add", "new"]) => said("Adding a calendar event", "Added a calendar event", C::Integration),
        "applecal" => said("Checking the calendar", "Checked the calendar", C::Integration),
        "apw" => said("Getting a saved password", "Got a saved password", C::Integration),
        "apw-unlock" => said("Unlocking Passwords", "Unlocked Passwords", C::Integration),
        "ph" => said("Using the phone", "Used the phone", C::Browser),
        "places" => said("Looking up a place", "Looked up a place", C::Search),
        _ => return None,
    };
    Some(Found::Said(found))
}

fn git(args: &[String]) -> Said {
    use ActionCategory as C;
    let sub = positionals(args, &["-C", "-c", "--git-dir", "--work-tree"]).into_iter().next().unwrap_or_default();
    let next = |after: &str| positionals(args, &["-C", "-c"]).into_iter().skip_while(|word| *word != after).nth(1).unwrap_or_default();
    match sub {
        "status" => said("Checking git status", "Checked git status", C::Run),
        "diff" => said("Reviewing changes", "Reviewed changes", C::Read),
        "log" | "reflog" | "shortlog" => said("Reading git history", "Read git history", C::Read),
        "show" => said("Reading a commit", "Read a commit", C::Read),
        "blame" => said("Reading git blame", "Read git blame", C::Read),
        "fetch" | "pull" => said("Fetching latest changes", "Fetched latest changes", C::Run),
        "push" => said("Pushing changes", "Pushed changes", C::Run),
        "commit" => said("Committing changes", "Committed changes", C::Edit),
        "add" => said("Staging changes", "Staged changes", C::Edit),
        "rebase" => said("Rebasing the branch", "Rebased the branch", C::Edit),
        "merge" => said("Merging changes", "Merged changes", C::Edit),
        "cherry-pick" => said("Cherry-picking a commit", "Cherry-picked a commit", C::Edit),
        "stash" => said("Stashing changes", "Stashed changes", C::Edit),
        "reset" | "restore" => said("Resetting changes", "Reset changes", C::Edit),
        "checkout" | "switch" => said("Switching branches", "Switched branches", C::Run),
        "branch" => said("Checking branches", "Checked branches", C::Run),
        "worktree" => match next("worktree") {
            "add" => said("Creating a worktree", "Created a worktree", C::Run),
            "remove" | "prune" => said("Removing a worktree", "Removed a worktree", C::Run),
            "list" => said("Listing worktrees", "Listed worktrees", C::Run),
            _ => said("Managing worktrees", "Managed worktrees", C::Run),
        },
        "grep" => search_for(positionals(args, &["-e"]).get(1).copied().unwrap_or_default()),
        "clone" => said("Cloning a repository", "Cloned a repository", C::Run),
        "rev-parse" | "ls-files" | "ls-tree" | "cat-file" | "merge-base" | "describe" | "remote" | "config" | "tag" | "rev-list" | "symbolic-ref" => {
            said("Checking git state", "Checked git state", C::Run)
        }
        _ => said("Running a git command", "Ran a git command", C::Run),
    }
}

/// The packages a cargo command names (`-p x`, `--package x`, `-px`).
fn cargo_packages(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "-p" || arg == "--package" {
            if let Some(name) = iter.next() {
                out.push(name.clone());
            }
        } else if let Some(name) = arg.strip_prefix("--package=").or_else(|| arg.strip_prefix("-p").filter(|rest| !rest.is_empty() && !rest.starts_with('-'))) {
            out.push(name.to_owned());
        }
    }
    out
}

fn cargo(args: &[String]) -> Said {
    use ActionCategory as C;
    let args: Vec<String> = args.iter().filter(|arg| !arg.starts_with('+')).cloned().collect();
    let sub = positionals(&args, &["-p", "--package", "--features", "-F", "-j", "--jobs", "--target", "--manifest-path", "--test", "--bin", "-Z"]).first().copied().unwrap_or_default();
    let packages = cargo_packages(&args);
    let one = match packages.as_slice() {
        [only] => Some(only.as_str()),
        _ => None,
    };
    match sub {
        "test" | "nextest" => match one {
            Some(package) => said(format!("Running {package} tests"), format!("Ran {package} tests"), C::Run),
            None => said("Running Rust tests", "Ran Rust tests", C::Run),
        },
        "check" => said(format!("Checking {}", one.unwrap_or("Rust code")), format!("Checked {}", one.unwrap_or("Rust code")), C::Run),
        "clippy" => said(format!("Linting {}", one.unwrap_or("Rust code")), format!("Linted {}", one.unwrap_or("Rust code")), C::Run),
        "build" => said(format!("Building {}", one.unwrap_or("Rust code")), format!("Built {}", one.unwrap_or("Rust code")), C::Run),
        "fmt" => said("Formatting Rust code", "Formatted Rust code", C::Edit),
        "run" => said(format!("Running {}", one.unwrap_or("a Rust program")), format!("Ran {}", one.unwrap_or("a Rust program")), C::Run),
        "bench" => said("Running benchmarks", "Ran benchmarks", C::Run),
        "doc" => said("Building docs", "Built docs", C::Run),
        "tree" | "metadata" => said("Checking dependencies", "Checked dependencies", C::Read),
        "update" | "add" | "remove" => said("Updating dependencies", "Updated dependencies", C::Edit),
        "install" => said("Installing a Rust tool", "Installed a Rust tool", C::Run),
        _ => said("Running cargo", "Ran cargo", C::Run),
    }
}

/// `npm test`, `bun run build`, `pnpm install`, `bun scripts/x.ts`.
fn js(program: &str, args: &[String]) -> Found {
    use ActionCategory as C;
    let positional = positionals(args, &["--filter", "-F", "--cwd", "-C", "--prefix", "-w", "--workspace"]);
    let Some(sub) = positional.first().copied() else {
        return Found::Said(said(format!("Running {program}"), format!("Ran {program}"), C::Run));
    };
    Found::Said(match sub {
        "test" | "t" => said("Running tests", "Ran tests", C::Run),
        "run" | "run-script" => script(positional.get(1).copied().unwrap_or_default()),
        "install" | "i" | "ci" | "add" => said("Installing dependencies", "Installed dependencies", C::Run),
        "x" | "exec" | "dlx" => js_tool(positional.get(1).copied().unwrap_or_default(), args),
        "build" => said("Building the project", "Built the project", C::Run),
        _ if [".ts", ".js", ".mjs", ".tsx", ".cjs"].iter().any(|ext| sub.ends_with(ext)) => {
            let file = short_path(sub);
            said(format!("Running {file}"), format!("Ran {file}"), C::Run)
        }
        // `yarn lint`, `pnpm typecheck`: a script by its name alone.
        _ if program != "deno" => script(sub),
        _ => said("Running Deno", "Ran Deno", C::Run),
    })
}

/// A package script, by what its name says it does.
fn script(name: &str) -> Said {
    use ActionCategory as C;
    let lower = name.to_ascii_lowercase();
    if lower.contains("test") || lower.contains("spec") {
        said("Running tests", "Ran tests", C::Run)
    } else if lower.contains("lint") {
        said("Linting code", "Linted code", C::Run)
    } else if lower.contains("typecheck") || lower.contains("tsc") || lower.contains("types") {
        said("Type-checking code", "Type-checked code", C::Run)
    } else if lower.contains("build") {
        said("Building the project", "Built the project", C::Run)
    } else if matches!(lower.as_str(), "dev" | "start" | "serve" | "preview") {
        said("Starting the dev server", "Started the dev server", C::Run)
    } else if lower.contains("format") || lower.contains("fmt") {
        said("Formatting code", "Formatted code", C::Edit)
    } else if lower.contains("check") {
        said("Checking code", "Checked code", C::Run)
    } else if !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '.')) {
        said(format!("Running the {name} script"), format!("Ran the {name} script"), C::Run)
    } else {
        said("Running a script", "Ran a script", C::Run)
    }
}

/// A JS tool run by name (`npx vitest`, `tsc`, `vite build`).
fn js_tool(tool: &str, args: &[String]) -> Said {
    use ActionCategory as C;
    match tool {
        "vitest" | "jest" | "mocha" | "ava" => said("Running tests", "Ran tests", C::Run),
        "playwright" => said("Running browser tests", "Ran browser tests", C::Run),
        "tsc" | "vue-tsc" => said("Type-checking code", "Type-checked code", C::Run),
        "eslint" | "oxlint" => said("Linting code", "Linted code", C::Run),
        "prettier" | "biome" => said("Formatting code", "Formatted code", C::Edit),
        "vite" if args.iter().any(|arg| arg == "build") => said("Building the project", "Built the project", C::Run),
        "vite" => said("Starting the dev server", "Started the dev server", C::Run),
        _ if !tool.is_empty() && tool.len() <= 32 && tool.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '@' | '/' | '.')) => {
            let tool = tool.rsplit('/').next().unwrap_or(tool);
            said(format!("Running {tool}"), format!("Ran {tool}"), C::Run)
        }
        _ => said("Running a script", "Ran a script", C::Run),
    }
}

/// What `gh` was asked to do, by its subcommand: whether it looked at one
/// thing or many, and what it changed. Never which: no number, name or
/// address it was given. A subcommand nobody has words for is read as any
/// integration's command line is ([`cli`]).
fn github(args: &[String]) -> Said {
    #[rustfmt::skip]
    const TAKES: &[&str] = &[
        "-R", "--repo", "-L", "--limit", "--json", "-q", "--jq", "-b", "--body", "-F", "--body-file", "-t", "--title", "--template", "-H", "--head", "-B", "--base", "-s", "--state", "-l", "--label",
        "-a", "--assignee", "-A", "--author", "-S", "--search", "-w", "--workflow", "-j", "--job", "-n", "--name", "-m", "--milestone", "-p", "--project",
    ];
    let args = args.strip_prefix(&["gh".to_owned()]).unwrap_or(args);
    let positional = positionals(args, TAKES);
    let has = |flags: &[&str]| args.iter().any(|arg| flags.contains(&arg.as_str()));
    let (active, done) = match (positional.first().copied().unwrap_or_default(), positional.get(1).copied().unwrap_or_default()) {
        ("api", _) => return github_api(args.iter().position(|arg| arg == "api").map_or(args, |at| &args[at + 1..])),
        ("pr", "" | "list" | "ls" | "status") => ("Checking pull requests", "Checked pull requests"),
        ("pr", "view") => ("Checking a pull request", "Checked a pull request"),
        ("pr", "checks") => ("Checking pull request checks", "Checked pull request checks"),
        ("pr", "diff") => ("Reading a pull request diff", "Read a pull request diff"),
        ("pr", "create" | "new") => ("Opening a pull request", "Opened a pull request"),
        ("pr", "merge") => ("Merging a pull request", "Merged a pull request"),
        ("pr", "comment" | "review") => ("Commenting on a pull request", "Commented on a pull request"),
        ("pr", "close") => ("Closing a pull request", "Closed a pull request"),
        ("pr", "reopen") => ("Reopening a pull request", "Reopened a pull request"),
        ("pr", "edit" | "ready" | "update-branch") => ("Updating a pull request", "Updated a pull request"),
        ("pr", "checkout" | "co") => ("Checking out a pull request", "Checked out a pull request"),
        ("run", "" | "list" | "ls") => ("Checking CI runs", "Checked CI runs"),
        ("run", "view") if has(&["--log", "--log-failed"]) => ("Reading CI logs", "Read CI logs"),
        ("run", "view") => ("Checking a CI run", "Checked a CI run"),
        ("run", "watch") => ("Watching a CI run", "Watched a CI run"),
        ("run", "rerun") => ("Rerunning a CI run", "Reran a CI run"),
        ("run", "cancel") => ("Canceling a CI run", "Canceled a CI run"),
        ("run", "download") => ("Downloading CI artifacts", "Downloaded CI artifacts"),
        ("workflow", "" | "list" | "ls" | "view") => ("Checking CI workflows", "Checked CI workflows"),
        ("workflow", "run") => ("Starting a CI workflow", "Started a CI workflow"),
        ("issue", "" | "list" | "ls" | "status") => ("Checking issues", "Checked issues"),
        ("issue", "view") => ("Checking an issue", "Checked an issue"),
        ("issue", "create" | "new") => ("Opening an issue", "Opened an issue"),
        ("issue", "comment") => ("Commenting on an issue", "Commented on an issue"),
        ("issue", "close") => ("Closing an issue", "Closed an issue"),
        ("issue", "reopen") => ("Reopening an issue", "Reopened an issue"),
        ("issue", "edit") => ("Updating an issue", "Updated an issue"),
        ("release", "" | "list" | "ls") => ("Checking releases", "Checked releases"),
        ("release", "view") => ("Checking a release", "Checked a release"),
        ("release", "create" | "new") => ("Creating a release", "Created a release"),
        ("release", "edit") => ("Updating a release", "Updated a release"),
        ("release", "upload") => ("Uploading release files", "Uploaded release files"),
        ("release", "download") => ("Downloading release files", "Downloaded release files"),
        ("repo", "" | "view") => ("Checking the repository", "Checked the repository"),
        ("repo", "list" | "ls") => ("Checking repositories", "Checked repositories"),
        ("repo", "clone") => ("Cloning a repository", "Cloned a repository"),
        ("repo", "create" | "new") => ("Creating a repository", "Created a repository"),
        ("repo", "fork") => ("Forking a repository", "Forked a repository"),
        ("search", "prs") => ("Searching pull requests", "Searched pull requests"),
        ("search", "issues") => ("Searching issues", "Searched issues"),
        ("search", "code") => ("Searching code on GitHub", "Searched code on GitHub"),
        ("search", "repos") => ("Searching repositories", "Searched repositories"),
        ("search", "commits") => ("Searching commits", "Searched commits"),
        _ => return cli("github", "GitHub", args),
    };
    said(active, done, ActionCategory::Integration)
}

/// What `gh api` read or changed, by its method and the kinds of thing its
/// address is made of: never whose they are, nor which.
fn github_api(args: &[String]) -> Said {
    #[rustfmt::skip]
    const TAKES: &[&str] = &[
        "-X", "--method", "-f", "--raw-field", "-F", "--field", "-H", "--header", "--input", "-q", "--jq", "-t", "--template", "-p", "--preview", "--hostname", "--cache",
    ];
    // What each of `flags` was given: after it, after its `=`, or, one of a
    // letter, written on to it (`-XDELETE`, `-iXDELETE`).
    let all = |flags: &'static [&'static str]| {
        args.iter().enumerate().flat_map(move |(at, arg)| {
            flags.iter().filter_map(move |flag| {
                if flag.starts_with("--") {
                    return if arg == flag { args.get(at + 1).map(String::as_str) } else { arg.strip_prefix(flag)?.strip_prefix('=') };
                }
                let letters = arg.strip_prefix('-').filter(|letters| !letters.starts_with('-'))?.trim_start_matches('i');
                let rest = letters.strip_prefix(&flag[1..])?;
                if rest.is_empty() { args.get(at + 1).map(String::as_str) } else { Some(rest.strip_prefix('=').unwrap_or(rest)) }
            })
        })
    };
    const FIELDS: &[&str] = &["-f", "--raw-field", "-F", "--field"];
    let from_file = all(&["--input"]).next().is_some();
    // As `gh` picks it: a call given fields is a POST unless it says.
    let method = all(&["-X", "--method"]).last().map_or_else(|| (if from_file || all(FIELDS).next().is_some() { "POST" } else { "GET" }).to_owned(), str::to_ascii_uppercase);
    let address = positionals(args, TAKES).first().copied().unwrap_or_default();
    let path = address.split(['?', '#']).next().unwrap_or_default().trim_start_matches("https://api.github.com").trim_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    // Past whose repository it is of: `repos/{owner}/{repo}/pulls/7/files`.
    let of = if parts.first() == Some(&"repos") { parts.get(3..).unwrap_or_default() } else { &parts[..] };
    let reads = method == "GET" || method == "HEAD";
    let unsaid = ("Calling GitHub", "Called GitHub");
    let (active, done) = match (reads, of) {
        // A query reads whatever its method, and a mutation changes: one kept
        // in a file, or known to the shell alone, may be either.
        (_, ["graphql"]) => match all(FIELDS).find_map(|field| field.strip_prefix("query=")).map(str::trim_start).filter(|_| !from_file) {
            Some(query) if query.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == "mutation") => ("Sending a change to GitHub", "Sent a change to GitHub"),
            Some(query) if ["{", "query", "fragment", "subscription"].iter().any(|start| query.starts_with(start)) && !query.contains("$(") => ("Reading from GitHub", "Read from GitHub"),
            _ => unsaid,
        },
        // So may a method only the shell knows (`-X "$METHOD"`).
        _ if !matches!(method.as_str(), "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE") => unsaid,
        (true, ["pulls"]) => ("Checking pull requests", "Checked pull requests"),
        (true, ["pulls", _]) => ("Checking a pull request", "Checked a pull request"),
        (true, ["pulls", _, "files" | "commits"]) => ("Reading a pull request diff", "Read a pull request diff"),
        (true, ["pulls", _, "comments" | "reviews", ..]) => ("Reading pull request comments", "Read pull request comments"),
        (true, ["issues"]) => ("Checking issues", "Checked issues"),
        (true, ["issues", _]) => ("Checking an issue", "Checked an issue"),
        (true, ["issues", _, "comments", ..]) => ("Reading issue comments", "Read issue comments"),
        (true, ["actions", "runs"] | ["actions", "workflows", _, "runs"]) => ("Checking CI runs", "Checked CI runs"),
        (true, ["actions", "runs" | "jobs", _, "logs"]) => ("Reading CI logs", "Read CI logs"),
        (true, ["actions", "runs" | "jobs", _, ..]) => ("Checking a CI run", "Checked a CI run"),
        (true, ["actions", "workflows", ..]) => ("Checking CI workflows", "Checked CI workflows"),
        (true, ["commits", _, "check-runs" | "check-suites" | "status" | "statuses"]) => ("Checking CI runs", "Checked CI runs"),
        (true, ["commits", ..] | ["compare", ..]) => ("Checking commits", "Checked commits"),
        (true, ["branches", ..]) => ("Checking branches", "Checked branches"),
        (true, ["releases"]) => ("Checking releases", "Checked releases"),
        (true, ["releases", ..]) => ("Checking a release", "Checked a release"),
        (true, ["contents", ..]) => ("Reading files from GitHub", "Read files from GitHub"),
        (true, []) if !path.is_empty() => ("Checking the repository", "Checked the repository"),
        (true, _) => ("Reading from GitHub", "Read from GitHub"),
        (false, ["pulls"]) if method == "POST" => ("Opening a pull request", "Opened a pull request"),
        (false, ["pulls", _, "merge"]) if method == "PUT" => ("Merging a pull request", "Merged a pull request"),
        (false, ["pulls", _, "comments" | "reviews", ..]) if method == "POST" => ("Commenting on a pull request", "Commented on a pull request"),
        (false, ["issues"]) if method == "POST" => ("Opening an issue", "Opened an issue"),
        (false, ["actions", "runs", _, "rerun" | "rerun-failed-jobs"]) => ("Rerunning a CI run", "Reran a CI run"),
        (false, ["actions", "workflows", _, "dispatches"]) => ("Starting a CI workflow", "Started a CI workflow"),
        _ if method == "DELETE" => ("Deleting from GitHub", "Deleted from GitHub"),
        _ => ("Sending a change to GitHub", "Sent a change to GitHub"),
    };
    said(active, done, ActionCategory::Integration)
}

/// What a mail program (`himalaya`) was asked to do. None for what nobody
/// has words for.
fn mail(args: &[String]) -> Option<(&'static str, &'static str)> {
    let args = args.strip_prefix(&["himalaya".to_owned()]).unwrap_or(args);
    let positional = positionals(args, &["-a", "--account", "-f", "--folder", "-s", "--page-size", "-p", "--page", "-o", "--output", "-c", "--config", "-w", "--max-width"]);
    Some(match (positional.first().copied().unwrap_or_default(), positional.get(1).copied().unwrap_or_default()) {
        // A listing given more is given what to look for.
        ("envelope" | "envelopes", "list" | "thread") if positional.len() > 2 => ("Searching email", "Searched email"),
        ("envelope" | "envelopes", "" | "list" | "thread") | ("list", _) => ("Checking email", "Checked email"),
        ("search", _) => ("Searching email", "Searched email"),
        ("message" | "messages", "read" | "thread" | "export") | ("read", _) => ("Reading an email", "Read an email"),
        ("message" | "messages", "send" | "write" | "reply" | "forward") | ("template" | "templates", "send") | ("send" | "write" | "reply" | "forward", _) => ("Sending an email", "Sent an email"),
        ("message" | "messages" | "template" | "templates", "save") | ("template" | "templates", "write" | "reply" | "forward") => ("Drafting an email", "Drafted an email"),
        ("message" | "messages", "move" | "mv") => ("Moving an email", "Moved an email"),
        ("message" | "messages", "copy" | "cp") => ("Copying an email", "Copied an email"),
        ("message" | "messages", "delete" | "remove" | "rm") => ("Deleting an email", "Deleted an email"),
        ("flag" | "flags", "add" | "set" | "remove") => ("Marking an email", "Marked an email"),
        ("attachment" | "attachments", _) => ("Downloading email attachments", "Downloaded email attachments"),
        ("folder" | "folders", "" | "list") => ("Checking email folders", "Checked email folders"),
        ("account" | "accounts", "" | "list") => ("Checking email accounts", "Checked email accounts"),
        _ => return None,
    })
}

/// What iMessage's program (`imsg`) was asked to do. None for what nobody
/// has words for.
fn imessage(args: &[String]) -> Option<(&'static str, &'static str)> {
    let args = args.strip_prefix(&["imsg".to_owned()]).unwrap_or(args);
    Some(match positionals(args, &["--db", "--limit", "--chat-id"]).first().copied().unwrap_or_default() {
        "send" => ("Sending an iMessage", "Sent an iMessage"),
        "react" => ("Reacting to an iMessage", "Reacted to an iMessage"),
        "chats" => ("Checking iMessage chats", "Checked iMessage chats"),
        "history" => ("Reading an iMessage chat", "Read an iMessage chat"),
        "search" => ("Searching iMessage", "Searched iMessage"),
        "watch" => ("Watching iMessage", "Watched iMessage"),
        _ => return None,
    })
}

/// What WhatsApp's program (`wacli`) was asked to do. None for what nobody
/// has words for.
fn whatsapp(args: &[String]) -> Option<(&'static str, &'static str)> {
    let args = args.strip_prefix(&["wacli".to_owned()]).unwrap_or(args);
    let positional = positionals(args, &["--store", "--timeout", "--account"]);
    Some(match (positional.first().copied().unwrap_or_default(), positional.get(1).copied().unwrap_or_default()) {
        ("send", "react" | "reaction") => ("Reacting to a WhatsApp message", "Reacted to a WhatsApp message"),
        ("send", _) => ("Sending a WhatsApp message", "Sent a WhatsApp message"),
        ("messages", "search") => ("Searching WhatsApp", "Searched WhatsApp"),
        ("messages", "" | "list" | "show" | "context") => ("Reading WhatsApp messages", "Read WhatsApp messages"),
        ("chats", "" | "list" | "show") => ("Checking WhatsApp chats", "Checked WhatsApp chats"),
        ("contacts", "" | "list" | "search" | "show") => ("Checking WhatsApp contacts", "Checked WhatsApp contacts"),
        ("groups", "" | "list" | "info") => ("Checking WhatsApp groups", "Checked WhatsApp groups"),
        ("media", "download") => ("Downloading WhatsApp media", "Downloaded WhatsApp media"),
        _ => return None,
    })
}

/// A JS Code Mode call (Pi's `codemode`, OpenCode's `execute`, Claude
/// Code's `REPL` and `Poll`, Codex's `exec` and `code_mode`), read from its
/// script before any of the tools it calls is seen: its leading `// intent`
/// comment when it has one, else the first tool it calls (`tools.<name>(`
/// or `tools.<namespace>.<name>(`), else a file it reads (`Bun.file(`),
/// else a look at what tools there are (plumbing) or code run. Once its
/// steps are seen, they say it instead ([`code_mode_observed`]).
fn codemode(input: &Value, who: &dyn Senders) -> Said {
    let code = pill_proto::transcript::code_mode_source(input).unwrap_or_default();
    let first = code.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    // What it does decides its kind and whether it is plumbing; an intent
    // comment only says it in the model's words.
    let found = match first_tool_call(code) {
        Some((Some(server), tool)) if server != crate::tools::SERVER => mcp(server, tool, &Value::Null, who).0,
        Some((_, tool)) => pill(tool, &Value::Null, None, who),
        None => match bun_file(code) {
            Some(path) => read_file(path),
            None if only_discovers(code) => said("Checking available tools", "Checked available tools", ActionCategory::Search).quiet(),
            None => said("Running code", "Ran code", ActionCategory::Run),
        },
    };
    match first.strip_prefix("//").and_then(readable_intent) {
        Some(intent) => {
            let (active, done) = tensed(&intent).unwrap_or_else(|| (intent.clone(), intent.clone()));
            Said { active, done, ..found }
        }
        None => found,
    }
}

/// The name at the start of `text`: letters, digits and `_`.
fn ident(text: &str) -> &str {
    &text[..text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(text.len())]
}

/// The first tool a script calls: `tools.<name>(` (no namespace), or
/// `tools.<namespace>.<name>(` (its namespace, `pill` for Pill's own).
fn first_tool_call(code: &str) -> Option<(Option<&str>, &str)> {
    let mut rest = code;
    while let Some(at) = rest.find("tools.") {
        let after = &rest[at + "tools.".len()..];
        let before = rest[..at].chars().next_back();
        let name = ident(after);
        if !name.is_empty() && !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            let tail = &after[name.len()..];
            if tail.starts_with('(') {
                return Some((None, name));
            }
            if let Some(next) = tail.strip_prefix('.') {
                let inner = ident(next);
                if !inner.is_empty() && next[inner.len()..].starts_with('(') {
                    return Some((Some(name), inner));
                }
            }
        }
        rest = after;
    }
    None
}

/// The path a script first reads with `Bun.file("<path>")`, when it gives
/// it as a plain string.
fn bun_file(code: &str) -> Option<&str> {
    let at = code.find("Bun.file(")?;
    let rest = code[at + "Bun.file(".len()..].trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(&body[..end]).filter(|path| !path.trim().is_empty() && !path.contains("${"))
}

/// The calls a Code Mode script makes only to see what tools there are.
const DISCOVERY_CALLS: &[&str] = &["api", "search", "searchTools", "describeTool", "describeNamespace"];

/// Whether a step a Code Mode script took is its harness's own look at
/// what tools there are: a call the harness names bare (`kind: "unknown"`)
/// by one of [`DISCOVERY_CALLS`] (OpenCode's `search({ query })` inside
/// `execute`). Never by its tool id alone: a real search of files
/// (`kind: "search"`) is no lookup.
pub(crate) fn is_discovery_call(called: &Value) -> bool {
    called.get("kind").and_then(Value::as_str) == Some("unknown") && called.get("name").and_then(Value::as_str).is_some_and(|name| DISCOVERY_CALLS.contains(&name))
}

/// Whether a script that calls no tool only looks at what tools there are:
/// it reads `ALL_TOOLS`, or calls one of [`DISCOVERY_CALLS`] as a function
/// of its own (never a method, `text.search(`).
fn only_discovers(code: &str) -> bool {
    code.contains("ALL_TOOLS") || DISCOVERY_CALLS.iter().any(|name| calls_function(code, name))
}

/// Whether `code` calls `name(` as a function of its own: nothing that
/// makes it part of a longer name or a method comes before it.
fn calls_function(code: &str, name: &str) -> bool {
    let called = format!("{name}(");
    let mut from = 0;
    while let Some(at) = code[from..].find(&called) {
        let at = from + at;
        if !code[..at].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$') {
            return true;
        }
        from = at + called.len();
    }
    false
}

/// One tool a Code Mode script was seen to call, in its words
/// ([`narrate`]): what a Code Mode call is said as once its steps are seen
/// ([`code_mode_observed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedStep {
    pub active: String,
    pub done: String,
    pub category: ActionCategory,
    /// The step is plumbing (a tool looked up, a claim renewed).
    pub internal: bool,
    /// The integration it used, for its icon ([`NarratedAction::integration`]).
    pub integration: Option<String>,
}

/// A Code Mode call's words from the steps its script was seen to take,
/// under its own tool's id (`tool_id`): one step that is not plumbing is
/// said as that step is (`Read Thread.tsx`); more are summed up by their
/// kinds (`Read 3 files and checked git status`, `Ran 4 workspace
/// actions`), as the kind most of them are. A script whose steps are all
/// plumbing is plumbing itself, said as its one step, or as a look at what
/// tools there are. None while no step was seen: its script says it
/// ([`codemode`]).
pub fn code_mode_observed(steps: &[ObservedStep], tool_id: &str) -> Option<NarratedAction> {
    use ActionCategory as C;
    if steps.is_empty() {
        return None;
    }
    let real: Vec<&ObservedStep> = steps.iter().filter(|step| !step.internal).collect();
    let (active, done, category, visibility) = match real.as_slice() {
        [] => {
            let first = &steps[0];
            let looked = steps.iter().all(|step| step.category == C::Search);
            if steps.len() > 1 && looked {
                ("Checking available tools".to_owned(), "Checked available tools".to_owned(), C::Search, ActionVisibility::Internal)
            } else {
                (first.active.clone(), first.done.clone(), first.category, ActionVisibility::Internal)
            }
        }
        [one] => (one.active.clone(), one.done.clone(), one.category, ActionVisibility::Normal),
        many => {
            // Its steps by kind, each kind where it first came.
            let mut groups: Vec<(ActionCategory, Vec<&ObservedStep>)> = Vec::new();
            for step in many {
                match groups.iter_mut().find(|(category, _)| *category == step.category) {
                    Some((_, list)) => list.push(step),
                    None => groups.push((step.category, vec![*step])),
                }
            }
            // The kind most of them are; of kinds as many, the first.
            let category = groups.iter().enumerate().max_by_key(|(at, (_, list))| (list.len(), std::cmp::Reverse(*at))).map_or(C::Other, |(_, (category, _))| *category);
            let phrase = |(category, list): &(ActionCategory, Vec<&ObservedStep>), done: bool| -> String {
                if let [one] = list.as_slice() {
                    return if done { one.done.clone() } else { one.active.clone() };
                }
                let (active, past, things) = match category {
                    C::Read => ("Reading", "Read", "files"),
                    C::Edit => ("Editing", "Edited", "files"),
                    C::Run => ("Running", "Ran", "commands"),
                    C::Search => ("Running", "Ran", "searches"),
                    C::Web => ("Fetching", "Fetched", "pages"),
                    _ => ("Running", "Ran", "workspace actions"),
                };
                format!("{} {} {things}", if done { past } else { active }, list.len())
            };
            let line = |done: bool| match groups.as_slice() {
                [one] => phrase(one, done),
                [first, second] => format!("{} and {}", phrase(first, done), lower_first(&phrase(second, done))),
                _ => format!("{} {} workspace actions", if done { "Ran" } else { "Running" }, many.len()),
            };
            (line(false), line(true), category, ActionVisibility::Normal)
        }
    };
    let active = Some(tidy(&active)).filter(|text| !text.is_empty()).unwrap_or_else(|| "Running code".to_owned());
    let done = Some(tidy(&done)).filter(|text| !text.is_empty()).unwrap_or_else(|| active.clone());
    // The integration it used, where every step that is not plumbing used
    // the same one (one step's own, or a script that ran one integration's
    // commands): the call's icon is that integration's. Mixed or none: none.
    let integration = match real.split_first() {
        Some((first, rest)) => first.integration.clone().filter(|id| rest.iter().all(|step| step.integration.as_ref() == Some(id))),
        None => None,
    };
    Some(NarratedAction { active, done, category, tool_id: tool_id.to_owned(), visibility, integration })
}

/// `text` with its first letter made small, unless it starts a word in
/// capitals (`GitHub`, `CI`): the second part of a sentence.
fn lower_first(text: &str) -> String {
    // A first word with a capital past its first letter is a name as it is
    // spelled (`URL`, `GitHub`, `OpenCode`): never lowered.
    let word = text.split_whitespace().next().unwrap_or_default();
    if word.chars().skip(1).any(char::is_uppercase) {
        return text.to_owned();
    }
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Tool servers and the harnesses' own tools.

fn mcp(server: &str, tool: &str, input: &Value, who: &dyn Senders) -> (Said, String) {
    match server {
        crate::tools::SERVER => {
            // Its server put on its name (`mcp_pill_tool_run` on the `pill`
            // server) comes off first, so a runner so named unwraps.
            let tool = pill_tool_name(tool, input, who).unwrap_or(tool);
            let run = crate::tools::runs(tool, input);
            let (tool, args) = (run.tool.as_ref(), run.arguments.as_ref());
            // Its server put on its name a second time (`pill_thread_create`
            // on the `pill` server): the tool it names.
            let tool = pill_tool_name(tool, args, who).unwrap_or(tool);
            (pill(tool, args, run.through_run().then_some(input), who), tool.to_owned())
        }
        "zeron" => {
            let call = json!({ "kind": "mcp", "server": server, "tool": tool, "input": input });
            let found = crate::engine::own_tool_action(&call).map(|(active, done, category, internal)| Said { active: active.to_owned(), done: done.to_owned(), category, internal, integration: None });
            (found.unwrap_or_else(|| said("Using a built-in tool", "Used a built-in tool", ActionCategory::Other)), tool.to_owned())
        }
        _ => {
            let call = json!({ "kind": "mcp", "server": server, "tool": tool, "input": input });
            // The node's own words for it, when it has any.
            let said = match who.tool_label(&call).map(|label| label.trim().to_owned()).filter(|label| !label.is_empty()) {
                Some(label) if !KNOWN_SERVERS.contains(&server) => {
                    let (active, done) = tensed(&label).unwrap_or_else(|| (label.clone(), label.clone()));
                    said(active, done, ActionCategory::Integration)
                }
                _ => third_party(server, tool, input),
            };
            // The integration the turn's server of that name serves, as the
            // hub said when it gave it (none for one added by hand).
            (said.via(who.integration_of_server(server)), format!("mcp:{server}:{tool}"))
        }
    }
}

/// The tool servers with words of their own here.
const KNOWN_SERVERS: &[&str] = &["betterstack", "dia", "perplexity", "flighty", "inbody", CUA_SERVER];

/// A call nothing typed: a harness's own tool (`ToolSearch`, `Skill`), a
/// subagent spawn, or a tool server's tool the harness named without its
/// server (Antigravity sends `board_read`, or `Running schedule`).
fn unknown(name: &str, input: &Value, who: &dyn Senders) -> (Said, String) {
    let name = name.trim();
    // A spawn keeps the name every harness gives it (`Agent: Scan the
    // repo`): what a client knows it by.
    if name == "Agent" || name.starts_with("Agent: ") {
        return (said(name, name, ActionCategory::Agent), "agent".to_owned());
    }
    // Antigravity titles a call `Running <tool>`, `Calling <tool>`, or an
    // eager MCP tool `Run mcp_<server>_<tool>` (or a Pill tool by a
    // prefixed name, `Run pill_thread_create`). `Run` before anything else
    // (`Run tests`, `Run board_read`) is a title, never a tool's name.
    let bare = pill_proto::tool_run::untitled(name);
    // A Code Mode script, by any harness's name for it: its id is its
    // tool's own name, so the node knows it for one by it. An `exec` is
    // one only with a script (Pill's own `exec` is a shell command).
    if pill_proto::transcript::is_code_mode_call(bare, Some(input)) {
        return (codemode(input, who), bare.to_owned());
    }
    if let Some(rest) = bare.strip_prefix("mcp__")
        && let Some((server, tool)) = rest.split_once("__")
    {
        return mcp(server, tool, input, who);
    }
    // Antigravity CLI's eager MCP tools, named `mcp_<server>_<tool>`: the
    // servers it is known to run with.
    if let Some(tool) = bare.strip_prefix("mcp_pill_cua_").filter(|tool| !tool.is_empty()) {
        return mcp(CUA_SERVER, tool, input, who);
    }
    if let Some(tool) = bare.strip_prefix("mcp_dia_").filter(|tool| !tool.is_empty()) {
        return mcp("dia", tool, input, who);
    }
    if let Some(tool) = bare.strip_prefix("mcp_perplexity_").filter(|tool| !tool.is_empty()) {
        return mcp("perplexity", tool, input, who);
    }
    if bare.starts_with("dia_") {
        return mcp("dia", bare, input, who);
    }
    if bare.starts_with("perplexity_") {
        return mcp("perplexity", bare, input, who);
    }
    // A tool server's lazy lookup, its server stripped: plumbing.
    if is_tool_lookup(bare) {
        return (said("Looking up tools", "Looked up tools", ActionCategory::Search).quiet(), bare.to_owned());
    }
    if let Some(found) = native(bare, input) {
        return (found, bare.to_owned());
    }
    // A computer-use tool, its server stripped.
    if is_cua_tool(bare, input) {
        return (third_party(CUA_SERVER, bare, input), format!("mcp:{CUA_SERVER}:{bare}"));
    }
    // Pill's tool with its server put on as a prefix (`pill_board_read`,
    // `mcp_pill_thread_create`, `pill.wiki_read`): the tool it names.
    if let Some(tool) = pill_tool_name(bare, input, who) {
        return mcp(crate::tools::SERVER, tool, input, who);
    }
    let run = crate::tools::runs(bare, input);
    let (tool, args) = (run.tool.as_ref(), run.arguments.as_ref());
    if bare == crate::tools::TOOL_RUN || run.through_run() || pill_template(tool, args).is_some() {
        return (pill(tool, args, run.through_run().then_some(input), who), tool.to_owned());
    }
    if let Some(label) = hub_label(tool, args, who) {
        return (pill_labeled(tool, label).via(pill_integration(tool, args)), tool.to_owned());
    }
    // A name that is words (a title, with a space or none:
    // `<word>:summarize`) is never an id for a client to match.
    let tool_id = if pill_proto::transcript::is_tool_id(bare) { bare.to_owned() } else { "unknown".to_owned() };
    // What the model said the call is for, then the name in words.
    if let Some(intent) = ["toolSummary", "toolAction", "description"].iter().find_map(|key| input.get(*key).and_then(Value::as_str)).and_then(readable_intent) {
        let (active, done) = tensed(&intent).unwrap_or_else(|| (intent.clone(), intent.clone()));
        return (said(active, done, ActionCategory::Other), tool_id);
    }
    if let Some((active, done)) = tensed(name) {
        return (said(active, done, ActionCategory::Other), tool_id);
    }
    let words = humanize(bare);
    if words.is_empty() {
        return (said("Using a tool", "Used a tool", ActionCategory::Other), tool_id);
    }
    (said(format!("Using {words}"), format!("Used {words}"), ActionCategory::Other), tool_id)
}

/// The ways a harness puts Pill's server on one of its tools' names:
/// Claude Code's `mcp__pill__`, Antigravity CLI's eager `mcp_pill_`, and
/// `pill.`, `pill:` or `pill_`. The hub's own list
/// ([`pill_proto::tool_run::NAME_PREFIXES`]), so hub and node agree on the
/// tool a prefixed name names.
const PILL_PREFIXES: &[&str] = pill_proto::tool_run::NAME_PREFIXES;

/// The Pill tool a name with Pill's server put on as a prefix names
/// (`pill_board_read`, `mcp_pill_thread_create`, `pill.wiki_read`, or the
/// prefix twice): a prefix of [`PILL_PREFIXES`] taken off at a time, at most
/// a few times, until what is left is a tool a hub serves or has words for.
/// None where the name as sent is a tool of its own (`pill_router_connect`
/// is one), names computer use's server (`mcp_pill_cua_click`, `pill_cua`),
/// or leaves no tool (`pill_made_up_tool`).
fn pill_tool_name<'a>(name: &'a str, input: &Value, who: &dyn Senders) -> Option<&'a str> {
    let cua = |name: &str| name == CUA_SERVER || name.strip_prefix(CUA_SERVER).is_some_and(|rest| rest.starts_with('_'));
    if pill_proto::tool_run::served(name) || cua(name) || name.strip_prefix("mcp_").is_some_and(cua) {
        return None;
    }
    let mut rest = name;
    for _ in 0..PILL_PREFIXES.len() {
        rest = PILL_PREFIXES.iter().find_map(|prefix| rest.strip_prefix(prefix)).map(str::trim_start).filter(|rest| !rest.is_empty())?;
        if pill_proto::tool_run::served(rest) || hub_label(rest, input, who).is_some() {
            return Some(rest);
        }
    }
    None
}

/// A tool server's lazy tool lookup (`search_tools`, `get_tool`, any
/// `*_search_tools`), on any server.
fn is_tool_lookup(tool: &str) -> bool {
    matches!(tool, "search_tools" | "get_tool" | "tool_search") || tool.ends_with("_search_tools")
}

/// A computer-use tool by a name only it has (`type_text`,
/// `browser_navigate`, `get_window_state`), or by a bare action word
/// (`click`, `scroll`, `zoom`, `drag`, `hotkey`) given what only computer
/// use is given: a window, a process, an element, a machine, a point. A
/// bare word any harness may use (`move`, `type`, `screenshot`, or `click`
/// on a selector) is not taken for one. A `scope` of `desktop` or `window`
/// (`hotkey {keys, scope: "desktop"}`) is computer use's own; any other
/// (`scope: "user"`) is not.
fn is_cua_tool(tool: &str, input: &Value) -> bool {
    if CuaActionKind::of_tool(tool) == CuaActionKind::Other {
        return false;
    }
    if tool.starts_with("browser_") || tool.contains('_') {
        return true;
    }
    const CUA_ARGS: &[&str] = &["pid", "window_id", "element_token", "target", "machine", "capture_id", "delivery_mode", "app", "app_name", "bundle_id", "x", "from_x"];
    let cua_scope = matches!(input.get("scope").and_then(Value::as_str), Some("desktop" | "window"));
    matches!(tool, "click" | "scroll" | "zoom" | "hotkey" | "drag") && (cua_scope || CUA_ARGS.iter().any(|key| input.get(*key).is_some_and(|value| !value.is_null())))
}

/// A loop that only sleeps until something holds (`while ! test -f x; do
/// sleep 5; done`, `until curl -sf .../health; do sleep 2; done`): every
/// part of its body sleeps. One that does work each time round (`while
/// true; do curl .../health; sleep 30; done` polls) is no wait.
fn only_waits(command: &str) -> bool {
    let command = command.trim();
    let Some(rest) = command.strip_prefix("while ").or_else(|| command.strip_prefix("until ")) else {
        return false;
    };
    let Some((at, len)) = ["; do ", ";do ", "\ndo ", "\ndo\n", "; do\n", ";do\n"].iter().filter_map(|word| rest.find(word).map(|at| (at, word.len()))).min() else {
        return false;
    };
    let body = &rest[at + len..];
    let body = body.trim_end().trim_end_matches(';').trim_end();
    let Some(body) = body.strip_suffix("done") else {
        return false;
    };
    let parts: Vec<&str> = body.split([';', '\n']).map(str::trim).filter(|part| !part.is_empty()).collect();
    parts.iter().any(|part| is_pure_sleep(part)) && parts.iter().all(|part| is_pure_sleep(part) || matches!(*part, ":" | "true"))
}

/// What the model said a call is for (Antigravity's `toolSummary` or
/// `toolAction`, a `description`), in both tenses, when it is plain words.
fn intent_of(input: &Value) -> Option<(String, String)> {
    let intent = ["toolSummary", "toolAction", "description"].iter().find_map(|key| input.get(*key).and_then(Value::as_str)).and_then(readable_intent)?;
    Some(tensed(&intent).unwrap_or_else(|| (intent.clone(), intent)))
}

/// The harnesses' own tools: Claude Code's and Antigravity's.
fn native(name: &str, input: &Value) -> Option<Said> {
    use ActionCategory as C;
    let text = |key: &str| input.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    Some(match name {
        "ToolSearch" | "tool_search" => said("Looking up tools", "Looked up tools", C::Search).quiet(),
        "Monitor" => {
            // A loop that only sleeps until something holds is a wait:
            // plumbing, whatever words the model gave it. One that does
            // something each time round (`curl .../health`) is work.
            let waits = text("command").is_some_and(only_waits);
            let found = match intent_of(input) {
                Some((active, done)) => said(active, done, C::Task),
                None if waits => said("Waiting", "Waited", C::Task),
                None => said("Monitoring progress", "Monitored progress", C::Task),
            };
            if waits { found.quiet() } else { found }
        }
        "schedule" => {
            // A one-shot wait (a duration, no cron) is plumbing.
            let has = |keys: &[&str]| keys.iter().any(|key| input.get(*key).is_some_and(|value| !value.is_null()));
            let waits = has(&["DurationSeconds", "durationSeconds", "duration_seconds"]) && !has(&["CronExpression", "cronExpression", "cron_expression", "cron"]);
            let found = match intent_of(input) {
                Some((active, done)) => said(active, done, C::Task),
                None if waits => said("Waiting", "Waited", C::Task),
                None => said("Scheduling a check-in", "Scheduled a check-in", C::Task),
            };
            if waits { found.quiet() } else { found }
        }
        "ScheduleWakeup" => said("Scheduling a wake-up", "Scheduled a wake-up", C::Task).quiet(),
        "CronCreate" => said("Scheduling a recurring job", "Scheduled a recurring job", C::Task),
        "CronDelete" => said("Removing a schedule", "Removed a schedule", C::Task),
        "CronList" => said("Checking schedules", "Checked schedules", C::Task),
        "TaskStop" | "KillShell" | "KillBash" => said("Stopping a background task", "Stopped a background task", C::Run),
        // Antigravity's one tool for its background tasks: mostly a look at
        // how they stand, a stop only when it says so.
        "manage_task" => match intent_of(input) {
            Some((active, done)) => said(active, done, C::Run),
            None => match ["Action", "action"].iter().find_map(|key| text(key)).map(str::to_ascii_lowercase).as_deref() {
                Some("kill" | "cancel" | "stop" | "terminate") => said("Stopping a background task", "Stopped a background task", C::Run),
                Some("send_input" | "input" | "write") => said("Sending input to a background task", "Sent input to a background task", C::Run),
                _ => said("Checking background tasks", "Checked background tasks", C::Run),
            },
        },
        "TaskOutput" | "BashOutput" => said("Checking background output", "Checked background output", C::Run),
        "SendMessage" | "send_message" => said("Messaging a subagent", "Messaged a subagent", C::Agent),
        "ListAgents" | "manage_subagents" => said("Checking subagents", "Checked subagents", C::Agent).quiet(),
        "invoke_subagent" => said("Starting a subagent", "Started a subagent", C::Agent),
        "define_subagent" => said("Defining a subagent", "Defined a subagent", C::Agent),
        "Skill" => {
            let skill = text("skill").or_else(|| text("name")).map(humanize).unwrap_or_default();
            if skill.is_empty() { said("Loading a skill", "Loaded a skill", C::Read).quiet() } else { said(format!("Loading the {skill} skill"), format!("Loaded the {skill} skill"), C::Read).quiet() }
        }
        "ask_question" | "AskUserQuestion" => said("Asking a question", "Asked a question", C::Message),
        "generate_image" => said("Generating an image", "Generated an image", C::Media),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => said("Updating plan", "Updated plan", C::Task),
        "TaskList" | "TaskGet" => said("Checking plan", "Checked plan", C::Task),
        "EnterPlanMode" | "ExitPlanMode" => said("Presenting a plan", "Presented a plan", C::Task),
        "NotebookEdit" => on_file("Editing", "Edited", text("notebook_path").unwrap_or_default()),
        "EnterWorktree" | "ExitWorktree" => said("Switching worktree", "Switched worktree", C::Run),
        _ => return None,
    })
}

/// Words for a third-party tool server's tool.
fn third_party(server: &str, tool: &str, input: &Value) -> Said {
    use ActionCategory as C;
    let text = |keys: &[&str]| keys.iter().find_map(|key| input.get(*key).and_then(Value::as_str)).map(str::trim).filter(|text| !text.is_empty());
    let name = server_name(server);
    // Every server's lazy tool lookup is plumbing.
    if is_tool_lookup(tool) {
        return said(format!("Looking up {name} tools"), format!("Looked up {name} tools"), C::Search).quiet();
    }
    match server {
        "betterstack" => match tool {
            "query" | "render_chart" => said("Querying Better Stack", "Queried Better Stack", C::Search),
            "incidents" | "incident" | "incident_timeline" | "incident_comments" => said("Checking Better Stack incidents", "Checked Better Stack incidents", C::Integration),
            "monitors" | "monitor" | "heartbeats" => said("Checking Better Stack monitors", "Checked Better Stack monitors", C::Integration),
            "errors" | "error" => said("Checking Better Stack errors", "Checked Better Stack errors", C::Integration),
            "sources" | "source_fields" => said("Checking Better Stack sources", "Checked Better Stack sources", C::Integration),
            _ if tool.ends_with("_help") || tool == "documentation" => said("Reading Better Stack docs", "Read Better Stack docs", C::Integration),
            _ => generic_tool(&name, tool),
        },
        "dia" => {
            let action = tool.strip_prefix("dia_").unwrap_or(tool);
            match action {
                "navigate" => match text(&["url"]).map(site).filter(|site| !site.is_empty()) {
                    Some(site) => said(format!("Opening {site}"), format!("Opened {site}"), C::Browser),
                    None => said("Opening a link", "Opened a link", C::Browser),
                },
                "screenshot" => said("Taking a screenshot", "Took a screenshot", C::Browser),
                "evaluate" | "tab_execute" | "cdp" => said("Running a script in the browser", "Ran a script in the browser", C::Browser),
                "page_state" => said("Reading the site", "Read the site", C::Browser),
                "window_create" => said("Opening a browser window", "Opened a browser window", C::Browser),
                "tab_create" | "tab_recreate" => said("Opening a browser tab", "Opened a browser tab", C::Browser),
                "window_close" | "tab_close" => said("Closing a browser tab", "Closed a browser tab", C::Browser),
                "upload" => said("Uploading a file", "Uploaded a file", C::Browser),
                _ => generic_tool(&name, action).with(C::Browser),
            }
        }
        "perplexity" => {
            let action = tool.strip_prefix("perplexity_").unwrap_or(tool);
            let query = text(&["query", "question", "prompt"]).map(arg).unwrap_or_default();
            match action {
                "research" if !query.is_empty() => said(format!("Researching {query}"), format!("Researched {query}"), C::Web),
                "research" => said("Researching the web", "Researched the web", C::Web),
                "search" => web_search(&query),
                _ => said("Asking Perplexity", "Asked Perplexity", C::Web),
            }
        }
        "flighty" => match tool {
            "add_flight" => said("Adding a flight", "Added a flight", C::Integration),
            _ if tool.starts_with("search_") => said("Searching flights", "Searched flights", C::Search),
            _ => said("Checking flights", "Checked flights", C::Integration),
        },
        "inbody" => said("Checking InBody scans", "Checked InBody scans", C::Integration),
        CUA_SERVER => {
            let kind = CuaActionKind::of_tool(tool);
            let done = crate::cua::actions::summary(tool, kind, input);
            let active = progressive_label(&done);
            said(active, done, if kind == CuaActionKind::Other { C::Other } else { C::Browser })
        }
        _ => generic_tool(&name, tool),
    }
}

fn generic_tool(name: &str, tool: &str) -> Said {
    let words = humanize(tool).to_lowercase();
    if words.is_empty() {
        return said(format!("Using {name}"), format!("Used {name}"), ActionCategory::Integration);
    }
    said(format!("Using {name}: {words}"), format!("Used {name}: {words}"), ActionCategory::Integration)
}

/// A tool server's name as people know it.
fn server_name(server: &str) -> String {
    if server.eq_ignore_ascii_case(CUA_SERVER) {
        return "computer use".to_owned();
    }
    if let Some(name) = brand(server) {
        return name.to_owned();
    }
    let words: Vec<String> = server.split(['_', '-', '.', ' ']).filter(|word| !word.is_empty()).map(capitalized).collect();
    if words.is_empty() { "a tool server".to_owned() } else { words.join(" ") }
}

/// A name in words: `search_code` and `searchCode` read `search code`, a
/// raw id is left out.
fn humanize(name: &str) -> String {
    let mut words = String::new();
    let mut last_lower = false;
    for c in name.chars() {
        if c == '_' || c == '-' || c.is_whitespace() {
            words.push(' ');
            last_lower = false;
        } else if c.is_ascii_uppercase() && last_lower {
            words.push(' ');
            words.push(c.to_ascii_lowercase());
            last_lower = false;
        } else {
            words.push(c);
            last_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        }
    }
    let words: Vec<&str> = words.split_whitespace().collect();
    let text = words.join(" ");
    if is_raw_id(name) { String::new() } else { text }
}

// ---------------------------------------------------------------------------
// Integrations' command lines (`integration_exec`, `cf`, `aws`, ...).

/// What an integration is called, by its id, where its id in capitals is
/// not its name ([`brand`]).
const BRANDS: &[(&str, &str)] = &[
    ("alpha-vantage", "Alpha Vantage"),
    ("amazon-sp", "Amazon Selling Partner"),
    ("appdrop", "AppDrop"),
    ("apple-calendar", "Apple Calendar"),
    ("apple-notes", "Apple Notes"),
    ("apple-reminders", "Apple Reminders"),
    ("argocd", "Argo CD"),
    ("aws", "AWS"),
    ("azure", "Azure"),
    ("better-stack", "Better Stack"),
    ("betterstack", "Better Stack"),
    ("cal-com", "Cal.com"),
    ("circleci", "CircleCI"),
    ("clickup", "ClickUp"),
    ("close-crm", "Close CRM"),
    ("cloudflare", "Cloudflare"),
    ("coingecko", "CoinGecko"),
    ("digitalocean", "DigitalOcean"),
    ("duckdb", "DuckDB"),
    ("elevenlabs", "ElevenLabs"),
    ("emails", "Email"),
    ("fal-ai", "fal.ai"),
    ("ffmpeg", "FFmpeg"),
    ("flighty", "Flighty"),
    ("flyctl", "Fly.io"),
    ("forgejo", "Forgejo"),
    ("frame-io", "Frame.io"),
    ("gcp", "Google Cloud"),
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("google-analytics", "Google Analytics"),
    ("google-workspace", "Google Workspace"),
    ("growthbook", "GrowthBook"),
    ("hetzner-cloud", "Hetzner Cloud"),
    ("hibob", "HiBob"),
    ("hubspot", "HubSpot"),
    ("huggingface", "Hugging Face"),
    ("imagemagick", "ImageMagick"),
    ("imessage", "iMessage"),
    ("inbody", "InBody"),
    ("incident-io", "incident.io"),
    ("kubectl", "Kubernetes"),
    ("launchdarkly", "LaunchDarkly"),
    ("linear", "Linear"),
    ("mlflow", "MLflow"),
    ("monday-com", "monday.com"),
    ("new-relic", "New Relic"),
    ("openai", "OpenAI"),
    ("openbao", "OpenBao"),
    ("opentofu", "OpenTofu"),
    ("pagerduty", "PagerDuty"),
    ("pandadoc", "PandaDoc"),
    ("paypal", "PayPal"),
    ("planetscale", "PlanetScale"),
    ("postgres", "Postgres"),
    ("postgresql", "Postgres"),
    ("posthog", "PostHog"),
    ("proxmox", "Proxmox VE"),
    ("remote-com", "Remote.com"),
    ("resend", "Resend"),
    ("sentry", "Sentry"),
    ("shiphero", "ShipHero"),
    ("stripe", "Stripe"),
    ("stripe-link", "Stripe Link"),
    ("supabase", "Supabase"),
    ("tailscale", "Tailscale"),
    ("vercel", "Vercel"),
    ("wacli", "WhatsApp"),
    ("whoop", "WHOOP"),
    ("wp-cli", "WordPress"),
    ("zoho-books", "Zoho Books"),
    ("zoho-cliq", "Zoho Cliq"),
    ("zoho-crm", "Zoho CRM"),
    ("zoho-desk", "Zoho Desk"),
    ("zoho-mail", "Zoho Mail"),
    ("zoho-projects", "Zoho Projects"),
    ("zoho-workdrive", "Zoho WorkDrive"),
];

/// A name of [`BRANDS`], however its id is spelled (`Better_Stack`).
fn brand(id: &str) -> Option<&'static str> {
    let id = id.to_ascii_lowercase().replace('_', "-");
    BRANDS.iter().find(|(known, _)| *known == id).map(|(_, name)| *name)
}

/// An integration's name as people know it, from its id as a call says it:
/// a built-in's (`cloudflare`, `dev.pill.cloudflare`) or a custom plugin's
/// (`com.example.desk` is `Desk`). None for what is no id.
fn integration_display_name(raw: &str) -> Option<String> {
    let id = integration_id(raw)?;
    if let Some(name) = brand(&id) {
        return Some(name.to_owned());
    }
    let last = id.rsplit('.').find(|part| !part.is_empty())?;
    let words: Vec<String> = last.split(['-', '_']).filter(|word| !word.is_empty()).map(capitalized).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// `integration_exec`: what the model said the call is for, on the call
/// itself or on the `tool_run` around it (`outer`), when that says more
/// than that an integration is used; else what its command line says.
fn integration_exec(args: &Value, outer: Option<&Value>) -> Said {
    let raw = args.get("integration").and_then(Value::as_str).unwrap_or_default();
    let id = integration_id(raw);
    let name = integration_display_name(raw);
    let named = id.as_deref().zip(name.as_deref());
    if let Some((active, done)) = [Some(args), outer].into_iter().flatten().find_map(|input| integration_intent(input, named)) {
        return said(active, done, ActionCategory::Integration);
    }
    let Some((id, name)) = named else {
        return said("Using an integration", "Used an integration", ActionCategory::Integration);
    };
    let argv: Vec<String> = args.get("args").and_then(Value::as_array).map(|words| words.iter().map(|word| word.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default();
    let own = match id {
        "github" => return github(&argv),
        "emails" => mail(&argv),
        "imessage" => imessage(&argv),
        "wacli" => whatsapp(&argv),
        _ => None,
    };
    own.map_or_else(|| cli(id, name, &argv), |(active, done)| said(active, done, ActionCategory::Integration))
}

/// What a run of `integration`'s program is said as once it ended with an
/// error of its own: that it ran, never that what it was run for was done
/// (`Purged the cache` beside `Exit 1`). Its call went well, so nothing else
/// on its line says it did not. `tool_id`: the call's own ([`NarratedAction`]):
/// one typed in a shell that names no integration (`himalaya`, `imsg`) is a
/// command that ran.
pub fn ended_badly(integration: Option<&str>, tool_id: Option<&str>) -> String {
    match integration.and_then(integration_display_name) {
        Some(name) => tidy(&format!("Ran a command on {name}")),
        None if tool_id == Some("exec") => "Ran command".to_owned(),
        None => "Used an integration".to_owned(),
    }
}

/// The tools that write to someone on a channel, each with what it is said
/// as where nothing went out: it waits for the member's yes, it ended with an
/// error of its own, or there was nothing to do. The record holds each back
/// the same way (`reduce/channel.rs`, `outward`).
const OUTWARD: &[(&str, &str, &str, &str)] = &[
    ("channel_send", "Drafted a message for approval", "Tried to send a message", "Did not send a message"),
    ("channel_react", "Drafted a reaction for approval", "Tried to react to a message", "Did not react to a message"),
    ("channel_edit", "Drafted a message edit for approval", "Tried to edit a message", "Did not edit a message"),
    ("channel_location_request", "Drafted a location request for approval", "Tried to request a location", "Did not request a location"),
];

/// Whether `tool_id` writes to someone on a channel: what it is said as waits
/// for its answer ([`unsent`]).
pub fn writes_out(tool_id: &str) -> bool {
    OUTWARD.iter().any(|(tool, ..)| *tool == tool_id)
}

/// Whether `said` is one of `tool_id`'s own words for nothing gone out
/// ([`unsent`]).
pub fn says_unsent(tool_id: &str, said: &str) -> bool {
    OUTWARD.iter().any(|(tool, waits, tried, not)| *tool == tool_id && [*waits, *tried, *not].contains(&said))
}

/// What a call of `tool_id` that returned well is said as when its answer
/// says nothing went out to anyone: never `Sent a message` beside `Waiting
/// for approval`. The hub answers `{"output": {"kind": …}}`: `raised` with the
/// ask that holds it, `skipped` with why. One that ended with an error may
/// have sent a part, so it is said tried. None for any other tool, one that
/// went out, and an answer that says neither.
pub fn unsent(tool_id: Option<&str>, output: Option<&str>) -> Option<&'static str> {
    let (_, waits, tried, not) = OUTWARD.iter().find(|(tool, ..)| Some(*tool) == tool_id)?;
    let output = output.filter(|output| output.len() <= crate::row_hint::ANSWER_BYTES)?;
    let read = |text: &str| serde_json::from_str::<Value>(text.trim()).ok();
    let whole = read(output)?;
    if whole.get("isError").and_then(Value::as_bool) == Some(true) {
        return Some(tried);
    }
    let answer = crate::row_hint::unboxed(output).map_or(Some(whole), |text| read(&text))?;
    let errs = |error: &Value| !matches!(error, Value::Null | Value::Bool(false)) && error.as_str() != Some("");
    if answer.get("error").is_some_and(errs) {
        return Some(tried);
    }
    let out = answer.get("output")?;
    match out.get("kind").and_then(Value::as_str)? {
        // One that is not open (a standing answer settled it as it was
        // raised) waits for nobody, and nothing went out on this call.
        "raised" if out.pointer("/ask/state").and_then(Value::as_str).is_none_or(|state| state == "open") => Some(waits),
        "raised" | "skipped" => Some(not),
        _ => None,
    }
}

/// The verbs that say only that something is used.
const USES: &[&str] = &["use", "using", "used", "run", "running", "ran", "call", "calling", "called", "execute", "executing", "executed", "invoke", "invoking", "invoked"];

/// The integrations' own programs, as a command names them.
const CLI_PROGRAMS: &[&str] = &["cf", "gh", "aws", "hcloud", "fj", "tea", "kubectl", "stripe", "gcloud", "az", "doctl", "flyctl", "vercel", "supabase", "linear", "resend", "tailscale"];

/// What a model said an `integration_exec` is for, in both tenses, on the
/// integration it names (its id and name): None when it is not words a
/// member reads, starts with no verb, or says nothing of what is done.
fn integration_intent(input: &Value, named: Option<(&str, &str)>) -> Option<(String, String)> {
    ["description", "toolAction", "toolSummary"].iter().find_map(|key| {
        let intent = readable_intent(input.get(*key)?.as_str()?)?;
        if says_little(&intent, named) {
            return None;
        }
        let (active, done) = tensed(&intent)?;
        let Some((id, name)) = named else {
            return Some((active, done));
        };
        // One cut short is said as it is.
        if says_phrase(&active, name) || says_phrase(&active, id) || active.ends_with('\u{2026}') || active.ends_with("...") {
            return Some((active, done));
        }
        // `Checking alert history on` leads to the name; `Signing in` is
        // whole, and `who is logged in` keeps its `in`.
        let on = |label: &str| {
            let (label, joined) = match label.rsplit_once(' ') {
                Some((before, particle)) if before.contains(' ') && is_particle(before, particle) => (label, if particle == "on" { "in" } else { "on" }),
                Some((before, "on" | "in" | "for" | "at" | "from" | "to")) if before.contains(' ') => (before, "on"),
                Some((_, "on" | "in" | "for" | "at" | "from" | "to")) => return None,
                _ => (label, "on"),
            };
            Some(format!("{label} {joined} {name}")).filter(|label| label.chars().count() <= MAX_LABEL_CHARS)
        };
        Some(on(&active).zip(on(&done)).unwrap_or((active, done)))
    })
}

/// Whether a phrase's last word belongs to its verb (`who is logged in`,
/// `what is turned on`, `Turning alerts on`) rather than leading to a name.
fn is_particle(before: &str, particle: &str) -> bool {
    let before = before.to_lowercase();
    let mut words = before.split_whitespace();
    let (first, last) = (words.next().unwrap_or_default(), words.next_back().unwrap_or_default());
    // Never `log`, `logs` or `logging`: they are things (`Checking logs on`).
    let signs = matches!(last, "logged" | "signed");
    // These may have what they switch before the particle.
    let switches = |word: &str| ["turn", "switch", "power"].iter().any(|verb| word.strip_prefix(verb).is_some_and(|end| matches!(end, "" | "s" | "es" | "ed" | "ing")));
    match particle {
        // `signing` is a thing before `on` (`Checking commit signing on`).
        "in" => signs || matches!(last, "signing" | "opt" | "opted" | "opting" | "checked" | "built"),
        "on" => signs || switches(last) || switches(first),
        _ => false,
    }
}

/// Text in small letters, its words alone, one space around each.
fn spaced(text: &str) -> String {
    let words: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Whether a text says a phrase as whole words (`Checking AWS costs` says
/// `aws`, `Reviewing draws` does not).
fn says_phrase(text: &str, phrase: &str) -> bool {
    let phrase = spaced(phrase);
    !phrase.trim().is_empty() && spaced(text).contains(&phrase)
}

/// How the keys and tokens of well-known services start.
const TOKEN_PREFIXES: &[&str] = &["sk-", "pk-", "rk-", "xoxa-", "xoxb-", "xoxp-", "xoxr-", "xoxs-", "xapp-", "glpat-", "gldt-", "glrt-"];

/// Whether a word is a key or a token by its start (`sk-live-abc123`), and
/// not a name that starts the same way (`sk-learn`).
pub(crate) fn is_token(word: &str) -> bool {
    word.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(|word| {
        let word = word.trim_start_matches('-').to_ascii_lowercase();
        TOKEN_PREFIXES.iter().find_map(|prefix| word.strip_prefix(prefix)).is_some_and(|rest| {
            rest.len() >= 16 || rest.contains(|c: char| c.is_ascii_digit()) || rest.split('-').any(|part| matches!(part, "live" | "test" | "proj" | "ant"))
        })
    })
}

/// Whether a word of an intent is a value, not a word a member reads: a
/// file's path, a hash, a UUID, a token.
pub(crate) fn is_value(word: &str) -> bool {
    if is_token(word) {
        return true;
    }
    let word = word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '~' | '.'));
    let path = word.starts_with(['/', '~']) || word.starts_with("./") || word.starts_with("../") || word.contains('\\');
    // `read/write` and `CI/CD` are words; `src/main.rs` and `a/b/c` are paths.
    if path || word.matches('/').count() > 1 || (word.contains('/') && word.trim_end_matches('.').contains('.')) {
        return true;
    }
    let pieces: Vec<&str> = word.split(|c: char| !c.is_ascii_alphanumeric()).filter(|piece| !piece.is_empty()).collect();
    let hex = |piece: &str| piece.chars().all(|c| c.is_ascii_hexdigit());
    if pieces.iter().map(|piece| piece.len()).eq([8, 4, 4, 4, 12]) && pieces.iter().all(|piece| hex(piece)) {
        return true;
    }
    pieces.iter().any(|piece| {
        let has = |test: fn(&char) -> bool| piece.chars().any(|c| test(&c));
        let digits = has(char::is_ascii_digit);
        // A digit with a letter after it: `AbC123xYz`, never `PostgreSQL16`.
        let mixed = has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase) && piece.trim_end_matches(|c: char| c.is_ascii_digit()).contains(|c: char| c.is_ascii_digit());
        // Letters and digits by turns: `abc123def456`, never `PostgreSQL16`.
        let turns = piece.as_bytes().windows(2).filter(|two| two[0].is_ascii_digit() != two[1].is_ascii_digit()).count();
        digits && piece.len() >= 8 && (hex(piece) || mixed || piece.len() >= 20 || (piece.len() >= 12 && turns >= 3))
    })
}

/// An intent that names no work: it speaks of the tool rather than what it
/// is for, only says the integration is used, is its command line, or
/// holds a value ([`is_value`]) or somebody's address.
fn says_little(intent: &str, named: Option<(&str, &str)>) -> bool {
    if intent.contains('@')
        || intent.split_whitespace().any(is_value)
        || ["integration exec", "tool run", "integration", "integrations", "a tool", "cli"].iter().any(|phrase| says_phrase(intent, phrase))
    {
        return true;
    }
    let words = spaced(intent);
    let (verb, rest) = words.trim().split_once(' ').unwrap_or((words.trim(), ""));
    if !USES.contains(&verb) {
        return false;
    }
    // Nothing left but the integration's names, its program and `a tool`.
    let own: Vec<String> = named.map(|(id, name)| format!("{}{}", spaced(id), spaced(name)).split_whitespace().map(str::to_owned).collect()).unwrap_or_default();
    let says_nothing = |word: &str| matches!(word, "the" | "a" | "an" | "its" | "tool" | "tools" | "command" | "commands") || CLI_PROGRAMS.contains(&word) || own.iter().any(|name| name == word);
    if rest.split_whitespace().all(says_nothing) {
        return true;
    }
    let program = rest.split(' ').next().unwrap_or_default();
    !matches!(verb, "use" | "using" | "used") && (CLI_PROGRAMS.contains(&program) || named.is_some_and(|(id, _)| says_phrase(rest, id) && spaced(rest).starts_with(&spaced(id))))
}

/// An integration's command line in words: what its subcommand does and to
/// what kind of thing (`dns records list` is `Listing DNS records on
/// Cloudflare`), else that it is used. Never a flag, a value or the name
/// of anything it is given ([`subcommand`]).
fn cli(id: &str, name: &str, argv: &[String]) -> Said {
    let (active, done) = subcommand(id, argv).map(|found| found.phrase(id, name)).unwrap_or_else(|| (format!("Using {name}"), format!("Used {name}")));
    said(active, done, ActionCategory::Integration)
}

/// What a command line asks for: its verb, and the kinds of thing it is
/// done to, as typed.
#[derive(Debug, Default, PartialEq, Eq)]
struct Subcommand {
    verb: Option<String>,
    nouns: Vec<String>,
}

/// Flags before a subcommand that take the word after them.
#[rustfmt::skip]
const VALUE_FLAGS: &[&str] = &[
    "-n", "--namespace", "-p", "--profile", "--project", "-R", "--repo", "--region", "--zone", "--zone-id", "--account", "--account-id", "--org", "--team", "--context", "-c", "--config", "-o",
    "--output", "--format", "-f", "--file", "--env", "--scope", "--cluster", "--app", "-a", "--host", "-H", "--url", "--endpoint", "--token", "-C", "--cwd", "--dir", "--database", "--db",
];

/// First words that say it all: what follows is what they are given.
const WHOLE: &[&str] = &["deploy", "status", "whoami", "login", "logout", "logs", "version", "help", "ping", "doctor", "health"];

/// First words that act on the one kind of thing named after them.
const LEADING: &[&str] = &[
    "get", "list", "ls", "describe", "inspect", "show", "view", "read", "create", "add", "new", "update", "edit", "set", "patch", "delete", "del", "rm", "remove", "destroy", "purge", "revoke",
    "cancel", "close", "archive", "apply", "scale", "restart", "start", "stop", "tail", "watch", "search", "find", "query", "send", "upload", "download", "fetch", "export", "push", "pull", "sync",
    "verify", "test", "validate",
];

/// Verbs that name a kind of thing too: one of [`PLAIN`] after them makes
/// them one (`runs`, `release list`, `logs list`).
const NOUN_VERBS: &[&str] =
    &["run", "release", "post", "query", "export", "check", "filter", "change", "test", "deploy", "comment", "status", "logs", "import", "build", "request", "tag", "label", "transfer"];

/// The verbs that are never the name of a kind of thing.
const PLAIN: &[&str] = &["list", "ls", "get", "show", "view", "describe", "retrieve", "create", "add", "update", "edit", "delete", "remove", "rm"];

/// The most kinds of thing a label names.
const MOST_NOUNS: usize = 3;

/// First words that are a verb whatever follows them, never the name of a
/// kind of thing (`scale show` is a look at the scale, `delete show` is a
/// delete).
#[rustfmt::skip]
const SURE: &[&str] = &[
    "whoami", "login", "logout", "help", "ping", "doctor", "get", "ls", "describe", "inspect", "show", "read", "create", "add", "new", "update", "edit", "set", "delete", "del", "rm", "remove",
    "destroy", "purge", "revoke", "cancel", "close", "send", "apply", "start", "stop", "restart",
];

/// First words that look at the kind of thing named after them, so that
/// `list status` is a list.
const LOOKS: &[&str] = &["list", "view", "tail", "watch", "test"];

/// First words that look for what follows them, which is never said: it may
/// be somebody's own words (`search budget plan`, `lookup budget list`).
const SEARCHES: &[&str] = &["search", "find", "query", "lookup", "grep"];

/// Kinds of thing that are also what a command does (`vercel link`, `helm
/// package`): one with no verb is no look at any.
#[rustfmt::skip]
const ACTION_NOUNS: &[&str] = &[
    "alias", "backup", "block", "branch", "charge", "checkout", "commit", "deploy", "draft", "email", "hold", "index", "link", "load", "lock", "mail", "message", "monitor", "order", "package",
    "proxy", "record", "redirect", "replay", "report", "review", "route", "run", "schedule", "snapshot", "stream", "text", "trace", "track",
];

/// Flags that take no word after them. Any other may, so the word after
/// one is its value.
const SWITCHES: &[&str] = &["-q", "--quiet", "-v", "--verbose", "--debug", "-y", "--yes", "--force", "--json", "--live", "--all", "--dry-run", "--help", "--async"];

/// What a program does for a living, and what such a program is: one of each
/// is a target's name (`send-worker`, `sync-api`), where `send-message` and
/// `restart-worker` are something done.
const JOB_VERBS: &[&str] = &[
    "send", "post", "reply", "notify", "forward", "publish", "sync", "import", "export", "fetch", "upload", "download", "convert", "extract", "generate", "parse", "render", "scan", "search", "query",
];
const PROGRAMS: &[&str] = &["worker", "api", "app", "service", "server", "job", "queue", "gateway", "backend", "proxy", "runner", "agent", "consumer", "cron", "webapp"];

/// Whether a word that starts as a verb does is a target's name, `bulk-` or
/// `batch-` before it left out (`batch-import-worker`). Anything that starts
/// `resend-` is: it is named for the service. After a prefix only a program
/// is (`batch-resend-worker`, never `bulk-resend-invites`).
fn is_target_name(word: &str) -> bool {
    let one = one_of_many(word);
    let Some((verb, noun)) = one.unwrap_or(word).split_once(['-', '_']) else {
        return false;
    };
    let program = noun.rsplit(['-', '_']).next().is_some_and(|last| PROGRAMS.contains(&last));
    if verb == "resend" { program || one.is_none() } else { program && JOB_VERBS.contains(&verb) }
}

/// A word without the `bulk-` or `batch-` before it, or None when it has
/// neither.
fn one_of_many(word: &str) -> Option<&str> {
    word.strip_prefix("bulk-").or_else(|| word.strip_prefix("batch-"))
}

/// Flags that name a target past a subcommand's end, beside [`VALUE_FLAGS`].
const TARGET_FLAGS: &[&str] = &["--service", "-s", "--name", "--container", "--image", "--tag", "--deployment"];

/// Whether the word at `at`, past a subcommand's end, is the name its flag
/// is given (`--app resend-api`) and so no verb. Only a flag known to take a
/// word is given one: any other may be a switch, and the word after it the
/// verb (`--wait publish-app`), as a whole verb after any flag may be
/// (`--app delete`). A short flag may be a switch too (`-a` is all, `-f` is
/// force), so it is given one only where the verb was read already (`acts`:
/// `logs -a send-worker`, never `apps -f publish-app`).
fn is_flags_name(rest: &[String], at: usize, acts: bool) -> bool {
    let word = rest[at].as_str();
    let Some(flag) = at.checked_sub(1).map(|before| rest[before].as_str()).filter(|flag| flag.starts_with('-')) else {
        return false;
    };
    if !acts && !flag.starts_with("--") {
        return false;
    }
    let takes = VALUE_FLAGS.contains(&flag);
    !word.starts_with('-') && !word.contains(':') && (((takes || TARGET_FLAGS.contains(&flag)) && is_target_name(word)) || (takes && flag.starts_with("--") && word.contains(['-', '_'])))
}

/// Whether a flag takes no word after it: it is known to, or has its value.
fn is_switch(flag: &str) -> bool {
    flag == "--" || flag.contains('=') || flag.starts_with("--no-") || SWITCHES.contains(&flag)
}

/// Whether words past a subcommand's end hold one that is no flag and no
/// flag's value: it may be the verb (`builds --project acme submit`).
fn has_bare_word(rest: &[String]) -> bool {
    let mut words = rest.iter().peekable();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            return true;
        }
        if !is_switch(word) {
            words.next_if(|value| !value.starts_with('-'));
        }
    }
    false
}

/// Whether a command line's verb only looks.
fn only_reads(verb: &str) -> bool {
    cli_verb(verb).is_some_and(|(active, _)| matches!(active.as_str(), "Listing" | "Checking" | "Reading" | "Searching"))
}

/// Whether `word`, after a command line's first word, is its verb, and so
/// the first (`deploy releases list`, `sync status`) a kind of thing.
fn makes_a_noun(first: &str, word: &str) -> bool {
    match word {
        "logs" => matches!(first, "deploy" | "scale" | "sync"),
        "status" | "view" | "check" | "info" => !LOOKS.contains(&first) && !SEARCHES.contains(&first),
        "inspect" => true,
        _ => PLAIN.contains(&word),
    }
}

/// The verb a word past a subcommand's end may be: whole (`delete`), first
/// in a name (`delete-user`, `bulk-delete`, `DeleteInstance`), or a flag
/// that changes something (`--unset`).
fn later_verb(word: &str) -> Option<String> {
    if let Some(flag) = word.strip_prefix("--") {
        let flag = flag.split('=').next().unwrap_or_default();
        return (matches!(flag, "set" | "unset") || (PLAIN.contains(&flag) && !only_reads(flag))).then(|| flag.to_owned());
    }
    word.split(':').find_map(|part| {
        if !part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
            return None;
        }
        let part = one_of_many(part).unwrap_or(part);
        let mut verb = String::new();
        let mut last_lower = false;
        for c in part.chars().take_while(char::is_ascii_alphabetic) {
            if c.is_ascii_uppercase() && last_lower {
                break;
            }
            last_lower = c.is_ascii_lowercase();
            verb.push(c.to_ascii_lowercase());
        }
        cli_verb(&verb).map(|_| verb)
    })
}

/// Kinds of thing that start as a verb does, each as one: many of them
/// (`pull-requests`), or of what they have (`pull-request-comments`), are
/// things, where many of any other may be what is done (`run-tests`,
/// `import-contacts`).
#[rustfmt::skip]
const VERB_THINGS: &[&str] = &[
    "build-artifact", "build-config", "build-environment", "build-job", "build-log", "build-result", "build-run", "build-step", "build-target", "build-trigger", "build-variable", "change-event",
    "change-request", "comment-thread", "deploy-config", "deploy-environment", "deploy-event", "deploy-hook", "deploy-key", "deploy-log", "deploy-request", "deploy-target", "deploy-token",
    "export-job", "export-task", "import-error", "import-job", "import-task", "invite-code", "invite-link", "label-group", "label-value", "pull-request",
    "release-asset", "release-branch", "release-channel", "release-note", "release-tag", "request-log", "run-artifact", "run-log", "run-result", "tag-key", "tag-value", "test-environment",
    "test-plan", "test-result", "test-run", "transfer-config", "transfer-job", "transfer-request", "trigger-rule",
];

/// Whether a kind of thing put together of two may be something done to one
/// instead (`import-app`, `refund-order`), or to many (`refund-orders`).
/// Many of a known thing ([`VERB_THINGS`]) or that are only filtered, what is
/// only ever looked at (`deploy-history`) and one whose verb only looks
/// (`check-run`) are no change.
fn may_act(kind: &str) -> bool {
    if !kind.contains(['-', '_']) || later_verb(kind).is_none_or(|verb| only_reads(&verb)) {
        return false;
    }
    let name = kind.replace('_', "-");
    let of_a_thing = |thing: &&str| name.strip_prefix(*thing).is_some_and(|end| matches!(end, "s" | "es") || end.starts_with('-'));
    let known = name.ends_with('s') && (name.starts_with("filter-") || VERB_THINGS.iter().any(of_a_thing));
    // Logs, metrics and events may be sent somewhere too (`export-logs`).
    let looked_at = is_checked(kind) && !["logs", "metrics", "events"].iter().any(|many| name.ends_with(many));
    !known && !looked_at
}

/// A command line's subcommand. Words of its own (a target's name, an id,
/// a path, a search) are never taken: past the first word only a known
/// verb or a known kind of thing is, and nothing after the verb. A word
/// that is neither ends it, unless the verb comes right after it.
///
/// None where it cannot tell what is done: a verb past where the reading
/// ended (`iam --profile prod delete-user`) is never said as a look.
fn subcommand(id: &str, argv: &[String]) -> Option<Subcommand> {
    let (words, rest) = subcommand_words(id, argv);
    let is_verb = |at: usize| words.get(at).is_some_and(|word| cli_verb(word).is_some());
    let names_a_thing = |at: usize| NOUN_VERBS.contains(&words[at].as_str()) && words.get(at + 1).is_some_and(|next| PLAIN.contains(&next.as_str()));
    // An AWS operation is always its service's second word, whatever it names.
    // Elsewhere one after a kind of thing may be a target's name.
    let operation = |at: usize| {
        let any = id == "aws" && at == 1;
        words.get(at).filter(|word| any || at == 0 || !is_target_name(word)).and_then(|word| verb_noun(word, any))
    };
    let only = |verb: &str, nouns: Vec<String>| Some(Subcommand { verb: Some(verb.to_owned()), nouns });

    let first = words.first()?.as_str();
    if first == "api" {
        return only(first, Vec::new());
    }
    // AWS's first word is a service (`logs`, `deploy`), whatever it reads
    // as, and so is Google Cloud's `deploy`.
    let is_service = match id {
        "aws" => !SURE.contains(&first) && (words.len() > 1 || !rest.is_empty()),
        "gcp" => first == "deploy",
        _ => false,
    };
    let mut acts = (is_verb(0) || WHOLE.contains(&first)) && !is_service && !names_a_thing(0);
    if acts && matches!(first, "run" | "exec" | "execute") {
        // What is run is somebody's own, but `run cancel` is on a run, and
        // Google Cloud's `run` is a service.
        let on_a_run = first == "run" && (id == "gcp" || words.get(1).is_some_and(|next| matches!(next.as_str(), "cancel" | "rerun" | "watch" | "download")));
        if !on_a_run {
            return only(first, Vec::new());
        }
        acts = false;
    }
    if acts && !SURE.contains(&first) {
        let after = &words[1..];
        let searches = SEARCHES.contains(&first);
        let mut noun = if NOUN_VERBS.contains(&first) && !WHOLE.contains(&first) && !LEADING.contains(&first) {
            after.iter().any(|word| cli_verb(word).is_some())
        } else {
            after.iter().any(|word| makes_a_noun(first, word))
        };
        // `search index delete`, or a search for `delete`: no telling.
        if noun && searches && after.iter().any(|word| PLAIN.contains(&word.as_str()) && !only_reads(word)) {
            return None;
        }
        // Only a verb right after a search is one (`search list`): a later
        // one is looked for too (`search budget list`).
        noun &= !searches || after.first().is_some_and(|word| makes_a_noun(first, word));
        acts = !noun;
        // A look may be given a word that looks (`logs --level info`).
        let looks = only_reads(first) || matches!(first, "version" | "health");
        // What an action is given may read as a verb and be none: a value
        // it sets (`install web --set a=b`), a tagged name (`push web:test`).
        // A tagged name right after a look is given to it (`logs web:test`).
        let tagged = |word: &str| word.contains(':') && !word.starts_with('-');
        let given = |at: usize, word: &str| (!looks && (word == "--set" || word.starts_with("--set="))) || ((!looks || at == 0) && tagged(word));
        if acts && rest.iter().enumerate().filter(|(at, word)| !given(*at, word) && !is_flags_name(rest, *at, true)).filter_map(|(_, word)| later_verb(word)).any(|verb| !looks || !only_reads(&verb)) {
            return None;
        }
    }
    if acts {
        if WHOLE.contains(&first) || SEARCHES.contains(&first) || matches!(first, "invoke" | "trigger") {
            return only(first, Vec::new());
        }
        if LEADING.contains(&first) {
            return only(first, words.get(1).filter(|word| is_plain_kind(word)).cloned().into_iter().collect());
        }
        return only(first, words[1..].iter().take_while(|word| is_plain_kind(word)).take(MOST_NOUNS - 1).cloned().collect());
    }
    if !is_service && let Some((verb, noun)) = operation(0) {
        return only(&verb, noun);
    }
    let mut nouns = vec![first.to_owned()];
    // What is changed is said only when all that leads to it is: `network
    // nsg delete` deletes no network.
    let on = |verb: &str, nouns: Vec<String>, whole: bool| only(verb, if whole || only_reads(verb) { nouns } else { Vec::new() });
    // The first word is a subcommand's when it is known, or what follows is.
    let mut known = is_kind(first) || is_verb(0);
    let (mut whole, mut end) = (true, words.len());
    for at in 1..words.len() {
        if is_verb(at) && !names_a_thing(at) {
            return on(&words[at], nouns, whole);
        }
        if let Some((verb, noun)) = operation(at) {
            if !whole && !only_reads(&verb) {
                nouns.clear();
            }
            nouns.extend(noun);
            return only(&verb, nouns);
        }
        if is_kind(&words[at]) {
            known = true;
            if nouns.len() < MOST_NOUNS {
                nouns.push(words[at].clone());
            } else {
                whole = false;
            }
            continue;
        }
        if is_verb(at + 1) {
            return on(&words[at + 1], nouns, false);
        }
        end = at;
        break;
    }
    // No verb was read. An AWS service alone does nothing, and one further
    // on may do anything.
    let unread = rest.iter().enumerate().filter(|(at, _)| !is_flags_name(rest, *at, false)).map(|(_, word)| word);
    if id == "aws" || words[end..].iter().chain(unread).any(|word| later_verb(word).is_some()) {
        return None;
    }
    // A kind of thing may be the verb nobody read (`projects import-app`).
    if words[..end].iter().any(|word| may_act(word)) {
        return None;
    }
    // With no verb after it, a thing put together of common words
    // (`payment-service`) may be a target's name.
    let sure = nouns.iter().skip(1).take_while(|noun| is_plain_kind(noun)).count();
    nouns.truncate(1 + sure);
    // Cut short at a word nobody knows, or with one past its flags, it may
    // do anything: only a look at what is only ever looked at is said.
    let looked_at = nouns.last().is_some_and(|noun| is_checked(noun));
    if !looked_at && nouns.iter().any(|noun| ACTION_NOUNS.contains(&noun.as_str())) {
        return None;
    }
    (known && (looked_at || (end == words.len() && !has_bare_word(rest)))).then_some(Subcommand { verb: None, nouns })
}

/// The words a command line's subcommand is read from: past its leading
/// flags (and what they take), the program's own name and Google Cloud's
/// `alpha` or `beta`, up to the first flag or word that is no subcommand's;
/// and the rest, from there on.
fn subcommand_words<'a>(id: &str, argv: &'a [String]) -> (Vec<String>, &'a [String]) {
    let own = id.rsplit('.').next().unwrap_or(id);
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    // Whether the word before may take this one (`--sort name zones list`),
    // and whether the program's own name may still come.
    let (mut after_flag, mut named) = (false, false);
    while let Some(word) = argv.get(at) {
        if word.starts_with('-') {
            if !out.is_empty() {
                break;
            }
            let takes = VALUE_FLAGS.contains(&word.as_str());
            after_flag = !takes && !word.contains('=');
            at += if takes { 2 } else { 1 };
            continue;
        }
        let parts = subcommand_parts(word);
        if out.is_empty() {
            let known = !parts.is_empty() && parts.iter().all(|part| cli_verb(part).is_some() || is_kind(part));
            if std::mem::take(&mut after_flag) && !known {
                at += 1;
                continue;
            }
            if !named && (word == own || CLI_PROGRAMS.contains(&word.as_str())) {
                named = true;
                at += 1;
                continue;
            }
            // `beta deploy rollouts` does what `deploy rollouts` does.
            if id == "gcp" && matches!(word.as_str(), "alpha" | "beta") {
                at += 1;
                continue;
            }
        }
        // Only the first word is two (`apps:info`): a later one is a tagged
        // name (`tag web:test`).
        if parts.is_empty() || (parts.len() > 1 && !out.is_empty()) {
            break;
        }
        out.extend(parts);
        at += 1;
    }
    (out, argv.get(at..).unwrap_or_default())
}

/// A word as the subcommand it may be (`apps:info` is two), or none when
/// it can only be a value: a path, an address, an id, a hash, JSON.
fn subcommand_parts(word: &str) -> Vec<String> {
    let fits = |part: &str| {
        (1..=32).contains(&part.len())
            && part.starts_with(|c: char| c.is_ascii_lowercase())
            && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
            && !is_raw_id(part)
            && part.split(['-', '_']).all(|piece| !piece.contains(|c: char| c.is_ascii_digit()) || SERVICES.contains(&piece))
    };
    let parts: Vec<&str> = word.split(':').collect();
    if parts.len() <= 2 && parts.iter().all(|part| fits(part)) { parts.into_iter().map(str::to_owned).collect() } else { Vec::new() }
}

/// The words with a digit that name a service or a version of one, never
/// an id.
const SERVICES: &[&str] =
    &["r2", "d1", "s3", "s3api", "s3control", "ec2", "k8s", "v1", "v2", "v3", "ipv4", "ipv6", "http2", "http3", "oauth2", "route53", "elbv2", "wafv2", "sesv2", "apigatewayv2", "p12", "x509", "db2"];

/// `describe-db-instances` as its verb and what it is done to; `bulk-` or
/// `batch-` before a verb is left out. Only a known kind of thing, unless
/// `any` (the word is a subcommand for certain), and then alone may it
/// start `resend-` ([`is_target_name`]).
fn verb_noun(word: &str, any: bool) -> Option<(String, Vec<String>)> {
    if !any && (is_kind(word) || word.starts_with("resend-") || word.starts_with("resend_")) {
        return None;
    }
    let one = one_of_many(word);
    let word = one.unwrap_or(word);
    let (verb, noun) = word.split_once(['-', '_']).unwrap_or((word, ""));
    cli_verb(verb)?;
    if noun.is_empty() {
        return one.map(|_| (verb.to_owned(), Vec::new()));
    }
    (any || is_kind(noun)).then(|| (verb.to_owned(), vec![noun.to_owned()]))
}

/// A command line's verb in both tenses, or None when it is no verb.
fn cli_verb(word: &str) -> Option<(String, String)> {
    let (active, done) = match word {
        "list" | "ls" => ("Listing", "Listed"),
        "get" | "show" | "view" | "describe" | "inspect" | "info" | "status" | "check" | "retrieve" | "stat" | "head" | "whoami" | "top" => ("Checking", "Checked"),
        "read" | "cat" | "logs" | "tail" => ("Reading", "Read"),
        "search" | "find" | "query" | "lookup" | "grep" => ("Searching", "Searched"),
        "create" | "add" | "new" | "init" | "make" | "register" => ("Creating", "Created"),
        "open" => ("Opening", "Opened"),
        "update" | "edit" | "set" | "patch" | "modify" | "change" | "put" | "upsert" | "rename" | "apply" => ("Updating", "Updated"),
        "delete" | "del" | "rm" | "remove" | "destroy" | "drop" | "unset" => ("Deleting", "Deleted"),
        "purge" | "flush" | "clear" => ("Purging", "Purged"),
        "run" | "exec" | "execute" => ("Running", "Ran"),
        "cp" => ("Copying", "Copied"),
        "mv" => ("Moving", "Moved"),
        "diff" => ("Comparing", "Compared"),
        "comment" => ("Commenting on", "Commented on"),
        "rollback" => ("Rolling back", "Rolled back"),
        "poweron" => ("Powering on", "Powered on"),
        "poweroff" => ("Powering off", "Powered off"),
        "shutdown" => ("Shutting down", "Shut down"),
        "login" => ("Signing in to", "Signed in to"),
        "logout" => ("Signing out of", "Signed out of"),
        _ if CLI_VERBS.contains(&word) => return Some((capitalized(&progressive(word)), capitalized(&past(word)))),
        _ => return None,
    };
    Some((active.to_owned(), done.to_owned()))
}

/// The verbs of command lines said as themselves ([`progressive`],
/// [`past`]).
#[rustfmt::skip]
const CLI_VERBS: &[&str] = &[
    "revoke", "cancel", "close", "archive", "deploy", "publish", "release", "push", "upload", "download", "pull", "fetch", "export", "sync", "copy", "send", "post", "reply", "notify", "trigger",
    "invoke", "start", "stop", "restart", "enable", "disable", "pause", "resume", "scale", "watch", "verify", "validate", "test", "filter", "approve", "assign", "associate", "attach", "authorize",
    "clone", "complete", "confirm", "detach", "disassociate", "drain", "forward", "generate", "grant", "import", "install", "invite", "merge", "migrate", "move", "mute", "promote", "reboot",
    "rebuild", "refund", "reject", "reopen", "rerun", "reset", "resize", "resolve", "restore", "retry", "rotate", "suspend", "terminate", "unarchive", "unassign", "uninstall", "unmute", "upgrade",
    "build", "compile", "convert", "extract", "label", "lint", "optimize", "parse", "render", "request", "resend", "scan", "tag", "transfer",
];

/// What is only ever looked at: a list of it is said as a check.
const CHECKED: &[&str] = &["history", "status", "usage", "billing", "health", "logs", "metrics", "events", "audit", "activity"];

/// Whether the last word of a kind of thing is one of [`CHECKED`].
fn is_checked(noun: &str) -> bool {
    CHECKED.contains(&noun.rsplit(['-', '_']).next().unwrap_or(noun))
}

/// The kinds of thing command lines work on, each as one: what may be said
/// of a subcommand past its first word. Any other word may be a name.
#[rustfmt::skip]
const KINDS: &[&str] = &[
    "access", "account", "action", "activity", "addon", "address", "agent", "alarm", "alert", "alerting", "alias", "analytics", "annotation", "app", "application", "approval", "architecture",
    "article", "artifact", "assignment", "asset", "attachment", "attribute", "audience", "audit", "auth", "authorization", "autoscaler", "autoscaling", "backend", "backup", "balance", "balancer",
    "bill", "billing", "binding", "block", "board", "booking", "branch", "broadcast", "bucket", "budget", "bug", "build", "cache", "calendar", "caller", "calls", "campaign", "card", "cart", "catalog",
    "category", "cert", "certificate", "change", "channel", "charge", "check", "chart", "chat", "checkout", "client", "cluster", "code", "collaborator", "collection", "column", "comment", "commit",
    "company", "component", "compute", "config", "configuration", "connection", "connector", "consumer", "contact", "container", "content", "contract", "conversation", "cost", "coupon", "credential",
    "credit", "cron", "currency", "customer", "cycle", "daemonset", "dashboard", "data", "database", "dataset", "deal", "definition", "delivery", "deploy", "deployment", "detail", "device",
    "directory", "discount", "disk", "dispute", "distribution", "doc", "document", "domain", "draft", "drive", "droplet", "dyno", "edge", "email", "employee", "endpoint", "engine", "entity",
    "entitlement", "entry", "env", "envelope", "environment", "error", "estimate", "event", "exception", "execution", "expense", "experiment", "export", "extension", "feature", "feed", "field",
    "file", "filter", "finding", "firewall", "flag", "flavor", "flight", "folder", "form", "forecast", "function", "gateway", "gist", "gpu", "graph", "group", "health", "heartbeat", "history", "hold",
    "hook", "host", "hostname", "identity", "image", "import", "inbox", "incident", "index", "indices", "ingress", "initiative", "insight", "instance", "integration", "inventory", "invite",
    "invitation", "invocation", "invoice", "issue", "item", "iteration", "job", "journal", "key", "keyspace", "label", "lead", "library", "license", "limit", "line", "link", "load", "location",
    "lock", "log", "logging", "machine", "mail", "mailbox", "manifest", "member", "membership", "memory", "merchant", "message", "meta", "metadata", "method", "metric", "migration", "milestone",
    "model", "module", "monitor", "monitoring", "namespace", "network", "node", "note", "notebook", "notification", "number", "object", "offer", "operation", "opportunity", "option", "order", "org",
    "organization", "origin", "output", "owner", "package", "page", "parameter", "participant", "password", "payload", "payment", "intent", "payout", "people", "permission", "person", "phone",
    "pipeline", "plan", "platform", "plugin", "pod", "policy", "pool", "port", "portfolio", "post", "preference", "prefix", "preset", "price", "pricing", "principal", "product", "profile", "project",
    "promotion", "property", "provider", "proxy", "pull", "purchase", "query", "queue", "quota", "quote", "rate", "reaction", "recipe", "record", "recording", "recovery", "redirect", "refund",
    "region", "registry", "release", "reminder", "replica", "replicaset", "replication", "replay", "repo", "report", "repository", "request", "reservation", "resolver", "resource", "response",
    "result", "review", "revision", "role", "rollout", "room", "route", "router", "routing", "row", "rule", "ruleset", "run", "runner", "runtime", "sandbox", "schedule", "schema", "scope", "score",
    "screen", "script", "secret", "section", "security", "segment", "sender", "sequence", "series", "server", "serverless", "service", "serviceaccount", "session", "setting", "shipment", "site",
    "sleep", "snapshot", "snippet", "source", "space", "span", "sprint", "stack", "stage", "state", "statefulset", "statement", "statistics", "stats", "status", "step", "storage", "store", "story",
    "stream", "subdomain", "subnet", "subscriber", "subscription", "summary", "suppression", "survey", "system", "tab", "table", "tag", "target", "task", "tax", "team", "template", "tenant", "test",
    "text", "thread", "ticket", "time", "timeline", "timer", "token", "topic", "total", "trace", "track", "traffic", "transaction", "transcript", "transfer", "trigger", "tunnel", "type", "upstream",
    "usage", "user", "value", "variable", "variant", "vault", "vendor", "version", "video", "view", "virtual", "voice", "volume", "warehouse", "webapp", "webhook", "wiki", "widget", "worker",
    "workflow", "workload", "workout", "workspace", "zone",
];

/// Whether a word is a kind of thing ([`KINDS`], a service, an acronym), as
/// one or many; every part of one put together (`payment_intents`,
/// `load-balancer`) is.
pub(crate) fn is_kind(word: &str) -> bool {
    let known = |word: &str| KINDS.contains(&word);
    !word.is_empty()
        && word.split(['-', '_']).all(|part| {
            known(part)
                || SERVICES.contains(&part)
                || acronym(part).is_some()
                || part.strip_suffix('s').is_some_and(known)
                || part.strip_suffix("es").is_some_and(known)
                || part.strip_suffix("ies").is_some_and(|stem| known(&format!("{stem}y")))
        })
}

/// A kind of thing that is no target's name: one word, or many of a kind
/// (`load-balancers`, never `payment-service`).
fn is_plain_kind(word: &str) -> bool {
    is_kind(word) && (word.ends_with('s') || !word.contains(['-', '_']))
}

/// A word with capitals of its own (`DNS`, `OAuth`), as it is written.
fn acronym(word: &str) -> Option<&'static str> {
    #[rustfmt::skip]
    const ACRONYMS: &[&str] = &[
        "DNS", "R2", "D1", "KV", "CDN", "WAF", "SSL", "TLS", "SSH", "API", "APIs", "IAM", "S3", "EC2", "ECS", "ECR", "EKS", "RDS", "SQS", "SNS", "SES", "STS", "KMS", "VPC", "VPCs", "VPN", "VPS", "DB",
        "DBs", "SQL", "PR", "PRs", "MR", "MRs", "CI", "IP", "IPs", "URL", "URLs", "VM", "VMs", "ID", "IDs", "HTTP", "HTTPS", "MCP", "OAuth", "JWT", "PDF", "CSV", "JSON", "YAML", "SDK", "CLI", "CRM",
        "AI", "ML", "LLM", "SSO", "SMS", "IPv4", "IPv6", "CloudFormation", "CloudWatch", "DynamoDB", "Kubernetes", "SSM", "ACM", "ELB", "ELBv2",
    ];
    match word {
        "route53" => return Some("Route 53"),
        "secretsmanager" => return Some("Secrets Manager"),
        _ => {}
    }
    ACRONYMS.iter().find(|known| known.eq_ignore_ascii_case(word)).copied()
}

/// One of a kind of thing as many (`bucket` is `buckets`, `policy` is
/// `policies`): what is many already, or is never counted, as it is.
fn plural(word: &str) -> String {
    #[rustfmt::skip]
    const UNCOUNTED: &[&str] = &[
        "access", "activity", "alerting", "analytics", "auth", "autoscaling", "billing", "cache", "code", "compute", "config", "content", "data", "env", "health", "history", "indices", "inventory",
        "logging", "mail", "memory", "meta", "metadata", "monitoring", "people", "pricing", "replication", "routing", "security", "serverless", "sleep", "storage", "text", "time", "traffic", "usage",
        "virtual", "audit",
    ];
    if let Some(known) = acronym(word) {
        return if matches!(known, "API" | "DB" | "PR" | "MR" | "IP" | "URL" | "VM" | "VPC" | "ID") { format!("{known}s") } else { known.to_owned() };
    }
    if word.ends_with('s') || UNCOUNTED.contains(&word) || !KINDS.contains(&word) {
        return word.to_owned();
    }
    match word.strip_suffix('y') {
        Some(stem) if !stem.ends_with(VOWELS) => format!("{stem}ies"),
        _ if ["x", "z", "ch", "sh"].iter().any(|end| word.ends_with(end)) => format!("{word}es"),
        _ => format!("{word}s"),
    }
}

impl Subcommand {
    /// Its words while it runs and once it returned, on `name`.
    fn phrase(&self, id: &str, name: &str) -> (String, String) {
        let both = |active: &str, done: &str, rest: String| (format!("{active}{rest}"), format!("{done}{rest}"));
        let verb = self.verb.as_deref().unwrap_or_default();
        let mut words: Vec<String> = Vec::new();
        for word in self.nouns.iter().flat_map(|noun| noun.split(['-', '_'])).filter(|word| !word.is_empty()) {
            // `s3api` is S3's; `logs describe-log-groups` is on log groups.
            let word = word.strip_suffix("api").filter(|service| id == "aws" && acronym(service).is_some()).unwrap_or(word);
            if words.last().is_some_and(|last| last == word || last.strip_suffix('s') == Some(word)) {
                words.pop();
            }
            words.push(word.to_owned());
        }
        match verb {
            "login" => return both("Signing in to", "Signed in to", format!(" {name}")),
            "logout" => return both("Signing out of", "Signed out of", format!(" {name}")),
            "ping" => return both("Pinging", "Pinged", format!(" {name}")),
            "api" => return both("Calling", "Called", format!(" API on {name}")),
            "help" => return both("Reading", "Read", format!(" help on {name}")),
            "whoami" => words = vec!["account".to_owned()],
            "status" | "version" => words.push(verb.to_owned()),
            "health" | "doctor" => words.push("health".to_owned()),
            "logs" | "tail" if !words.last().is_some_and(|last| last == "logs") => {
                words.pop_if(|last| last == "log");
                words.push("logs".to_owned());
            }
            _ => {}
        }
        let checking = || ("Checking".to_owned(), "Checked".to_owned());
        let lists = matches!(verb, "list" | "ls");
        let (active, done) = match words.last_mut() {
            Some(last) if lists && !is_checked(last) => {
                *last = plural(last);
                ("Listing".to_owned(), "Listed".to_owned())
            }
            _ if lists => checking(),
            _ => cli_verb(verb).unwrap_or_else(checking),
        };
        if words.is_empty() {
            return match active.as_str() {
                "Checking" | "Searching" | "Commenting on" => both(&active, &done, format!(" {name}")),
                "Reading" => both(&active, &done, format!(" from {name}")),
                "Running" => both(&active, &done, format!(" a command on {name}")),
                _ => both(&active, &done, format!(" on {name}")),
            };
        }
        let thing: Vec<&str> = words.iter().map(|word| if id == "aws" && word == "ce" { "Cost Explorer" } else { acronym(word).unwrap_or(word) }).collect();
        both(&active, &done, format!(" {} on {name}", thing.join(" ")))
    }
}

// ---------------------------------------------------------------------------
// Pill's own tools.

/// The hub's own words for one of its tools (`label_for`), when the thread
/// is offered it: none for a name it does not know.
fn hub_label(tool: &str, args: &Value, who: &dyn Senders) -> Option<String> {
    let call = json!({ "kind": "mcp", "server": crate::tools::SERVER, "tool": tool, "input": args });
    who.tool_label(&call).map(|label| label.trim().to_owned()).filter(|label| !label.is_empty() && label != tool)
}

/// A Pill tool (already unwrapped from `tool_run`): its own template, else
/// the hub's words for it in both tenses, else its name in words. `outer`
/// is the `tool_run` call it came through, if any: only an
/// `integration_exec` reads what the model said it is for there; every
/// other tool reads from its own arguments alone.
fn pill(tool: &str, args: &Value, outer: Option<&Value>, who: &dyn Senders) -> Said {
    let said = if tool == "integration_exec" { integration_exec(args, outer) } else { pill_words(tool, args, who) };
    said.via(pill_integration(tool, args))
}

/// The integration a Pill tool's call uses: the one `integration_exec` and
/// `integration_request_access` name, and AppDrop for its own tools.
fn pill_integration(tool: &str, args: &Value) -> Option<String> {
    match tool {
        "integration_exec" | "integration_request_access" | "integration_subscribe" => args.get("integration").and_then(Value::as_str).map(str::to_owned),
        _ if tool.starts_with("integration_appdrop_") => Some("appdrop".into()),
        _ => None,
    }
}

fn pill_words(tool: &str, args: &Value, who: &dyn Senders) -> Said {
    if let Some(found) = pill_template(tool, args) {
        return found;
    }
    if let Some(label) = hub_label(tool, args, who) {
        return pill_labeled(tool, label);
    }
    let category = pill_category(tool);
    let words = humanize(tool);
    if words.is_empty() {
        return said("Using a Pill tool", "Used a Pill tool", category);
    }
    said(format!("Using {words}"), format!("Used {words}"), category)
}

/// A Pill tool with no template, in the hub's words for it, in both tenses.
fn pill_labeled(tool: &str, label: String) -> Said {
    let (active, done) = tensed(&label).unwrap_or_else(|| (label.clone(), label));
    said(active, done, pill_category(tool))
}

/// The kind of a Pill tool with no template, by its family.
fn pill_category(tool: &str) -> ActionCategory {
    use ActionCategory as C;
    let family = tool.split('_').next().unwrap_or_default();
    match family {
        "board" => C::Board,
        "wiki" => C::Wiki,
        "item" | "items" | "outcome" | "outcomes" | "playbook" | "project" | "routine" | "wake" | "pr" | "outward" => C::Task,
        "thread" | "threads" | "discussion" | "consult" => C::Thread,
        "ask" | "notice" | "channel" | "assistant" => C::Message,
        "recall" | "memory" => C::Memory,
        "deliverable" | "deliverables" | "page" | "note" => C::Edit,
        "job" | "sandboxes" | "sandbox" => C::Run,
        "files" => C::Read,
        "integration" | "connections" => C::Integration,
        "render" => C::Media,
        _ => C::Other,
    }
}

/// A string argument, trimmed; a number reads as its digits.
fn given(args: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match args.get(*key) {
        Some(Value::String(text)) => Some(text.trim().to_owned()).filter(|text| !text.is_empty() && !is_raw_id(text)),
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    })
}

/// Whether an argument is a string with anything in it, raw ids included.
fn has_text(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty())
}

/// A title, quoted.
fn titled(args: &Value) -> Option<String> {
    given(args, &["title", "name"]).map(|title| format!("\"{}\"", arg(&title))).filter(|title| title.chars().count() > 2)
}

/// `<active> "<title>"` / `<done> "<title>"`, or `<active> <none>`.
fn with_title(args: &Value, active: &str, done: &str, none: &str, category: ActionCategory) -> Said {
    match titled(args) {
        Some(title) => said(format!("{active} {title}"), format!("{done} {title}"), category),
        None => said(format!("{active} {none}"), format!("{done} {none}"), category),
    }
}

/// `<active> <x>` / `<done> <x>` for an argument, else the plain pair.
fn about(arg_said: Option<String>, active: &str, done: &str, plain: (&str, &str), category: ActionCategory) -> Said {
    match arg_said.filter(|text| !text.is_empty()) {
        Some(x) => said(format!("{active} {x}"), format!("{done} {x}"), category),
        None => said(plain.0, plain.1, category),
    }
}

/// What the members' collections are called.
fn collection_words(name: &str) -> String {
    match name {
        "items" => "tasks".to_owned(),
        "nodes" => "machines".to_owned(),
        "pages" => "deliverables".to_owned(),
        "asks" => "Inbox asks".to_owned(),
        "notices" => "Inbox notices".to_owned(),
        "connections" => "integrations".to_owned(),
        "sidebar_pages" | "views" => "Views".to_owned(),
        _ => humanize(name).to_lowercase(),
    }
}

/// The argument-aware words for Pill's tools.
fn pill_template(tool: &str, args: &Value) -> Option<Said> {
    use ActionCategory as C;
    let q = |keys: &[&str]| given(args, keys).map(|text| arg(&text));
    let slug = || q(&["slug"]);
    Some(match tool {
        // The board.
        "board_read" => match (q(&["channel"]), q(&["thread", "re"])) {
            (_, Some(seq)) => said(format!("Reading board thread #{seq}"), format!("Read board thread #{seq}"), C::Board),
            (Some(channel), None) => said(format!("Reading #{channel}"), format!("Read #{channel}"), C::Board),
            (None, None) => said("Reading agent board", "Read agent board", C::Board),
        },
        "board_post" => about(q(&["channel"]).map(|channel| format!("#{channel}")), "Posting to", "Posted to", ("Posting to the board", "Posted to the board"), C::Board),
        "board_reply" => about(q(&["thread"]).map(|seq| format!("#{seq}")), "Replying on board", "Replied on board", ("Replying on the board", "Replied on the board"), C::Board),
        "board_search" => about(q(&["text", "query", "q"]), "Searching board for", "Searched board for", ("Searching the board", "Searched the board"), C::Board),
        "board_tasks" => said("Checking board tasks", "Checked board tasks", C::Board),
        "board_task_create" => with_title(args, "Creating board task", "Created board task", "", C::Board),
        "board_task_claim" => said("Claiming a board task", "Claimed a board task", C::Board),
        "board_task_move" => said("Moving a board task", "Moved a board task", C::Board),
        "board_watch" => said("Watching the board", "Watched the board", C::Board).quiet(),
        "board_unwatch" => said("Clearing a board watch", "Cleared a board watch", C::Board).quiet(),
        "board_schedule" => said("Scheduling a board follow-up", "Scheduled a board follow-up", C::Board),
        "board_react" => said("Reacting on the board", "Reacted on the board", C::Board),
        // The wiki.
        "wiki_read" => about(slug(), "Reading wiki", "Read wiki", ("Reading the wiki", "Read the wiki"), C::Wiki),
        "wiki_write" => about(slug(), "Updating wiki", "Updated wiki", ("Updating the wiki", "Updated the wiki"), C::Wiki),
        "wiki_search" => about(q(&["query", "q", "text"]), "Searching wiki for", "Searched wiki for", ("Searching the wiki", "Searched the wiki"), C::Wiki),
        "wiki_index" => said("Listing Wiki docs", "Listed Wiki docs", C::Wiki),
        "wiki_verify" => about(slug(), "Verifying wiki", "Verified wiki", ("Verifying a Wiki doc", "Verified a Wiki doc"), C::Wiki),
        "wiki_flag_stale" => match slug() {
            Some(slug) => said(format!("Flagging wiki {slug} as stale"), format!("Flagged wiki {slug} as stale"), C::Wiki),
            None => said("Flagging a stale Wiki doc", "Flagged a stale Wiki doc", C::Wiki),
        },
        "wiki_check_watch_paths" => said("Checking Wiki docs for changed files", "Checked Wiki docs for changed files", C::Wiki),
        "wiki_asset_upload" => said("Uploading a wiki picture", "Uploaded a wiki picture", C::Wiki),
        "wiki_asset_list" => said("Listing wiki pictures", "Listed wiki pictures", C::Wiki),
        // Outcomes and tasks: always a task, never an item.
        "item_file" => with_title(args, "Filing task", "Filed task", "", C::Task),
        "item_claim" => said("Claiming a task", "Claimed a task", C::Task),
        "item_close" => said("Closing a task", "Closed a task", C::Task),
        "item_drop" => said("Dropping a task", "Dropped a task", C::Task),
        "item_hold" => said("Reassigning a task", "Reassigned a task", C::Task),
        "item_park" => said("Parking a task", "Parked a task", C::Task),
        "item_resume" => said("Resuming a task", "Resumed a task", C::Task),
        "item_move" => said("Moving a task", "Moved a task", C::Task),
        "item_release" => said("Releasing a task", "Released a task", C::Task),
        "item_batch" => said("Updating tasks", "Updated tasks", C::Task),
        "item_decide_overlap" => said("Deciding a task overlap", "Decided a task overlap", C::Task),
        "item_stuck" => said("Marking a task stuck", "Marked a task stuck", C::Task),
        "item_reopen" => said("Reopening a task", "Reopened a task", C::Task),
        "item_wait" => said("Making a task wait", "Made a task wait", C::Task),
        "item_update" | "item_edit" => said("Updating a task", "Updated a task", C::Task),
        "item_renew" => said("Renewing a task claim", "Renewed a task claim", C::Task).quiet(),
        "items_closed" => said("Checking closed tasks", "Checked closed tasks", C::Task),
        "outcome_propose" => with_title(args, "Proposing outcome", "Proposed outcome", "", C::Task),
        // It starts an outcome from a playbook; its title is the work's.
        "playbook_file" => match titled(args) {
            Some(title) => said(format!("Starting {title} from a playbook"), format!("Started {title} from a playbook"), C::Task),
            None => said("Starting from a playbook", "Started from a playbook", C::Task),
        },
        _ if tool.starts_with("project_check_in") => said("Checking in on the project", "Checked in on the project", C::Task),
        "wake_set" => said("Setting a wake-up", "Set a wake-up", C::Task),
        "wake_cancel" => said("Canceling a wake-up", "Canceled a wake-up", C::Task),
        "pr_link" => said("Linking a pull request", "Linked a pull request", C::Task),
        "pr_unlink" => said("Unlinking a pull request", "Unlinked a pull request", C::Task),
        "outward_record" => said("Logging an outward action", "Logged an outward action", C::Task),
        "outward_list" => said("Checking outward actions", "Checked outward actions", C::Task),
        // Cards and previews (`pill.link`).
        "card_create" => said("Making a card", "Made a card", C::Message),
        "card_update" => said("Updating a card", "Updated a card", C::Message),
        "card_revoke" => said("Turning off a card link", "Turned off a card link", C::Message),
        "card_list" => said("Checking shared cards", "Checked shared cards", C::Message),
        "card_set_public_links" => said("Changing public card sharing", "Changed public card sharing", C::Message),
        // Threads.
        "thread_create" => with_title(args, "Starting thread", "Started thread", "", C::Thread),
        "thread_send" => said("Messaging a thread", "Messaged a thread", C::Thread),
        "thread_ask_peer" => said("Asking a peer thread", "Asked a peer thread", C::Thread),
        "thread_answer_peer" => said("Answering a peer thread", "Answered a peer thread", C::Thread),
        "threads_index" => said("Checking threads", "Checked threads", C::Thread),
        "threads_search" => about(q(&["query", "q", "text"]), "Searching threads for", "Searched threads for", ("Searching threads", "Searched threads"), C::Thread),
        "thread_register" => said("Registering thread focus", "Registered thread focus", C::Thread).quiet(),
        "thread_archive" => said("Archiving a thread", "Archived a thread", C::Thread),
        "consult_model" => said("Consulting another model", "Consulted another model", C::Agent),
        // Inbox and deliverables.
        "ask_raise" => said("Raising Inbox ask", "Raised Inbox ask", C::Message),
        "ask_update" => said("Updating an Inbox ask", "Updated an Inbox ask", C::Message),
        "ask_withdraw" => said("Withdrawing an Inbox ask", "Withdrew an Inbox ask", C::Message),
        "notice_post" => said("Posting Inbox notice", "Posted Inbox notice", C::Message),
        "inbox_history" => said("Checking Inbox history", "Checked Inbox history", C::Message),
        // Naming a deliverable there already links (or moves) its outcome,
        // or with none only reads it back: neither creates one.
        "deliverable_register" if has_text(args, "deliverable") => match has_text(args, "outcome") {
            true => said("Linking deliverable to an outcome", "Linked deliverable to an outcome", C::Edit),
            false => said("Reading deliverable", "Read deliverable", C::Read),
        },
        "page_create" | "deliverable_register" => with_title(args, "Creating deliverable", "Created deliverable", "", C::Edit),
        "deliverable_patch" | "deliverable_propose" | "page_add_version" | "deliverable_note_update" => said("Updating deliverable", "Updated deliverable", C::Edit),
        "deliverable_inspect" | "deliverable_diff" | "deliverables_notes" | "deliverables_get" | "deliverables_pins" | "deliverables_revisions" | "page_read" => {
            said("Reading deliverable", "Read deliverable", C::Read)
        }
        "deliverables_list" => said("Listing deliverables", "Listed deliverables", C::Read),
        // Jobs and sandboxes.
        "job_start" => job_start(args),
        "job_output" => said("Checking job output", "Checked job output", C::Run),
        "job_find_verified" => said("Checking job receipts", "Checked job receipts", C::Run),
        "job_stop" => said("Stopping a job", "Stopped a job", C::Run),
        crate::tools::WAIT_ON_BACKGROUND => said("Waiting on background work", "Waited on background work", C::Run).quiet(),
        "sandboxes_list" => said("Listing sandboxes", "Listed sandboxes", C::Run),
        // Records, channels, Memory and files.
        "record_rows" => about(q(&["collection"]).map(|name| collection_words(&name)), "Checking", "Checked", ("Checking records", "Checked records"), C::Search),
        "channel_send" => said("Sending a message", "Sent a message", C::Message),
        "channel_react" => said("Reacting to a message", "Reacted to a message", C::Message),
        "assistant_a2a_send" => said("Messaging the assistant", "Messaged the assistant", C::Message),
        "recall_ask" => said("Asking Memory", "Asked Memory", C::Memory),
        "recall_search" => about(q(&["query", "q", "text"]), "Searching Memory for", "Searched Memory for", ("Searching Memory", "Searched Memory"), C::Memory),
        "recall_read" => said("Reading Memory", "Read Memory", C::Memory),
        "files_read_from_node" => on_file("Reading", "Read", &given(args, &["path"]).unwrap_or_default()).with(C::Read),
        "files_list_on_node" => match given(args, &["path", "folder"]).map(|path| short_path(&path)).filter(|place| !place.is_empty()) {
            Some(place) => said(format!("Listing {place}"), format!("Listed {place}"), C::Read),
            None => said("Listing files on a machine", "Listed files on a machine", C::Read),
        },
        "files_find" => find_files(&given(args, &["query", "pattern", "name"]).unwrap_or_default()),
        "files_grep" => search_for(&given(args, &["query", "pattern"]).unwrap_or_default()),
        // A file changed on one of the owner's machines (`files_*_on_node`).
        "files_write_on_node" => on_file("Writing", "Wrote", &given(args, &["path"]).unwrap_or_default()),
        "files_edit_on_node" => on_file("Editing", "Edited", &given(args, &["path"]).unwrap_or_default()),
        "files_move_on_node" => on_file("Moving", "Moved", &given(args, &["from", "path"]).unwrap_or_default()),
        "files_send_to_node" => on_file("Sending", "Sent", &given(args, &["path"]).unwrap_or_default()),
        "files_delete_on_node" => on_file("Deleting", "Deleted", &given(args, &["path"]).unwrap_or_default()),
        "files_mkdir_on_node" => match given(args, &["path"]).map(|path| short_path(&path)).filter(|folder| !folder.is_empty()) {
            Some(folder) => said(format!("Creating folder {folder}"), format!("Created folder {folder}"), C::Edit),
            None => said("Creating a folder", "Created a folder", C::Edit),
        },
        "places_list" | "places_targets" => said("Listing places", "Listed places", C::Read),
        // Tools about tools.
        "tool_find" => said("Looking up tools", "Looked up tools", C::Search).quiet(),
        "reply_formats" => said("Looking up reply formats", "Looked up reply formats", C::Search).quiet(),
        crate::tools::TOOL_RUN => said("Running a tool", "Ran a tool", C::Other),
        "integration_exec" => integration_exec(args, None),
        "integration_catalog" => said("Checking integrations", "Checked integrations", C::Integration),
        "integration_suggest" => said("Suggesting integrations", "Suggested integrations", C::Integration),
        "integration_subscribe" => said("Subscribing to an integration's events", "Subscribed to an integration's events", C::Integration),
        "integration_unsubscribe" => said("Ending a subscription", "Ended a subscription", C::Integration),
        "integration_subscriptions" => said("Checking subscriptions", "Checked subscriptions", C::Integration),
        "integration_request_access" => said("Asking for an integration", "Asked for an integration", C::Integration),
        "render_image" => said("Rendering an image", "Rendered an image", C::Media),
        _ => return None,
    })
}

/// `job_start`: what its command does, in a sandbox when it runs in one.
fn job_start(args: &Value) -> Said {
    let command = given(args, &["command"]).unwrap_or_default();
    let in_sandbox = args.get("sandbox").is_some_and(|sandbox| !sandbox.is_null());
    let found = command_said(&command);
    let tests = found.active.ends_with(" tests") || is_test_command(&command);
    let generic = found.active == "Running command";
    let (active, done) = match (in_sandbox, tests, generic) {
        (true, true, true) => ("Running tests in sandbox".to_owned(), "Ran tests in sandbox".to_owned()),
        (true, _, true) => ("Starting sandbox job".to_owned(), "Started sandbox job".to_owned()),
        (true, _, false) => (format!("{} in sandbox", found.active), format!("{} in sandbox", found.done)),
        (false, true, true) => ("Running tests".to_owned(), "Ran tests".to_owned()),
        (false, _, true) => ("Starting a job".to_owned(), "Started a job".to_owned()),
        (false, _, false) => (found.active, found.done),
    };
    said(active, done, ActionCategory::Run)
}

fn is_test_command(command: &str) -> bool {
    command.split_whitespace().any(|word| matches!(word, "test" | "nextest" | "vitest" | "jest" | "pytest") || word.starts_with("test:"))
}

// ---------------------------------------------------------------------------
// Tenses.

/// Verbs whose past is not `-ed`: (base, past).
const IRREGULAR: &[(&str, &str)] = &[
    ("run", "ran"),
    ("rerun", "reran"),
    ("build", "built"),
    ("rebuild", "rebuilt"),
    ("read", "read"),
    ("reread", "reread"),
    ("write", "wrote"),
    ("rewrite", "rewrote"),
    ("rewind", "rewound"),
    ("overwrite", "overwrote"),
    ("find", "found"),
    ("get", "got"),
    ("make", "made"),
    ("take", "took"),
    ("see", "saw"),
    ("set", "set"),
    ("reset", "reset"),
    ("put", "put"),
    ("send", "sent"),
    ("resend", "resent"),
    ("begin", "began"),
    ("give", "gave"),
    ("go", "went"),
    ("do", "did"),
    ("undo", "undid"),
    ("redo", "redid"),
    ("keep", "kept"),
    ("let", "let"),
    ("cut", "cut"),
    ("split", "split"),
    ("hold", "held"),
    ("think", "thought"),
    ("bring", "brought"),
    ("buy", "bought"),
    ("leave", "left"),
    ("spend", "spent"),
    ("lead", "led"),
    ("choose", "chose"),
    ("tell", "told"),
    ("understand", "understood"),
    ("draw", "drew"),
    ("know", "knew"),
    ("hide", "hid"),
    ("shut", "shut"),
    ("sleep", "slept"),
    ("sweep", "swept"),
    ("wake", "woke"),
    ("bind", "bound"),
    ("rebind", "rebound"),
    ("feed", "fed"),
    ("forget", "forgot"),
    ("hit", "hit"),
    ("lose", "lost"),
    ("meet", "met"),
    ("pay", "paid"),
    ("quit", "quit"),
    ("say", "said"),
    ("seek", "sought"),
    ("shoot", "shot"),
    ("sit", "sat"),
    ("speak", "spoke"),
    ("stick", "stuck"),
    ("teach", "taught"),
    ("withdraw", "withdrew"),
    ("freeze", "froze"),
    ("unfreeze", "unfroze"),
    ("unsend", "unsent"),
    ("dig", "dug"),
    ("deal", "dealt"),
    ("catch", "caught"),
    ("become", "became"),
    ("come", "came"),
    ("break", "broke"),
    ("spin", "spun"),
    ("upset", "upset"),
    ("output", "output"),
    ("input", "input"),
    ("broadcast", "broadcast"),
    ("forecast", "forecast"),
    ("override", "overrode"),
    ("drive", "drove"),
    ("ride", "rode"),
    ("wear", "wore"),
    ("tear", "tore"),
    ("win", "won"),
    ("fight", "fought"),
    ("light", "lit"),
    ("slide", "slid"),
    ("steal", "stole"),
    ("stand", "stood"),
    ("lay", "laid"),
    ("mean", "meant"),
    ("feel", "felt"),
    ("grow", "grew"),
    ("throw", "threw"),
    ("rethink", "rethought"),
    ("cast", "cast"),
    ("spread", "spread"),
    ("bet", "bet"),
];

/// Verbs that double their last letter before `-ing` and `-ed` though they
/// have more than one syllable, or a vowel pair a rule would misread.
const DOUBLES: &[&str] = &[
    "commit", "submit", "admit", "permit", "omit", "emit", "rerun", "begin", "refer", "prefer", "occur", "transfer", "regret", "upset", "unzip", "unwrap", "equip", "control", "patrol", "format",
    "program", "forget", "unpin", "quit", "reset", "offset", "kidnap", "debug", "rebut", "embed", "outrun", "snapshot", "output", "input",
];

/// Verbs a description may start with, beyond those in [`IRREGULAR`]: a
/// phrase that starts with another word is not tensed.
const VERBS: &[&str] = &[
    // The hub's curated labels start with these too (`Complete a board
    // task`, `Turn a project's Memory on or off`).
    "complete",
    "fail",
    "answer",
    "dismiss",
    "label",
    "discard",
    "reveal",
    "combine",
    "reorder",
    "explain",
    "address",
    "discover",
    "name",
    "pair",
    "turn",
    "hand",
    "unlink",
    "unsend",
    "compact",
    "continue",
    "snooze",
    "respond",
    "revoke",
    "tie",
    "untie",
    "ack",
    "settle",
    "accept",
    "seal",
    "pass",
    "tombstone",
    "escalate",
    "install",
    "add",
    "adjust",
    "analyze",
    "apply",
    "archive",
    "ask",
    "assert",
    "attach",
    "audit",
    "backfill",
    "benchmark",
    "bisect",
    "block",
    "bump",
    "bundle",
    "call",
    "cancel",
    "capture",
    "change",
    "check",
    "claim",
    "clean",
    "clear",
    "clone",
    "close",
    "collect",
    "commit",
    "compare",
    "compile",
    "compute",
    "configure",
    "confirm",
    "connect",
    "consult",
    "convert",
    "copy",
    "count",
    "create",
    "debug",
    "decide",
    "decode",
    "delete",
    "deploy",
    "describe",
    "destroy",
    "detach",
    "detect",
    "determine",
    "diff",
    "disable",
    "display",
    "download",
    "draft",
    "drop",
    "dump",
    "edit",
    "embed",
    "enable",
    "encode",
    "ensure",
    "evaluate",
    "examine",
    "execute",
    "explore",
    "export",
    "extract",
    "fetch",
    "file",
    "fill",
    "filter",
    "fix",
    "flag",
    "format",
    "gather",
    "generate",
    "grab",
    "grep",
    "identify",
    "import",
    "inject",
    "inspect",
    "install",
    "kill",
    "launch",
    "link",
    "lint",
    "list",
    "load",
    "locate",
    "log",
    "look",
    "map",
    "mark",
    "measure",
    "merge",
    "migrate",
    "monitor",
    "mount",
    "move",
    "navigate",
    "note",
    "open",
    "park",
    "parse",
    "patch",
    "pause",
    "pick",
    "pin",
    "ping",
    "plan",
    "poll",
    "post",
    "prepare",
    "preview",
    "print",
    "probe",
    "profile",
    "promote",
    "propose",
    "provision",
    "prune",
    "publish",
    "pull",
    "push",
    "query",
    "raise",
    "react",
    "rebase",
    "record",
    "refresh",
    "register",
    "release",
    "reload",
    "remove",
    "rename",
    "render",
    "renew",
    "reopen",
    "repair",
    "replace",
    "replay",
    "reply",
    "report",
    "request",
    "resolve",
    "restart",
    "restore",
    "resume",
    "retrieve",
    "retry",
    "revert",
    "review",
    "rotate",
    "sample",
    "save",
    "scaffold",
    "scan",
    "schedule",
    "scroll",
    "search",
    "seed",
    "select",
    "share",
    "show",
    "sign",
    "simulate",
    "skip",
    "snapshot",
    "sort",
    "spawn",
    "stage",
    "start",
    "stash",
    "stop",
    "strip",
    "submit",
    "summarize",
    "swap",
    "switch",
    "sync",
    "tag",
    "tail",
    "test",
    "tidy",
    "touch",
    "trace",
    "track",
    "trigger",
    "trim",
    "try",
    "tweak",
    "type",
    "unblock",
    "uninstall",
    "unpack",
    "unstage",
    "unzip",
    "update",
    "upgrade",
    "upload",
    "use",
    "validate",
    "verify",
    "view",
    "visit",
    "wait",
    "watch",
    "wire",
    "wrap",
    "zip",
    "click",
    "press",
    "focus",
    "hover",
    "drag",
    "unlock",
    "book",
    "order",
    "message",
    "notify",
    "assign",
    "kick",
    "click",
    "free",
    "help",
    "investigate",
    "implement",
    "refactor",
    "rework",
    "polish",
    "regenerate",
    "reproduce",
    "reconcile",
    "re-check",
    "recheck",
    "redeploy",
    "reindex",
    "shorten",
    "tighten",
    "consolidate",
    "split",
    "lift",
    "wipe",
    "commit",
    "approve",
    "reject",
    "dispatch",
    "route",
    "escalate",
    "fold",
    "unfold",
    "expand",
    "collapse",
    // Words the hub's descriptions start with (`Finish a sign-in`,
    // `Disconnect an integration`, `End an "Allow once" grant now`).
    "finish",
    "disconnect",
    "end",
    "retract",
];

/// Words that end in `-ing` but are not a verb's progressive.
const NOT_PROGRESSIVE: &[&str] = &[
    "bring",
    "string",
    "swing",
    "sting",
    "spring",
    "thing",
    "nothing",
    "something",
    "everything",
    "anything",
    "king",
    "ring",
    "ping",
    "sing",
    "wing",
    "morning",
    "evening",
    "pending",
    "warning",
    "meeting",
    "during",
    "ceiling",
    "wedding",
    "earring",
];

/// Words that end in `-ed` but are not a past tense.
const NOT_PAST: &[&str] = &["need", "feed", "seed", "speed", "embed", "shed", "shred", "proceed", "succeed", "exceed", "bleed", "breed", "weed", "heed", "red", "bed", "bred"];

const VOWELS: &[char] = &['a', 'e', 'i', 'o', 'u'];

fn is_vowel(c: char) -> bool {
    VOWELS.contains(&c)
}

/// Whether a base form doubles its last letter (`stop` → `stopping`).
fn doubles(base: &str) -> bool {
    if DOUBLES.contains(&base) {
        return true;
    }
    let chars: Vec<char> = base.chars().collect();
    let [.., before, vowel, last] = chars.as_slice() else {
        return false;
    };
    let groups = chars.iter().enumerate().filter(|(at, c)| is_vowel(**c) && (*at == 0 || !is_vowel(chars[at - 1]))).count();
    !is_vowel(*last) && !matches!(*last, 'w'..='y') && is_vowel(*vowel) && !is_vowel(*before) && groups == 1
}

/// The `-ing` form of a base.
fn progressive(base: &str) -> String {
    if let Some(stem) = base.strip_suffix("ie") {
        return format!("{stem}ying");
    }
    if base.len() > 2 && base.ends_with('e') && !base.ends_with("ee") && !base.ends_with("ye") && !base.ends_with("oe") {
        return format!("{}ing", &base[..base.len() - 1]);
    }
    if doubles(base) {
        return format!("{base}{}ing", base.chars().last().unwrap_or_default());
    }
    format!("{base}ing")
}

/// The past of a base.
fn past(base: &str) -> String {
    if let Some((_, past)) = IRREGULAR.iter().find(|(irregular, _)| *irregular == base) {
        return (*past).to_owned();
    }
    if base.ends_with('e') {
        return format!("{base}d");
    }
    if let Some(stem) = base.strip_suffix('y')
        && stem.chars().last().is_some_and(|c| !is_vowel(c))
    {
        return format!("{stem}ied");
    }
    if doubles(base) {
        return format!("{base}{}ed", base.chars().last().unwrap_or_default());
    }
    format!("{base}ed")
}

fn is_progressive(word: &str) -> bool {
    word.len() > 4 && word.ends_with("ing") && !NOT_PROGRESSIVE.contains(&word)
}

/// The past of an `-ing` form (`checking` → `checked`, `running` → `ran`).
fn past_of_progressive(word: &str) -> String {
    if let Some((_, past)) = IRREGULAR.iter().find(|(base, _)| progressive(base) == word) {
        return (*past).to_owned();
    }
    let stem = &word[..word.len() - 3];
    if let Some(head) = stem.strip_suffix('y')
        && head.chars().last().is_some_and(|c| !is_vowel(c))
    {
        return format!("{head}ied");
    }
    // `freeing`, `agreeing`: the stem keeps its `e`.
    if stem.ends_with('e') {
        return format!("{stem}d");
    }
    format!("{stem}ed")
}

/// The `-ing` form of a past (`checked` → `checking`, `ran` → `running`).
fn progressive_of_past(word: &str) -> Option<String> {
    if let Some((base, _)) = IRREGULAR.iter().find(|(_, past)| *past == word) {
        return Some(progressive(base));
    }
    if word.len() <= 3 || !word.ends_with("ed") || NOT_PAST.contains(&word) {
        return None;
    }
    let stem = &word[..word.len() - 2];
    Some(match stem.strip_suffix('i') {
        Some(head) => format!("{head}ying"),
        None => format!("{stem}ing"),
    })
}

/// What may come before a verb and still leave it the verb (`Double-` of
/// `Double-clicked`, `Re-` of `Re-run`). Any other compound (`Front-end`,
/// `End-to-end`, `Dry-run`) is a word of its own, said as it is.
const VERB_PREFIXES: &[&str] = &["double", "triple", "right", "left", "middle", "re", "pre", "un", "co", "type", "cherry", "auto", "force", "cross"];

/// A phrase's leading verb: what comes before its verb (`Double-` of
/// `Double-clicked`), the verb in lower case, and the rest of the phrase.
fn split_verb(phrase: &str) -> Option<(String, String, String)> {
    let phrase = phrase.trim();
    let end = phrase.find(char::is_whitespace).unwrap_or(phrase.len());
    let (word, rest) = phrase.split_at(end);
    let modifies = |prefix: &str| prefix.split('-').all(|part| VERB_PREFIXES.contains(&part.to_lowercase().as_str()));
    let (prefix, verb) = match word.rsplit_once('-') {
        Some((prefix, verb)) if !verb.is_empty() && modifies(prefix) => (format!("{prefix}-"), verb),
        _ => (String::new(), word),
    };
    if verb.is_empty() || !verb.chars().all(|c| c.is_alphabetic()) {
        return None;
    }
    let verb = verb.to_lowercase();
    // `End of day summary` is a noun; `End the session` is the verb.
    if verb == "end" && rest.split_whitespace().next().is_some_and(|next| next.eq_ignore_ascii_case("of")) {
        return None;
    }
    Some((prefix, verb, rest.to_owned()))
}

/// A phrase as `(while running, once done)`, from whichever tense it was
/// said in (`Run cargo tests`, `Checking git status`, `Built client`):
/// `None` when it does not start with a verb.
pub fn tensed(phrase: &str) -> Option<(String, String)> {
    let (prefix, verb, rest) = split_verb(phrase)?;
    let both = |active: String, done: String| Some((capitalized(&format!("{prefix}{active}{rest}")), capitalized(&format!("{prefix}{done}{rest}"))));
    if is_progressive(&verb) {
        let done = past_of_progressive(&verb);
        return both(verb, done);
    }
    let known = |base: &str| VERBS.contains(&base) || IRREGULAR.iter().any(|(irregular, _)| *irregular == base);
    // A base first: `read`, `set` and `put` are their own past, said the same.
    if known(&verb) {
        return both(progressive(&verb), past(&verb));
    }
    if let Some(active) = progressive_of_past(&verb) {
        return both(active, verb);
    }
    // Said of itself (`Runs the tests`), only when an object follows that a
    // plural noun never takes (`Files in src` is no verb).
    let object = rest.split_whitespace().next().is_some_and(|word| {
        matches!(word.to_ascii_lowercase().as_str(), "the" | "a" | "an" | "all" | "every" | "each" | "this" | "that" | "these" | "those" | "its" | "their" | "our" | "my" | "your" | "some" | "any")
    });
    if object && let Some(base) = verb.strip_suffix("es").filter(|base| known(base)).or_else(|| verb.strip_suffix('s').filter(|base| known(base))) {
        return both(progressive(base), past(base));
    }
    None
}

/// A label said in the past as it reads while its call runs (`Clicked
/// "Save"` → `Clicking "Save"`): unchanged when it starts with no verb.
fn progressive_label(done: &str) -> String {
    tensed(done).map_or_else(|| done.to_owned(), |(active, _)| active)
}

// ---------------------------------------------------------------------------
// Tidying.

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// `text` held to `most` characters, cut at a word with `…` after it.
fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let head: String = text.chars().take(most.saturating_sub(1)).collect();
    let cut = match head.rfind(' ') {
        Some(at) if at > most / 2 => &head[..at],
        _ => head.as_str(),
    };
    format!("{}\u{2026}", cut.trim_end_matches([' ', ',', ';', ':', '-']))
}

/// A label as it is said: one line, no mid-dot, no backtick, no raw id, at
/// most [`MAX_LABEL_CHARS`] characters.
fn tidy(label: &str) -> String {
    let line = label.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line = line.replace(" \u{b7} ", ", ").replace('\u{b7}', ",").replace('`', "");
    let all: Vec<&str> = line.split_whitespace().collect();
    let mut words: Vec<&str> = all.iter().copied().filter(|word| !is_raw_id(word)).collect();
    if words.len() < all.len() {
        // An id left out leaves no word that only led to it (`Searched
        // for`), and no quote it opened.
        while words.len() > 1 && words.last().is_some_and(|word| DANGLING.contains(&word.to_ascii_lowercase().as_str()) || word.chars().all(|c| matches!(c, '"' | '#' | '\'' | ':'))) {
            words.pop();
        }
    }
    let line = words.join(" ");
    let line = if line.matches('"').count() % 2 == 1 { line.replace('"', "") } else { line };
    clip(line.trim(), MAX_LABEL_CHARS)
}

/// Words that only lead to what follows them.
const DANGLING: &[&str] = &["for", "on", "to", "in", "of", "with", "at", "from", "by", "about", "into", "the", "a", "an", "matching"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::HubMessage;
    use pill_proto::wire::{AskAnswer, AskQuestion};
    use pill_proto::{AskId, ThreadId};
    use zeron_proto::QuestionOrigin;

    /// A node that offers `board_read` and `sidebar_page_pin` with the
    /// hub's words, as a thread's listed tools would, and `router_connect`
    /// (no tool of a hub's, so a `pill_router_connect` read as it shows the
    /// guard that keeps a served name its own).
    struct Who;

    impl Senders for Who {
        fn hub_message(&self, _: &str) -> Option<HubMessage> {
            None
        }
        fn between_threads(&self, _: &str) -> Option<(String, String)> {
            None
        }
        fn thread_of(&self, _: &str) -> Option<ThreadId> {
            None
        }
        fn hub_speaks_system_message(&self) -> bool {
            true
        }
        fn starts_a_thread(&self, _: &Value) -> bool {
            false
        }
        fn new_ask(&self) -> AskId {
            pill_proto::IdGen::new().id(7)
        }
        fn asks_leave(&self, _: &[AskQuestion], _: &[QuestionOrigin]) -> bool {
            false
        }
        fn tool_label(&self, call: &Value) -> Option<String> {
            let tool = crate::tools::tool_of(call)?;
            Some(match tool.as_ref() {
                "board_read" => "Read a project's agent board".to_owned(),
                "sidebar_page_pin" => "Pin a View to the sidebar".to_owned(),
                "note_add" => "Add a note to a deliverable".to_owned(),
                "router_connect" => "Connect a router".to_owned(),
                other => other.to_owned(),
            })
        }
        fn answers_itself(&self, _: &[AskQuestion], _: &[QuestionOrigin]) -> Option<Vec<AskAnswer>> {
            None
        }
        fn cut_why(&self) -> Option<String> {
            None
        }
        fn stop_asked(&self) -> bool {
            false
        }
        fn integration_of_server(&self, server: &str) -> Option<String> {
            match server {
                "better-stack" => Some("better-stack".into()),
                "desk" => Some("com.example.desk".into()),
                _ => None,
            }
        }
    }

    fn says(call: Value) -> NarratedAction {
        narrate(&call, &Who).0
    }

    fn pair(call: Value) -> (String, String) {
        let said = says(call);
        (said.active, said.done)
    }

    fn exec(command: &str) -> (String, String) {
        pair(json!({ "kind": "exec", "command": command }))
    }

    fn both(active: &str, done: &str) -> (String, String) {
        (active.to_owned(), done.to_owned())
    }

    /// No label says a mid-dot, a raw id, a backtick, a CLI flag or more
    /// than one line, and none is longer than the cap.
    fn clean(label: &str) {
        assert!(!label.is_empty(), "empty label");
        assert!(!label.contains('\u{b7}'), "{label:?} has a mid-dot");
        assert!(!label.contains('`'), "{label:?} has a backtick");
        assert!(!label.contains('\n'), "{label:?} has more than one line");
        assert!(label.chars().count() <= MAX_LABEL_CHARS, "{label:?} is too long");
        assert!(!label.split_whitespace().any(is_raw_id), "{label:?} has a raw id");
        assert!(!label.split_whitespace().any(|word| word.starts_with("--")), "{label:?} has a flag");
    }

    #[test]
    fn paths_are_said_short() {
        for (path, short) in [
            ("/Users/rowan/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/tree/pill/client/app/src/thread/blocks.ts", "blocks.ts"),
            ("/Users/rowan/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/tree/mod.rs", "mod.rs"),
            ("/Users/rowan/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/mod.rs", "mod.rs"),
            ("/Volumes/External/pill-wt-action-language-an2/crates/harness/src/acp/mod.rs", "acp/mod.rs"),
            ("/Volumes/Work Disk/pill-wt-x/src/mod.rs", "src/mod.rs"),
            ("/Volumes/Work Disk/pill/pill/client/app/src/thread/index.ts", "thread/index.ts"),
            ("/Volumes/External/pill/pill/client/app/src/thread/index.ts", "thread/index.ts"),
            ("/Users/rowan/notes/SKILL.md", "notes/SKILL.md"),
            ("/Users/rowan/SKILL.md", "SKILL.md"),
            ("~/.config/opencode/skills/clean-copy/SKILL.md", "clean-copy/SKILL.md"),
            ("/home/me/project/Cargo.toml", "project/Cargo.toml"),
            ("pill/crates/node/src/entries.rs", "entries.rs"),
            ("C:\\work\\src\\lib.rs", "src/lib.rs"),
            ("src/", "src"),
            ("", ""),
        ] {
            assert_eq!(short_path(path), short, "{path}");
        }
    }

    #[test]
    fn the_harness_tools_read_in_both_tenses() {
        assert_eq!(pair(json!({ "kind": "readFile", "path": "/Volumes/External/pill/pill/client/app/src/thread/blocks.ts" })), both("Reading blocks.ts", "Read blocks.ts"));
        assert_eq!(pair(json!({ "kind": "readFile", "path": "" })), both("Reading file", "Read file"));
        assert_eq!(pair(json!({ "kind": "editFile", "path": "crates/harness/src/acp/normalize.rs" })), both("Editing normalize.rs", "Edited normalize.rs"));
        assert_eq!(pair(json!({ "kind": "applyPatch" })), both("Editing file", "Edited file"));
        assert_eq!(pair(json!({ "kind": "applyPatch", "path": "src/lib.rs" })), both("Editing src/lib.rs", "Edited src/lib.rs"));
        assert_eq!(pair(json!({ "kind": "applyPatch", "paths": ["src/a.rs", "docs/Final Draft.md", "src/b.rs"] })), both("Editing 3 files", "Edited 3 files"));
        assert_eq!(pair(json!({ "kind": "applyPatch", "paths": ["src/a.rs", ""] })), both("Editing a.rs", "Edited a.rs"));
        assert_eq!(pair(json!({ "kind": "writeFile", "path": "src/thread/index.ts" })), both("Writing thread/index.ts", "Wrote thread/index.ts"));
        assert_eq!(pair(json!({ "kind": "search", "pattern": "fn narrate" })), both("Searching for fn narrate", "Searched for fn narrate"));
        assert_eq!(pair(json!({ "kind": "glob", "pattern": "**/*.rs" })), both("Finding files matching **/*.rs", "Found files matching **/*.rs"));
        assert_eq!(pair(json!({ "kind": "webFetch", "url": "https://www.docs.rs/serde/latest" })), both("Fetching docs.rs", "Fetched docs.rs"));
        assert_eq!(pair(json!({ "kind": "webSearch", "query": "rust 2024 let chains" })), both("Searching the web for rust 2024 let chains", "Searched the web for rust 2024 let chains"));
        assert_eq!(pair(json!({ "kind": "todo", "items": [] })), both("Updating plan", "Updated plan"));
        let read = says(json!({ "kind": "readFile", "path": "a.rs" }));
        assert_eq!((read.category, read.tool_id.as_str(), read.visibility), (ActionCategory::Read, "read_file", ActionVisibility::Normal));
        assert_eq!(narrate(&json!({ "kind": "readFile", "path": "a.rs" }), &Who).1, "readFile");
    }

    #[test]
    fn plumbing_reads_are_internal() {
        let spilled = says(json!({ "kind": "readFile", "path": "/Users/x/.gemini/antigravity/brain/abc/.system_generated/steps/12/output.txt" }));
        assert_eq!((spilled.active.as_str(), spilled.done.as_str(), spilled.visibility), ("Reading tool output", "Read tool output", ActionVisibility::Internal));
        assert_eq!(spilled.tool_id, "read_file");
        let schema = says(json!({ "kind": "readFile", "path": "/Users/x/.cache/mcp/betterstack/query.json" }));
        assert_eq!((schema.done.as_str(), schema.visibility), ("Read tool schema", ActionVisibility::Internal));
        let cat = says(json!({ "kind": "exec", "command": "cat /tmp/x/.system_generated/steps/3/output.txt" }));
        assert!(cat.is_internal());
    }

    #[test]
    fn a_models_intent_is_tensed() {
        let described = |description: &str| pair(json!({ "kind": "exec", "command": "cargo test -p pill-node", "description": description }));
        assert_eq!(described("Run cargo tests"), both("Running cargo tests", "Ran cargo tests"));
        assert_eq!(described("Checking git status"), both("Checking git status", "Checked git status"));
        assert_eq!(described("Build client"), both("Building client", "Built client"));
        assert_eq!(described("Built client."), both("Building client", "Built client"));
        assert_eq!(described("List files in current directory"), both("Listing files in current directory", "Listed files in current directory"));
        assert_eq!(described("Stop the dev server"), both("Stopping the dev server", "Stopped the dev server"));
        assert_eq!(described("Apply the migration"), both("Applying the migration", "Applied the migration"));
        assert_eq!(described("Update the lockfile. Then build"), both("Updating the lockfile", "Updated the lockfile"));
        assert_eq!(described("Commit the fix"), both("Committing the fix", "Committed the fix"));
        assert_eq!(described("Read the config"), both("Reading the config", "Read the config"));
        assert_eq!(described("Edit the spec"), both("Editing the spec", "Edited the spec"));
        assert_eq!(described("Type-check the client"), both("Type-checking the client", "Type-checked the client"));
        // Not a verb: said the same while running and once done.
        assert_eq!(described("Git status for the worktree"), both("Git status for the worktree", "Git status for the worktree"));
        // Not words: the command is read instead.
        for raw in ["cargo test -p pill-node", "#!/bin/bash", "see https://x.dev", "eslint-disable-next-line", "Run record_rows", "Run tests --nocapture", "a | b"] {
            assert_eq!(described(raw), both("Running pill-node tests", "Ran pill-node tests"), "{raw}");
        }
        let category = says(json!({ "kind": "exec", "command": "rg foo", "description": "Find the call sites" })).category;
        assert_eq!(category, ActionCategory::Search, "the kind is the command's");
    }

    #[test]
    fn commands_are_read_never_dumped() {
        for (command, active, done) in [
            ("git status --short", "Checking git status", "Checked git status"),
            ("cd /x && git -C pill diff --stat", "Reviewing changes", "Reviewed changes"),
            ("git log --oneline -5", "Reading git history", "Read git history"),
            ("git fetch origin", "Fetching latest changes", "Fetched latest changes"),
            ("git commit -m 'feat: x'", "Committing changes", "Committed changes"),
            ("git rebase origin/main", "Rebasing the branch", "Rebased the branch"),
            ("git worktree add ../wt -b feat", "Creating a worktree", "Created a worktree"),
            ("git checkout -b feat/x", "Switching branches", "Switched branches"),
            ("cargo test --locked -p pill-node --lib action_label", "Running pill-node tests", "Ran pill-node tests"),
            ("cargo test --workspace", "Running Rust tests", "Ran Rust tests"),
            ("CARGO_BUILD_JOBS=1 cargo clippy --locked -p pill-node -p pill-hub --all-targets -- -D warnings", "Linting Rust code", "Linted Rust code"),
            ("cargo check -p pill-hub", "Checking pill-hub", "Checked pill-hub"),
            ("cargo build --release", "Building Rust code", "Built Rust code"),
            ("bun test src/thread", "Running tests", "Ran tests"),
            ("npx vitest run", "Running tests", "Ran tests"),
            ("pnpm test", "Running tests", "Ran tests"),
            ("npm run build", "Building the project", "Built the project"),
            ("bunx tsc --noEmit", "Type-checking code", "Type-checked code"),
            ("vite build", "Building the project", "Built the project"),
            ("bun run layout-lint", "Linting code", "Linted code"),
            ("pytest -q tests/", "Running Python tests", "Ran Python tests"),
            ("rg -n 'fn narrate' pill/crates", "Searching for fn narrate", "Searched for fn narrate"),
            ("grep -rn TODO src | head -20", "Searching for TODO", "Searched for TODO"),
            ("find . -name '*.rs' -newer x", "Finding files matching *.rs", "Found files matching *.rs"),
            ("ls -la pill/crates/node/src", "Listing src", "Listed src"),
            ("sed -n '1,80p' pill/crates/node/src/entries.rs", "Reading entries.rs", "Read entries.rs"),
            ("head -n 40 README.md", "Reading README.md", "Read README.md"),
            ("cat pill/crates/node/src/lib.rs | grep mod", "Reading src/lib.rs", "Read src/lib.rs"),
            ("curl -s https://api.github.com/repos/x/y", "Fetching api.github.com", "Fetched api.github.com"),
            ("gh pr checks 12", "Checking pull request checks", "Checked pull request checks"),
            ("gh run view 99 --log-failed", "Reading CI logs", "Read CI logs"),
            ("python3 ~/.local/bin/whoop.py sync", "Checking WHOOP data", "Checked WHOOP data"),
            ("food.py today --json", "Checking the nutrition log", "Checked the nutrition log"),
            ("/Users/rowan/.local/bin/pill-card send-file --to owner --file a.png", "Sending a card", "Sent a card"),
            ("uber rides status --json", "Checking Uber", "Checked Uber"),
            ("himalaya envelope list", "Checking email", "Checked email"),
            ("himalaya message read 4182", "Reading an email", "Read an email"),
            ("wacli messages list --chat x", "Reading WhatsApp messages", "Read WhatsApp messages"),
            ("imsg send --to x 'hi'", "Sending an iMessage", "Sent an iMessage"),
            ("apw pw get example.com me", "Getting a saved password", "Got a saved password"),
            ("mkdir -p out && cargo build -p pill-node", "Building pill-node", "Built pill-node"),
            ("mkdir -p out/x", "Creating a folder", "Created a folder"),
            ("bash -s <<'EOF'\nset -e\ncd pill\nexport X=1\ncargo test --locked -p pill-record --lib\nEOF", "Running pill-record tests", "Ran pill-record tests"),
            ("bash -c 'git status'", "Checking git status", "Checked git status"),
            ("./scripts/release.sh --dry-run", "Running release.sh", "Ran release.sh"),
            ("python3 - <<'PY'\nimport json\nPY", "Running a Python script", "Ran a Python script"),
            ("sudo -S -p '' launchctl list", "Running command", "Ran command"),
            ("frobnicate --all | tee out.log", "Running command", "Ran command"),
            ("echo hi", "Running command", "Ran command"),
        ] {
            assert_eq!(exec(command), both(active, done), "{command}");
        }
    }

    #[test]
    fn a_pure_sleep_is_internal() {
        let wait = says(json!({ "kind": "exec", "command": "sleep 30" }));
        assert_eq!((wait.active.as_str(), wait.done.as_str(), wait.visibility, wait.category), ("Waiting", "Waited", ActionVisibility::Internal, ActionCategory::Run));
        assert!(!says(json!({ "kind": "exec", "command": "sleep 5 && curl https://x.dev" })).is_internal());
    }

    #[test]
    fn code_mode_reads_its_intent_or_its_first_tool() {
        let code = |code: &str| says(json!({ "kind": "unknown", "name": "codemode", "input": { "code": code } }));
        let intent = code("// List the open items\nconst rows = await tools.record_rows({collection: \"items\"});");
        assert_eq!((intent.active.as_str(), intent.done.as_str(), intent.tool_id.as_str()), ("Listing the open items", "Listed the open items", "codemode"));
        let first = code("const rows = await tools.wiki_read({slug: \"rules\"});\nreturn rows;");
        assert_eq!((first.active.as_str(), first.category), ("Reading the wiki", ActionCategory::Wiki));
        let lookup = code("return ALL_TOOLS.filter(t => t.name.includes('board'));");
        assert_eq!((lookup.done.as_str(), lookup.visibility), ("Checked available tools", ActionVisibility::Internal));
        assert_eq!(code("let x = 1 + 2;\nreturn x;").done, "Ran code");
    }

    /// Every harness's Code Mode tool is read from its script before its
    /// steps are seen; an `exec` only with a script, a command never.
    #[test]
    fn every_code_mode_tool_reads_its_script_and_a_command_stays_a_command() {
        let code = |name: &str, code: &str| says(json!({ "kind": "unknown", "name": name, "input": { "code": code } }));
        for name in ["codemode", "execute", "REPL", "Poll", "code_mode", "exec"] {
            let said = code(name, "let x = 1;");
            assert_eq!((said.done.as_str(), said.tool_id.as_str()), ("Ran code", name), "{name}");
        }
        let script = says(json!({ "kind": "unknown", "name": "execute", "input": { "script": "await tools.pill.wiki_read({ slug: 'rules' })" } }));
        assert_eq!((script.active.as_str(), script.category), ("Reading the wiki", ActionCategory::Wiki), "a namespaced Pill tool, under `script`");
        let file = code("codemode", "const text = await Bun.file('docs/notes.md').text();");
        assert_eq!((file.done.as_str(), file.category), ("Read notes.md", ActionCategory::Read));
        for discovery in ["return api()", "await search('board')", "await searchTools('x')", "describeTool('a')", "await describeNamespace('pill')"] {
            let said = code("codemode", discovery);
            assert_eq!((said.done.as_str(), said.visibility), ("Checked available tools", ActionVisibility::Internal), "{discovery}");
        }
        assert_eq!(code("codemode", "return text.search('x')").done, "Ran code", "a method is no lookup");
        let shell = says(json!({ "kind": "unknown", "name": "exec", "input": { "command": "ls" } }));
        assert_ne!(shell.done, "Ran code", "an `exec` with no script is no Code Mode call");
        let command = says(json!({ "kind": "exec", "command": "ls" }));
        assert_eq!(command.tool_id, "exec", "a shell command keeps its own name");
        assert_ne!(command.done, "Ran code", "and is said as the command it is");
    }

    /// A Code Mode call is said by the steps its script was seen to take.
    #[test]
    fn a_code_mode_call_is_said_by_its_steps() {
        let step = |active: &str, done: &str, category: ActionCategory, internal: bool| ObservedStep { active: active.into(), done: done.into(), category, internal, integration: None };
        assert_eq!(code_mode_observed(&[], "codemode"), None, "no step yet: its script says it");
        let one = code_mode_observed(&[step("Reading Thread.tsx", "Read Thread.tsx", ActionCategory::Read, false), step("Looking up tools", "Looked up tools", ActionCategory::Search, true)], "codemode").unwrap();
        assert_eq!((one.active.as_str(), one.done.as_str(), one.category, one.visibility, one.tool_id.as_str()), ("Reading Thread.tsx", "Read Thread.tsx", ActionCategory::Read, ActionVisibility::Normal, "codemode"));
        let reads = |n: usize| (0..n).map(|i| step(&format!("Reading f{i}.rs"), &format!("Read f{i}.rs"), ActionCategory::Read, false));
        let two: Vec<_> = reads(3).chain([step("Checking git status", "Checked git status", ActionCategory::Run, false)]).collect();
        let said = code_mode_observed(&two, "execute").unwrap();
        assert_eq!((said.active.as_str(), said.done.as_str(), said.category), ("Reading 3 files and checking git status", "Read 3 files and checked git status", ActionCategory::Read));
        let many = vec![
            step("Reading a", "Read a", ActionCategory::Read, false),
            step("Posting to #x", "Posted to #x", ActionCategory::Board, false),
            step("Filing an item", "Filed an item", ActionCategory::Task, false),
            step("Filing another", "Filed another", ActionCategory::Task, false),
        ];
        let said = code_mode_observed(&many, "REPL").unwrap();
        assert_eq!((said.done.as_str(), said.category), ("Ran 4 workspace actions", ActionCategory::Task), "the kind most are");
        let board = vec![step("Posting to #x", "Posted to #x", ActionCategory::Board, false), step("Replying on #x", "Replied on #x", ActionCategory::Board, false)];
        assert_eq!(code_mode_observed(&board, "codemode").unwrap().done, "Ran 2 workspace actions");
        let lookups = vec![step("Looking up tools", "Looked up tools", ActionCategory::Search, true), step("Looking up tools", "Looked up tools", ActionCategory::Search, true)];
        let said = code_mode_observed(&lookups, "codemode").unwrap();
        assert_eq!((said.done.as_str(), said.visibility), ("Checked available tools", ActionVisibility::Internal));
        let renew = code_mode_observed(&[step("Keeping the claim", "Kept the claim", ActionCategory::Task, true)], "codemode").unwrap();
        assert_eq!((renew.done.as_str(), renew.visibility), ("Kept the claim", ActionVisibility::Internal), "plumbing alone is plumbing");
        assert_eq!(lower_first("GitHub issues"), "GitHub issues");
        assert_eq!(lower_first("Checked git status"), "checked git status");
        assert_eq!(lower_first("URL fetched"), "URL fetched");
        assert_eq!(lower_first("OpenCode"), "OpenCode");
        assert_eq!(lower_first("A"), "a");
        assert_eq!(lower_first(""), "");
    }

    #[test]
    fn pill_tools_read_from_their_arguments() {
        let pill = |tool: &str, input: Value| says(json!({ "kind": "mcp", "server": "pill", "tool": tool, "input": input }));
        let cases = [
            (pill("board_read", json!({ "channel": "waves/active" })), "Reading #waves/active", "Read #waves/active", ActionCategory::Board, "board_read"),
            (pill("board_read", json!({ "thread": 13436, "view": "full" })), "Reading board thread #13436", "Read board thread #13436", ActionCategory::Board, "board_read"),
            (pill("board_read", json!({})), "Reading agent board", "Read agent board", ActionCategory::Board, "board_read"),
            (pill("board_post", json!({ "channel": "waves/active", "body": "x" })), "Posting to #waves/active", "Posted to #waves/active", ActionCategory::Board, "board_post"),
            (pill("board_reply", json!({ "thread": 13436, "body": "x" })), "Replying on board #13436", "Replied on board #13436", ActionCategory::Board, "board_reply"),
            (
                pill("wiki_read", json!({ "slug": "architecture/action-language" })),
                "Reading wiki architecture/action-language",
                "Read wiki architecture/action-language",
                ActionCategory::Wiki,
                "wiki_read",
            ),
            (pill("wiki_write", json!({ "slug": "rules" })), "Updating wiki rules", "Updated wiki rules", ActionCategory::Wiki, "wiki_write"),
            (
                pill("item_file", json!({ "title": "Fix the drawer", "outcome": "out_01M9D36J8FN91HZWKXSJH465TX" })),
                "Filing task \"Fix the drawer\"",
                "Filed task \"Fix the drawer\"",
                ActionCategory::Task,
                "item_file",
            ),
            (pill("item_claim", json!({ "item": "itm_01M9QJ40G6HNJ6KXHKN9D9JY7S" })), "Claiming a task", "Claimed a task", ActionCategory::Task, "item_claim"),
            (pill("thread_create", json!({ "title": "Review AN-2" })), "Starting thread \"Review AN-2\"", "Started thread \"Review AN-2\"", ActionCategory::Thread, "thread_create"),
            (pill("ask_raise", json!({ "title": "Ship it?" })), "Raising Inbox ask", "Raised Inbox ask", ActionCategory::Message, "ask_raise"),
            (pill("notice_post", json!({})), "Posting Inbox notice", "Posted Inbox notice", ActionCategory::Message, "notice_post"),
            (pill("deliverable_register", json!({ "title": "Spec" })), "Creating deliverable \"Spec\"", "Created deliverable \"Spec\"", ActionCategory::Edit, "deliverable_register"),
            (
                pill("deliverable_register", json!({ "deliverable": "del_01M9QJ40G6HNJ6KXHKN9D9JY7S", "outcome": "out_01M9D36J8FN91HZWKXSJH465TX" })),
                "Linking deliverable to an outcome",
                "Linked deliverable to an outcome",
                ActionCategory::Edit,
                "deliverable_register",
            ),
            (pill("deliverable_register", json!({ "deliverable": "del_01M9QJ40G6HNJ6KXHKN9D9JY7S" })), "Reading deliverable", "Read deliverable", ActionCategory::Read, "deliverable_register"),
            (pill("deliverable_register", json!({ "deliverable": " ", "name": "plan.md" })), "Creating deliverable \"plan.md\"", "Created deliverable \"plan.md\"", ActionCategory::Edit, "deliverable_register"),
            (pill("deliverable_inspect", json!({})), "Reading deliverable", "Read deliverable", ActionCategory::Read, "deliverable_inspect"),
            (pill("record_rows", json!({ "collection": "items" })), "Checking tasks", "Checked tasks", ActionCategory::Search, "record_rows"),
            (pill("record_rows", json!({ "collection": "nodes" })), "Checking machines", "Checked machines", ActionCategory::Search, "record_rows"),
            (pill("record_rows", json!({ "collection": "pages" })), "Checking deliverables", "Checked deliverables", ActionCategory::Search, "record_rows"),
            (pill("recall_search", json!({ "query": "deploy cadence" })), "Searching Memory for deploy cadence", "Searched Memory for deploy cadence", ActionCategory::Memory, "recall_search"),
            (pill("files_grep", json!({ "query": "fn main", "path": "~/src" })), "Searching for fn main", "Searched for fn main", ActionCategory::Search, "files_grep"),
            (pill("files_grep", json!({ "path": "~/src" })), "Searching files", "Searched files", ActionCategory::Search, "files_grep"),
            (pill("files_write_on_node", json!({ "node": "MacBook", "path": "~/notes/plan.md", "content": "x" })), "Writing plan.md", "Wrote plan.md", ActionCategory::Edit, "files_write_on_node"),
            (pill("files_write_on_node", json!({})), "Writing file", "Wrote file", ActionCategory::Edit, "files_write_on_node"),
            (pill("files_edit_on_node", json!({ "path": "/srv/app/router.rs", "old_text": "a", "new_text": "b" })), "Editing router.rs", "Edited router.rs", ActionCategory::Edit, "files_edit_on_node"),
            (pill("files_move_on_node", json!({ "from": "~/a/draft.md", "to": "~/b/final.md" })), "Moving draft.md", "Moved draft.md", ActionCategory::Edit, "files_move_on_node"),
            (pill("files_send_to_node", json!({ "node": "MacBook", "from": "dist/app.zip", "path": "~/Downloads/app.zip" })), "Sending app.zip", "Sent app.zip", ActionCategory::Edit, "files_send_to_node"),
            (pill("files_delete_on_node", json!({ "path": "~/tmp/old.log" })), "Deleting old.log", "Deleted old.log", ActionCategory::Edit, "files_delete_on_node"),
            (pill("files_mkdir_on_node", json!({ "path": "~/notes/2027" })), "Creating folder 2027", "Created folder 2027", ActionCategory::Edit, "files_mkdir_on_node"),
            (pill("files_mkdir_on_node", json!({})), "Creating a folder", "Created a folder", ActionCategory::Edit, "files_mkdir_on_node"),
            (
                pill("job_start", json!({ "command": "bash -s <<'EOF'\ncd pill\ncargo test -p pill-node --lib entries\nEOF", "sandbox": {} })),
                "Running pill-node tests in sandbox",
                "Ran pill-node tests in sandbox",
                ActionCategory::Run,
                "job_start",
            ),
            (pill("job_start", json!({ "command": "./scripts/check.sh", "sandbox": {} })), "Running check.sh in sandbox", "Ran check.sh in sandbox", ActionCategory::Run, "job_start"),
            (pill("job_start", json!({ "command": "frob", "sandbox": {} })), "Starting sandbox job", "Started sandbox job", ActionCategory::Run, "job_start"),
            (pill("tool_run", json!({ "name": "item_file", "args": { "title": "X" } })), "Filing task \"X\"", "Filed task \"X\"", ActionCategory::Task, "item_file"),
            // No template: the hub's own words, in both tenses.
            (pill("sidebar_page_pin", json!({})), "Pinning a View to the sidebar", "Pinned a View to the sidebar", ActionCategory::Other, "sidebar_page_pin"),
            (pill("note_add", json!({})), "Adding a note to a deliverable", "Added a note to a deliverable", ActionCategory::Edit, "note_add"),
            // Not even the hub's words: its name in words.
            (pill("frob_widget", json!({})), "Using frob widget", "Used frob widget", ActionCategory::Other, "frob_widget"),
        ];
        for (said, active, done, category, tool_id) in cases {
            assert_eq!((said.active.as_str(), said.done.as_str(), said.category, said.tool_id.as_str()), (active, done, category, tool_id));
            clean(&said.active);
            clean(&said.done);
        }
        for internal in ["item_renew", "thread_register", "wait_on_background", "tool_find", "board_watch"] {
            assert!(pill(internal, json!({})).is_internal(), "{internal}");
        }
        assert!(!pill("item_file", json!({})).is_internal());
    }

    /// Antigravity names Pill's tools without their server, sometimes still
    /// as `Running <tool>`: each reads as the tool it is.
    #[test]
    fn stripped_calls_read_as_their_tool() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        let read = unknown("board_read", json!({ "channel": "dev/hub" }));
        assert_eq!((read.active.as_str(), read.tool_id.as_str(), read.category), ("Reading #dev/hub", "board_read", ActionCategory::Board));
        let running = unknown("Running wiki_read", json!({ "slug": "rules" }));
        assert_eq!((running.done.as_str(), running.tool_id.as_str()), ("Read wiki rules", "wiki_read"));
        let run = unknown("tool_run", json!({ "name": "item_file", "args": { "title": "Y" } }));
        assert_eq!((run.done.as_str(), run.tool_id.as_str()), ("Filed task \"Y\"", "item_file"));
        let schedule = unknown("Running schedule", json!({ "toolSummary": "Check back on the build" }));
        assert_eq!((schedule.active.as_str(), schedule.done.as_str(), schedule.category), ("Checking back on the build", "Checked back on the build", ActionCategory::Task));
        let plain = unknown("Running schedule", json!({}));
        assert_eq!(plain.done, "Scheduled a check-in");
        let dia = unknown("dia_navigate", json!({ "url": "https://hub.tail/inbox" }));
        assert_eq!((dia.done.as_str(), dia.category, dia.tool_id.as_str()), ("Opened hub.tail", ActionCategory::Browser, "mcp:dia:dia_navigate"));
        let perplexity = unknown("perplexity_search", json!({ "query": "rust let chains" }));
        assert_eq!((perplexity.done.as_str(), perplexity.category), ("Searched the web for rust let chains", ActionCategory::Web));
        let claude_mcp = unknown("mcp__github__search_code", json!({}));
        assert_eq!((claude_mcp.done.as_str(), claude_mcp.tool_id.as_str()), ("Used GitHub: search code", "mcp:github:search_code"));
        // A free title is tensed; a name is said in words.
        assert_eq!(unknown("Running the migration", json!({})).done, "Ran the migration");
        assert_eq!(unknown("frobWidget", json!({})).done, "Used frob widget");
        // A spawn keeps the name a client knows it by.
        let spawn = unknown("Agent: Scan the repo", json!({ "description": "Scan the repo" }));
        assert_eq!((spawn.active.as_str(), spawn.done.as_str(), spawn.category), ("Agent: Scan the repo", "Agent: Scan the repo", ActionCategory::Agent));
    }

    /// Antigravity names Pill's tools with their server put on as a prefix
    /// (`pill_board_read`): each reads as the tool it names, but a tool
    /// whose own name starts so (`pill_router_connect`) and a name no tool
    /// has keep theirs.
    #[test]
    fn pill_prefixed_calls_read_as_their_tool() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        let read = unknown("pill_board_read", json!({ "channel": "dev/hub" }));
        assert_eq!((read.active.as_str(), read.tool_id.as_str(), read.category), ("Reading #dev/hub", "board_read", ActionCategory::Board));
        let claim = unknown("pill_item_claim", json!({ "item": "itm_01M9QJ40G6HNJ6KXHKN9D9JY7S" }));
        assert_eq!((claim.done.as_str(), claim.tool_id.as_str(), claim.category), ("Claimed a task", "item_claim", ActionCategory::Task));
        let renew = unknown("pill_item_renew", json!({ "item": "itm_01M9QJ40G6HNJ6KXHKN9D9JY7S" }));
        assert_eq!(renew.tool_id, "item_renew");
        assert!(renew.is_internal(), "its renewal is plumbing");
        let running = unknown("Running pill_wiki_read", json!({ "slug": "rules" }));
        assert_eq!((running.done.as_str(), running.tool_id.as_str()), ("Read wiki rules", "wiki_read"));
        // The lookup and the runner, the tool it runs read as itself.
        let find = unknown("pill_tool_find", json!({ "query": "board" }));
        assert_eq!(find.tool_id, "tool_find");
        assert!(find.is_internal(), "a lookup is plumbing");
        let run = unknown("pill_tool_run", json!({ "name": "item_file", "args": { "title": "Y" } }));
        assert_eq!((run.done.as_str(), run.tool_id.as_str()), ("Filed task \"Y\"", "item_file"));
        // A tool with only the hub's words for it.
        let pin = unknown("pill_sidebar_page_pin", json!({}));
        assert_eq!((pin.done.as_str(), pin.tool_id.as_str()), ("Pinned a View to the sidebar", "sidebar_page_pin"));
        // A tool whose own name starts with the prefix keeps it, though
        // what is left has the hub's words (`router_connect`, labeled by
        // `Who`): the name as sent is served, so it is never stripped. One
        // sent with the prefix twice loses one.
        let router = unknown("pill_router_connect", json!({ "url": "https://r" }));
        assert_eq!((router.done.as_str(), router.tool_id.as_str()), ("Used pill router connect", "pill_router_connect"));
        assert_eq!(unknown("pill_pill_router_connect", json!({ "url": "https://r" })).tool_id, "pill_router_connect");
        // A name no tool has is never taken for one.
        assert_eq!(unknown("pill_made_up_tool", json!({})).tool_id, "pill_made_up_tool");
        // A server's lazy lookup stays a lookup.
        let lookup = unknown("pill_search_tools", json!({ "query": "board" }));
        assert_eq!((lookup.done.as_str(), lookup.tool_id.as_str()), ("Looked up tools", "pill_search_tools"));
        assert!(lookup.is_internal());
    }

    /// Antigravity's other spellings of a Pill tool (its eager `Run
    /// mcp_pill_<tool>` title, `mcp_pill_`, `pill.`, `pill:`) and a `pill`
    /// server call whose tool keeps the prefix all read as the tool itself:
    /// its words, its kind, its own id, never `Using pill thread create`.
    #[test]
    fn antigravity_spellings_of_a_pill_tool_read_as_the_tool() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        let mcp = |server: &str, tool: &str, input: Value| says(json!({ "kind": "mcp", "server": server, "tool": tool, "input": input }));
        let started = |said: &NarratedAction| (said.active.clone(), said.done.clone(), said.category, said.tool_id.clone());
        let want = ("Starting thread \"Review\"".to_owned(), "Started thread \"Review\"".to_owned(), ActionCategory::Thread, "thread_create".to_owned());
        let input = json!({ "title": "Review" });
        for name in ["pill_thread_create", "mcp_pill_thread_create", "pill.thread_create", "pill:thread_create", "Run mcp_pill_thread_create", "Run pill_thread_create", "Running pill_thread_create", "Calling mcp_pill_thread_create", "mcp__pill__thread_create", "pill_pill_thread_create"] {
            assert_eq!(started(&unknown(name, input.clone())), want, "{name}");
        }
        for tool in ["thread_create", "pill_thread_create", "mcp_pill_thread_create", "pill.thread_create"] {
            assert_eq!(started(&mcp("pill", tool, input.clone())), want, "pill: {tool}");
        }
        // The lazy call through `tool_run`, its name prefixed, and the
        // runner itself prefixed (M2): every spelling unwraps to the tool.
        let run = mcp("pill", "tool_run", json!({ "name": "mcp_pill_thread_create", "args": { "title": "Review" } }));
        assert_eq!(started(&run), want);
        for runner in ["mcp_pill_tool_run", "pill:tool_run", "pill_tool_run", "mcp_pill_call_tool"] {
            for named in ["thread_create", "mcp_pill_thread_create", "pill:thread_create"] {
                let run = mcp("pill", runner, json!({ "name": named, "args": { "title": "Review" } }));
                assert_eq!(started(&run), want, "{runner} of {named}");
            }
        }
        // A tool with only the hub's words, through the eager prefix.
        let pin = unknown("Run mcp_pill_sidebar_page_pin", json!({}));
        assert_eq!((pin.done.as_str(), pin.tool_id.as_str()), ("Pinned a View to the sidebar", "sidebar_page_pin"));
        // A served name of its own, computer use's server and a name no tool
        // has keep theirs.
        assert_eq!(unknown("Run pill_router_connect", json!({ "url": "https://r" })).tool_id, "pill_router_connect");
        assert_eq!(mcp("pill", "pill_router_connect", json!({ "url": "https://r" })).tool_id, "pill_router_connect");
        assert_eq!(unknown("mcp_pill_made_up_tool", json!({})).tool_id, "mcp_pill_made_up_tool");
        // Antigravity CLI's eager names on the servers it runs with.
        let click = unknown("Run mcp_pill_cua_click", json!({ "label": "Save", "app": "Safari" }));
        assert_eq!((click.done.as_str(), click.category, click.tool_id.as_str()), ("Clicked \"Save\" in Safari", ActionCategory::Browser, "mcp:pill_cua:click"));
        assert_eq!(unknown("mcp_dia_dia_navigate", json!({ "url": "https://pill.dev" })).tool_id, "mcp:dia:dia_navigate");
        let search = unknown("Run mcp_perplexity_perplexity_search", json!({ "query": "acp" }));
        assert_eq!(search.tool_id, "mcp:perplexity:perplexity_search");
        assert_ne!(search.category, ActionCategory::Other);
        // `Run` with words after it is a title, never a tool name; nor is
        // one word after it that is no eager MCP name (M3).
        assert_eq!(unknown("Run the tests", json!({})).tool_id, "unknown");
        let tests = unknown("Run tests", json!({}));
        assert_eq!(tests.tool_id, "unknown");
        assert_eq!(tests.done, "Ran tests");
        assert_eq!(unknown("Run board_read", json!({})).tool_id, "unknown");
    }

    /// A call that reaches its tool through `tool_run` by another name
    /// (`pill_call_tool`, `call_tool`) reads as the Pill tool it runs, even
    /// one with no template and no hub's words: its name in words, its
    /// family's kind and its own id, never the runner's.
    #[test]
    fn calls_through_run_read_as_the_pill_tool_they_run() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        let input = json!({ "name": "deliverable_provider_status", "args": { "provider": "x" } });
        assert!(crate::tools::runs("pill_call_tool", &input).through_run());
        assert!(pill_template("deliverable_provider_status", &json!({})).is_none(), "no template to read it by");
        assert!(hub_label("deliverable_provider_status", &json!({}), &Who).is_none(), "no hub's words to read it by");
        for name in ["pill_call_tool", "call_tool", "Running call_tool"] {
            let run = unknown(name, input.clone());
            assert_eq!(
                (run.active.as_str(), run.done.as_str(), run.category, run.tool_id.as_str()),
                ("Using deliverable provider status", "Used deliverable provider status", ActionCategory::Edit, "deliverable_provider_status"),
                "{name}"
            );
        }
        // Through `tool_run` of `tool_run`, the tool at the end.
        let nested = unknown("pill_call_tool", json!({ "name": "tool_run", "args": { "name": "deliverable_provider_status", "args": {} } }));
        assert_eq!(nested.tool_id, "deliverable_provider_status");
    }

    #[test]
    fn native_tools_and_plumbing() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        for (name, done, category, internal) in [
            ("ToolSearch", "Looked up tools", ActionCategory::Search, true),
            ("ListAgents", "Checked subagents", ActionCategory::Agent, true),
            ("manage_subagents", "Checked subagents", ActionCategory::Agent, true),
            ("SendMessage", "Messaged a subagent", ActionCategory::Agent, false),
            ("TaskStop", "Stopped a background task", ActionCategory::Run, false),
            ("ask_question", "Asked a question", ActionCategory::Message, false),
            ("generate_image", "Generated an image", ActionCategory::Media, false),
            ("ScheduleWakeup", "Scheduled a wake-up", ActionCategory::Task, true),
        ] {
            let said = unknown(name, json!({}));
            assert_eq!((said.done.as_str(), said.category, said.is_internal()), (done, category, internal), "{name}");
        }
        let skill = unknown("Skill", json!({ "skill": "clean-copy" }));
        assert_eq!((skill.done.as_str(), skill.is_internal()), ("Loaded the clean copy skill", true));
        let wait = unknown("Monitor", json!({ "command": "until [ -f x ]; do sleep 5; done" }));
        assert!(wait.is_internal());
        let monitor = unknown("Monitor", json!({ "command": "tail -f x", "description": "Watch the deploy" }));
        assert_eq!((monitor.active.as_str(), monitor.is_internal()), ("Watching the deploy", false));
    }

    #[test]
    fn engine_and_third_party_tools() {
        let mcp = |server: &str, tool: &str, input: Value| says(json!({ "kind": "mcp", "server": server, "tool": tool, "input": input }));
        let start = mcp("zeron", "create_chat", json!({}));
        assert_eq!((start.active.as_str(), start.done.as_str(), start.category), ("Starting another thread", "Started another thread", ActionCategory::Thread));
        assert_eq!(mcp("zeron", "list_devices", json!({})).done, "Listed machines");
        assert!(mcp("zeron", "wait_on_background", json!({})).is_internal());
        let query = mcp("betterstack", "query", json!({}));
        assert_eq!((query.done.as_str(), query.category, query.tool_id.as_str()), ("Queried Better Stack", ActionCategory::Search, "mcp:betterstack:query"));
        let lookup = mcp("betterstack", "search_tools", json!({}));
        assert_eq!((lookup.done.as_str(), lookup.is_internal()), ("Looked up Better Stack tools", true));
        assert!(mcp("linear", "linear_search_tools", json!({})).is_internal());
        assert_eq!(mcp("github", "search_code", json!({})).active, "Using GitHub: search code");
        assert_eq!(mcp("my-server", "listIssues", json!({})).done, "Used My Server: list issues");
        assert_eq!(mcp("flighty", "add_flight", json!({})).done, "Added a flight");
        assert_eq!(mcp("inbody", "list_scans", json!({})).category, ActionCategory::Integration);
        let click = mcp("pill_cua", "click", json!({ "label": "Save", "app": "Safari" }));
        assert_eq!((click.active.as_str(), click.done.as_str(), click.category), ("Clicking \"Save\" in Safari", "Clicked \"Save\" in Safari", ActionCategory::Browser));
    }

    #[test]
    fn tenses_round_trip() {
        for (phrase, active, done) in [
            ("Run the tests", "Running the tests", "Ran the tests"),
            ("Ran the tests", "Running the tests", "Ran the tests"),
            ("Running the tests", "Running the tests", "Ran the tests"),
            ("Updating the docs", "Updating the docs", "Updated the docs"),
            ("Updated the docs", "Updating the docs", "Updated the docs"),
            ("Stopping the server", "Stopping the server", "Stopped the server"),
            ("Applying the fix", "Applying the fix", "Applied the fix"),
            ("Applied the fix", "Applying the fix", "Applied the fix"),
            ("Making a card", "Making a card", "Made a card"),
            ("Use the cache", "Using the cache", "Used the cache"),
            ("Double-clicked in Safari", "Double-clicking in Safari", "Double-clicked in Safari"),
            ("Went to github.com", "Going to github.com", "Went to github.com"),
            ("Opened github.com", "Opening github.com", "Opened github.com"),
            ("Finish a sign-in", "Finishing a sign-in", "Finished a sign-in"),
            ("Promote to Deliverable", "Promoting to Deliverable", "Promoted to Deliverable"),
            ("Disconnect an integration", "Disconnecting an integration", "Disconnected an integration"),
            ("End an Allow once grant now", "Ending an Allow once grant now", "Ended an Allow once grant now"),
            ("Runs the suite", "Running the suite", "Ran the suite"),
            ("Looked at the screen", "Looking at the screen", "Looked at the screen"),
        ] {
            assert_eq!(tensed(phrase), Some(both(active, done)), "{phrase}");
        }
        assert_eq!(tensed("Agent: Scan"), None);
        assert_eq!(tensed("Postgres in prod"), None);
        assert_eq!(settle("Reading blocks.ts"), "Read blocks.ts");
        assert_eq!(settle("Promoting to Deliverable"), "Promoted to Deliverable");
        assert_eq!(settle("Running pill-node tests in sandbox"), "Ran pill-node tests in sandbox");
        assert_eq!(settle("Agent: Scan the repo"), "Agent: Scan the repo");
        assert_eq!(settle("Read blocks.ts"), "Read blocks.ts");
    }

    #[test]
    fn labels_are_tidy() {
        let long = format!("Reading {}", "a ".repeat(100));
        assert!(tidy(&long).chars().count() <= MAX_LABEL_CHARS);
        assert!(tidy(&long).ends_with('\u{2026}'));
        assert_eq!(tidy("Read a \u{b7} b"), "Read a, b");
        assert_eq!(tidy("Ran `cargo` for thr_01M9VDFV9BV3NM43KQ391D5CC7\nmore"), "Ran cargo", "no word left leading to the id");
        assert_eq!(tidy("Filed task \"thr_01M9VDFV9BV3NM43KQ391D5CC7\""), "Filed task");
        assert_eq!(tidy("Searched for thr_01M9VDFV9BV3NM43KQ391D5CC7 in x"), "Searched for in x", "only a trailing word is dropped");
        let said = pair(json!({ "kind": "search", "pattern": format!("line one\n{}", "x".repeat(300)) }));
        assert_eq!(said, both("Searching for line one", "Searched for line one"));
        for call in [json!({ "kind": "exec", "command": "" }), json!({ "kind": "mcp", "server": "", "tool": "" }), json!({ "kind": "unknown", "name": "" }), json!({})] {
            let said = says(call.clone());
            clean(&said.active);
            clean(&said.done);
        }
    }

    /// Redirects, heredoc bodies and subshells never reach a label: what is
    /// written to a file reads as a write, a body given to a program is no
    /// command, and `2>/dev/null` is never a file read.
    #[test]
    fn redirects_heredocs_and_subshells_read_as_what_they_do() {
        for (command, active, done) in [
            ("cat src/a.rs 2>/dev/null", "Reading a.rs", "Read a.rs"),
            ("ls -la pill/crates 2>/dev/null", "Listing crates", "Listed crates"),
            ("head -n 40 notes.md 2>&1 | tail", "Reading notes.md", "Read notes.md"),
            ("sed -n '1,80p' entries.rs 2>/dev/null", "Reading entries.rs", "Read entries.rs"),
            ("tail -f run.log 2>&1", "Watching run.log", "Watched run.log"),
            ("cat > /tmp/notes.md <<'EOF'\nsome text\ngit push\nEOF", "Writing notes.md", "Wrote notes.md"),
            ("cat <<'EOF' > out.md\n# Title\nEOF", "Writing out.md", "Wrote out.md"),
            ("cat >> log.txt < in.txt", "Writing log.txt", "Wrote log.txt"),
            ("tee f.txt <<EOF\ngit push origin main\nEOF", "Writing f.txt", "Wrote f.txt"),
            ("echo done > status.txt", "Writing status.txt", "Wrote status.txt"),
            ("echo hi | tee -a out.log", "Writing out.log", "Wrote out.log"),
            ("(cd x && cargo test -p y)", "Running y tests", "Ran y tests"),
            ("cargo test -p pill-node &> /tmp/test.log", "Running pill-node tests", "Ran pill-node tests"),
            ("grep '>' notes.md", "Searching for >", "Searched for >"),
            ("python3 - <<'PY'\nimport subprocess\nsubprocess.run(['git', 'push'])\nPY", "Running a Python script", "Ran a Python script"),
            ("bash -s <<'EOF'\nset -e\ncd pill\ncargo test --locked -p pill-hub --lib tools\nEOF", "Running pill-hub tests", "Ran pill-hub tests"),
            ("ssh box <<EOF\ngit status\nEOF", "Connecting to a machine", "Connected to a machine"),
        ] {
            assert_eq!(exec(command), both(active, done), "{command}");
        }
        assert_eq!(says(json!({ "kind": "exec", "command": "cat > notes.md <<EOF\nx\nEOF" })).category, ActionCategory::Edit, "a write is an edit");
    }

    /// The splitter and the redirect reader agree with the app's
    /// (`client/app/src/thread/actionFile.ts`): `>|` is one redirect, never a
    /// pipe; a redirect with no target writes nothing; a lone `&` ends its
    /// command (`|&` is a pipe); and a word is a redirect only when it begins
    /// unquoted and with no `\` (`2>"err.log"` is one, `\>` is not).
    #[test]
    fn shell_splitting_matches_the_apps_file_open() {
        for (command, active, done) in [
            // `>|`: one redirect; what follows a `;` is its own command.
            ("cat a.ts >| out.txt", "Writing out.txt", "Wrote out.txt"),
            ("cat a.ts >|out.txt", "Writing out.txt", "Wrote out.txt"),
            ("echo hi >| status.txt && cargo test -p y", "Running y tests", "Ran y tests"),
            // No target: nothing written, the read said.
            ("cat a.ts >|", "Reading a.ts", "Read a.ts"),
            ("cat a.ts >", "Reading a.ts", "Read a.ts"),
            // A redirect begins unquoted: its target may be quoted.
            ("cat a.ts 2>\"err.log\"", "Reading a.ts", "Read a.ts"),
            ("echo x >\"out.md\"", "Writing out.md", "Wrote out.md"),
            ("cat a.ts \\> b.ts", "Reading b.ts", "Read b.ts"),
            // A lone `&`: the job sent to the background, then the next command.
            ("cat a.ts & cat b/a.ts", "Reading a.ts", "Read a.ts"),
            ("sleep 5 & cargo test -p y", "Running y tests", "Ran y tests"),
            ("cargo test -p y 2>&1 &", "Running y tests", "Ran y tests"),
            ("cargo test -p y &>/dev/null", "Running y tests", "Ran y tests"),
            ("cargo test -p y |& tail -3", "Running y tests", "Ran y tests"),
        ] {
            assert_eq!(exec(command), both(active, done), "{command}");
        }
        assert_eq!(pipelines("cat a.ts >| out.txt; cat b.ts"), vec![vec!["cat a.ts >| out.txt".to_owned()], vec!["cat b.ts".to_owned()]]);
        assert_eq!(pipelines("cat a.ts & cat b/a.ts"), vec![vec!["cat a.ts".to_owned()], vec!["cat b/a.ts".to_owned()]]);
        assert_eq!(pipelines("a 2>&1 | b |& c &"), vec![vec!["a 2>&1".to_owned(), "b".to_owned(), "c".to_owned()]]);
        assert_eq!(pipelines("a <&0 && b"), vec![vec!["a <&0".to_owned()], vec!["b".to_owned()]]);
        assert_eq!(pipelines("echo '&' \\& x"), vec![vec!["echo '&' \\& x".to_owned()]]);
        assert_eq!(words_of("2>\"err.log\" \\>x '>'y"), vec![("2>err.log".to_owned(), true), (">x".to_owned(), false), (">y".to_owned(), false)]);
    }

    /// A file written is a preamble to the work a command goes on to do,
    /// yet said over a lesser part (a folder made).
    #[test]
    fn a_write_yields_to_the_work_that_follows_it() {
        for (command, active, done) in [
            ("echo x > f && cargo test -p y", "Running y tests", "Ran y tests"),
            ("cat > run.sh <<'EOF'\nset -e\nmake\nEOF\nbash run.sh", "Running run.sh", "Ran run.sh"),
            ("printf 'a' > in.txt; python3 -m pytest", "Running Python tests", "Ran Python tests"),
            ("echo hi | tee out.log && git push", "Pushing changes", "Pushed changes"),
            ("mkdir -p d && cat > d/notes.md <<EOF\nx\nEOF", "Writing notes.md", "Wrote notes.md"),
            ("cat > a.md <<EOF\nx\nEOF\ncat > b.md <<EOF\ny\nEOF", "Writing a.md", "Wrote a.md"),
        ] {
            assert_eq!(exec(command), both(active, done), "{command}");
        }
    }

    /// A quoted `<<` opens no heredoc, and a heredoc given to a shell
    /// behind a wrapper, or piped on to one, is read as what it runs.
    #[test]
    fn heredocs_are_found_where_a_shell_finds_them() {
        assert_eq!(heredoc_delimiter("echo \"use << to append\" > f"), None);
        assert_eq!(heredoc_delimiter("echo 'a <<b' && cat <<EOF"), Some("EOF".to_owned()));
        assert_eq!(heredoc_delimiter("grep x <<< \"$y\""), None);
        assert_eq!(heredoc_delimiter("cat <<-'END' > f"), Some("END".to_owned()));
        // The lines after a quoted `<<` are commands still.
        assert_eq!(exec("echo \"use << to append\" > notes.md\ncargo test -p pill-node"), both("Running pill-node tests", "Ran pill-node tests"));
        for line in ["timeout 600 bash -s <<'EOF'", "sudo -u build bash <<EOF", "cat <<EOF | bash", "cat <<'EOF' | sudo sh -s", "FOO=1 env bash -s <<EOF"] {
            assert!(feeds_a_shell(line), "{line}");
        }
        assert!(feeds_a_shell("timeout -s KILL 60 bash -s <<'EOF'"), "a flag's value is no program");
        assert!(feeds_a_shell("timeout --kill-after 5 -s KILL 60 bash -s <<'EOF'"));
        for line in ["cat <<EOF > f", "python3 - <<'PY'", "cat <<EOF | tee f", "tee f <<EOF", "cat <<EOF || bash", "cat <<EOF || true | bash"] {
            assert!(!feeds_a_shell(line), "{line}");
        }
        assert_eq!(exec("timeout 600 bash -s <<'EOF'\ncd pill\ncargo test -p pill-hub\nEOF"), both("Running pill-hub tests", "Ran pill-hub tests"));
        assert_eq!(exec("cat <<'EOF' | bash\ncargo build -p pill-node\nEOF"), both("Building pill-node", "Built pill-node"));
        assert_eq!(exec("timeout -s KILL 60 bash -s <<'EOF'\ncd pill\ncargo test -p pill-hub\nEOF"), both("Running pill-hub tests", "Ran pill-hub tests"));
    }

    /// A command that runs a command that runs a command is read only so
    /// deep, and never overflows the stack in the merge's path.
    #[test]
    fn nested_commands_are_read_only_so_deep() {
        let deep = format!("{} cargo test", "uv run ".repeat(10_000));
        assert_eq!(exec(&deep), both("Running command", "Ran command"));
        assert_eq!(exec("uv run pytest -q"), both("Running Python tests", "Ran Python tests"));
        let quoted = "bash -c 'bash -c \"bash -c ls\"'";
        assert!(!exec(quoted).0.is_empty());
    }

    /// Antigravity's background tasks, a reassigned or waiting task and a
    /// playbook started read as what they do.
    #[test]
    fn hive_tools_say_what_they_do() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        assert_eq!(unknown("manage_task", json!({})).done, "Checked background tasks");
        assert_eq!(unknown("manage_task", json!({ "Action": "status" })).done, "Checked background tasks");
        assert_eq!(unknown("manage_task", json!({ "Action": "kill" })).done, "Stopped a background task");
        assert_eq!(unknown("manage_task", json!({ "Action": "send_input" })).done, "Sent input to a background task");
        assert_eq!(unknown("manage_task", json!({ "toolSummary": "Check the build task", "Action": "kill" })).done, "Checked the build task", "the model's words first");
        assert_eq!(unknown("TaskStop", json!({})).done, "Stopped a background task");
        let pill = |tool: &str, input: Value| says(json!({ "kind": "mcp", "server": "pill", "tool": tool, "input": input }));
        assert_eq!(pair(json!({ "kind": "mcp", "server": "pill", "tool": "item_hold", "input": {} })), both("Reassigning a task", "Reassigned a task"));
        assert_eq!(pill("item_wait", json!({})).done, "Made a task wait");
        assert_eq!(pill("playbook_file", json!({ "title": "Ship AN-3" })).done, "Started \"Ship AN-3\" from a playbook");
        assert_eq!(pill("playbook_file", json!({})).active, "Starting from a playbook");
        assert_eq!(pill("wiki_asset_upload", json!({})).done, "Uploaded a wiki picture");
        assert_eq!(unknown("CronCreate", json!({})).done, "Scheduled a recurring job");
    }

    /// Lookups and waits are plumbing however they arrive: a lookup with its
    /// server stripped, code mode whose call is plumbing behind an intent
    /// comment, a one-shot `schedule`, a `Monitor` that only sleeps.
    #[test]
    fn plumbing_stays_internal_however_it_arrives() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        for name in ["search_tools", "get_tool", "betterstack_search_tools", "Running search_tools"] {
            let said = unknown(name, json!({ "toolSummary": "Find the right tool" }));
            assert_eq!((said.done.as_str(), said.is_internal(), said.category), ("Looked up tools", true, ActionCategory::Search), "{name}");
        }
        let code = |code: &str| says(json!({ "kind": "unknown", "name": "codemode", "input": { "code": code } }));
        let lookup = code("// Find the board tools\nreturn ALL_TOOLS.filter(t => t.name.includes('board'));");
        assert_eq!((lookup.active.as_str(), lookup.is_internal(), lookup.category), ("Finding the board tools", true, ActionCategory::Search));
        let renew = code("// Keep the claim\nawait tools.item_renew({item: 'x'});");
        assert!(renew.is_internal(), "its call is plumbing");
        assert_eq!(renew.category, ActionCategory::Task);
        assert!(!code("// File the follow-up\nawait tools.item_file({title: 'x'});").is_internal());
        let wait = unknown("schedule", json!({ "DurationSeconds": 120, "toolSummary": "Wait for the build" }));
        assert_eq!((wait.active.as_str(), wait.is_internal()), ("Waiting for the build", true));
        assert!(!unknown("schedule", json!({ "CronExpression": "0 9 * * *", "DurationSeconds": 60 })).is_internal(), "a recurring one is work");
        let monitor = unknown("Monitor", json!({ "command": "while ! test -f x; do sleep 5; done", "description": "Wait for the file" }));
        assert_eq!((monitor.active.as_str(), monitor.is_internal()), ("Waiting for the file", true));
    }

    /// A computer-use tool reads as one with its server stripped, by a name
    /// only it has.
    #[test]
    fn stripped_computer_use_tools_read_as_themselves() {
        let unknown = |name: &str, input: Value| says(json!({ "kind": "unknown", "name": name, "input": input }));
        let click = unknown("click", json!({ "label": "Save", "app": "Safari" }));
        assert_eq!((click.done.as_str(), click.category, click.tool_id.as_str()), ("Clicked \"Save\" in Safari", ActionCategory::Browser, "mcp:pill_cua:click"));
        assert_eq!(unknown("get_window_state", json!({})).category, ActionCategory::Browser);
        assert_eq!(unknown("type", json!({})).tool_id, "type", "a bare word another harness may use is not taken for one");
        // A bare action word is computer use only given what computer use is.
        assert_eq!(unknown("click", json!({ "pid": 42, "element_token": "s0000002a:11" })).tool_id, "mcp:pill_cua:click");
        assert_eq!(unknown("scroll", json!({ "pid": 42, "direction": "down" })).tool_id, "mcp:pill_cua:scroll");
        for (name, input) in [("click", json!({ "selector": "#save" })), ("click", json!({})), ("scroll", json!({ "direction": "down" })), ("screenshot", json!({})), ("screenshot", json!({ "fullPage": true })), ("hover", json!({ "ref": "e12" }))] {
            assert!(!unknown(name, input.clone()).tool_id.starts_with("mcp:pill_cua:"), "{name} {input}");
        }
        assert_eq!(unknown("get_window_state", json!({})).tool_id, "mcp:pill_cua:get_window_state", "a name only it has needs no argument");
        // A desktop or window scope is computer use's own; another is not.
        let hotkey = unknown("hotkey", json!({ "keys": ["cmd", "c"], "scope": "desktop" }));
        assert_eq!((hotkey.tool_id.as_str(), hotkey.category), ("mcp:pill_cua:hotkey", ActionCategory::Browser));
        assert_eq!(unknown("scroll", json!({ "direction": "down", "scope": "desktop" })).tool_id, "mcp:pill_cua:scroll");
        assert_eq!(unknown("scroll", json!({ "direction": "down", "scope": "window" })).tool_id, "mcp:pill_cua:scroll");
        assert!(!unknown("click", json!({ "scope": "user" })).tool_id.starts_with("mcp:pill_cua:"), "a scope of its own is no computer use");
    }

    /// The tense rules hold for nouns that look like verbs.
    #[test]
    fn nouns_are_not_tensed() {
        assert_eq!(tensed("Morning brief for today"), None);
        assert_eq!(tensed("Pending review"), None);
        assert_eq!(tensed("Files in src"), None, "a plural noun is no verb said of itself");
        assert_eq!(tensed("Logs from CI"), None);
        assert_eq!(tensed("Lookup the user"), None);
        assert_eq!(tensed("Freeing space"), Some(both("Freeing space", "Freed space")));
        assert_eq!(tensed("Snapshot the database"), Some(both("Snapshotting the database", "Snapshotted the database")));
        assert_eq!(tensed("Cancel the job"), Some(both("Canceling the job", "Canceled the job")));
        assert_eq!(tensed("Unsend a message"), Some(both("Unsending a message", "Unsent a message")));
        // A compound is no verb with something before it: said as it is.
        for noun in ["Front-end build", "End-to-end tests", "Back-end tests", "High-end GPU check", "Dry-run deploy", "End of day summary"] {
            assert_eq!(tensed(noun), None, "{noun}");
            assert_eq!(settle(noun), noun, "{noun}");
        }
        assert_eq!(tensed("End the session"), Some(both("Ending the session", "Ended the session")));
        assert_eq!(tensed("Re-run the tests"), Some(both("Re-running the tests", "Re-ran the tests")));
        assert_eq!(settle("Ran tests"), "Ran tests", "a past label settles as itself");
        assert_eq!(settle("ls"), "ls", "a label from before stands");
        assert_eq!(settle("Morning brief"), "Morning brief");
    }

    /// What the hub answers a write to someone on a channel is read as the
    /// record writes it ([`pill_proto::Output`]): held for a yes, nothing to
    /// do, or gone out. An answer that says none of these leaves the words.
    #[test]
    fn a_write_that_did_not_go_out_is_said_so() {
        let ask = |state: &str| -> pill_proto::Ask {
            serde_json::from_value(json!({ "id": "ask_01JD0000000000000000000001", "title": "Send a message to Dana?", "state": state, "parts": [], "raised": { "by": { "kind": "hub" }, "at": 1 }, "rev": 7, "created_rev": 7 })).unwrap()
        };
        let answer = |output: pill_proto::Output| json!({ "output": output, "revision": 7 }).to_string();
        let raised = |state: &str| answer(pill_proto::Output::Raised { ask: Box::new(ask(state)) });
        let skipped = answer(pill_proto::Output::Skipped { reason: "nothing was sent: it waits for the answer to ask".into() });
        let sent = json!({ "output": { "kind": "channel_sent", "channel": "Example line", "messages": ["{\"error\":\"x\"}"] }, "revision": 7 }).to_string();
        for (tool, waits, tried, not) in OUTWARD {
            let said = |output: &str| unsent(Some(tool), Some(output));
            assert_eq!(said(&raised("open")), Some(*waits));
            assert_eq!(said(&json!({ "output": { "kind": "raised" } }).to_string()), Some(*waits), "an ask with no state said");
            for state in ["withdrawn", "answered"] {
                assert_eq!(said(&raised(state)), Some(*not), "{state}: nobody is waited for");
            }
            assert_eq!(said(&skipped), Some(*not));
            // In the envelope a tool server puts it in.
            for boxed in [json!({ "content": [{ "type": "text", "text": skipped }] }), json!([{ "type": "text", "text": skipped }])] {
                assert_eq!(said(&boxed.to_string()), Some(*not));
            }
            assert_eq!(said(&json!({ "isError": true, "content": [{ "type": "text", "text": "1 of 3 went out" }] }).to_string()), Some(*tried));
            assert_eq!(said(&json!({ "error": "the member said no" }).to_string()), Some(*tried));
            for other in [sent.as_str(), "", "  ", "ok", "{", "[]", "7", "null", r#"{"output":"raised"}"#, r#"{"error":null}"#, r#"{"error":"","ok":true}"#, r#"{"output":{"kind":"done"}}"#, &skipped[..skipped.len() - 9]] {
                assert_eq!(said(other), None, "{other}");
            }
            assert_eq!(unsent(Some(tool), None), None);
            for line in [waits, tried, not] {
                assert_eq!((tidy(line).as_str(), line.contains('_')), (*line, false), "said as it is written");
                assert!(line.chars().count() <= MAX_LABEL_CHARS && !line.contains('\u{b7}'), "{line}");
            }
        }
        for tool in [None, Some("ask_raise"), Some("board_post"), Some("mcp:other:channel_send")] {
            assert_eq!(unsent(tool, Some(&raised("open"))), None, "{tool:?}");
        }
    }

    /// Every label the hub curates (`hub/src/tools.rs`, `CURATED`) starts
    /// with a verb this narrator says in both tenses, so none reads the same
    /// while it runs and once it is done.
    #[test]
    fn every_curated_hub_label_reads_in_both_tenses() {
        let hub = include_str!("../../hub/src/tools.rs");
        let start = hub.find("const CURATED: &[(&str, &str)] = &[").expect("the hub's curated labels");
        let table = &hub[start..];
        let table = &table[..table.find("\n];").expect("the end of the table")];
        let labels: Vec<(&str, &str)> = table
            .lines()
            .filter_map(|line| {
                let line = line.trim().strip_prefix("(\"")?;
                let (name, rest) = line.split_once("\", \"")?;
                Some((name, rest.strip_suffix("\"),")?))
            })
            .collect();
        assert!(labels.len() > 200, "the whole table: {}", labels.len());
        for (name, label) in labels {
            let (active, done) = tensed(label).unwrap_or_else(|| panic!("{name}: {label:?} starts with no verb said in both tenses"));
            assert_ne!(active, done, "{name}: {label:?}");
        }
    }

    /// Text in any script reads safely: nothing cuts a character in two.
    #[test]
    fn multibyte_text_reads_whole() {
        let long = "日本語".repeat(60);
        for call in [
            json!({ "kind": "readFile", "path": format!("/Users/x/ドキュメント/{long}.md") }),
            json!({ "kind": "search", "pattern": format!("ünïcödé {long} 🙂") }),
            json!({ "kind": "exec", "command": format!("rg '{long}' src") }),
            json!({ "kind": "exec", "command": "ls 📁", "description": format!("Check the {long} folder 🙂") }),
            json!({ "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "title": format!("Fix {long} 🙂") } }),
            json!({ "kind": "webFetch", "url": "https://例え.jp/パス?token=secret" }),
        ] {
            let said = says(call.clone());
            clean(&said.active);
            clean(&said.done);
        }
        assert_eq!(pair(json!({ "kind": "webFetch", "url": "https://例え.jp/パス?token=secret" })), both("Fetching a URL", "Fetched a URL"), "never its path or query");
        assert_eq!(pair(json!({ "kind": "webFetch", "url": "http://[::1]:8080/x?key=1" })), both("Fetching a URL", "Fetched a URL"));
    }

    /// A project's own `mcp/` JSON is a file like any other; only a
    /// harness's cache of tool schemas is plumbing.
    #[test]
    fn only_a_harness_cache_is_a_tool_schema() {
        assert!(!says(json!({ "kind": "readFile", "path": "/Volumes/External/pill/pill/mcp/servers.json" })).is_internal());
        assert!(says(json!({ "kind": "readFile", "path": "/Users/x/.gemini/antigravity/brain/abc/mcp/dia/navigate.json" })).is_internal());
        // A project's `mcp/` in a thread's own tree is the project's.
        assert!(!says(json!({ "kind": "readFile", "path": "/Users/x/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/tree/pill/mcp/servers.json" })).is_internal());
        assert!(!says(json!({ "kind": "readFile", "path": "/Users/x/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/tree/.claude/mcp/x.json" })).is_internal());
        assert_eq!(exec("cat /Users/x/.pill/node/threads/thr_01M9VDFV9BV3NM43KQ391D5CC7/tree/mcp/servers.json"), both("Reading servers.json", "Read servers.json"));
        // A harness's home under the node is its cache.
        assert!(says(json!({ "kind": "readFile", "path": "/Users/x/.pill/node/homes/antigravity/brain/abc/mcp/dia/navigate.json" })).is_internal());
        assert!(says(json!({ "kind": "readFile", "path": "/Users/x/.pill/node/homes/muse/mcp/pill/board_read.json" })).is_internal());
    }

    /// A `Monitor` is a wait only when its loop does nothing but sleep: one
    /// that polls (does work each time round) is visible work.
    #[test]
    fn only_a_loop_that_only_sleeps_is_a_wait() {
        let monitor = |command: &str| says(json!({ "kind": "unknown", "name": "Monitor", "input": { "command": command } }));
        for command in ["while ! test -f x; do sleep 5; done", "until curl -sf localhost:3000/health; do sleep 2; done", "while pgrep cargo >/dev/null; do\n  sleep 10\ndone", "while true; do sleep 30; done"] {
            assert!(monitor(command).is_internal(), "{command}");
        }
        for command in ["while true; do curl -s localhost:3000/health; sleep 30; done", "while true; do tail -n 5 run.log; sleep 10; done", "tail -f run.log | grep --line-buffered ERROR", "sleep 30 && cat out.log"] {
            let said = monitor(command);
            assert!(!said.is_internal(), "{command}");
            assert_eq!(said.done, "Monitored progress", "{command}");
        }
    }

    /// A name that is words never becomes an id a client matches on.
    #[test]
    fn a_tool_id_is_never_words() {
        assert_eq!(says(json!({ "kind": "unknown", "name": "Running the migration" })).tool_id, "unknown");
        assert_eq!(says(json!({ "kind": "unknown", "name": "frobWidget" })).tool_id, "frobWidget");
        // A title with no space is no id either.
        for title in ["zephyrine_q3:summarize", "zephyrine_q3's", "Running zephyrine_q3:summarize"] {
            assert_eq!(says(json!({ "kind": "unknown", "name": title })).tool_id, "unknown", "{title}");
        }
    }

    /// A label of an integration's command: tidy, and nothing in it that a
    /// call was given.
    fn discreet(label: &str) {
        clean(label);
        assert!(!label.contains(['@', '/', '{', '[', '=', '$', ':']), "{label:?} has a value");
        assert!(!label.split_whitespace().any(|word| word.starts_with('-')), "{label:?} has a flag");
    }

    /// An `integration_exec` of `line` split at its spaces, on its server.
    fn exec_of(integration: &str, line: &str) -> Value {
        let args: Vec<&str> = line.split_whitespace().collect();
        json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": integration, "args": args } })
    }

    #[test]
    fn an_integrations_command_says_what_it_does() {
        for (integration, line, active, done) in [
            ("cloudflare", "alerting history list --per-page 10", "Checking alerting history on Cloudflare", "Checked alerting history on Cloudflare"),
            ("cloudflare", "zones list", "Listing zones on Cloudflare", "Listed zones on Cloudflare"),
            ("cloudflare", "cf zones list", "Listing zones on Cloudflare", "Listed zones on Cloudflare"),
            ("dev.pill.Cloudflare", "dns records create my-record", "Creating DNS records on Cloudflare", "Created DNS records on Cloudflare"),
            ("cloudflare", "dns records bulk-apply", "Updating DNS records on Cloudflare", "Updated DNS records on Cloudflare"),
            ("cloudflare", "r2 bucket list", "Listing R2 buckets on Cloudflare", "Listed R2 buckets on Cloudflare"),
            ("cloudflare", "hyperdrive list", "Listing hyperdrive on Cloudflare", "Listed hyperdrive on Cloudflare"),
            ("cloudflare", "cache purge --everything", "Purging cache on Cloudflare", "Purged cache on Cloudflare"),
            ("cloudflare", "workers tail api", "Reading workers logs on Cloudflare", "Read workers logs on Cloudflare"),
            ("cloudflare", "--account-id acme zones list", "Listing zones on Cloudflare", "Listed zones on Cloudflare"),
            ("cloudflare", "--sort name zones list", "Listing zones on Cloudflare", "Listed zones on Cloudflare"),
            ("aws", "rds describe-db-instances my-db", "Checking RDS DB instances on AWS", "Checked RDS DB instances on AWS"),
            ("aws", "s3api list-buckets", "Listing S3 buckets on AWS", "Listed S3 buckets on AWS"),
            ("aws", "s3 cp notes.txt s3://acme/notes.txt", "Copying S3 on AWS", "Copied S3 on AWS"),
            ("aws", "logs describe-log-groups", "Checking log groups on AWS", "Checked log groups on AWS"),
            ("aws", "ecs run-task", "Running ECS task on AWS", "Ran ECS task on AWS"),
            ("aws", "cloudformation describe-stacks", "Checking CloudFormation stacks on AWS", "Checked CloudFormation stacks on AWS"),
            ("kubectl", "get pods web-frontend", "Checking pods on Kubernetes", "Checked pods on Kubernetes"),
            ("kubectl", "-n prod get pods", "Checking pods on Kubernetes", "Checked pods on Kubernetes"),
            ("kubectl", "logs web-frontend", "Reading logs on Kubernetes", "Read logs on Kubernetes"),
            ("kubectl", "rollout status deployment/api", "Checking rollout status on Kubernetes", "Checked rollout status on Kubernetes"),
            ("kubectl", "exec api -- ls", "Running a command on Kubernetes", "Ran a command on Kubernetes"),
            ("stripe", "balance", "Checking balance on Stripe", "Checked balance on Stripe"),
            ("stripe", "payment_intents retrieve pi_3AbC", "Checking payment intents on Stripe", "Checked payment intents on Stripe"),
            ("stripe", "get /v1/balance", "Checking Stripe", "Checked Stripe"),
            ("heroku", "apps:info acme", "Checking apps on Heroku", "Checked apps on Heroku"),
            ("heroku", "config:set A=b", "Updating config on Heroku", "Updated config on Heroku"),
            ("gcp", "run services describe acme", "Checking run services on Google Cloud", "Checked run services on Google Cloud"),
            ("forgejo", "pr list", "Listing PRs on Forgejo", "Listed PRs on Forgejo"),
            ("forgejo", "issue comment 3 Thanks", "Commenting on issue on Forgejo", "Commented on issue on Forgejo"),
            ("circleci", "run list", "Listing runs on CircleCI", "Listed runs on CircleCI"),
            ("gitlab", "deploy-key list", "Listing deploy keys on GitLab", "Listed deploy keys on GitLab"),
            ("vercel", "policy list", "Listing policies on Vercel", "Listed policies on Vercel"),
            ("vercel", "deploy", "Deploying on Vercel", "Deployed on Vercel"),
            ("vercel", "list", "Checking Vercel", "Checked Vercel"),
            ("vercel", "whoami", "Checking account on Vercel", "Checked account on Vercel"),
            ("vercel", "login", "Signing in to Vercel", "Signed in to Vercel"),
            ("sentry", "api organizations/", "Calling API on Sentry", "Called API on Sentry"),
            ("uber", "rides request --from home", "Requesting rides on Uber", "Requested rides on Uber"),
            ("wacli", "send text --to 15551234567", "Sending a WhatsApp message", "Sent a WhatsApp message"),
            ("com.example.desk", "tickets list", "Listing tickets on Desk", "Listed tickets on Desk"),
            ("my-tool", "tickets list", "Listing tickets on My Tool", "Listed tickets on My Tool"),
            // `gh`'s own words.
            ("github", "pr create --fill", "Opening a pull request", "Opened a pull request"),
            ("github", "run view 12", "Checking a CI run", "Checked a CI run"),
            // Nothing it can say.
            ("cloudflare", "", "Using Cloudflare", "Used Cloudflare"),
            ("cloudflare", "--version", "Using Cloudflare", "Used Cloudflare"),
            ("", "zones list", "Using an integration", "Used an integration"),
            ("not an id!", "zones list", "Using an integration", "Used an integration"),
        ] {
            let said = says(exec_of(integration, line));
            assert_eq!((said.active.as_str(), said.done.as_str()), (active, done), "{integration} {line}");
            assert_eq!(said.category, ActionCategory::Integration, "{integration} {line}");
            discreet(&said.active);
            discreet(&said.done);
        }
        // No arguments at all, or ones the hub refuses.
        for input in [json!({ "integration": "cloudflare" }), json!({ "integration": "cloudflare", "args": "zones list" }), json!({ "integration": "cloudflare", "args": [7, null] })] {
            assert_eq!(pair(json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": input })), both("Using Cloudflare", "Used Cloudflare"));
        }
    }

    /// The flagships' everyday commands each say what they do, one thing
    /// apart from many and a look from a change, and none says only that an
    /// integration was used or called.
    #[test]
    fn a_flagships_everyday_commands_are_never_only_used_or_called() {
        for (integration, line, done) in [
            ("github", "gh pr list --repo northwind/core", "Checked pull requests"),
            ("github", "pr view 771 --json title", "Checked a pull request"),
            ("github", "pr checks 771 --watch", "Checked pull request checks"),
            ("github", "pr diff 771", "Read a pull request diff"),
            ("github", "pr merge 771 --squash", "Merged a pull request"),
            ("github", "pr close 771", "Closed a pull request"),
            ("github", "pr edit 771 --title x", "Updated a pull request"),
            ("github", "--repo northwind/core pr view 771", "Checked a pull request"),
            ("github", "run list --branch main", "Checked CI runs"),
            ("github", "run view 99 --log", "Read CI logs"),
            ("github", "run rerun 99 --failed", "Reran a CI run"),
            ("github", "run cancel 99", "Canceled a CI run"),
            ("github", "workflow run release.yml", "Started a CI workflow"),
            ("github", "issue view 12", "Checked an issue"),
            ("github", "issue close 12", "Closed an issue"),
            ("github", "issue comment 12 --body x", "Commented on an issue"),
            ("github", "release create v1", "Created a release"),
            ("github", "search prs rounding", "Searched pull requests"),
            ("github", "label list", "Listed labels on GitHub"),
            ("github", "api repos/northwind/core/pulls", "Checked pull requests"),
            ("github", "api repos/northwind/core/pulls/771/files --paginate", "Read a pull request diff"),
            ("github", "api -H Accept:x /repos/northwind/core/pulls/771/comments", "Read pull request comments"),
            ("github", "api repos/northwind/core/actions/runs?branch=main", "Checked CI runs"),
            ("github", "api repos/northwind/core/commits/abc/check-runs", "Checked CI runs"),
            ("github", "api repos/northwind/core/contents/src/main.rs", "Read files from GitHub"),
            ("github", "api repos/northwind/core", "Checked the repository"),
            ("github", "api user", "Read from GitHub"),
            ("github", "api graphql -f query=query{viewer{login}}", "Read from GitHub"),
            ("github", "api graphql -f query=mutation{x}", "Sent a change to GitHub"),
            ("github", "api repos/northwind/core/pulls -f title=x", "Opened a pull request"),
            ("github", "api -X PUT repos/northwind/core/pulls/771/merge", "Merged a pull request"),
            ("github", "api --method=DELETE repos/northwind/core/git/refs/heads/x", "Deleted from GitHub"),
            ("github", "api repos/northwind/core/labels -f name=x", "Sent a change to GitHub"),
            ("emails", "envelope list --page-size 20", "Checked email"),
            ("emails", "envelope list from maya", "Searched email"),
            ("emails", "message read 4182", "Read an email"),
            ("emails", "-a work message send x", "Sent an email"),
            ("emails", "template reply 4182", "Drafted an email"),
            ("emails", "message delete 4182", "Deleted an email"),
            ("emails", "folder list", "Checked email folders"),
            ("imessage", "chats --limit 5", "Checked iMessage chats"),
            ("imessage", "history --chat-id 3", "Read an iMessage chat"),
            ("imessage", "send --to x --text y", "Sent an iMessage"),
            ("wacli", "chats list", "Checked WhatsApp chats"),
            ("wacli", "messages search dinner", "Searched WhatsApp"),
            ("cloudflare", "zones list", "Listed zones on Cloudflare"),
            ("cloudflare", "dns records list --zone x", "Listed DNS records on Cloudflare"),
            ("cloudflare", "api /zones", "Called API on Cloudflare"),
            ("aws", "ec2 describe-instances --region x", "Checked EC2 instances on AWS"),
            ("aws", "s3 ls", "Listed S3 on AWS"),
            ("aws", "sts get-caller-identity", "Checked STS caller identity on AWS"),
        ] {
            let said = says(exec_of(integration, line));
            assert_eq!(said.done, done, "{integration} {line}");
            assert_eq!(settle(&said.active), done, "{integration} {line}: its running words settle to it");
            discreet(&said.active);
            discreet(&said.done);
            for vague in ["Called GitHub", "Used "] {
                assert!(!said.done.starts_with(vague), "{line}: {}", said.done);
            }
            for given in ["northwind", "maya", "771", "4182", "rounding", "dinner"] {
                assert!(!says_phrase(&said.done, given), "{line}: {:?} says {given}", said.done);
            }
        }
    }

    /// What `gh api` changed is never said to be read, however its method is
    /// written; and where the call does not say which it did, nor do its words.
    #[test]
    fn a_github_api_call_never_says_a_change_was_a_read() {
        let api = |args: &[&str]| {
            let args: Vec<&str> = std::iter::once("api").chain(args.iter().copied()).collect();
            pair(json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "github", "args": args } })).1
        };
        let at = "repos/northwind/core/git/refs/heads/x";
        for delete in [&["-XDELETE", at][..], &["-X=DELETE", at], &[at, "-X", "delete"], &["-iXDELETE", at], &["--method=DELETE", at], &[at, "--method", "DELETE"], &["-XGET", at, "-XDELETE"]] {
            assert_eq!(api(delete), "Deleted from GitHub", "{delete:?}");
        }
        assert_eq!(api(&["-XPOST", "repos/northwind/core/pulls"]), "Opened a pull request");
        assert_eq!(api(&["-XPUT", "repos/northwind/core/pulls/771/merge"]), "Merged a pull request");
        for change in [&["-XPATCH", "repos/northwind/core/pulls/771"][..], &["-XPOST", "repos/northwind/core/labels"], &["repos/northwind/core/labels", "-fname=x"], &["repos/northwind/core/labels", "--input", "x.json"], &["graphql", "-f", "query=mutation { x }"], &["graphql", "-fquery=mutation($id: ID!) { x }"], &["graphql", "--raw-field=query=fragment F on X { id } mutation { x }"]] {
            assert_eq!(api(change), "Sent a change to GitHub", "{change:?}");
        }
        for unsaid in [&["graphql", "-F", "query=@m.graphql"][..], &["graphql", "-Fquery=@m.graphql"], &["graphql", "--field", "query=@-"], &["graphql", "--input", "m.json"], &["graphql"], &["graphql", "-f", "query=$QUERY"], &["graphql", "-f", "query=$(cat m.graphql)"], &["-X", "$METHOD", at], &["-X", "", at]] {
            assert_eq!(api(unsaid), "Called GitHub", "{unsaid:?}");
        }
        for read in [&["graphql", "-f", "query={ viewer { login } }"][..], &["graphql", "-f", "query=query { __schema { mutationType { name } } }"], &["graphql", "-F", "n=5", "-f", "query=query($n: Int!) { x }"], &["user"], &["-XGET", "user", "-f", "per_page=5"]] {
            assert_eq!(api(read), "Read from GitHub", "{read:?}");
        }
    }

    /// The name, id, address or words a command is given are never said,
    /// wherever they come in it.
    #[test]
    fn an_integrations_command_never_says_what_it_is_given() {
        for (integration, line, given) in [
            ("vercel", "remove acme-launch", "acme"),
            ("vercel", "acme-launch", "acme"),
            ("vercel", "acme", "acme"),
            ("vercel", "remove payment-service", "payment"),
            ("vercel", "env list production", "production"),
            ("kubectl", "get acme", "acme"),
            ("kubectl", "exec api", "api"),
            ("kubectl", "delete pod web-1", "web"),
            ("hetzner-cloud", "server reboot web-1", "web"),
            ("hetzner-cloud", "server frobnicate acme", "acme"),
            ("hetzner-cloud", "server acme delete", "acme"),
            ("hetzner-cloud", "server describe acme", "acme"),
            ("sentry", "issue events payment-service", "payment"),
            ("sentry", "issue ACME-123", "acme"),
            ("apple-calendar", "search invoice", "invoice"),
            ("apple-calendar", "search dentist", "dentist"),
            ("stripe", "customers cus_AbC123", "cus"),
            ("stripe", "cus_AbC123 retrieve", "cus"),
            ("cloudflare", "zones deadbeef0123 delete", "deadbeef"),
            ("cloudflare", "zones example.com", "example"),
            ("cloudflare", "--token-name acme zones list", "acme"),
            ("cloudflare", "--profile=acme zones list", "acme"),
            ("resend", "emails rowan@example.com", "rowan"),
            ("resend", "https://example.com/x send", "example"),
            ("dune", "{\"q\":1} query", "q"),
            ("argocd", "app get acme-api", "acme"),
        ] {
            let said = says(exec_of(integration, line));
            for label in [&said.active, &said.done] {
                discreet(label);
                assert!(!says_phrase(label, given), "{line}: {label:?} says {given:?}");
            }
        }
        // Cut short at a word nobody knows, it is no look at anything.
        assert_eq!(pair(exec_of("hetzner-cloud", "server frobnicate acme")), both("Using Hetzner Cloud", "Used Hetzner Cloud"));
        // The verb after a name still says what is done, never to what.
        assert_eq!(pair(exec_of("hetzner-cloud", "server acme delete")), both("Deleting on Hetzner Cloud", "Deleted on Hetzner Cloud"));
    }

    /// What a command does is never said as something else: a verb the
    /// reading did not reach leaves it vague, one past a word nobody knows
    /// is said alone, and a word that is a verb elsewhere is no verb here.
    #[test]
    fn an_integrations_command_never_says_the_wrong_thing_is_done() {
        for (integration, line, active, done) in [
            // A verb past a flag or a value: no telling (Review 1, P2-1).
            ("aws", "iam --profile prod delete-user --user-name x", "Using AWS", "Used AWS"),
            ("aws", "ec2 --region us-east-1 terminate-instances --instance-ids i-1", "Using AWS", "Used AWS"),
            ("aws", "s3 --profile prod rm s3://acme/x --recursive", "Using AWS", "Used AWS"),
            ("aws", "logs --region us-east-1 delete-log-group", "Using AWS", "Used AWS"),
            ("aws", "iam --profile prod deactivate-mfa-device", "Using AWS", "Used AWS"),
            ("aws", "logs frobnicate-group", "Using AWS", "Used AWS"),
            ("gcp", "sql --project acme instances delete db1", "Using Google Cloud", "Used Google Cloud"),
            ("alibaba-cloud", "ecs DeleteInstance --InstanceId i-1", "Using Alibaba Cloud", "Used Alibaba Cloud"),
            ("cloudflare", "zones 023e105f delete", "Using Cloudflare", "Used Cloudflare"),
            ("sentry", "issue events acme bulk-delete", "Using Sentry", "Used Sentry"),
            ("flyctl", "scale --app acme show", "Using Fly.io", "Used Fly.io"),
            ("flyctl", "logs --app acme delete", "Using Fly.io", "Used Fly.io"),
            ("stripe", "config --unset color", "Using Stripe", "Used Stripe"),
            ("stripe", "config --list", "Checking config on Stripe", "Checked config on Stripe"),
            ("stripe", "balance --live", "Checking balance on Stripe", "Checked balance on Stripe"),
            ("flyctl", "logs --level info", "Reading logs on Fly.io", "Read logs on Fly.io"),
            // A change past a word nobody knows: what it is made to is not
            // said (P2-2); a look still is.
            ("azure", "network nsg delete", "Deleting on Azure", "Deleted on Azure"),
            ("azure", "vm nic remove", "Deleting on Azure", "Deleted on Azure"),
            ("gcp", "dns managed-zones delete acme", "Deleting on Google Cloud", "Deleted on Google Cloud"),
            ("azure", "network nsg list", "Listing networks on Azure", "Listed networks on Azure"),
            ("azure", "network application gateway rule delete", "Deleting on Azure", "Deleted on Azure"),
            // What is run is somebody's own (P2-3).
            ("kubectl", "run test --image=x", "Running a command on Kubernetes", "Ran a command on Kubernetes"),
            ("docker", "exec web ls -la", "Running a command on Docker", "Ran a command on Docker"),
            ("railway", "run npm install", "Running a command on Railway", "Ran a command on Railway"),
            ("circleci", "run list", "Listing runs on CircleCI", "Listed runs on CircleCI"),
            ("circleci", "run cancel 12", "Canceling run on CircleCI", "Canceled run on CircleCI"),
            ("gcp", "run services list", "Listing run services on Google Cloud", "Listed run services on Google Cloud"),
            ("gcp", "run --region us-east1 services delete acme", "Using Google Cloud", "Used Google Cloud"),
            // A first word with its verb after it is a kind of thing.
            ("gcp", "deploy releases list", "Listing deploy releases on Google Cloud", "Listed deploy releases on Google Cloud"),
            ("gcp", "deploy releases delete acme", "Deleting deploy releases on Google Cloud", "Deleted deploy releases on Google Cloud"),
            ("flyctl", "scale show", "Checking scale on Fly.io", "Checked scale on Fly.io"),
            ("flyctl", "scale count 2", "Scaling on Fly.io", "Scaled on Fly.io"),
            ("wacli", "sync status", "Checking sync status on WhatsApp", "Checked sync status on WhatsApp"),
            ("wacli", "sync", "Syncing on WhatsApp", "Synced on WhatsApp"),
            ("vercel", "list delete", "Deleting list on Vercel", "Deleted list on Vercel"),
            ("vercel", "search index delete", "Using Vercel", "Used Vercel"),
            ("vercel", "search logs", "Searching Vercel", "Searched Vercel"),
            ("tailscale", "ping acme", "Pinging Tailscale", "Pinged Tailscale"),
            ("tailscale", "version", "Checking version on Tailscale", "Checked version on Tailscale"),
            ("tailscale", "version list", "Listing versions on Tailscale", "Listed versions on Tailscale"),
            ("tailscale", "help delete", "Reading help on Tailscale", "Read help on Tailscale"),
            ("flyctl", "doctor", "Checking health on Fly.io", "Checked health on Fly.io"),
            ("vercel", "clone test", "Cloning test on Vercel", "Cloned test on Vercel"),
            // Google Cloud's `deploy` is a service.
            ("gcp", "deploy rollouts cancel r1", "Canceling deploy rollouts on Google Cloud", "Canceled deploy rollouts on Google Cloud"),
            ("gcp", "deploy rollouts reject r1", "Rejecting deploy rollouts on Google Cloud", "Rejected deploy rollouts on Google Cloud"),
            ("gcp", "deploy releases promote --release r1", "Promoting deploy releases on Google Cloud", "Promoted deploy releases on Google Cloud"),
            ("gcp", "deploy rollouts advance r1", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "deploy --region us-east1 rollouts cancel r1", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "deploy --region us-east1 rollouts advance r1", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "deploy", "Using Google Cloud", "Used Google Cloud"),
            // Its `alpha` and `beta` are no part of what is done.
            ("gcp", "beta deploy rollouts cancel r1", "Canceling deploy rollouts on Google Cloud", "Canceled deploy rollouts on Google Cloud"),
            ("gcp", "gcloud --project acme alpha deploy rollouts reject r1", "Rejecting deploy rollouts on Google Cloud", "Rejected deploy rollouts on Google Cloud"),
            ("gcp", "beta run services list", "Listing run services on Google Cloud", "Listed run services on Google Cloud"),
            ("gcp", "beta builds submit", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "beta", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "app deploy", "Deploying app on Google Cloud", "Deployed app on Google Cloud"),
            ("flyctl", "deploy --remote-only", "Deploying on Fly.io", "Deployed on Fly.io"),
            // A word past the flags may be a verb nobody listed.
            ("gcp", "builds --project acme submit", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "builds --project=acme submit", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "builds --quiet submit", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "builds --no-user-output-enabled submit", "Using Google Cloud", "Used Google Cloud"),
            ("gcp", "builds --async submit", "Using Google Cloud", "Used Google Cloud"),
            ("azure", "vm --name x deallocate", "Using Azure", "Used Azure"),
            ("gcp", "builds --project acme", "Checking builds on Google Cloud", "Checked builds on Google Cloud"),
            ("stripe", "balance --currency usd --live", "Checking balance on Stripe", "Checked balance on Stripe"),
            // One sent again is no look at it.
            ("stripe", "events resend evt_123", "Resending events on Stripe", "Resent events on Stripe"),
            ("resend", "emails list", "Listing emails on Resend", "Listed emails on Resend"),
            ("resend", "resend emails list", "Listing emails on Resend", "Listed emails on Resend"),
            // A target named as a verb and a noun is no verb.
            ("railway", "service resend-worker", "Using Railway", "Used Railway"),
            ("railway", "service send-worker", "Using Railway", "Used Railway"),
            ("railway", "service send_email_worker", "Using Railway", "Used Railway"),
            ("railway", "service resend-emails", "Using Railway", "Used Railway"),
            ("railway", "resend-worker", "Using Railway", "Used Railway"),
            ("railway", "service send-worker delete", "Deleting on Railway", "Deleted on Railway"),
            ("railway", "logs --service resend-worker", "Reading logs on Railway", "Read logs on Railway"),
            ("railway", "deployments --service send-worker", "Checking deployments on Railway", "Checked deployments on Railway"),
            ("flyctl", "logs --app resend-api", "Reading logs on Fly.io", "Read logs on Fly.io"),
            ("flyctl", "logs -a resend-api", "Reading logs on Fly.io", "Read logs on Fly.io"),
            ("flyctl", "logs --app sync-prod", "Reading logs on Fly.io", "Read logs on Fly.io"),
            ("flyctl", "deploy --app send-worker", "Deploying on Fly.io", "Deployed on Fly.io"),
            // One past the name, a switch or an unknown flag still may be.
            ("flyctl", "logs --app resend-api delete", "Using Fly.io", "Used Fly.io"),
            ("flyctl", "logs --app resend-api delete-volume", "Using Fly.io", "Used Fly.io"),
            ("flyctl", "logs --json delete-volume", "Using Fly.io", "Used Fly.io"),
            ("flyctl", "logs --frob delete-volume", "Using Fly.io", "Used Fly.io"),
            ("com.example.desk", "apps --wait publish-app", "Using Desk", "Used Desk"),
            ("com.example.desk", "invites --now resend-invite", "Using Desk", "Used Desk"),
            ("com.example.desk", "events --now resend-event evt_1", "Using Desk", "Used Desk"),
            ("kubectl", "logs --follow send-worker", "Using Kubernetes", "Used Kubernetes"),
            ("railway", "logs -s resend-worker", "Reading logs on Railway", "Read logs on Railway"),
            ("railway", "logs --service delete-volume", "Using Railway", "Used Railway"),
            // What names a target is given its name, whatever is done.
            ("cloudflare", "deploy --name send-email-worker", "Deploying on Cloudflare", "Deployed on Cloudflare"),
            ("docker", "build --tag send-worker .", "Building on Docker", "Built on Docker"),
            ("kubectl", "logs --container send-worker web", "Reading logs on Kubernetes", "Read logs on Kubernetes"),
            ("kubectl", "logs --deployment send-worker", "Reading logs on Kubernetes", "Read logs on Kubernetes"),
            ("flyctl", "deploy --image batch-import-worker", "Deploying on Fly.io", "Deployed on Fly.io"),
            ("com.example.desk", "apps --name publish-app", "Checking apps on Desk", "Checked apps on Desk"),
            ("cloudflare", "deploy --name send-email-worker delete", "Using Cloudflare", "Used Cloudflare"),
            ("kubectl", "logs --container delete-volume", "Using Kubernetes", "Used Kubernetes"),
            // A short flag may be a switch: only past a verb is it given one.
            ("com.example.desk", "apps -f bulk-publish-app", "Using Desk", "Used Desk"),
            ("com.example.desk", "jobs -a bulk-send-job", "Using Desk", "Used Desk"),
            ("com.example.desk", "jobs -n batch-import-job", "Using Desk", "Used Desk"),
            ("com.example.desk", "jobs -s bulk-send-job", "Using Desk", "Used Desk"),
            ("com.example.desk", "apps -f publish-app", "Using Desk", "Used Desk"),
            ("com.example.desk", "apps --app bulk-publish-app", "Checking apps on Desk", "Checked apps on Desk"),
            ("com.example.desk", "apps -a acme", "Checking apps on Desk", "Checked apps on Desk"),
            ("com.example.desk", "apps list -a send-worker", "Listing apps on Desk", "Listed apps on Desk"),
            ("kubectl", "logs -n send-worker web", "Reading logs on Kubernetes", "Read logs on Kubernetes"),
            ("flyctl", "status -a send-worker", "Checking status on Fly.io", "Checked status on Fly.io"),
            ("flyctl", "deploy -a send-worker", "Deploying on Fly.io", "Deployed on Fly.io"),
            // `bulk-` or `batch-` before a target's name leaves it one.
            ("railway", "service batch-import-worker", "Using Railway", "Used Railway"),
            ("railway", "service bulk-send-worker", "Using Railway", "Used Railway"),
            ("railway", "service batch-import-worker --json", "Using Railway", "Used Railway"),
            ("railway", "deployments --service batch-import-worker", "Checking deployments on Railway", "Checked deployments on Railway"),
            ("flyctl", "logs -a batch-import-worker", "Reading logs on Fly.io", "Read logs on Fly.io"),
            ("railway", "service batch-resend-worker", "Using Railway", "Used Railway"),
            ("com.example.desk", "users bulk-resend-invites", "Resending users invites on Desk", "Resent users invites on Desk"),
            ("com.example.desk", "contacts bulk-import", "Importing contacts on Desk", "Imported contacts on Desk"),
            ("com.example.desk", "chat bulk-send-messages", "Sending chat messages on Desk", "Sent chat messages on Desk"),
            // A verb that is a kind of thing too may be what is done, or a name.
            ("com.example.desk", "projects import-app", "Using Desk", "Used Desk"),
            ("com.example.desk", "orders refund-order", "Using Desk", "Used Desk"),
            ("com.example.desk", "orders refund-order --id 5", "Using Desk", "Used Desk"),
            ("com.example.desk", "refund-order --id 5", "Using Desk", "Used Desk"),
            ("com.example.desk", "projects issues tasks import-app", "Using Desk", "Used Desk"),
            ("playwright", "run-server", "Using Playwright", "Used Playwright"),
            ("railway", "service deploy-api", "Using Railway", "Used Railway"),
            ("railway", "service build-worker", "Using Railway", "Used Railway"),
            // So may many of a kind be what it is done to.
            ("elevenlabs", "agents run_tests", "Using ElevenLabs", "Used ElevenLabs"),
            ("com.example.desk", "contacts import-contacts", "Using Desk", "Used Desk"),
            ("com.example.desk", "orders refund-orders", "Using Desk", "Used Desk"),
            ("com.example.desk", "refund-orders --id 5", "Using Desk", "Used Desk"),
            ("com.example.desk", "contacts export-contacts --json", "Using Desk", "Used Desk"),
            ("com.example.desk", "projects export-logs", "Using Desk", "Used Desk"),
            ("docker", "images pull-images", "Using Docker", "Used Docker"),
            ("com.example.desk", "files request_access", "Using Desk", "Used Desk"),
            // Many of a known thing, one only looked at and one with its verb are things.
            ("vercel", "project deploy-hooks", "Checking project deploy hooks on Vercel", "Checked project deploy hooks on Vercel"),
            ("vercel", "deploy-hooks list", "Listing deploy hooks on Vercel", "Listed deploy hooks on Vercel"),
            ("com.example.desk", "repo pull_requests", "Checking repo pull requests on Desk", "Checked repo pull requests on Desk"),
            ("com.example.desk", "repo pull-request-comments", "Checking repo pull request comments on Desk", "Checked repo pull request comments on Desk"),
            ("com.example.desk", "repo release-branches", "Checking repo release branches on Desk", "Checked repo release branches on Desk"),
            ("com.example.desk", "projects build-logs", "Checking projects build logs on Desk", "Checked projects build logs on Desk"),
            ("com.example.desk", "contacts import-jobs", "Checking contacts import jobs on Desk", "Checked contacts import jobs on Desk"),
            ("com.example.desk", "contacts imports", "Checking contacts imports on Desk", "Checked contacts imports on Desk"),
            ("com.example.desk", "projects deploy-status", "Checking projects deploy status on Desk", "Checked projects deploy status on Desk"),
            ("ashby", "filter_records", "Checking filter records on Ashby", "Checked filter records on Ashby"),
            ("com.example.desk", "repo pull-requests", "Checking repo pull requests on Desk", "Checked repo pull requests on Desk"),
            ("com.example.desk", "projects deploy-history", "Checking projects on Desk", "Checked projects on Desk"),
            ("com.example.desk", "commits check-run", "Checking commits on Desk", "Checked commits on Desk"),
            ("com.example.desk", "issue events payment-service", "Checking issue events on Desk", "Checked issue events on Desk"),
            ("com.example.desk", "projects deploy-key list", "Listing projects deploy keys on Desk", "Listed projects deploy keys on Desk"),
            // What is done, as a verb and a noun, still is.
            ("hetzner-cloud", "server create-image web-1", "Creating server image on Hetzner Cloud", "Created server image on Hetzner Cloud"),
            ("hetzner-cloud", "server delete-worker", "Deleting server worker on Hetzner Cloud", "Deleted server worker on Hetzner Cloud"),
            ("railway", "service restart-worker", "Restarting service worker on Railway", "Restarted service worker on Railway"),
            ("com.example.desk", "chat send-message", "Sending chat message on Desk", "Sent chat message on Desk"),
            ("com.example.desk", "send-message", "Sending message on Desk", "Sent message on Desk"),
            ("aws", "sqs send-message", "Sending SQS message on AWS", "Sent SQS message on AWS"),
            ("sentry", "issue events 12345", "Checking issue events on Sentry", "Checked issue events on Sentry"),
            // What an action sets, or a tagged name it is given, is no verb.
            ("helm", "install web ./chart --set a=b", "Installing on Helm", "Installed on Helm"),
            ("helm", "upgrade web ./chart --set=a=b --wait", "Upgrading on Helm", "Upgraded on Helm"),
            ("helm", "install web ./chart --unset a", "Using Helm", "Used Helm"),
            ("stripe", "config --set color off", "Using Stripe", "Used Stripe"),
            ("flyctl", "logs --set level", "Using Fly.io", "Used Fly.io"),
            ("docker", "tag web:test x", "Tagging on Docker", "Tagged on Docker"),
            ("docker", "push acme/web:test", "Pushing on Docker", "Pushed on Docker"),
            ("docker", "build -t web:test .", "Building on Docker", "Built on Docker"),
            ("docker", "logs web:test", "Reading logs on Docker", "Read logs on Docker"),
            ("docker", "search web:test", "Searching Docker", "Searched Docker"),
            ("heroku", "logs --app acme apps:destroy", "Using Heroku", "Used Heroku"),
            ("heroku", "addons --app acme backups:delete", "Using Heroku", "Used Heroku"),
            // What is looked for is not said.
            ("notion", "search budget plan", "Searching Notion", "Searched Notion"),
            ("notion", "search pages --query budget", "Searching Notion", "Searched Notion"),
            ("notion", "search budget list", "Searching Notion", "Searched Notion"),
            ("notion", "search budget plan show", "Searching Notion", "Searched Notion"),
            ("notion", "find budget inspect", "Searching Notion", "Searched Notion"),
            ("notion", "query budget list", "Searching Notion", "Searched Notion"),
            ("notion", "lookup budget plan", "Searching Notion", "Searched Notion"),
            ("notion", "lookup budget list", "Searching Notion", "Searched Notion"),
            ("notion", "lookup budget status", "Searching Notion", "Searched Notion"),
            ("notion", "lookup status", "Searching Notion", "Searched Notion"),
            ("notion", "grep budget plan", "Searching Notion", "Searched Notion"),
            ("notion", "search budget delete", "Using Notion", "Used Notion"),
            ("notion", "lookup budget delete", "Using Notion", "Used Notion"),
            ("notion", "query list", "Listing queries on Notion", "Listed queries on Notion"),
            ("stripe", "customers search --query x", "Searching customers on Stripe", "Searched customers on Stripe"),
            // A kind of thing that is an action too is no look.
            ("vercel", "link", "Using Vercel", "Used Vercel"),
            ("vercel", "link --yes", "Using Vercel", "Used Vercel"),
            ("helm", "package .", "Using Helm", "Used Helm"),
            ("helm", "package charts", "Using Helm", "Used Helm"),
            ("gcp", "billing projects link acme", "Using Google Cloud", "Used Google Cloud"),
            ("vercel", "project link app", "Using Vercel", "Used Vercel"),
            ("vercel", "links", "Checking links on Vercel", "Checked links on Vercel"),
            ("vercel", "link list", "Listing links on Vercel", "Listed links on Vercel"),
            ("sentry", "monitor events", "Checking monitor events on Sentry", "Checked monitor events on Sentry"),
            // AWS's services by name.
            ("aws", "ssm get-parameters", "Checking SSM parameters on AWS", "Checked SSM parameters on AWS"),
            ("aws", "acm list-certificates", "Listing ACM certificates on AWS", "Listed ACM certificates on AWS"),
            ("aws", "elbv2 describe-load-balancers", "Checking ELBv2 load balancers on AWS", "Checked ELBv2 load balancers on AWS"),
            ("aws", "route53 list-hosted-zones", "Listing Route 53 hosted zones on AWS", "Listed Route 53 hosted zones on AWS"),
            ("aws", "secretsmanager list-secrets", "Listing Secrets Manager secrets on AWS", "Listed Secrets Manager secrets on AWS"),
            ("aws", "ce get-cost-forecast", "Checking Cost Explorer cost forecast on AWS", "Checked Cost Explorer cost forecast on AWS"),
            ("aws", "deploy list-deployments", "Listing deploy deployments on AWS", "Listed deploy deployments on AWS"),
        ] {
            let said = says(exec_of(integration, line));
            assert_eq!((said.active.as_str(), said.done.as_str()), (active, done), "{integration} {line}");
            discreet(&said.active);
            discreet(&said.done);
        }
    }

    /// A model's words that hold a value (a path, a hash, a token) are not
    /// said; words that only look a little like one are.
    #[test]
    fn a_value_in_an_intent_is_known() {
        for value in [
            "023e105f4ecef8ad9ca31a8372d0c353",
            "550e8400-e29b-41d4-a716-446655440000",
            "deadbeef-abcd-abcd-abcd-abcdefabcdef",
            "(2754b1017d)",
            "i-0abcd1234ef567890",
            "sk-AbC123xYz9",
            "AKIAIOSFODNN7EXAMPLE",
            "sk-live-abc123def456ghi789",
            "(sk-live-abc123)",
            "key:sk-proj-acme",
            "PK-test-abc",
            "rk-abcdefghijklmnop",
            "xoxb-12-ab",
            "glpat-a1b2",
            "abc123def456ghi789",
            "/etc/acme/secret.json",
            "~/notes",
            "./run",
            "../x",
            "src/main.rs",
            "a/b/c",
            "C:\\acme",
        ] {
            assert!(is_value(value), "{value}");
        }
        for word in ["CI/CD", "read/write", "PostgreSQL16", "IPv6", "us-east-1", "ENG-123", "2026-12-23", "example.com", "deployments", "facade", "S3", "alerts,", "sk-learn", "pk-columns", "risk-1", "task-live"] {
            assert!(!is_value(word), "{word}");
        }
    }

    /// What a model said an `integration_exec` is for comes first, on the
    /// call or on the `tool_run` around it, with the integration's name.
    #[test]
    fn an_integrations_call_says_what_the_model_said_it_is_for() {
        let args = json!(["alerting", "history", "list"]);
        let through = |outer: Value| {
            let mut input = json!({ "name": "integration_exec", "args": { "integration": "cloudflare", "args": args } });
            input.as_object_mut().unwrap().extend(outer.as_object().unwrap().clone());
            input
        };
        let plain = both("Checking alerting history on Cloudflare", "Checked alerting history on Cloudflare");
        for (outer, want) in [
            (json!({ "toolAction": "Checking alert history", "toolSummary": "Alert history" }), both("Checking alert history on Cloudflare", "Checked alert history on Cloudflare")),
            (json!({ "toolAction": "Checking recent Cloudflare alert history" }), both("Checking recent Cloudflare alert history", "Checked recent Cloudflare alert history")),
            (json!({ "description": "Find noisy alerts", "toolAction": "Checking alert history" }), both("Finding noisy alerts on Cloudflare", "Found noisy alerts on Cloudflare")),
            (json!({ "toolAction": "Running client checks" }), both("Running client checks on Cloudflare", "Ran client checks on Cloudflare")),
            // The next that says something, where the first says little.
            (json!({ "toolAction": "Running integration_exec", "toolSummary": "Check alert history" }), both("Checking alert history on Cloudflare", "Checked alert history on Cloudflare")),
            // None says more than the command does.
            (json!({ "toolSummary": "Alert history" }), plain.clone()),
            (json!({ "toolAction": "Using Cloudflare" }), plain.clone()),
            (json!({ "toolAction": "Run cloudflare" }), plain.clone()),
            (json!({ "toolAction": "Running" }), plain.clone()),
            (json!({ "toolAction": "Running a command" }), plain.clone()),
            (json!({ "toolAction": "Using an integration" }), plain.clone()),
            (json!({ "toolAction": "Calling the integration" }), plain.clone()),
            (json!({ "toolAction": "Running a tool" }), plain.clone()),
            (json!({ "toolAction": "Running the Cloudflare CLI" }), plain.clone()),
            (json!({ "toolAction": "Running cf alerting history list" }), plain.clone()),
            (json!({ "toolAction": "Executing gh pr list" }), plain.clone()),
            (json!({ "toolAction": "Emailing rowan@example.com" }), plain.clone()),
            (json!({ "toolAction": "Checking zone 023e105f4ecef8ad9ca31a8372d0c353" }), plain.clone()),
            (json!({ "description": "Reading /etc/acme/secret.json", "toolSummary": "Check alert history" }), both("Checking alert history on Cloudflare", "Checked alert history on Cloudflare")),
            (json!({ "toolAction": "Using cf" }), plain.clone()),
            (json!({ "toolAction": "Calling tool" }), plain.clone()),
            (json!({ "toolAction": "Using the Cloudflare tool" }), plain.clone()),
            // Words that lead to the name are not said twice.
            (json!({ "toolAction": "Checking alert history on" }), both("Checking alert history on Cloudflare", "Checked alert history on Cloudflare")),
            (json!({ "toolAction": "Signing in" }), both("Signing in", "Signed in")),
            // One that is the verb's own is kept.
            (json!({ "toolAction": "Checking who is logged in" }), both("Checking who is logged in on Cloudflare", "Checked who is logged in on Cloudflare")),
            (json!({ "toolAction": "Checking who is signed in to" }), both("Checking who is signed in on Cloudflare", "Checked who is signed in on Cloudflare")),
            (json!({ "toolAction": "Checking what is turned on" }), both("Checking what is turned on in Cloudflare", "Checked what is turned on in Cloudflare")),
            (json!({ "toolAction": "Switching alerts on" }), both("Switching alerts on in Cloudflare", "Switched alerts on in Cloudflare")),
            (json!({ "toolAction": "Checking errors in" }), both("Checking errors on Cloudflare", "Checked errors on Cloudflare")),
            // Signing is a thing before `on`, and the verb's own before `in`.
            (json!({ "toolAction": "Checking commit signing on" }), both("Checking commit signing on Cloudflare", "Checked commit signing on Cloudflare")),
            (json!({ "toolAction": "Checking who is signing in" }), both("Checking who is signing in on Cloudflare", "Checked who is signing in on Cloudflare")),
            (json!({ "toolAction": "Checking who is signed on" }), both("Checking who is signed on in Cloudflare", "Checked who is signed on in Cloudflare")),
            // Logs are a thing, not signing in.
            (json!({ "toolAction": "Checking logs on" }), both("Checking logs on Cloudflare", "Checked logs on Cloudflare")),
            (json!({ "toolAction": "Reading worker logs in" }), both("Reading worker logs on Cloudflare", "Read worker logs on Cloudflare")),
            (json!({ "toolAction": "Reading the audit log on" }), both("Reading the audit log on Cloudflare", "Read the audit log on Cloudflare")),
            (json!({ "toolAction": "Enabling audit logging on" }), both("Enabling audit logging on Cloudflare", "Enabled audit logging on Cloudflare")),
            (json!({ "toolAction": "Checking a key like sk-live-abc123def456ghi789" }), plain.clone()),
            (json!({ "toolAction": "Checking alerts from last\u{2026}" }), both("Checking alerts from last\u{2026}", "Checked alerts from last\u{2026}")),
            (json!({ "toolAction": 7 }), plain.clone()),
            (json!({}), plain.clone()),
        ] {
            let input = through(outer.clone());
            // Every way a call comes through `tool_run`.
            for call in [
                json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": input }),
                json!({ "kind": "unknown", "name": "tool_run", "input": input }),
                json!({ "kind": "unknown", "name": "Run mcp_pill_tool_run", "input": input }),
            ] {
                let said = says(call);
                assert_eq!((said.active.clone(), said.done.clone()), want, "{outer}");
                assert_eq!((said.category, said.tool_id.as_str(), said.integration.as_deref()), (ActionCategory::Integration, "integration_exec", Some("cloudflare")));
                discreet(&said.active);
                discreet(&said.done);
            }
        }
        // On the call itself, before the `tool_run` around it.
        let mut input = through(json!({ "toolAction": "Checking the outer" }));
        input["args"]["description"] = json!("Check the inner");
        assert_eq!(pair(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": input })), both("Checking the inner on Cloudflare", "Checked the inner on Cloudflare"));
        let bare = json!({ "kind": "unknown", "name": "integration_exec", "input": { "integration": "aws", "args": ["s3", "ls"], "toolAction": "Reviewing draws" } });
        assert_eq!(pair(bare), both("Reviewing draws on AWS", "Reviewed draws on AWS"), "`draws` is no `AWS`");
        // One with no room for the name goes without it.
        let long = format!("Checking {}", "alerts ".repeat(16).trim_end());
        let said = says(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": through(json!({ "toolAction": long })) }));
        assert_eq!(said.active, long);
        clean(&said.done);
    }

    /// Every other Pill tool reads from its arguments alone, whatever the
    /// `tool_run` around it says.
    #[test]
    fn only_an_integrations_call_reads_the_run_around_it() {
        for (tool, args, done) in [
            ("board_read", json!({ "channel": "dev/hub" }), "Read #dev/hub"),
            ("wiki_read", json!({ "slug": "rules" }), "Read wiki rules"),
            ("item_file", json!({ "title": "Y" }), "Filed task \"Y\""),
            ("record_rows", json!({ "collection": "items" }), "Checked tasks"),
            ("integration_catalog", json!({}), "Checked integrations"),
        ] {
            let input = json!({ "name": tool, "args": args, "toolAction": "Looking for clues", "toolSummary": "Look for clues", "description": "Look for clues" });
            assert_eq!(says(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": input })).done, done);
            assert_eq!(says(json!({ "kind": "unknown", "name": "tool_run", "input": input })).done, done);
        }
    }

    /// The integrations' own programs, run as commands, read the same way.
    #[test]
    fn an_integrations_program_reads_as_its_calls_do() {
        for (command, active, done, integration) in [
            ("cf dns records list --zone example.com", "Listing DNS records on Cloudflare", "Listed DNS records on Cloudflare", "cloudflare"),
            ("aws ec2 describe-instances --region eu-west-1 | jq .", "Checking EC2 instances on AWS", "Checked EC2 instances on AWS", "aws"),
            ("hcloud server list -o json", "Listing servers on Hetzner Cloud", "Listed servers on Hetzner Cloud", "hetzner-cloud"),
            ("fj issue view 12", "Checking issue on Forgejo", "Checked issue on Forgejo", "forgejo"),
            ("cf", "Using Cloudflare", "Used Cloudflare", "cloudflare"),
            ("aws --version", "Using AWS", "Used AWS", "aws"),
        ] {
            let said = says(json!({ "kind": "exec", "command": command }));
            assert_eq!((said.active.as_str(), said.done.as_str()), (active, done), "{command}");
            assert_eq!((said.integration.as_deref(), said.category), (Some(integration), ActionCategory::Integration), "{command}");
            discreet(&said.active);
            discreet(&said.done);
        }
    }

    #[test]
    fn integrations_go_by_the_names_people_know() {
        for (id, name) in [
            ("cloudflare", "Cloudflare"),
            (" dev.pill.GitHub ", "GitHub"),
            ("stripe-link", "Stripe Link"),
            ("flyctl", "Fly.io"),
            ("incident-io", "incident.io"),
            ("zoho-workdrive", "Zoho WorkDrive"),
            ("com.example.desk", "Desk"),
            ("com.example.time-sheets", "Time Sheets"),
            ("made_up-tool", "Made Up Tool"),
        ] {
            assert_eq!(integration_display_name(id).as_deref(), Some(name), "{id}");
        }
        for id in ["", "not an id!", "dev.pill."] {
            assert_eq!(integration_display_name(id), None, "{id}");
        }
        // A tool server goes by the same names.
        assert_eq!((server_name("better_stack"), server_name("betterstack"), server_name("GitLab")), ("Better Stack".into(), "Better Stack".into(), "GitLab".into()));
        assert_eq!((server_name("pill_cua"), server_name("my_docs"), server_name("")), ("computer use".into(), "My Docs".into(), "a tool server".into()));
    }

    /// The tables a command line is read by hold together: every verb has
    /// both its tenses, and no word is listed twice.
    #[test]
    fn the_words_of_command_lines_hold_together() {
        for verb in LEADING.iter().chain(NOUN_VERBS).chain(PLAIN).chain(CLI_VERBS).chain(SEARCHES).chain(JOB_VERBS) {
            assert!(cli_verb(verb).is_some(), "{verb} has no tenses");
        }
        for noun in ACTION_NOUNS {
            assert!(is_kind(noun), "{noun} is no kind of thing");
        }
        for table in [KINDS, CLI_VERBS, LEADING, WHOLE, ACTION_NOUNS] {
            let once: std::collections::HashSet<_> = table.iter().collect();
            assert_eq!(once.len(), table.len(), "a word is listed twice in {:?}...", &table[..3]);
        }
        for (one, many) in [
            ("bucket", "buckets"),
            ("policy", "policies"),
            ("branch", "branches"),
            ("key", "keys"),
            ("history", "history"),
            ("dns", "DNS"),
            ("vm", "VMs"),
            ("status", "status"),
            ("hyperdrive", "hyperdrive"),
        ] {
            assert_eq!(plural(one), many);
        }
    }

    /// Suggesting integrations and asking for one are said as what they
    /// are, integration actions; asking keeps the integration it named.
    #[test]
    fn suggesting_and_asking_for_integrations_are_said_as_such() {
        let pill = |tool: &str, input: Value| says(json!({ "kind": "mcp", "server": "pill", "tool": tool, "input": input }));
        let suggest = pill("integration_suggest", json!({ "task": "track issues" }));
        assert_eq!((suggest.active.as_str(), suggest.done.as_str(), suggest.category), ("Suggesting integrations", "Suggested integrations", ActionCategory::Integration));
        let ask = pill("integration_request_access", json!({ "integration": "github", "reason": "open a PR" }));
        assert_eq!((ask.active.as_str(), ask.done.as_str(), ask.category), ("Asking for an integration", "Asked for an integration", ActionCategory::Integration));
        assert_eq!(ask.integration.as_deref(), Some("github"), "it keeps the integration it asked for");
    }

    /// Only a call a harness names bare by a discovery name is a look at
    /// its tools; a search of files is a search.
    #[test]
    fn a_discovery_call_is_known_by_its_bare_name_alone() {
        assert!(is_discovery_call(&json!({ "kind": "unknown", "name": "search", "input": { "query": "wiki_read" } })));
        assert!(is_discovery_call(&json!({ "kind": "unknown", "name": "describeTool", "input": {} })));
        assert!(!is_discovery_call(&json!({ "kind": "search", "pattern": "fn main" })), "a search of files");
        assert!(!is_discovery_call(&json!({ "kind": "unknown", "name": "read" })));
        assert!(!is_discovery_call(&json!({ "kind": "mcp", "server": "pill", "tool": "search", "input": {} })));
    }

    /// The integration a call used, for its icon: the one `integration_exec`
    /// and `integration_request_access` name (a built-in's `dev.pill.` off),
    /// AppDrop's own tools, a tool server the hub said serves one, and the
    /// built-ins' own programs run as commands. None for anything else.
    #[test]
    fn a_call_says_the_integration_it_used() {
        let via = |call: Value| says(call).integration;
        let exec = |integration: &str| json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": integration, "args": ["zones", "list"] } });
        assert_eq!(via(exec("cloudflare")).as_deref(), Some("cloudflare"));
        assert_eq!(via(exec(" dev.pill.Cloudflare ")).as_deref(), Some("cloudflare"));
        assert_eq!(via(exec("com.example.desk")).as_deref(), Some("com.example.desk"));
        assert_eq!(via(exec("not an id!")), None);
        assert_eq!(via(exec("")), None);
        assert_eq!(pair(exec("cloudflare")), ("Listing zones on Cloudflare".to_owned(), "Listed zones on Cloudflare".to_owned()), "its words are its command's");
        // Through `tool_run`, and by a harness's prefixed name.
        let run = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_request_access", "args": { "integration": "github", "reason": "open a PR" } } });
        assert_eq!(via(run).as_deref(), Some("github"));
        let prefixed = json!({ "kind": "unknown", "name": "mcp__pill__integration_exec", "input": { "integration": "stripe", "args": ["balance"] } });
        assert_eq!(via(prefixed).as_deref(), Some("stripe"));
        // AppDrop's own tools.
        let drop = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_appdrop_publish", "args": { "path": "/w/App.ipa" } } });
        assert_eq!(via(drop).as_deref(), Some("appdrop"));
        // A tool server the hub said serves one; one added by hand serves none.
        assert_eq!(via(json!({ "kind": "mcp", "server": "better-stack", "tool": "query", "input": {} })).as_deref(), Some("better-stack"));
        assert_eq!(via(json!({ "kind": "unknown", "name": "mcp__desk__forecast", "input": {} })).as_deref(), Some("com.example.desk"));
        assert_eq!(via(json!({ "kind": "mcp", "server": "docs", "tool": "search", "input": {} })), None);
        // A built-in's own program, run as a command.
        assert_eq!(via(json!({ "kind": "exec", "command": "gh pr list --repo pill-tech/pill" })).as_deref(), Some("github"));
        assert_eq!(via(json!({ "kind": "exec", "command": "cd pill && gh pr create --fill | tee out.txt", "description": "Open the pull request" })).as_deref(), Some("github"), "its words, its integration");
        assert_eq!(via(json!({ "kind": "exec", "command": "cf zones list" })).as_deref(), Some("cloudflare"));
        assert_eq!(via(json!({ "kind": "exec", "command": "fj pr list" })).as_deref(), Some("forgejo"));
        // Anything else uses none.
        for call in [
            json!({ "kind": "exec", "command": "cargo test" }),
            json!({ "kind": "readFile", "path": "src/lib.rs" }),
            json!({ "kind": "mcp", "server": "pill", "tool": "board_read", "input": {} }),
            json!({ "kind": "mcp", "server": "pill", "tool": "integration_catalog", "input": { "query": "deploys" } }),
        ] {
            assert_eq!(via(call.clone()), None, "{call}");
        }
    }
}
