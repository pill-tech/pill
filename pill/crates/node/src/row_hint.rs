//! The one small thing an action's folded line says beside its words
//! ([`ActionRowHint`]): what it was about, how much came back, or a change's
//! lines. Read by the node from the call and its answer, so a client draws
//! every folded line without asking for one detail.
//!
//! The client reads the same from a detail it has already
//! (`client/app/src/thread/actionUi/parsers`): `row_hint_cases.json`, beside
//! this file, is one table both are tested on.
//!
//! What it may say is narrow, as a folded line is read over a shoulder and a
//! label never says what a command was given
//! (`action_label`, `an_integrations_command_never_says_what_it_is_given`):
//! a count, a change's lines, a post's number; the name of a place of the
//! member's own, from a flag known to name one ([`SCOPES`]); a person's
//! display name. Never a bare phone number, an address, an id, a hash or an
//! ARN ([`is_sayable`]), nor any other flag's value. It is no part of the
//! label, and the label no part of it.

use pill_proto::transcript::ActionRowHint;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::action_label::{is_kind, is_raw_id, is_token, is_value};

/// The longest target said, in characters: a longer one is left out whole,
/// never cut.
const TARGET_CHARS: usize = 40;

/// The most bytes of an answer read for its count. A longer one says none:
/// its drawer counts it when it is opened.
pub(crate) const ANSWER_BYTES: usize = 1024 * 1024;

/// How an answer is counted, kept from a call to its return.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "as", rename_all = "snake_case")]
pub enum Tally {
    /// The records of a list, `unit` one of them.
    Records { unit: String },
    /// Lines found, as `path:line:text`.
    Matches,
    /// Pages a search of the web found.
    Pages,
    /// The number a board post was given.
    Post,
    /// A command's exit code, where it is not 0.
    Exit,
    /// An integration's program run, by Pill's tool or typed in a shell: its
    /// exit code where that is not 0, else what it printed, counted as `of`.
    Run {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<Box<Tally>>,
    },
}

/// What a call says of itself before it returns, and how its answer is
/// counted once it does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub hint: ActionRowHint,
    pub tally: Option<Tally>,
}

impl Plan {
    fn target(target: Option<String>) -> Self {
        Plan { hint: ActionRowHint { target, ..ActionRowHint::default() }, tally: None }
    }

    fn counted(self, tally: Tally) -> Self {
        Plan { tally: Some(tally), ..self }
    }

    /// The same of a program that says how it ended ([`Tally::Run`]).
    fn run(self) -> Self {
        Plan { tally: Some(Tally::Run { of: self.tally.map(Box::new) }), ..self }
    }

    /// The hint while the call runs: None where it says nothing yet.
    pub fn said(&self) -> Option<ActionRowHint> {
        Some(self.hint.clone()).filter(|hint| !hint.is_empty())
    }
}

/// `hint` once its call went well: what came back, counted, beside what it
/// was about. None where neither says anything.
pub fn settled(hint: Option<&ActionRowHint>, tally: Option<&Tally>, output: Option<&str>, exit_code: Option<i32>) -> Option<ActionRowHint> {
    let mut hint = hint.cloned().unwrap_or_default();
    let output = output.unwrap_or_default();
    let output = if output.len() <= ANSWER_BYTES { output } else { "" };
    let unboxed = tally.and_then(|_| unboxed(output));
    let read = unboxed.as_deref().unwrap_or(output);
    let counted = tally.and_then(|tally| count_of(tally, read, exit_code));
    if let Some((count, unit)) = counted.filter(|(count, _)| *count > 0) {
        hint.count = Some(count);
        hint.unit = Some(unit.to_owned());
    }
    Some(hint).filter(|hint| !hint.is_empty())
}

/// Whether an integration's program did not end well though its call did: it
/// exited with an error of its own, or was stopped before it ended. What it
/// was run to do cannot be said to be done.
pub fn ended_badly(tally: Option<&Tally>, output: Option<&str>, exit_code: Option<i32>) -> bool {
    if !matches!(tally, Some(Tally::Run { .. })) {
        return false;
    }
    let output = output.filter(|output| output.len() <= ANSWER_BYTES).unwrap_or_default();
    let ran = Ran::read(unboxed(output).as_deref().unwrap_or(output));
    ran.map_or(exit_code.is_some_and(|code| code != 0), |ran| ran.exit_code != Some(0))
}

/// What came back, and one of what: a list's records, or the number a unit of
/// its own says (`post`, `exit`).
fn count_of<'a>(tally: &'a Tally, read: &str, exit_code: Option<i32>) -> Option<(u64, &'a str)> {
    match tally {
        Tally::Records { unit } => records(read).map(|count| (count, unit.as_str())),
        Tally::Matches => matches(read).map(|count| (count, "match")),
        Tally::Pages => pages(read).map(|count| (count, "result")),
        Tally::Post => post_number(read).map(|number| (number, "post")),
        Tally::Exit => exit_code.and_then(|code| u64::try_from(code).ok()).map(|code| (code, "exit")),
        Tally::Run { of } => {
            let ran = Ran::read(read);
            let code = ran.as_ref().map_or(exit_code.map(i64::from), |ran| ran.exit_code);
            if let Some(code) = code.filter(|code| *code != 0) {
                return u64::try_from(code).ok().map(|code| (code, "exit"));
            }
            // One that was stopped, or whose output was cut, printed less
            // than all it had to say.
            if ran.as_ref().is_some_and(|ran| ran.truncated || ran.exit_code.is_none()) {
                return None;
            }
            let printed = ran.as_ref().map_or(read, |ran| &ran.stdout);
            count_of(of.as_deref()?, unboxed(printed).as_deref().unwrap_or(printed), None)
        }
    }
}

/// What `call` (the engine's, `{"kind": …}`) says on its folded line.
/// `integration`: the one its words say it used
/// ([`crate::action_label::NarratedAction::integration`]).
pub fn plan(call: &Value, integration: Option<&str>) -> Plan {
    let field = |name: &str| call.get(name).and_then(Value::as_str).unwrap_or_default();
    let input = call.get("input").unwrap_or(&Value::Null);
    match field("kind") {
        "exec" => shell(field("command"), integration),
        "editFile" | "writeFile" => change(field("old_string"), if call.get("new_string").is_some() { field("new_string") } else { field("content") }),
        "search" if !field("pattern").is_empty() => Plan::default().counted(Tally::Matches),
        "webSearch" if !field("query").is_empty() => Plan::default().counted(Tally::Pages),
        "mcp" if field("server") == crate::tools::SERVER => {
            let run = crate::tools::runs(field("tool"), input);
            tool(&run.tool, &run.arguments)
        }
        "mcp" => tool(field("tool"), input),
        "unknown" => {
            let name = field("name");
            let bare = pill_proto::tool_run::NAME_PREFIXES.iter().find_map(|prefix| name.strip_prefix(prefix));
            // Another server's, by a harness that puts its name before the tool's.
            let bare = bare.or_else(|| name.strip_prefix("mcp__")?.split_once("__").map(|(_, tool)| tool)).unwrap_or(name);
            // A shell, by a harness's own name for one.
            let typed = ["command", "CommandLine"].iter().find_map(|key| input.get(*key)?.as_str());
            if let Some(command) = typed.filter(|_| SHELLS.iter().any(|shell| bare.eq_ignore_ascii_case(shell))) {
                return shell(command, integration);
            }
            let run = crate::tools::runs(bare, input);
            tool(&run.tool, &run.arguments)
        }
        _ => Plan::default(),
    }
}

/// A tool of a server's, Pill's own or another's, by its name.
fn tool(name: &str, args: &Value) -> Plan {
    let word = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    match name {
        "integration_exec" => {
            let argv: Vec<String> = args.get("args").and_then(Value::as_array).into_iter().flatten().map(|word| word.as_str().unwrap_or_default().to_owned()).collect();
            let id = crate::action_label::integration_id(word("integration")).unwrap_or_default();
            if argv.is_empty() { Plan::default() } else { command_line(&id, &argv).run() }
        }
        "channel_send" => {
            let to = [word("to"), word("channel")].into_iter().find(|to| !to.is_empty()).unwrap_or_default();
            Plan::target(person(to))
        }
        "board_post" | "board_reply" if !word("body").is_empty() => Plan::default().counted(Tally::Post),
        "job_start" => {
            let size = args.get("sandbox").and_then(|sandbox| sandbox.get("size")).and_then(Value::as_str).unwrap_or_default();
            if (1..=16).contains(&size.len()) && size.chars().all(|c| c.is_ascii_lowercase()) {
                return Plan { hint: ActionRowHint { target: Some(size.to_owned()), unit: Some("sandbox".into()), ..ActionRowHint::default() }, tally: None };
            }
            Plan::target(Some(word("node").to_owned()).filter(|node| is_sayable(node)))
        }
        _ if searches_the_web(name) && !word("query").is_empty() => Plan::default().counted(Tally::Pages),
        _ if ["search", "grep"].iter().any(|search| name.eq_ignore_ascii_case(search)) && !(word("pattern").is_empty() && word("query").is_empty()) => Plan::default().counted(Tally::Matches),
        _ => Plan::default().counted(Tally::Records { unit: unit_of(&[name.to_owned()]) }),
    }
}

/// Whether a tool searches the web, by its name.
fn searches_the_web(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("web_search") || name.contains("websearch") || name == "perplexity_search"
}

/// Tools that run a shell, by the names harnesses with no kind of their own
/// for it give them.
const SHELLS: &[&str] = &["run_command", "run_terminal_cmd", "run_shell_command", "bash", "shell"];

/// The programs whose integration has a name of its own.
const PROGRAMS: [(&str, &str); 4] = [("gh", "github"), ("cf", "cloudflare"), ("himalaya", "emails"), ("imsg", "imessage")];

/// A shell command: one of an integration's program alone reads as the
/// integration's own call does; any other says only an exit that is not 0.
fn shell(command: &str, integration: Option<&str>) -> Plan {
    let words = plain_words(command);
    let known = words.as_ref().and_then(|words| words.first()).and_then(|program| {
        let named = PROGRAMS.iter().find(|(name, _)| name == program).map(|(_, id)| (*id).to_owned());
        named.or_else(|| integration.filter(|id| *id == program).map(str::to_owned))
    });
    match (known, words) {
        (Some(id), Some(words)) => command_line(&id, &words[1..]).run(),
        _ if command.trim().is_empty() => Plan::default(),
        _ => Plan::default().counted(Tally::Exit),
    }
}

/// A command as its words, or None where the shell does more than run one
/// program (a pipe, a list, a second line, a substitution, a redirect), or
/// where what it was given is known to the shell alone (`"$REPO"`).
fn plain_words(command: &str) -> Option<Vec<String>> {
    let (mut out, mut word) = (Vec::new(), String::new());
    let (mut on, mut quote) = (false, None);
    let mut chars = command.trim().chars().peekable();
    while let Some(c) = chars.next() {
        // A line carried on over its end, but inside single quotes.
        if c == '\\' && quote != Some('\'') && chars.next_if_eq(&'\n').is_some() {
            continue;
        }
        match quote {
            Some(open) if c == open => quote = None,
            Some('"') if matches!(c, '$' | '`') => return None,
            Some('"') if c == '\\' && chars.peek().is_some_and(|next| matches!(next, '"' | '\\' | '$' | '`')) => word.extend(chars.next()),
            Some(_) => word.push(c),
            None => match c {
                '\'' | '"' => (quote, on) = (Some(c), true),
                '\\' => {
                    word.extend(chars.next());
                    on = true;
                }
                '\n' => return None,
                '#' if !on => return None,
                c if c.is_whitespace() => {
                    if std::mem::take(&mut on) {
                        out.push(std::mem::take(&mut word));
                    }
                }
                '|' | '&' | ';' | '<' | '>' | '`' | '$' | '(' | ')' => return None,
                c => {
                    word.push(c);
                    on = true;
                }
            },
        }
    }
    if quote.is_some() {
        return None;
    }
    if on {
        out.push(word);
    }
    Some(out)
}

/// A command line's own words, and its flags with what each is given.
struct Line {
    words: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

/// Flags that take no value, though a word may follow them.
const SWITCHES: &[&str] = &["draft", "web", "all", "recursive", "force", "yes", "watch", "paginate", "no-cli-pager", "no-color", "dry-run"];

impl Line {
    fn read(integration: &str, argv: &[String]) -> Line {
        let dashed = |word: &str| {
            let name = word.strip_prefix("--").or_else(|| word.strip_prefix('-'))?;
            name.starts_with(|c: char| c.is_ascii_alphabetic()).then(|| name.to_owned())
        };
        let flag = |word: &str| dashed(word).filter(|name| name.split('=').next().is_some_and(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))));
        let mut line = Line { words: Vec::new(), flags: Vec::new() };
        let mut argv = argv.iter().peekable();
        while let Some(word) = argv.next() {
            let Some(name) = flag(word) else {
                line.words.push(word.clone());
                continue;
            };
            if let Some((name, value)) = name.split_once('=') {
                line.flags.push((long_name(integration, name).to_owned(), Some(value.to_owned())));
                continue;
            }
            let name = long_name(integration, &name).to_owned();
            let value = if SWITCHES.contains(&name.as_str()) { None } else { argv.next_if(|next| dashed(next).is_none()).cloned() };
            line.flags.push((name, value));
        }
        line
    }

    fn flag(&self, name: &str) -> &str {
        self.flags.iter().find(|(flag, _)| flag == name).and_then(|(_, value)| value.as_deref()).unwrap_or_default()
    }

    /// Where it ran: the first of [`SCOPES`] it was given that may be said.
    fn scope(&self) -> Option<String> {
        SCOPES.iter().find_map(|scope| {
            let given = self.flag(scope);
            // A repository by its own name: whose it is, its drawer says.
            let name = if *scope == "repo" { given.trim_end_matches('/').rsplit('/').next().unwrap_or(given) } else { given };
            is_sayable(name).then(|| name.to_owned())
        })
    }
}

/// A one-letter flag by its long name, where its program is known to mean
/// that by it.
fn long_name<'a>(integration: &str, flag: &'a str) -> &'a str {
    match (integration, flag) {
        ("github" | "gitlab", "R") => "repo",
        ("github", "L") => "limit",
        ("github", "s") => "state",
        ("kubectl" | "helm" | "argocd", "n") => "namespace",
        ("flyctl" | "heroku", "a") => "app",
        _ => flag,
    }
}

/// Flags that name a place of the member's own a call was about, in the
/// order they are looked for. Never `env`: several programs are given a
/// secret by it (`--env KEY=value`).
const SCOPES: &[&str] = &["zone", "repo", "project", "app", "cluster", "namespace", "profile", "region", "environment"];

/// An integration's command line.
fn command_line(integration: &str, argv: &[String]) -> Plan {
    // Its program's name said again before its words is no word of them.
    let again = |word: &String| word == integration || PROGRAMS.contains(&(word.as_str(), integration));
    let argv = match argv {
        [first, rest @ ..] if !rest.is_empty() && again(first) => rest,
        _ => argv,
    };
    let line = Line::read(integration, argv);
    let word = |at: usize| line.words.get(at).map(String::as_str).unwrap_or_default();
    let by_scope = Plan::target(line.scope());
    match (integration, word(0), word(1)) {
        ("github", noun @ ("pr" | "issue"), "list") => by_scope.counted(Tally::Records { unit: noun.to_owned() }),
        ("emails", "message" | "template", "send" | "write") => Plan::target(mail_to(word(2)).and_then(|to| person(&to))),
        (_, "send", _) if !line.flag("to").is_empty() && !(line.flag("text").is_empty() && line.flag("message").is_empty()) => Plan::target(person(line.flag("to"))),
        _ => by_scope.counted(Tally::Records { unit: unit_of(&line.words) }),
    }
}

/// Who a letter is to, as its headers say it.
fn mail_to(raw: &str) -> Option<String> {
    let text = raw.replace("\r\n", "\n");
    let (head, _) = text.split_once("\n\n")?;
    head.lines().find_map(|line| line.get(..3).filter(|name| name.eq_ignore_ascii_case("to:")).map(|_| line[3..].trim().to_owned()))
}

/// The name of whom something went to (`Maya Lindqvist <maya@…>`): none for
/// a bare number or address, several people, or a name that holds one.
fn person(said: &str) -> Option<String> {
    let said = said.trim();
    let name = match said.split_once('<') {
        Some((name, address)) if address.ends_with('>') && !address.contains('<') => name.trim().trim_matches('"').trim(),
        Some(_) => return None,
        None => said,
    };
    // Said with no address beside it, one with any digit may be a handle.
    let bare = name.len() == said.len() && name.contains(|c: char| c.is_ascii_digit() || c == '+');
    let digits = |name: &str| bare || name.split(|c: char| !c.is_ascii_digit()).any(|run| run.len() >= 3);
    let encoded = name.contains("=?");
    (is_sayable(name) && !digits(name) && !encoded && !name.contains("://")).then(|| name.to_owned())
}

/// Whether a name may stand on a folded line: short, and no address, phone
/// number, id, hash, ARN, key, path, or `KEY=value`. A doubt is a no: the
/// drawer says it. The client decides the same (`isSayable`), and the two are
/// held to one table (`refused` and `sayable`, `row_hint_cases.json`).
fn is_sayable(name: &str) -> bool {
    let long_run = name.split(|c: char| !c.is_ascii_digit()).any(|run| run.len() >= 5);
    // `+1 (415) 555-0132`, `415.555.0132`: a number however it is spaced.
    let digits = name.chars().filter(char::is_ascii_digit).count();
    let number = digits >= 7 && !name.chars().any(char::is_alphabetic);
    // What reads as hex alone and holds a digit is a hash, cut short or not.
    let hash = name.len() >= 7 && digits > 0 && name.chars().all(|c| c.is_ascii_hexdigit());
    // `10.0.1.42`, `10.0.0.0/8`, `fe80::1`.
    let part = |part: &str| (1..=3).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit());
    let ip = name.contains("::") || name.split(|c: char| !c.is_ascii_digit() && c != '.').any(|run| run.split('.').count() == 4 && run.split('.').all(part));
    // A character that is drawn as none, or turns the line round it.
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    !name.trim().is_empty()
        && name.chars().count() <= TARGET_CHARS
        && !name.contains(['@', '='])
        && !name.to_ascii_lowercase().starts_with("arn:")
        && !(long_run || number || hash || ip)
        && !name.chars().any(hidden)
        && !name.split_whitespace().any(|word| is_raw_id(word) || is_token(word) || is_value(word))
}

/// The verbs of a command that lists.
const LISTS: &[&str] = &["list", "ls", "get", "describe", "search", "find", "show"];

/// What a list is of, as one of it, in the command's own word (`dns records
/// list`, `describe-instances`, `list_issues`): `row` where it says none, or
/// one that may be somebody's own word ([`is_kind`]).
fn unit_of(words: &[String]) -> String {
    let many = |word: &str| word.ends_with('s') && !word.ends_with("ss");
    let said = match words.iter().position(|word| LISTS.contains(&word.as_str())) {
        // What is looked for is somebody's own words, never a kind of thing.
        Some(0) if matches!(words[0].as_str(), "search" | "find") => None,
        Some(0) => words.get(1).filter(|word| many(word)).cloned(),
        Some(at) => Some(words[at - 1].clone()),
        None => words.iter().find_map(|word| {
            let named = |verb: &str| word.strip_prefix(verb).and_then(|rest| rest.strip_prefix(['-', '_'])).filter(|rest| many(rest));
            let verbs = |word: &str| ["_list", "-list", "_search", "-search"].iter().find_map(|end| word.strip_suffix(end).map(str::to_owned));
            ["list", "describe", "get", "search"].iter().find_map(|verb| named(verb).map(str::to_owned)).or_else(|| verbs(word))
        }),
    };
    let noun = said.unwrap_or_default().to_lowercase();
    if noun.len() < 3 || !noun.starts_with(|c: char| c.is_ascii_lowercase()) || noun.contains(|c: char| c.is_ascii_digit()) || !is_kind(&noun) {
        return "row".to_owned();
    }
    let noun = noun.replace(['-', '_'], " ");
    one_of(&noun)
}

/// One of a kind of thing said as many (`policies` is `policy`).
fn one_of(noun: &str) -> String {
    if let Some(stem) = noun.strip_suffix("ies") {
        return format!("{stem}y");
    }
    if ["sses", "xes", "ches", "shes"].iter().any(|end| noun.ends_with(end)) {
        return noun[..noun.len() - 2].to_owned();
    }
    match noun.strip_suffix('s') {
        Some(stem) if !stem.ends_with('s') => stem.to_owned(),
        _ => noun.to_owned(),
    }
}

/// The lines a change put in and took out, those both sides share at either
/// end left out. One that says neither side (a patch whose text the engine
/// does not pass on) says nothing.
fn change(before: &str, after: &str) -> Plan {
    fn lines(text: &str) -> Vec<&str> {
        if text.is_empty() { Vec::new() } else { text.strip_suffix('\n').unwrap_or(text).split('\n').collect() }
    }
    let (was, is) = (lines(before), lines(after));
    if was.is_empty() && is.is_empty() {
        return Plan::default();
    }
    let head = was.iter().zip(&is).take_while(|(a, b)| a == b).count();
    let foot = was[head..].iter().rev().zip(is[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let count = |side: &[&str]| Some((side.len() - head - foot) as u64);
    Plan { hint: ActionRowHint { added: count(&is), removed: count(&was), ..ActionRowHint::default() }, tally: None }
}

// ---------------------------------------------------------------------------
// The answer.

/// An answer out of the envelope a tool server puts it in
/// (`{"content": [{"type": "text", "text": …}]}`), or that list alone. None
/// for one in none.
pub(crate) fn unboxed(text: &str) -> Option<String> {
    if !text.contains("\"text\"") {
        return None;
    }
    let json: Value = serde_json::from_str(text.trim()).ok()?;
    let parts = json.as_array().or_else(|| json.get("content")?.as_array()).filter(|parts| !parts.is_empty())?;
    let said: Option<Vec<&str>> = parts.iter().map(|part| part.get("text").filter(|_| part.get("type").and_then(Value::as_str) == Some("text"))?.as_str()).collect();
    said.map(|said| said.join("\n"))
}

/// What an integration's program printed and how it ended, out of the answer
/// Pill's tool gives (`integration_exec`, the hub's `integrations.rs`):
/// `{"exit_code", "stdout", "stderr", "truncated", …}`, or, where its output
/// went to a file, that file's path in place of `stdout`.
struct Ran {
    /// None: it was stopped before it ended.
    exit_code: Option<i64>,
    stdout: String,
    truncated: bool,
}

impl Ran {
    /// None for an answer that is none of these: a shell's own.
    fn read(text: &str) -> Option<Ran> {
        let said = text.trim();
        if !said.starts_with('{') || !said.contains("\"exit_code\"") {
            return None;
        }
        let Ok(mut json) = serde_json::from_str::<Value>(said) else { return Ran::cut(said) };
        let exit_code = json.get("exit_code")?.as_i64();
        let truncated = json.get("truncated").and_then(Value::as_bool).unwrap_or_default();
        let stdout = match json.get_mut("stdout").map(Value::take) {
            Some(Value::String(stdout)) => stdout,
            _ => json.get("output_file").filter(|path| path.is_string()).map(|_| String::new())?,
        };
        Some(Ran { exit_code, stdout, truncated })
    }

    /// One an adapter cut inside itself: the hub writes its keys in order, so
    /// how it ended is there still. A key inside a text it holds has its
    /// quotes escaped, so none is found there.
    fn cut(said: &str) -> Option<Ran> {
        let (before, after) = said.split_once("\"exit_code\":")?;
        let (code, _) = after.split_once(',').filter(|_| before.ends_with(['{', ',']))?;
        let exit_code = if code == "null" { None } else { Some(code.parse().ok()?) };
        Some(Ran { exit_code, stdout: String::new(), truncated: true })
    }
}

/// How an adapter ends an answer it cut (Pi's, Muse's and ACP's).
const CUT_MARK: &str = "\u{2026} [truncated]";

/// Whether an answer was cut short: it says so, or it is as long as the most
/// an adapter keeps of one, whose end it keeps with no word of the rest
/// ([`zeron_proto::command_output_cap`]). None of its counts would be so.
fn is_cut(text: &str) -> bool {
    // A character that did not fit leaves it up to three bytes short.
    if (zeron_proto::COMMAND_OUTPUT_CAP - 3..=zeron_proto::COMMAND_OUTPUT_CAP).contains(&text.len()) {
        return true;
    }
    let text = text.trim_end();
    if text.ends_with('\u{2026}') || text.ends_with(CUT_MARK) {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    ["characters", "lines", "bytes", "tokens", "output"].iter().any(|what| ["truncated", "omitted"].iter().any(|how| lower.contains(&format!("{what} {how}"))))
}

/// How many records an answer holds: a JSON list of them (itself, or the one
/// list in its envelope), tab separated rows, a record a line, a program's own
/// table ([`columns`]) or comma separated rows ([`comma_rows`]). None for
/// anything else.
fn records(text: &str) -> Option<u64> {
    let said = text.trim();
    if said.starts_with(['[', '{'])
        && let Ok(json) = serde_json::from_str::<Value>(said)
    {
        return list_in(&json, 0).map(|list| list as u64);
    }
    if is_cut(text) {
        return None;
    }
    let lines: Vec<&str> = said.lines().filter(|line| !line.trim().is_empty()).collect();
    let tabs = |line: &&str| line.split('\t').count();
    let first = tabs(lines.first()?);
    if first >= 2 && lines.iter().all(|line| tabs(line) == first) {
        return Some(lines.len() as u64);
    }
    let record = |line: &&str| line.trim_start().starts_with('{') && serde_json::from_str::<Map<String, Value>>(line).is_ok();
    if lines.len() >= 2 && lines.iter().all(record) {
        return Some(lines.len() as u64);
    }
    columns(said).or_else(|| comma_rows(said))
}

/// How many comma separated rows stand under a line of names, as many values
/// in each. Prose with commas in it is none: a space follows them.
fn comma_rows(text: &str) -> Option<u64> {
    let said = text.replace('\r', "");
    let (mut head, mut row, mut rows) = (None::<Vec<String>>, Vec::new(), 0);
    let (mut cell, mut quoted, mut was) = (String::new(), false, false);
    let mut chars = said.trim().chars().chain(['\n']).peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.next_if_eq(&'"').is_some() => cell.push('"'),
            '"' if quoted => quoted = false,
            _ if quoted => cell.push(c),
            '"' if cell.is_empty() && !was => (quoted, was) = (true, true),
            ',' | '\n' => {
                if !was && cell.starts_with(char::is_whitespace) {
                    return None;
                }
                was = false;
                row.push(std::mem::take(&mut cell));
                if c == '\n' {
                    let row = std::mem::take(&mut row);
                    match &head {
                        None => head = Some(row),
                        Some(head) if head.len() == row.len() => rows += 1,
                        Some(_) => return None,
                    }
                }
            }
            _ if was => return None,
            _ => cell.push(c),
        }
    }
    let head = head?;
    let named = |name: &String| {
        name.len() <= 41 && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ' ' | '.' | '#' | '%' | '(' | ')' | '/' | '-'))
    };
    let apart = head.iter().collect::<std::collections::HashSet<_>>().len() == head.len();
    (!quoted && head.len() >= 2 && rows > 0 && apart && head.iter().all(named)).then_some(rows)
}

/// The most columns a table set by spaces is read with.
const COLUMNS_READ: usize = 64;

/// How many rows a table set by spaces holds: a line of names in capitals,
/// two spaces or more between them, each row's values under them
/// (`kubectl get`, `docker ps`). None where a value runs over the start of
/// the next column's.
fn columns(text: &str) -> Option<u64> {
    let lines: Vec<Vec<char>> = text.lines().filter(|line| !line.trim().is_empty()).map(|line| line.trim_end_matches('\r').chars().collect()).collect();
    let (head, rows) = lines.split_first()?;
    let named = |c: &char| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '_' | '/' | '(' | ')' | '%' | '.' | ' ' | '-');
    if rows.is_empty() || !head[0].is_ascii_uppercase() || !head.iter().all(named) {
        return None;
    }
    // Where each name after the first starts.
    let starts: Vec<usize> = (2..head.len()).filter(|&at| head[at] != ' ' && head[at - 1] == ' ' && head[at - 2] == ' ').collect();
    let apart = |row: &Vec<char>| starts.iter().all(|&at| row.len() < at || row[at - 1] == ' ');
    // Each name once: said twice, which is whose cannot be told.
    let ends = starts.iter().copied().chain([head.len()]);
    let names: std::collections::HashSet<String> = std::iter::once(0).chain(starts.iter().copied()).zip(ends).map(|(from, to)| head[from..to].iter().collect::<String>().trim().to_owned()).collect();
    ((1..COLUMNS_READ).contains(&starts.len()) && names.len() == starts.len() + 1 && rows.iter().all(apart)).then_some(rows.len() as u64)
}

/// The keys an envelope holds its one list or its answer under.
const ENVELOPES: &[&str] = &["result", "results", "items", "data", "nodes", "rows", "output"];

/// How many records the one list in `json` holds.
fn list_in(json: &Value, depth: usize) -> Option<usize> {
    let records = |value: &Value| value.as_array().filter(|list| !list.is_empty() && list.iter().all(Value::is_object)).map(Vec::len);
    if let Some(count) = records(json) {
        return Some(count);
    }
    let map: &Map<String, Value> = json.as_object()?;
    if let Some(count) = ENVELOPES.iter().find_map(|key| records(map.get(*key)?)) {
        return Some(count);
    }
    let mut inside = map.values().filter(|value| value.is_object() || value.is_array());
    match (inside.next(), inside.next()) {
        (Some(one), None) if records(one).is_some() => records(one),
        _ if depth < 2 => ENVELOPES.iter().find_map(|key| list_in(map.get(*key).filter(|value| value.is_object())?, depth + 1)),
        _ => None,
    }
}

/// How many lines a search found, where every line of its answer is one.
fn matches(text: &str) -> Option<u64> {
    let one = |line: &str| {
        let Some((path, rest)) = line.split_once(':') else { return false };
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        !path.is_empty() && !path.starts_with(char::is_whitespace) && digits > 0 && rest[digits..].starts_with([':', '-'])
    };
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    (!is_cut(text) && !lines.is_empty() && lines.iter().all(|line| one(line))).then_some(lines.len() as u64)
}

/// Whether an address is one the drawer links to, as the client tells
/// (`httpsHref`): `https:` with a host, and no name or password before it
/// (`https://github.com@evil.example` is another's page). Both read it by the
/// one standard browsers do.
fn is_page(url: &str) -> bool {
    reqwest::Url::parse(url.trim()).is_ok_and(|url| url.scheme() == "https" && url.has_host() && url.username().is_empty() && url.password().unwrap_or_default().is_empty())
}

/// How many pages with an `https` address a search of the web found.
fn pages(text: &str) -> Option<u64> {
    let said = text.trim();
    if said.starts_with(['[', '{']) {
        let json: Value = serde_json::from_str(said).ok()?;
        let list = json.as_array().or_else(|| ENVELOPES.iter().find_map(|key| json.get(*key)?.as_array()))?;
        let found = list.iter().filter(|page| ["url", "link"].iter().find_map(|key| page.get(*key)?.as_str().filter(|url| !url.is_empty())).is_some_and(is_page)).count();
        return Some(found as u64);
    }
    if is_cut(text) {
        return None;
    }
    // Exa's: a `Title:` line begins each page, its `URL:` on a line under it.
    let mut found = 0;
    let mut open = false;
    for line in said.lines() {
        if line.starts_with("Title: ") {
            open = true;
        } else if open && let Some(url) = line.strip_prefix("URL: ") {
            open = false;
            found += u64::from(is_page(url));
        }
    }
    Some(found)
}

/// The number a board post was given, out of the hub's answer
/// (`{"output": {"kind": "board", "board": {"seq": …}}}`).
fn post_number(text: &str) -> Option<u64> {
    let json: Value = serde_json::from_str(text.trim()).ok()?;
    let inside = |json: &Value, key: &str| json.get(key).filter(|inner| inner.is_object()).cloned();
    let output = inside(&json, "output").unwrap_or(json);
    inside(&output, "board").unwrap_or(output).get("seq")?.as_u64()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The hint of `call` once it went well with `output`.
    fn hint(call: Value, integration: Option<&str>, output: &str, exit_code: Option<i32>) -> Option<ActionRowHint> {
        let plan = plan(&call, integration);
        settled(plan.said().as_ref(), plan.tally.as_ref(), Some(output), exit_code)
    }

    /// The same of an integration's program that printed `stdout`, in the
    /// answer the hub gives of it.
    fn exec_of(integration: &str, args: &[&str], stdout: &str) -> Option<ActionRowHint> {
        let output = json!({ "duration_ms": 412, "exit_code": 0, "integration": integration, "profile": null, "stderr": "", "stdout": stdout, "truncated": false }).to_string();
        hint(json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": integration, "args": args } }), Some(integration), &output, None)
    }

    fn table() -> Value {
        serde_json::from_str(include_str!("row_hint_cases.json")).unwrap()
    }

    fn names(key: &str) -> Vec<String> {
        serde_json::from_value(table()[key].take()).unwrap()
    }

    /// Every case of the table the client is held to as well.
    #[test]
    fn the_shared_cases_read_as_the_client_reads_them() {
        let cases: Vec<Value> = serde_json::from_value(table()["cases"].take()).unwrap();
        assert!(cases.len() >= 70, "{}", cases.len());
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let exit = case.get("exit_code").and_then(Value::as_i64).map(|code| code as i32);
            let said = hint(case["call"].clone(), case.get("integration").and_then(Value::as_str), case["output"].as_str().unwrap_or_default(), exit);
            assert_eq!(serde_json::to_value(said).unwrap(), case["hint"], "{name}");
        }
    }

    /// No phone number, address, id, hash, ARN, key or path is ever a target,
    /// however it is given; nor is any flag that names no place of the
    /// member's own.
    #[test]
    fn a_target_is_never_a_number_an_address_or_an_id() {
        for given in &names("refused") {
            assert!(!is_sayable(given), "{given:?}");
            for args in [["zones", "list", "--project", given], ["x", "y", "--profile", given]] {
                assert_eq!(exec_of("aws", &args, ""), None, "{given:?}");
            }
            assert_eq!(person(given), None, "{given:?}");
            assert_eq!(person(&format!("<{given}>")), None, "{given:?}");
            assert_eq!(hint(json!({ "kind": "mcp", "server": "pill", "tool": "channel_send", "input": { "to": given, "text": "hi" } }), None, "", None), None, "{given:?}");
        }
        for given in names("sayable") {
            assert!(is_sayable(&given), "{given:?}");
        }
        for flag in ["--to", "--name", "--token", "--query", "--user", "--id", "-n", "--title", "--env"] {
            assert_eq!(exec_of("aws", &["x", "y", flag, "someone"], ""), None, "{flag}");
        }
        // Whom, by name alone: never the address beside it.
        assert_eq!(person("\"Maya Lindqvist\" <maya@northwind.example>").as_deref(), Some("Maya Lindqvist"));
        for several in ["Maya <m@x.example>, Sam <s@x.example>", "Desk 415 <d@x.example>", "=?utf-8?B?TWF5YQ==?= <m@x.example>"] {
            assert_eq!(person(several), None, "{several}");
        }
    }

    /// What a list counts is its command's own word for a kind of thing, and
    /// never a word of somebody's own.
    #[test]
    fn a_unit_is_a_kind_of_thing() {
        for (words, unit) in [
            ("dns records list", "record"), ("zone list", "zone"), ("ec2 describe-instances", "instance"), ("rds describe-db-instances", "db instance"), ("get pods", "pod"), ("iam list-policies", "policy"),
            ("list_issues", "issue"), ("items_list", "item"), ("s3 ls", "row"), ("addresses list", "address"), ("get acmes", "row"), ("get pod web", "row"), ("search invoices", "row"), ("search dentist", "row"),
            ("acme list", "row"), ("search_code", "row"), ("", "row"),
        ] {
            let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
            assert_eq!(unit_of(&words), unit, "{words:?}");
        }
    }

    /// An answer cut short, too long, empty or in words counts nothing, and
    /// what the call was about is said still.
    #[test]
    fn an_answer_it_cannot_count_says_no_count() {
        let list = ["pr", "list", "--repo", "northwind/trading-core"];
        let about = Some(ActionRowHint { target: Some("trading-core".into()), ..ActionRowHint::default() });
        let long = format!("[{}]", vec!["{\"number\":1,\"title\":\"x\"}"; 60_000].join(","));
        assert!(long.len() > ANSWER_BYTES);
        for output in ["", "[]", "no pull requests match", "[{\"number\":1},{\"num", "1\ta\n2\tb\n\u{2026}", "1\ta\n[12 lines truncated]\tb", "1\ta\n2\tb\n\u{2026} [truncated]", long.as_str()] {
            assert_eq!(exec_of("github", &list, output), about, "{:.40}", output);
        }
        assert_eq!(plan(&json!({}), None), Plan::default());
        assert_eq!(plan(&json!({ "kind": "mcp", "server": "x" }), None).said(), None);
    }

    /// An adapter that keeps only the end of a long answer (Codex's) says no
    /// word of it: one as long as the most it keeps is counted by nobody.
    #[test]
    fn an_answer_as_long_as_the_most_kept_of_one_says_no_count() {
        let most = zeron_proto::COMMAND_OUTPUT_CAP;
        let row = "7\tSettle partial fills\n";
        let whole = row.repeat(most / row.len() + 40);
        let listed = |output: &str| hint(json!({ "kind": "exec", "command": "gh pr list" }), Some("github"), output, None).and_then(|hint| hint.count);
        let kept = zeron_proto::command_output_cap(&whole).unwrap();
        assert_eq!((kept.len(), listed(&kept)), (most, None));
        assert_eq!(listed(&kept[3..]), None, "started past a character that did not fit");
        assert!(listed(&row.repeat(100)) == Some(100) && listed(&whole) == Some(whole.lines().count() as u64), "one shorter, or longer, is whole");
        let found = "a.rs:7:x\n".repeat(most / 9 + 1);
        assert_eq!(matches(&found[found.len() - most..]), None);
        assert_eq!(matches("a.rs:7:x\na.rs:8:x"), Some(2));
    }

    /// A page is counted where the drawer links to it, and only there: no name
    /// before its host, no address that is none, and a host that is a number.
    #[test]
    fn a_page_is_counted_where_the_drawer_links_to_it() {
        for (url, linked) in [
            ("https://one.example/a", true), (" https://one.example ", true), ("HTTPS://One.example/a b", true), ("https://[::1]/", true), ("https://[::1]:8443/x", true), ("https://\u{4f8b}.example/", true),
            ("https://github.com@evil.example/", false), ("https://user:pw@one.example/", false), ("https://:pw@one.example/", false), ("https://a b", false), ("https://a b.example/", false), ("https://[::1", false),
            ("https://", false), ("https:///", false), ("http://one.example/", false), ("javascript:alert(1)", false), ("one.example", false), ("", false),
        ] {
            assert_eq!(is_page(url), linked, "{url:?}");
            assert_eq!(pages(&json!([{ "url": url }, { "url": "", "link": "https://two.example/" }]).to_string()), Some(1 + u64::from(linked)), "{url:?}");
            assert_eq!(pages(&format!("Title: One\nURL: {url}\n\nTitle: Two\nURL: https://two.example/")), Some(1 + u64::from(linked)), "{url:?}");
        }
    }

    /// A web search of Claude Code's own, as its adapter keeps it, is counted by
    /// its pages, and its note that an answer was too long counts nothing.
    #[test]
    fn a_search_of_claude_codes_own_is_counted_by_its_pages() {
        let pages: Vec<Value> = (0..10).map(|n| json!({ "title": format!("Page {n}: what it is"), "url": format!("https://www.one.example/a-{n}?gi=8239a6f9225d") })).collect();
        let call = json!({ "kind": "webSearch", "query": "half to even" });
        let said = hint(call.clone(), None, &json!({ "results": pages }).to_string(), None).unwrap();
        assert_eq!((said.count, said.unit.as_deref()), (Some(10), Some("result")));
        let long = "Error: result (780,643 characters across 1 line) exceeds maximum allowed tokens\n\u{2026} [truncated]";
        assert!(is_cut(long));
        assert_eq!(hint(call, None, long, None), None);
        assert_eq!(exec_of("aws", &["zones", "list"], long), None);
    }

    /// A program that ended with an error, or was stopped, did not do what it
    /// was run for, whole or cut; any other answer says nothing of it.
    #[test]
    fn a_run_that_did_not_end_well_is_told_from_one_that_did() {
        let run = Tally::Run { of: None };
        let said = |code: Value| json!({ "duration_ms": 4, "exit_code": code, "stderr": "", "stdout": "x", "truncated": false }).to_string();
        for (output, exit_code, badly) in [
            (said(json!(0)), None, false), (said(json!(1)), None, true), (said(json!(-1)), None, true), (said(Value::Null), None, true),
            (said(json!(2))[..50].to_owned(), None, true), (said(json!(0))[..50].to_owned(), None, false), (json!([{ "type": "text", "text": said(json!(1)) }]).to_string(), None, true),
            ("HTTP 404".to_owned(), Some(1), true), ("ok".to_owned(), Some(0), false), ("ok".to_owned(), None, false), (String::new(), None, false),
        ] {
            assert_eq!(ended_badly(Some(&run), Some(&output), exit_code), badly, "{output}");
            assert!(!ended_badly(Some(&Tally::Exit), Some(&output), exit_code) && !ended_badly(None, Some(&output), exit_code));
        }
    }

    /// Kept from a call to its return as it is written, over a restart.
    #[test]
    fn a_tally_reads_as_it_was_written() {
        for tally in [Tally::Records { unit: "zone".into() }, Tally::Matches, Tally::Pages, Tally::Post, Tally::Exit, Tally::Run { of: None }, Tally::Run { of: Some(Box::new(Tally::Records { unit: "pr".into() })) }] {
            let written = serde_json::to_value(&tally).unwrap();
            assert_eq!(serde_json::from_value::<Tally>(written).unwrap(), tally);
        }
    }
}
