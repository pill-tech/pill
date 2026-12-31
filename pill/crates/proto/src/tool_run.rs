//! How a call of `tool_run` (one tool run by name through another) is read,
//! shared by the hub, which runs it, and the node, which waits for it,
//! sends it again after a reconnect and says whether a late answer may
//! still be done. Both read a call with [`unwrap`], so for every tool the
//! hub knows (and the node, by [`served`]) they agree on the tool a call
//! runs, its arguments and whether it is refused.
//!
//! A model sends `tool_run` in more shapes than it is taught (Hill-Climb
//! Wave 5A): `input` or `arguments` for `args`, `tool` for `name` (Wave
//! 11B), its harness's prefixes on the name
//! (`mcp__pill__wiki_read`, `mcp_pill_wiki_read`, `pill.wiki_read`,
//! `pill:wiki_read`), `.` for `_`, `tool_run` of
//! `tool_run` (at most [`RUN_DEPTH`] deep), and the whole call written into
//! `name` (`board_post", "args": {...}`), and `args` as the JSON text of
//! their object ([`args_text`], Wave 23D). Each is read as it was meant and
//! never guessed past that.
//!
//! Pure: nothing here knows the hub or the node. A caller says which names
//! are tools (`known`), as its own list says them; a node, which is not
//! given the hub's whole list, uses [`served`].

use std::borrow::Cow;

use serde_json::{json, Value};

/// The name of Pill's own tool server, as every harness is given it: a
/// `tool_run` on another server is that server's tool, never this one.
pub const PILL_SERVER: &str = "pill";
/// The hub's tool that runs another by name.
pub const TOOL_RUN: &str = "tool_run";
/// The hub's tool that finds the tools a thread is not listed.
pub const TOOL_FIND: &str = "tool_find";
/// The names a model sends meaning [`TOOL_FIND`]: its own and a harness's
/// (`pill_search_tools`, its prefix taken off by [`normalized_name`]).
pub const FIND_NAMES: &[&str] = &[TOOL_FIND, "search_tools"];
/// The names a model sends meaning [`TOOL_RUN`] (`pill_call_tool`).
pub const RUN_NAMES: &[&str] = &[TOOL_RUN, "call_tool"];
/// How many `tool_run`s deep one call is unwrapped: `tool_run` of
/// `tool_run` of a tool runs the tool, up to this many.
pub const RUN_DEPTH: usize = 3;

/// The prefixes a model puts on a tool's name (its harness's server name:
/// Claude Code's `mcp__pill__wiki_read`, Antigravity CLI's eager
/// `mcp_pill_wiki_read`, `pill.wiki_read`, `pill:wiki_read`,
/// `pill_wiki_read`), taken off only where the name as sent is no tool
/// (`pill_router_connect` is one). The node's narration reads the same
/// spellings, so hub and node agree on the tool a prefixed name names.
pub const NAME_PREFIXES: &[&str] = &["mcp__pill__", "mcp__pill_", "mcp_pill_", "pill.", "pill:", "pill_"];

/// The hub's tools that are neither the record's reads nor its commands
/// (the hub's `consult`, `notifications`, `ops`, `integrations`,
/// `deliverables`, `deliverable_providers`, `git_handoff`,
/// `sign_in_tools` and `workflow_guides` tools), with
/// [`TOOL_FIND`] and [`TOOL_RUN`]: with those, every name the hub serves
/// ([`served`]). The hub checks in its tests that it serves no tool
/// [`served`] does not name.
///
/// Fixed when a node is built: a tool a newer hub adds is unknown to an
/// older node until it is updated. Its plain or prefixed name still reads
/// the same on both ([`normalized_name`] only takes prefixes off a name it
/// does not know), but a call of it written into `name` (`new_tool", "args":
/// {...}`) the older node reads as refused, so waits for it as for
/// `tool_run` itself and calls it a read when it answers late.
pub const HUB_OWN_TOOLS: &[&str] = &[
    TOOL_FIND,
    TOOL_RUN,
    "consult_model",
    "notify_user",
    "op_wait",
    "op_cancel",
    "integration_catalog",
    "integration_exec",
    "integration_suggest",
    "integration_request_access",
    // A thread's live subscriptions to an integration's trigger.
    "integration_subscribe",
    "integration_unsubscribe",
    "integration_subscriptions",
    "integration_appdrop_publish",
    "integration_appdrop_drops",
    "integration_appdrop_crashes",
    // A pull request's snapshot kept as a deliverable (`NI-W2`).
    "integration_pr_snapshot",
    "integration_pr_refresh",
    // An email or invite the member approved in Inbox, sent once (NI-W5).
    "integration_outward_send",
    // Saves into a thread's own folder (the hub's `file_save`).
    "deliverable_save",
    "attachment_save",
    "files_save_from_node",
    "wiki_asset_save",
    "integration_plugin_check",
    "integration_profile_test",
    "integration_owner_step",
    "integration_owner_step_start",
    "integration_owner_step_poll",
    "integration_owner_step_cancel",
    "integration_owner_step_input",
    "integration_extension_pair",
    "integration_remote_mcp_oauth_start",
    "integration_remote_mcp_oauth_poll",
    "integration_remote_mcp_oauth_cancel",
    // Metered media and 3D renders (NI-W7).
    "media_render_estimate",
    "media_render_start",
    "media_render_update",
    "media_render_status",
    "media_render_cancel",
    "deliverable_inspect",
    "deliverable_patch",
    "deliverable_propose",
    "deliverable_diff",
    "deliverable_commit",
    "deliverable_provider_link",
    "deliverable_provider_sync",
    "deliverable_provider_status",
    "deliverable_provider_purge",
    "branch_publish",
    "branch_fetch",
    "branch_list",
    "branch_push",
    "branch_delete",
    // Origin read, fetched and tagged through the hub's key (`git_handoff.rs`).
    "git_remote_refs",
    "git_fetch",
    "git_tag",
    // A cloud sandbox's screen, started, driven and stopped (`pill-hub`'s
    // `sandbox_screens`).
    "sandbox_screen_start",
    "sandbox_screen_action",
    "sandbox_screen_stop",
    // `harness_sign_in` is served under `harness.sign_in`'s own name.
    "harness_updates",
    "sidebar_page_auth",
    // Edits of a View's page, published whole (`pill-hub`'s `sidebar_pages`).
    "sidebar_page_patch",
    // Pill's built-in workflow guides, read on demand (Foundations F1-A),
    // and the reviewed workflows matched to some work (Foundations F4-A).
    "workflow_guide",
    "workflow_match",
    // pill.link cards and previews (`pill-hub`'s `cards`).
    "card_create",
    "card_update",
    "card_revoke",
    "card_list",
    // An agent's writes on the owner's machines (`pill-hub`'s `file_write`).
    "files_write_on_node",
    "files_edit_on_node",
    "files_move_on_node",
    "files_delete_on_node",
    "files_mkdir_on_node",
    // And a file of its own, or one the hub keeps, sent there.
    "files_send_to_node",
];

/// Whether `name` is a tool any hub may serve: one of the record's reads or
/// commands by its tool name (`board.read` as `board_read`), or one of
/// [`HUB_OWN_TOOLS`]. What a node, which is listed only some of a hub's
/// tools, reads a `tool_run` call's names against.
pub fn served(name: &str) -> bool {
    use std::collections::HashSet;
    use std::sync::OnceLock;
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let reads = crate::reads::reads().into_iter().map(|read| read.name.replace('.', "_"));
            let commands = crate::registry().into_iter().map(|spec| spec.name.replace('.', "_"));
            reads.chain(commands).chain(HUB_OWN_TOOLS.iter().map(|name| (*name).to_owned())).collect()
        })
        .contains(name)
}

/// A tool's name as a model may send it, as the hub names it: trimmed, its
/// `.`s as `_`, and a prefix of [`NAME_PREFIXES`] taken off (with any space
/// after it, `pill: wiki_read`) while what is left is not `known` (at most a
/// few times). A name `known` as sent is
/// never changed but for its `.`s.
pub fn normalized_name(name: &str, known: &dyn Fn(&str) -> bool) -> String {
    let mut name = name.trim().to_owned();
    for _ in 0..NAME_PREFIXES.len() {
        let plain = name.replace('.', "_");
        if known(&plain) {
            return plain;
        }
        match NAME_PREFIXES.iter().find_map(|prefix| name.strip_prefix(prefix).map(str::trim_start).filter(|rest| !rest.is_empty())) {
            Some(rest) => name = rest.to_owned(),
            None => return plain,
        }
    }
    name.replace('.', "_")
}

/// The tool's name in a harness's title of a call: Antigravity says `Running
/// <tool>`, `Calling <tool>`, and `Run <tool>` before a prefixed name alone
/// (`Run mcp_pill_tool_run`; `Run tests` is a title). A space may follow the
/// `pill:` of one (`Running pill: tool_run`). Any other, and one with more
/// than a name after it, is as it came, trimmed.
pub fn untitled(name: &str) -> &str {
    let name = name.trim();
    let prefixed = |rest: &str| rest.starts_with("mcp_") || NAME_PREFIXES.iter().any(|prefix| rest.starts_with(prefix));
    ["Running ", "Calling ", "Run "]
        .iter()
        .find_map(|title| name.strip_prefix(title).filter(|rest| *title != "Run " || prefixed(rest)))
        .filter(|rest| {
            let tool = rest.strip_prefix("pill: ").unwrap_or(rest);
            !tool.is_empty() && !tool.contains(char::is_whitespace)
        })
        .unwrap_or(name)
}

/// Whether `name` (as a model or harness sent it) is `tool_run`: by any
/// spelling of it ([`RUN_NAMES`], prefixed or titled, [`untitled`]), as a
/// subagent's step names it too (`pill: tool_run`). Never by what ends
/// another title (`<words>: tool_run`). For a tool server's call, only
/// [`PILL_SERVER`]'s is one: the caller checks the server.
pub fn is_run(name: &str) -> bool {
    RUN_NAMES.contains(&normalized_name(untitled(name), &served).as_str())
}

/// The hub's tool `name` (as a model or harness sent it) names, by its own
/// name: its title and prefix aside ([`untitled`], [`normalized_name`]),
/// [`TOOL_RUN`] for any spelling of that ([`is_run`]). None where it names no
/// tool the hub serves: words, or another server's tool.
pub fn served_name(name: &str) -> Option<String> {
    if is_run(name) {
        return Some(TOOL_RUN.to_owned());
    }
    Some(normalized_name(untitled(name), &served)).filter(|name| served(name))
}

/// The call shape `tool_run` takes, for `tool` (a placeholder when there is
/// no tool to name).
pub fn run_shape(tool: Option<&str>) -> String {
    format!("{{\"name\": \"{}\", \"args\": {{...}}}}", tool.unwrap_or("<tool>"))
}

/// The key a model names the tool by where it sends no `name` (Hill-Climb
/// Wave 11B).
const TOOL: &str = "tool";

/// The keys one `tool_run` level's tool may be named by, the first read
/// first ([`name_key_in`]).
pub const RUN_NAME_KEYS: [&str; 2] = ["name", TOOL];

/// The key one `tool_run` level names its tool by: `tool` where its `name`
/// is left out, `null` or blank and `tool` says something, else `name`. A
/// `name` of any other kind is never passed over. Whatever cuts, scrubs or
/// matches a kept `tool_run` call goes by this too.
pub fn name_key_in(level: &serde_json::Map<String, Value>) -> &'static str {
    let blank = |value: &Value| value.as_str().is_some_and(|text| text.trim().is_empty());
    let unnamed = level.get("name").is_none_or(|name| name.is_null() || blank(name));
    let told = level.get(TOOL).is_some_and(|tool| tool.is_string() && !blank(tool));
    if unnamed && told {
        TOOL
    } else {
        "name"
    }
}

/// What one `tool_run` level names its tool as ([`name_key_in`]), as sent.
fn named(level: &Value) -> Option<&str> {
    level.as_object().and_then(|level| level.get(name_key_in(level))).and_then(Value::as_str)
}

/// A harness's own word for a tool's arguments, sent for `args` (Hill-Climb
/// Wave 9A).
const INPUT: &str = "input";

/// The keys one `tool_run` level's arguments may be under, the first read
/// first. Whatever cuts, scrubs or matches a kept `tool_run` call goes by
/// these too, so it never takes a run's arguments for any other field.
pub const RUN_ARGS_KEYS: [&str; 3] = ["args", INPUT, "arguments"];

/// The key one `tool_run` level's arguments are under: the first of
/// [`RUN_ARGS_KEYS`] that is there and not `null`. None: none of them is.
fn args_key(arguments: &Value) -> Option<&'static str> {
    arguments.as_object().and_then(args_key_in)
}

/// [`args_key`], of a level read as an object already.
pub fn args_key_in(level: &serde_json::Map<String, Value>) -> Option<&'static str> {
    RUN_ARGS_KEYS.into_iter().find(|key| level.get(*key).is_some_and(|args| !args.is_null()))
}

/// The object `text` is the JSON of, for `args` sent as text: read once, and
/// only a whole object. None for a list, a scalar, an object written as text
/// twice over, no JSON, or anything after it.
pub fn args_text(text: &str) -> Option<serde_json::Map<String, Value>> {
    match serde_json::from_str(text) {
        Ok(Value::Object(args)) => Some(args),
        _ => None,
    }
}

/// Whether one `tool_run` level's arguments were sent as text.
fn sent_as_text(arguments: &Value) -> bool {
    args_key(arguments).is_some_and(|key| arguments[key].is_string())
}

/// `run`, what a `tool_run` was given, made ready for what cuts a call's
/// strings, so a long one still says what it ran. At each level of it,
/// arguments sent as text ([`args_text`]) are put in as the object they are,
/// and a blank `name` beside the `tool` that names it ([`name_key_in`]) is
/// made `""`: cut to a `…`, it would be read as the name.
pub fn ready_to_cut(mut run: &mut Value) {
    for _ in 0..RUN_DEPTH {
        if let Some(level) = run.as_object_mut().filter(|level| name_key_in(level) != "name") {
            if let Some(Value::String(blank)) = level.get_mut("name") {
                blank.clear();
            }
        }
        let Some(key) = args_key(run) else { return };
        let nested = named(run).is_some_and(is_run);
        let args = &mut run[key];
        if let Some(object) = args.as_str().and_then(args_text) {
            *args = Value::Object(object);
        }
        if !nested {
            return;
        }
        run = args;
    }
}

/// That `args` sent for `name` as text are not taken, never quoting them.
pub fn text_refused(name: &str) -> String {
    format!("`tool_run`'s `args` for `{name}` must be a JSON object, not a JSON string: send the arguments themselves")
}

/// A `tool_run` call's arguments as `args`, or `input` or `arguments` where
/// a model sent that ([`args_key`]): an object, or the JSON text of one ([`args_text`]), none (or
/// `null`) being `{}`.
fn run_args(arguments: &Value, name: &str) -> Result<Value, String> {
    match args_key(arguments).and_then(|key| arguments.get(key)) {
        None => Ok(json!({})),
        Some(Value::Object(args)) => Ok(Value::Object(args.clone())),
        Some(Value::String(text)) => args_text(text).map(Value::Object).ok_or_else(|| text_refused(name)),
        Some(_) => Err(format!("`tool_run`'s `args` for `{name}` must be a JSON object of its arguments")),
    }
}

/// The first JSON value after `"args":` (or `"arguments":`) in `tail`, read
/// as a stream so whatever follows it is let be: the arguments a model
/// wrote into `tool_run`'s `name` after the tool's.
fn args_in(tail: &str) -> Option<Value> {
    let at = ["\"args\"", "\"arguments\"", "'args'", "'arguments'"].iter().filter_map(|key| tail.find(key).map(|at| at + key.len())).min()?;
    let rest = tail[at..].trim_start().strip_prefix(':')?;
    let first = |text: &str| serde_json::Deserializer::from_str(text).into_iter::<Value>().next().and_then(Result::ok).filter(Value::is_object);
    // Written with `'` for `"` (`{'collection': 'items'}`): read with `"`,
    // where that reads as an object at all.
    first(rest).or_else(|| first(&rest.replace('\'', "\"")))
}

/// How many of a nameless call's keys its refusal says, and how many
/// characters of each.
const KEYS_SAID: usize = 6;
const KEY_CHARS: usize = 32;

/// The keys `arguments` came with, as a refusal says them ([`keys_listed`]).
fn keys_said(arguments: &Value) -> String {
    let keys: Vec<&str> = arguments.as_object().map(|object| object.keys().map(String::as_str).collect()).unwrap_or_default();
    if keys.is_empty() {
        return "got no keys".to_owned();
    }
    format!("got keys {}", keys_listed(keys))
}

/// Keys a caller sent, as a refusal says them: sorted, the first
/// [`KEYS_SAID`], each cut to [`KEY_CHARS`] and any character but
/// `[A-Za-z0-9_.-]` said as `?`. Never a value.
pub fn keys_listed(mut keys: Vec<&str>) -> String {
    keys.sort_unstable();
    let plain = |c: char| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '?' };
    let said: Vec<String> = keys.iter().take(KEYS_SAID).map(|key| format!("`{}`", key.chars().take(KEY_CHARS).map(plain).collect::<String>())).collect();
    let more = match keys.len().saturating_sub(KEYS_SAID) {
        0 => String::new(),
        more => format!(" +{more} more"),
    };
    format!("{}{more}", said.join(", "))
}

/// The tool a call that names none seems to mean, to show it the call's
/// shape and nothing else: a string under `name` in another case (`Name`),
/// or under `tool` beside a `name` that is no string, that names a `known`
/// tool. Advice only: no call is ever run by it.
fn meant(arguments: &Value, known: &dyn Fn(&str) -> bool) -> Option<String> {
    let object = arguments.as_object()?;
    let mut others: Vec<&String> = object.keys().filter(|key| key.as_str() != "name" && key.eq_ignore_ascii_case("name")).collect();
    others.sort_unstable();
    std::iter::once(TOOL)
        .chain(others.into_iter().map(String::as_str))
        .filter_map(|key| object.get(key).and_then(Value::as_str))
        .map(|name| normalized_name(name, known))
        .find(|name| known(name))
}

/// What a call that names no tool is told first: by the hub and by the node,
/// in the same words.
pub const NEEDS_NAME: &str = "`tool_run` needs `name`, the tool's name (`tool_find` finds it), and its `args`";

/// Why a `tool_run` level with no `name` is refused: the keys it came with
/// and the call's shape, with the tool it seems to mean ([`meant`]).
fn no_name(arguments: &Value, known: &dyn Fn(&str) -> bool) -> String {
    format!("{NEEDS_NAME}; {}: {}", keys_said(arguments), run_shape(meant(arguments, known).as_deref()))
}

/// What one `tool_run` level runs: the tool its `name` names (or its `tool`,
/// [`name_key_in`]; as [`normalized_name`] reads it), its arguments
/// ([`run_args`]) and the key
/// they were under (None: none were given, or they were read out of `name`
/// or of text). A `name` with a `"` or `'` in it is a call written into the
/// name (`board_post", "args": {...}`, `record_rows','arguments':{...}`):
/// the tool is what comes before the first quote, and when it is a tool and
/// no `args` were given, its arguments are the first JSON object after
/// `"args":` or `"arguments":` (either quote) in the rest; with `args` sent
/// as text beside it, neither is guessed at: refused. Anything else
/// there is told the shape of the call; one with no `name` is told the keys
/// it came with too ([`no_name`]).
fn target(arguments: &Value, known: &dyn Fn(&str) -> bool) -> Result<(String, Value, Option<&'static str>), String> {
    let raw = named(arguments).map(str::trim).unwrap_or_default();
    if raw.is_empty() {
        return Err(no_name(arguments, known));
    }
    let key = args_key(arguments);
    let Some((head, tail)) = raw.split_once(['"', '\'']) else {
        let name = normalized_name(raw, known);
        let args = run_args(arguments, &name)?;
        return Ok((name, args, key.filter(|_| !sent_as_text(arguments))));
    };
    let head = normalized_name(head.trim().trim_end_matches([',', ':', '{', ' ']), known);
    let shape = |tool: Option<&str>| format!("`tool_run`'s `name` is the tool's name alone, its arguments the object `args`: {}", run_shape(tool));
    if head.is_empty() || !known(&head) {
        return Err(shape(None));
    }
    if sent_as_text(arguments) {
        return Err(text_refused(&head));
    }
    let given = run_args(arguments, &head)?;
    if given.as_object().is_some_and(|args| !args.is_empty()) {
        return Ok((head, given, key));
    }
    match args_in(tail) {
        Some(args) => Ok((head, args, None)),
        None => Err(shape(Some(&head))),
    }
}

/// What a node from before every shape was read (Hill-Climb Wave 5A-Node)
/// read a call as running: for a call named exactly [`TOOL_RUN`] with a
/// `name`, that name trimmed and its `args` (none: `null`); for any other,
/// the call itself. A hub still talking to such a node holds back what that
/// node would read wrong (the hub's `held_back`).
pub fn legacy_reads<'a>(tool: &'a str, arguments: &'a Value) -> (&'a str, &'a Value) {
    static NONE: Value = Value::Null;
    if tool != TOOL_RUN {
        return (tool, arguments);
    }
    match arguments.get("name").and_then(Value::as_str) {
        Some(name) => (name.trim(), arguments.get("args").unwrap_or(&NONE)),
        None => (tool, arguments),
    }
}

/// How a call reaches the tool it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// By the tool's own name (or [`TOOL_FIND`] by a name meaning it).
    Direct,
    /// Through [`TOOL_RUN`] (or a name meaning it), `depth` levels of it
    /// (1 to [`RUN_DEPTH`]). `canonical`: one `tool_run`, named exactly
    /// that, with the tool's exact name and its arguments as `args` (or
    /// none), as a node from before every shape was read reads it
    /// ([`legacy_reads`]). `text`: the arguments of some level were sent as
    /// JSON text ([`args_text`]), which a node that does not say
    /// [`crate::wire::TOOL_RUN_TEXT_ARGS_FEATURE`] reads as refused.
    /// `input`: those of some level were under `input`, which a node that
    /// does not say [`crate::wire::TOOL_RUN_INPUT_ARGS_FEATURE`] passes over.
    /// `by_tool`: some level named its tool by `tool` ([`name_key_in`]),
    /// which a node that does not say
    /// [`crate::wire::TOOL_RUN_TOOL_KEY_FEATURE`] reads as refused.
    ToolRun { depth: usize, canonical: bool, text: bool, input: bool, by_tool: bool },
    /// Through [`TOOL_RUN`] with no tool or arguments that read: why. The
    /// hub refuses it at once and runs nothing.
    Refused(String),
}

/// Where the arguments of the tool a call runs are held in the call's own
/// arguments, for a node that rewrites them (a long poll's `wait` sent
/// again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgsAt {
    /// The call's arguments themselves: a direct call, or one refused.
    Own,
    /// The object down these keys (`args`, `input` or `arguments` at each
    /// `tool_run` level).
    Under(Vec<&'static str>),
    /// In no object of the call: none were given (`{}`), or they were read
    /// out of a `name` they were written into, or of JSON text.
    Written,
}

/// A call as it is run ([`unwrap`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Unwrapped<'a> {
    /// The tool it runs: [`TOOL_RUN`] for one refused.
    pub tool: Cow<'a, str>,
    /// That tool's arguments: the call's own for a direct call or one
    /// refused.
    pub arguments: Cow<'a, Value>,
    pub shape: Shape,
    pub at: ArgsAt,
}

impl Unwrapped<'_> {
    /// Whether it reached its tool through [`TOOL_RUN`].
    pub fn through_run(&self) -> bool {
        matches!(self.shape, Shape::ToolRun { .. })
    }
}

/// A call of `tool` with `arguments` as it is run: a [`TOOL_RUN`] call (or
/// one by a name meaning it, [`RUN_NAMES`]) is the call of the tool it names
/// with its `args` (an object, or its JSON text; none is `{}`; `input` or
/// `arguments` read as `args`, and `tool` as `name`, [`name_key_in`]),
/// unwrapped again where that tool is `tool_run` itself, at most
/// [`RUN_DEPTH`] deep. One naming [`TOOL_FIND`] (or [`FIND_NAMES`]), by its
/// own name or through `tool_run`, is a `tool_find` call. Any other call is
/// as it came. `known` says which names are tools, for [`normalized_name`]
/// and a call written into `name`.
pub fn unwrap<'a>(tool: &'a str, arguments: &'a Value, known: &dyn Fn(&str) -> bool) -> Unwrapped<'a> {
    let direct = |tool: Cow<'a, str>| Unwrapped { tool, arguments: Cow::Borrowed(arguments), shape: Shape::Direct, at: ArgsAt::Own };
    let refused = |why: String| Unwrapped { tool: Cow::Borrowed(TOOL_RUN), arguments: Cow::Borrowed(arguments), shape: Shape::Refused(why), at: ArgsAt::Own };
    let own = normalized_name(tool, known);
    if FIND_NAMES.contains(&own.as_str()) {
        return direct(Cow::Borrowed(TOOL_FIND));
    }
    if !RUN_NAMES.contains(&own.as_str()) {
        return direct(Cow::Borrowed(tool));
    }
    let mut level: Cow<'a, Value> = Cow::Borrowed(arguments);
    let mut path: Vec<&'static str> = Vec::new();
    let (mut written, mut text, mut input, mut by_tool) = (false, false, false, false);
    for depth in 1..=RUN_DEPTH {
        let (name, args, key) = match target(&level, known) {
            Ok(target) => target,
            Err(why) => return refused(why),
        };
        text |= sent_as_text(&level);
        input |= args_key(&level) == Some(INPUT);
        by_tool |= level.as_object().is_some_and(|level| name_key_in(level) == TOOL);
        match key {
            Some(key) if !written => path.push(key),
            _ => written = true,
        }
        if RUN_NAMES.contains(&name.as_str()) {
            level = Cow::Owned(args);
            continue;
        }
        let at = if written { ArgsAt::Written } else { ArgsAt::Under(path) };
        let name = if FIND_NAMES.contains(&name.as_str()) { TOOL_FIND.to_owned() } else { name };
        let canonical = depth == 1 && !text && {
            let (old_tool, old_args) = legacy_reads(tool, arguments);
            let empty = json!({});
            old_tool == name && (if old_args.is_null() { &empty } else { old_args }) == &args
        };
        return Unwrapped { tool: Cow::Owned(name), arguments: Cow::Owned(args), shape: Shape::ToolRun { depth, canonical, text, input, by_tool }, at };
    }
    refused(format!("`tool_run` runs `tool_run` at most {RUN_DEPTH} deep: name the tool itself, {}", run_shape(None)))
}

/// The object [`ArgsAt::Under`] names in a call's `arguments`, to change.
pub fn args_under<'v>(arguments: &'v mut Value, path: &[&str]) -> Option<&'v mut serde_json::Map<String, Value>> {
    path.iter().try_fold(arguments, |level, key| level.get_mut(*key))?.as_object_mut()
}

/// The calls a View's bridge carries for a thread that the hub may hold past
/// a short one, each by its command's or read's name and its tool's: a
/// message naming a file where the thread runs, a dataset read from there,
/// and a board read that waits. Every other call the bridge carries is
/// answered at once, and one it refuses a thread is refused at once. The hub
/// checks in its tests that this is all of them (its `sidebar_page_bridge`).
const HELD_THROUGH_A_VIEW: [(&str, &str); 3] =
    [("board.read", "board_read"), ("sidebar_page.dataset_put", "sidebar_page_dataset_put"), ("thread.send", "thread_send")];

/// The call a `sidebar_page_call` carries, as the tool and arguments the
/// hub runs, where the hub may hold it ([`HELD_THROUGH_A_VIEW`]); none for
/// any other call. The hub lets such a call in, and the node waits for it
/// and sends it again, as the call it carries.
pub fn through_view<'a>(tool: &str, arguments: &'a Value) -> Option<(&'static str, Cow<'a, Value>)> {
    if tool != "sidebar_page_call" {
        return None;
    }
    let named = arguments.get("tool")?.as_str()?.trim();
    let (_, carried) = HELD_THROUGH_A_VIEW.into_iter().find(|(command, tool)| named == *command || named == *tool)?;
    Some((carried, as_read(arguments.get("args")?)))
}

/// Whether the hub reads (or writes) a file where the thread runs for a call
/// of `tool` with `arguments`, a piece at a time. The hub lets such a call in
/// as a long one (its `tools::long_poll`) and the node waits longer for it
/// (its `tools::wait_for`): both ask here. Content given inline, or a file
/// the hub keeps already, is no such call.
///
/// What the arguments cannot tell is taken as one: a `deliverable_commit`
/// onto a `deliverable` there already, inline too, and a `deliverable_patch`
/// may read and write back that machine's file;
/// `deliverable_commit_revision`, and a `deliverable_register` of a
/// `deliverable`, read a machine's file again to keep what it holds (the
/// hub's `deliverables::warm_node_snapshot`); and a `thread_send_attached`
/// file with a `node` may be on the thread's own sandbox.
///
/// A `thread_send` or `thread_steer` naming a file in its words
/// (`[[pill:file:…]]`) is one: the hub makes it the `thread_send_attached`
/// it means and reads the file as that one's.
///
/// A `sidebar_page_call` is one when the call it carries is
/// ([`through_view`]): of those a View's bridge carries for a thread,
/// `sidebar_page.dataset_put` and `thread.send` may read its folder.
pub fn reads_from_folder(tool: &str, arguments: &Value) -> bool {
    let named = |field: &str| arguments.get(field).is_some_and(is_named);
    // `field` of the object at `within`.
    let named_in = |within: &str, field: &str| arguments.get(within).is_some_and(|value| as_read(value).get(field).is_some_and(is_named));
    let shows = |within: &[&str]| within.iter().any(|field| arguments.get(field).is_some_and(shows_a_file));
    // A file named in the words themselves, outside code.
    let words_name_one = || {
        let inline = |text: &str| crate::attach::inline_chips(text).iter().any(|inline| matches!(inline.chip, crate::attach::Chip::File { .. }));
        arguments.get("text").and_then(Value::as_str).is_some_and(inline)
    };
    match tool {
        "wiki_asset_upload" => named("path"),
        "media_render_update" => named("output_file_path"),
        "sidebar_page_upsert" => named("path") || named_in("custom_icon", "path"),
        "sidebar_page_update_meta" => named_in("custom_icon", "path"),
        "sidebar_page_dataset_put" => named("path"),
        "sidebar_page_call" => through_view(tool, arguments).is_some_and(|(tool, arguments)| reads_from_folder(tool, &arguments)),
        "deliverable_commit" => named("file_path") || named("deliverable"),
        "deliverable_register" => named("deliverable") || named_in("source", "path"),
        "deliverable_commit_revision" | "deliverable_patch" => true,
        "thread_send_attached" => {
            let file = |file: &Value| as_read(file).get("path").is_some_and(is_named);
            let listed = arguments.get("files").is_some_and(|files| as_read(files).as_array().is_some_and(|files| files.iter().any(file)));
            listed || words_name_one()
        }
        "thread_send" | "thread_steer" => words_name_one(),
        "ask_raise" => shows(&["blocks", "parts", "attachments"]),
        "ask_update" => shows(&["blocks", "add_parts", "replace_parts"]),
        _ => false,
    }
}

/// Whether a field names something: absent, `null` or blank is none.
fn is_named(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.trim().is_empty())
}

/// An object or a list, read from its JSON text where a harness sent it so
/// (as the hub's `tool_args::coerced` reads it).
fn as_read(value: &Value) -> Cow<'_, Value> {
    match value {
        Value::String(text) if text.trim_start().starts_with(['{', '[']) => serde_json::from_str(text).map_or(Cow::Borrowed(value), Cow::Owned),
        _ => Cow::Borrowed(value),
    }
}

/// Whether an ask's blocks, parts or `attachments` name a file where its
/// thread runs, in each place [`crate::command::AskFilesMut`] finds one:
/// a picture's `src`, a small page's `path` (with no `html`), the `at` of a
/// picture or a file it brings (a bare `att_…` is one the hub keeps).
fn shows_a_file(value: &Value) -> bool {
    use crate::command::names_thread_file;
    match as_read(value).as_ref() {
        Value::Array(items) => items.iter().any(shows_a_file),
        Value::Object(fields) => {
            let file = |field: &str| fields.get(field).and_then(Value::as_str).filter(|at| names_thread_file(at));
            let shown = match fields.get("kind").and_then(Value::as_str) {
                Some("html_view") => file("path").is_some() && !fields.get("html").is_some_and(is_named),
                Some("picture" | "file") => file("at").is_some_and(|at| crate::AttachmentId::parse(at.trim()).is_err()),
                _ => file("src").is_some(),
            };
            shown || ["blocks", "spec", "options", "items", "block"].iter().any(|within| fields.get(*within).is_some_and(shows_a_file))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names as a hub serving these knows them.
    fn known(name: &str) -> bool {
        ["board_read", "board_post", "wiki_index", "wiki_read", "record_rows", "channel_send", "pill_router_connect", TOOL_FIND, TOOL_RUN].contains(&name)
    }

    fn of(tool: &str, arguments: Value) -> (String, Value, Shape, ArgsAt) {
        let run = unwrap(tool, &arguments, &known);
        (run.tool.into_owned(), run.arguments.into_owned(), run.shape, run.at)
    }

    fn through(depth: usize, canonical: bool) -> Shape {
        Shape::ToolRun { depth, canonical, text: false, input: false, by_tool: false }
    }

    /// Reached with arguments sent as JSON text.
    fn as_text(depth: usize) -> Shape {
        Shape::ToolRun { depth, canonical: false, text: true, input: false, by_tool: false }
    }

    /// Reached with arguments sent under `input`.
    fn as_input(depth: usize) -> Shape {
        Shape::ToolRun { depth, canonical: false, text: false, input: true, by_tool: false }
    }

    /// Reached by a name under `tool`.
    fn by_tool(depth: usize) -> Shape {
        Shape::ToolRun { depth, canonical: false, text: false, input: false, by_tool: true }
    }

    fn under(path: &[&'static str]) -> ArgsAt {
        ArgsAt::Under(path.to_vec())
    }

    /// `tool_run` by any spelling a harness gives it, its title and a space
    /// after its server's name aside; never a title that ends as it does.
    #[test]
    fn tool_run_is_read_through_a_title_and_a_prefix() {
        for name in ["tool_run", " call_tool ", "pill:tool_run", "pill: tool_run", "pill.tool_run", "mcp__pill__call_tool", "Running tool_run", "Calling mcp_pill_tool_run", "Run pill_tool_run", "Run pill: tool_run", "Running pill: call_tool"] {
            assert!(is_run(name), "{name}");
        }
        for name in ["", "Run tool_run", "Agent: tool_run", "notes: tool_run", "slack: call_tool", "Running notes: tool_run", "notes: pill: tool_run", "mcp__slack__call_tool", "item_file", "Running tool_run\nnotes", "Running tool_run\tnotes", "Running pill: tool_run notes", "Running pill:  tool_run"] {
            assert!(!is_run(name), "{name}");
        }
        assert_eq!(untitled("Running schedule"), "schedule");
        assert_eq!(untitled("Running the migration"), "Running the migration");
        assert_eq!(untitled("Run board_read"), "Run board_read");
        for name in ["integration_exec", "Running integration_exec", "pill: integration_exec", "Run pill: integration_exec", "Run mcp_pill_integration_exec"] {
            assert_eq!(served_name(name).as_deref(), Some("integration_exec"), "{name}");
        }
        assert_eq!(served_name("pill:call_tool").as_deref(), Some(TOOL_RUN));
        for name in ["", "Running the migration", "notes: integration_exec", "slack: integration_exec", "mcp:gws:search", "pill:notes"] {
            assert_eq!(served_name(name), None, "{name}");
        }
        assert_eq!(normalized_name("pill: wiki_read", &known), "wiki_read");
        assert_eq!(normalized_name("pill: ", &known), "pill:", "nothing after the prefix: as it is");
    }

    #[test]
    fn a_direct_call_is_as_it_came() {
        let args = json!({ "wait": 5 });
        let run = unwrap("board_read", &args, &known);
        assert!(matches!(run.tool, Cow::Borrowed("board_read")) && matches!(run.arguments, Cow::Borrowed(_)), "borrowed, never copied");
        assert_eq!((run.shape, run.at), (Shape::Direct, ArgsAt::Own));
        // Never renamed, prefixed or not.
        assert_eq!(of("pill_wiki_index", json!({})).0, "pill_wiki_index");
        assert_eq!(of(" board_read ", json!({})).0, " board_read ");
        // `tool_find` by a harness's name.
        for name in ["pill_search_tools", "mcp__pill__tool_find", "search_tools", TOOL_FIND] {
            assert_eq!(of(name, json!({ "query": "q" })), (TOOL_FIND.into(), json!({ "query": "q" }), Shape::Direct, ArgsAt::Own), "{name}");
        }
    }

    #[test]
    fn the_canonical_call_and_its_near_shapes() {
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "args": { "wait": 5 } })), ("board_read".into(), json!({ "wait": 5 }), through(1, true), under(&["args"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": " board_read ", "args": { "wait": 5 } })).2, through(1, true), "trimmed, as the old node trims");
        // No args, or `null`: `{}`, still canonical.
        assert_eq!(of(TOOL_RUN, json!({ "name": "wiki_index" })), ("wiki_index".into(), json!({}), through(1, true), ArgsAt::Written));
        assert_eq!(of(TOOL_RUN, json!({ "name": "wiki_index", "args": null })).2, through(1, true));
        // `arguments` for `args`; `args` first.
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "arguments": { "wait": 5 } })), ("board_read".into(), json!({ "wait": 5 }), through(1, false), under(&["arguments"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "args": { "c": 1 }, "arguments": { "c": 2 } })), ("board_read".into(), json!({ "c": 1 }), through(1, true), under(&["args"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "args": null, "arguments": { "c": 2 } })).3, under(&["arguments"]));
        // Read the same as the old node: an empty `arguments` is canonical too.
        assert_eq!(of(TOOL_RUN, json!({ "name": "wiki_index", "arguments": {} })).2, through(1, true));
        // Prefixed and dotted names, and `pill_call_tool`.
        for name in ["mcp__pill__wiki_index", "mcp__pill_wiki_index", "mcp_pill_wiki_index", "pill.wiki_index", "pill:wiki_index", "pill_wiki_index", "wiki.index", "pill.wiki.index", "mcp_pill_pill_wiki_index"] {
            assert_eq!(of(TOOL_RUN, json!({ "name": name })).0, "wiki_index", "{name}");
            assert_eq!(of(TOOL_RUN, json!({ "name": name })).2, through(1, false), "{name}");
        }
        assert_eq!(of("pill_call_tool", json!({ "name": "board_read", "args": { "wait": 5 } })).2, through(1, false), "the old node read only `tool_run`");
        assert_eq!(of("mcp__pill__tool_run", json!({ "name": "wiki_index" })).0, "wiki_index");
        // Antigravity CLI's eager `mcp_pill_` and a `pill:` runner unwrap too.
        for runner in ["mcp_pill_tool_run", "pill:tool_run", "mcp_pill_call_tool"] {
            assert_eq!(of(runner, json!({ "name": "board_read", "args": { "wait": 5 } })), ("board_read".into(), json!({ "wait": 5 }), through(1, false), under(&["args"])), "{runner}");
        }
        assert_eq!(of("mcp_pill_search_tools", json!({ "query": "q" })).0, TOOL_FIND);
        // A known name with a prefix of its own keeps it.
        assert_eq!(of(TOOL_RUN, json!({ "name": "pill_router_connect" })).0, "pill_router_connect");
        assert_eq!(of(TOOL_RUN, json!({ "name": "mcp__pill__pill_router_connect" })).0, "pill_router_connect");
        assert_eq!(of(TOOL_RUN, json!({ "name": "mcp_pill_pill_router_connect" })).0, "pill_router_connect");
        // `tool_find` through `tool_run`.
        assert_eq!(of(TOOL_RUN, json!({ "name": "pill_search_tools", "args": { "query": "q" } })).0, TOOL_FIND);
    }

    #[test]
    fn tool_run_of_tool_run_is_read_at_most_three_deep() {
        let two = json!({ "name": TOOL_RUN, "args": { "name": "board_read", "arguments": { "wait": 30 } } });
        assert_eq!(of(TOOL_RUN, two), ("board_read".into(), json!({ "wait": 30 }), through(2, false), under(&["args", "arguments"])));
        let three = json!({ "name": "pill_call_tool", "arguments": { "name": "mcp__pill__tool_run", "args": { "name": "board_post", "args": { "body": "b" } } } });
        assert_eq!(of("call_tool", three), ("board_post".into(), json!({ "body": "b" }), through(3, false), under(&["arguments", "args", "args"])));
        let four = json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "wiki_index" } } } });
        let (tool, args, shape, at) = of(TOOL_RUN, four.clone());
        assert_eq!((tool.as_str(), &args, &at), (TOOL_RUN, &four, &ArgsAt::Own));
        assert!(matches!(&shape, Shape::Refused(why) if why.contains("at most 3 deep")), "{shape:?}");
        // Nothing to run inside.
        assert!(matches!(of(TOOL_RUN, json!({ "name": TOOL_RUN, "args": {} })).2, Shape::Refused(why) if why.contains("needs `name`")));
        // A nested level with no args of its own: in no object.
        assert_eq!(of(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "wiki_index" } })).3, ArgsAt::Written);
    }

    #[test]
    fn a_call_written_into_name() {
        let (tool, args, shape, at) = of(TOOL_RUN, json!({ "name": "board_post\", \"args\": {\"channel\": \"c\", \"body\": \"b\"}}}junk" }));
        assert_eq!((tool.as_str(), &args, &shape, &at), ("board_post", &json!({ "channel": "c", "body": "b" }), &through(1, false), &ArgsAt::Written));
        // Given args win, and are where they sit.
        let (_, args, _, at) = of(TOOL_RUN, json!({ "name": "wiki_read\", \"args\": {\"slug\": \"a\"}", "arguments": { "slug": "b" } }));
        assert_eq!((args, at), (json!({ "slug": "b" }), under(&["arguments"])));
        // With `'`.
        assert_eq!(of(TOOL_RUN, json!({ "name": "record_rows','arguments':{'collection':'items'}}" })).1, json!({ "collection": "items" }));
        // Written into a nested level: the rest is written too.
        let nested = json!({ "name": TOOL_RUN, "args": { "name": "board_read\", \"args\": {\"wait\": 9}" } });
        assert_eq!(of(TOOL_RUN, nested), ("board_read".into(), json!({ "wait": 9 }), through(2, false), ArgsAt::Written));
        for name in ["no_such_tool\", \"args\": {}", "wiki_read\"", "wiki_read\", \"args\": [1]", "wiki_read\", \"args\": {broken", "\"wiki_read\""] {
            assert!(matches!(of(TOOL_RUN, json!({ "name": name })).2, Shape::Refused(why) if why.contains("the tool's name alone")), "{name}");
        }
    }

    /// Hill-Climb Wave 9A: `input` is read as `args` where no `args` are
    /// given (or `null`), before `arguments`, at any level; one that is no
    /// object is refused in the same words, never passed over.
    #[test]
    fn input_is_read_as_args_where_no_args_are_given() {
        let wait = json!({ "wait": 5 });
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "input": wait })), ("board_read".into(), wait.clone(), as_input(1), under(&["input"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "args": null, "input": wait })), ("board_read".into(), wait.clone(), as_input(1), under(&["input"])));
        // `args` first, an empty one too; then `input`; then `arguments`.
        for args in [json!({ "c": 1 }), json!({})] {
            assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "args": args, "input": wait, "arguments": wait })), ("board_read".into(), args, through(1, true), under(&["args"])));
        }
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "input": wait, "arguments": { "c": 2 } })), ("board_read".into(), wait.clone(), as_input(1), under(&["input"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "input": null, "arguments": wait })), ("board_read".into(), wait.clone(), through(1, false), under(&["arguments"])));
        // `tool_run` of `tool_run`, at either level.
        assert_eq!(of(TOOL_RUN, json!({ "name": TOOL_RUN, "input": { "name": "board_read", "args": wait } })), ("board_read".into(), wait.clone(), as_input(2), under(&["input", "args"])));
        assert_eq!(of(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read", "input": wait } })), ("board_read".into(), wait.clone(), as_input(2), under(&["args", "input"])));
        // The JSON text of an object is that object, as of `args`.
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "input": wait.to_string() })), ("board_read".into(), wait.clone(), Shape::ToolRun { depth: 1, canonical: false, text: true, input: true, by_tool: false }, ArgsAt::Written));
        // No object: refused, `arguments` never standing in for it.
        for (wrong, right) in [(json!([1]), json!([1])), (json!(4), json!(4)), (json!("zephyrine"), json!("zephyrine"))] {
            assert_eq!(refusal(json!({ "name": "wiki_read", "input": wrong, "arguments": { "slug": "a" } })), refusal(json!({ "name": "wiki_read", "args": right })));
        }
    }

    /// Hill-Climb Wave 11B: `tool` is read as `name` where `name` is left
    /// out, `null` or blank, at any level and in every way a `name` is; a
    /// `name` that says anything, or is of another kind, is never passed
    /// over for it.
    #[test]
    fn tool_is_read_as_name_where_no_name_is_given() {
        let wait = json!({ "wait": 5 });
        for name in [None, Some(Value::Null), Some(json!("")), Some(json!(" \n"))] {
            let mut sent = json!({ "tool": "board_read", "args": wait });
            if let Some(name) = name {
                sent["name"] = name;
            }
            assert_eq!(of(TOOL_RUN, sent.clone()), ("board_read".into(), wait.clone(), by_tool(1), under(&["args"])), "{sent}");
        }
        // `name` first, whatever `tool` says.
        for tool in [json!("wiki_read"), json!("no_such_tool"), json!(TOOL_RUN), json!(7), Value::Null] {
            assert_eq!(of(TOOL_RUN, json!({ "name": "board_read", "tool": tool, "args": wait })), ("board_read".into(), wait.clone(), through(1, true), under(&["args"])), "{tool}");
        }
        // A `name` of another kind is refused as ever.
        for name in [json!(3), json!(false), json!(["board_read"]), json!({ "a": 1 })] {
            assert!(refusal(json!({ "name": name, "tool": "board_read" })).contains("needs `name`"), "{name}");
        }
        // A `tool` that names nothing is no name.
        for tool in [json!(""), json!("  "), json!(42), Value::Null, json!({ "name": "board_read" })] {
            assert!(refusal(json!({ "tool": tool })).contains("needs `name`"), "{tool}");
        }
        // Prefixed, dotted, and with the call written into it.
        for tool in ["mcp_pill_wiki_index", "pill:wiki_index", "wiki.index", " wiki_index "] {
            assert_eq!(of(TOOL_RUN, json!({ "tool": tool })), ("wiki_index".into(), json!({}), by_tool(1), ArgsAt::Written), "{tool}");
        }
        assert_eq!(of(TOOL_RUN, json!({ "tool": "board_read\", \"args\": {\"wait\": 5}" })), ("board_read".into(), wait.clone(), by_tool(1), ArgsAt::Written));
        assert_eq!(of(TOOL_RUN, json!({ "tool": "search_tools", "args": { "query": "q" } })).0, TOOL_FIND);
        // With each key its arguments may be under.
        for key in RUN_ARGS_KEYS {
            let (tool, args, shape, at) = of(TOOL_RUN, json!({ "tool": "board_read", key: wait }));
            assert_eq!((tool.as_str(), &args, &at), ("board_read", &wait, &under(&[key])), "{key}");
            assert_eq!(shape, Shape::ToolRun { depth: 1, canonical: false, text: false, input: key == INPUT, by_tool: true }, "{key}");
        }
        // `tool_run` of `tool_run`, at either level or both.
        for (outer, inner) in [("tool", "name"), ("name", "tool"), ("tool", "tool")] {
            assert_eq!(of(TOOL_RUN, json!({ outer: TOOL_RUN, "args": { inner: "board_read", "args": wait } })), ("board_read".into(), wait.clone(), by_tool(2), under(&["args", "args"])), "{outer} {inner}");
        }
        // Arguments sent as text are put in under it too.
        let mut run = json!({ "tool": TOOL_RUN, "args": json!({ "tool": "board_read", "args": wait.to_string() }).to_string() });
        ready_to_cut(&mut run);
        assert_eq!(run, json!({ "tool": TOOL_RUN, "args": { "tool": "board_read", "args": wait } }));
    }

    #[test]
    fn args_that_are_no_object_are_refused() {
        for wrong in [json!({}), json!({ "name": "" }), json!({ "name": "  " }), json!({ "name": 3 }), json!({ "name": "wiki_read", "args": [1] }), json!({ "name": "wiki_read", "arguments": 4 })] {
            let (tool, args, shape, at) = of(TOOL_RUN, wrong.clone());
            assert_eq!((tool.as_str(), &args, &at), (TOOL_RUN, &wrong, &ArgsAt::Own), "{wrong}");
            assert!(matches!(shape, Shape::Refused(_)), "{wrong}");
        }
    }

    /// Wave 23D: `args` (or `arguments`) as the JSON text of an object are
    /// that object, for a read and a write alike, at any level.
    #[test]
    fn args_as_the_text_of_an_object_are_that_object() {
        for (name, args) in [("board_read", json!({ "thread": 7, "wait": 5 })), ("board_post", json!({ "channel": "c", "body": "a \"b\" {c}" })), ("wiki_index", json!({}))] {
            for key in ["args", "arguments"] {
                for text in [args.to_string(), format!(" \n{args:#}\n ")] {
                    assert_eq!(of(TOOL_RUN, json!({ "name": name, key: text })), (name.into(), args.clone(), as_text(1), ArgsAt::Written), "{name} {key}");
                }
            }
        }
        // What is text inside them stays text.
        let inner = json!({ "body": "{\"a\":1}" });
        assert_eq!(of(TOOL_RUN, json!({ "name": "board_post", "args": inner.to_string() })).1, inner);
        // Each level read once: the outer's text, the inner's, or both.
        let wait = json!({ "wait": 9 });
        let level = |args: Value| json!({ "name": "board_read", "args": args });
        for args in [json!(level(wait.clone()).to_string()), level(json!(wait.to_string())), json!(level(json!(wait.to_string())).to_string())] {
            assert_eq!(of(TOOL_RUN, json!({ "name": TOOL_RUN, "args": args })), ("board_read".into(), wait.clone(), as_text(2), ArgsAt::Written), "{args}");
        }
        // `tool_find` too.
        assert_eq!(of(TOOL_RUN, json!({ "name": "search_tools", "args": "{\"query\":\"q\"}" })).0, TOOL_FIND);
    }

    /// Any other text is refused as it was, and never quoted; so is text
    /// beside a call written into `name`, which says its arguments twice.
    #[test]
    fn text_that_is_no_one_object_is_refused_and_never_quoted() {
        let object = json!({ "slug": "zephyrine" }).to_string();
        let twice = json!(object).to_string();
        for text in ["", "  ", "zephyrine", "[\"zephyrine\"]", "\"zephyrine\"", "42", "true", "null", twice.as_str(), "{\"slug\":\"zephyrine\"", "{'slug':'zephyrine'}", &format!("{object} zephyrine"), &format!("{object}{object}"), &format!("{object}}}")] {
            for (name, key) in [("wiki_read", "args"), ("board_post", "arguments")] {
                let why = refusal(json!({ "name": name, key: text }));
                assert_eq!(why, text_refused(name), "{text}");
                assert!(!why.contains("zephyrine"));
            }
        }
        for name in ["wiki_read\", \"args\": {broken", "wiki_read\", \"args\": {\"slug\": \"zephyrine\"}", "wiki_read\""] {
            assert_eq!(refusal(json!({ "name": name, "args": object })), text_refused("wiki_read"), "{name}");
        }
        // `args` first, as ever: `arguments` never stands in for bad text.
        assert_eq!(refusal(json!({ "name": "wiki_read", "args": "", "arguments": { "slug": "a" } })), text_refused("wiki_read"));
    }

    #[test]
    fn ready_to_cut_puts_in_each_levels_text_and_empties_a_blank_name() {
        let exec = json!({ "integration": "gws", "q": "{\"a\":1}" });
        let mut run = json!({ "name": "pill:tool_run", "note": "{}", "arguments": json!({ "name": "integration_exec", "args": exec.to_string() }).to_string() });
        ready_to_cut(&mut run);
        assert_eq!(run, json!({ "name": "pill:tool_run", "note": "{}", "arguments": { "name": "integration_exec", "args": exec } }));
        // Another tool's own `args` are its data; text of no object, and a
        // run with none, are let be.
        for same in [json!({ "name": "integration_exec", "args": { "args": "{}" } }), json!({ "name": "wiki_read", "args": "[1]" }), json!({ "name": TOOL_RUN, "args": "x" }), json!({ "name": TOOL_RUN }), json!("{}"), Value::Null] {
            let mut run = same.clone();
            ready_to_cut(&mut run);
            assert_eq!(run, same);
        }
        // Hill-Climb Wave 11B: a blank `name` beside the `tool` that names
        // it, at each level, one in text and one with no arguments included.
        let blank = " ".repeat(2_000);
        let mut run = json!({ "name": blank, "tool": TOOL_RUN, "args": json!({ "name": "\t \n", "tool": TOOL_RUN, "input": { "name": " ", "tool": "wiki_index" } }).to_string() });
        ready_to_cut(&mut run);
        assert_eq!(run, json!({ "name": "", "tool": TOOL_RUN, "args": { "name": "", "tool": TOOL_RUN, "input": { "name": "", "tool": "wiki_index" } } }));
        // One that no `tool` stands in for, one that is no text, and another
        // tool's own are let be.
        for same in [json!({ "name": "  " }), json!({ "name": " ", "tool": " " }), json!({ "name": " ", "tool": 3 }), json!({ "name": null, "tool": "wiki_index" }), json!({ "name": 3, "tool": "wiki_index" }), json!({ "tool": "wiki_index", "args": { "name": " ", "tool": "x" } })] {
            let mut run = same.clone();
            ready_to_cut(&mut run);
            assert_eq!(run, same);
        }
    }

    /// Why a `tool_run` with these arguments is refused, nothing of it run.
    fn refusal(arguments: Value) -> String {
        let (tool, args, shape, at) = of(TOOL_RUN, arguments.clone());
        assert_eq!((tool.as_str(), &args, &at), (TOOL_RUN, &arguments, &ArgsAt::Own), "never dispatched");
        match shape {
            Shape::Refused(why) => why,
            other => panic!("{arguments}: {other:?}"),
        }
    }

    const NEEDS_NAME: &str = "`tool_run` needs `name`, the tool's name (`tool_find` finds it), and its `args`; ";

    #[test]
    fn a_call_with_no_name_is_told_its_keys_and_the_shape_of_the_tool_it_means() {
        for (arguments, said) in [
            (json!({ "Name": "record_rows", "Arguments": { "collection": "items" } }), "got keys `Arguments`, `Name`: {\"name\": \"record_rows\", \"args\": {...}}"),
            (json!({ "NAME": "mcp__pill__wiki.read", "args": {} }), "got keys `NAME`, `args`: {\"name\": \"wiki_read\", \"args\": {...}}"),
            // An empty `name` is a key it came with, never the tool meant.
            (json!({ "name": " ", "Name": "board_read" }), "got keys `Name`, `name`: {\"name\": \"board_read\", \"args\": {...}}"),
            // The first that is a tool, beside a `name` that is no string:
            // `tool`, then `name` in another case.
            (json!({ "name": 3, "tool": "board_read", "Name": "wiki_read" }), "got keys `Name`, `name`, `tool`: {\"name\": \"board_read\", \"args\": {...}}"),
            (json!({ "name": 3, "tool": "nope", "Name": "wiki_read" }), "got keys `Name`, `name`, `tool`: {\"name\": \"wiki_read\", \"args\": {...}}"),
            // No tool meant: a name of none, no string, or none at all.
            (json!({ "Name": "no_such_tool" }), "got keys `Name`: {\"name\": \"<tool>\", \"args\": {...}}"),
            (json!({ "tool": 42 }), "got keys `tool`: {\"name\": \"<tool>\", \"args\": {...}}"),
            (json!({ "tool": { "name": "wiki_read" } }), "got keys `tool`: {\"name\": \"<tool>\", \"args\": {...}}"),
            (json!({ "tool_name": "wiki_read", "args": {} }), "got keys `args`, `tool_name`: {\"name\": \"<tool>\", \"args\": {...}}"),
            (json!({ "name": 3 }), "got keys `name`: {\"name\": \"<tool>\", \"args\": {...}}"),
            (json!({}), "got no keys: {\"name\": \"<tool>\", \"args\": {...}}"),
            (Value::Null, "got no keys: {\"name\": \"<tool>\", \"args\": {...}}"),
        ] {
            assert_eq!(refusal(arguments.clone()), format!("{NEEDS_NAME}{said}"), "{arguments}");
        }
        // A nested level: its own keys.
        let nested = refusal(json!({ "name": TOOL_RUN, "args": { "Name": "wiki_read" } }));
        assert_eq!(nested, format!("{NEEDS_NAME}got keys `Name`: {{\"name\": \"wiki_read\", \"args\": {{...}}}}"));
    }

    #[test]
    fn hostile_keys_are_capped_and_cleaned_and_no_value_is_said() {
        let secret = "sk-secret-value-123";
        let mut arguments = serde_json::Map::new();
        for n in 0..40 {
            arguments.insert(format!("{:02}\u{7}`\"'\n{{é}}{}", 39 - n, "k".repeat(200)), json!({ "deep": secret }));
        }
        let why = refusal(Value::Object(arguments.clone()));
        let list = why.strip_prefix(&format!("{NEEDS_NAME}got keys ")).and_then(|rest| rest.strip_suffix(" +34 more: {\"name\": \"<tool>\", \"args\": {...}}")).unwrap_or_else(|| panic!("{why}"));
        let keys: Vec<&str> = list.split(", ").map(|key| key.strip_prefix('`').and_then(|key| key.strip_suffix('`')).unwrap()).collect();
        assert_eq!(keys.iter().map(|key| &key[..2]).collect::<Vec<_>>(), ["00", "01", "02", "03", "04", "05"], "sorted, the first six");
        for key in &keys {
            assert_eq!(key.chars().count(), KEY_CHARS, "{key}");
            assert!(key.chars().all(|c| c.is_ascii_alphanumeric() || "_.-?".contains(c)), "{key}");
        }
        assert!(!why.contains(secret), "{why}");
        // Nor a value where a tool's name is looked for.
        arguments.clear();
        arguments.insert("name".into(), json!(3));
        arguments.insert("tool".into(), json!(secret));
        arguments.insert("Name".into(), json!(secret));
        assert!(!refusal(Value::Object(arguments)).contains(secret));
        // Six keys are all said.
        let six = refusal(json!({ "a": 1, "b": 1, "c": 1, "d": 1, "e": 1, "f": 1 }));
        assert!(six.contains("got keys `a`, `b`, `c`, `d`, `e`, `f`: {"), "{six}");
    }

    #[test]
    fn args_under_finds_the_object_to_change() {
        let mut call = json!({ "name": TOOL_RUN, "args": { "name": "board_read", "arguments": { "wait": 30 } } });
        args_under(&mut call, &["args", "arguments"]).unwrap().insert("wait".into(), json!(5));
        assert_eq!(call["args"]["arguments"]["wait"], json!(5));
        assert!(args_under(&mut call, &["args", "nope"]).is_none());
        assert!(args_under(&mut call, &["args", "name"]).is_none(), "no object");
        assert!(args_under(&mut call, &[]).is_some());
    }

    #[test]
    fn served_names_the_records_tools_and_the_hubs_own() {
        for name in ["board_read", "board_post", "wiki_read", "item_file", "consult_model", "integration_exec", "deliverable_patch", "harness_sign_in", "harness_updates", "sidebar_page_auth", "sidebar_page_patch", "branch_delete", "git_remote_refs", "git_fetch", "git_tag", "attachment_save", "wiki_asset_read", "wiki_asset_save", "files_write_on_node", "files_send_to_node", TOOL_RUN, TOOL_FIND] {
            assert!(served(name), "{name}");
        }
        for name in ["board.read", "no_such_tool", "mcp__pill__board_read", ""] {
            assert!(!served(name), "{name}");
        }
    }

    #[test]
    fn legacy_reads_is_the_old_nodes_reading() {
        assert_eq!(legacy_reads(TOOL_RUN, &json!({ "name": " x ", "args": { "a": 1 } })), ("x", &json!({ "a": 1 })));
        assert_eq!(legacy_reads(TOOL_RUN, &json!({ "name": "x", "arguments": { "a": 1 } })), ("x", &Value::Null));
        assert_eq!(legacy_reads(TOOL_RUN, &json!({ "args": {} })).0, TOOL_RUN);
        assert_eq!(legacy_reads("pill_call_tool", &json!({ "name": "x" })).0, "pill_call_tool");
    }

    /// Calls whose file the hub reads where the thread runs, and calls of
    /// the same tools that name none.
    fn folder_reads() -> Vec<(&'static str, Value, bool)> {
        let file = "/w/shots/a.png";
        let kept = "att_01JD0000000000000000000001";
        let del = "del_01JD0000000000000000000001";
        let node = "nod_01JD0000000000000000000001";
        let media = |src: &str| json!({ "kind": "media", "src": src });
        vec![
            ("wiki_asset_upload", json!({ "path": "shots/a.png" }), true),
            ("wiki_asset_upload", json!({ "data_base64": "iVBORw0KGgo=", "filename": "a.png" }), false),
            ("wiki_asset_upload", json!({ "data_base64": "iVBORw0KGgo=", "filename": "a.png", "path": null }), false),
            ("wiki_asset_upload", json!({ "attachment": kept, "path": " " }), false),
            ("wiki_asset_upload", json!({}), false),
            ("media_render_update", json!({ "render": "rnd_1", "state": "succeeded", "output_file_path": file }), true),
            ("media_render_update", json!({ "render": "rnd_1", "state": "succeeded", "output_bytes_base64": "AAAA", "output_file_path": "" }), false),
            ("media_render_update", json!({ "render": "rnd_1", "state": "running", "output_file_path": null }), false),
            ("sidebar_page_upsert", json!({ "title": "Prices", "path": "view/index.html" }), true),
            ("sidebar_page_upsert", json!({ "title": "Prices", "html": "<p>1</p>", "custom_icon": { "kind": "file", "path": "icon.svg" } }), true),
            ("sidebar_page_upsert", json!({ "title": "Prices", "html": "<p>1</p>", "custom_icon": "{\"kind\":\"file\",\"path\":\"icon.svg\"}" }), true),
            ("sidebar_page_upsert", json!({ "title": "Prices", "html": "<p>1</p>", "path": "", "custom_icon": { "kind": "brand", "brand": "x" } }), false),
            ("deliverable_commit", json!({ "name": "a", "media_type": "image/png", "summary": "s", "file_path": file }), true),
            ("deliverable_commit", json!({ "deliverable": del, "summary": "s", "text": "a" }), true),
            ("deliverable_commit", json!({ "name": "a", "media_type": "text/plain", "summary": "s", "text": "a", "file_path": null }), false),
            ("deliverable_commit", json!({ "name": "a", "media_type": "image/png", "summary": "s", "bytes_base64": "AAAA", "deliverable": null }), false),
            ("deliverable_register", json!({ "name": "a", "source": { "kind": "node", "node": node, "path": file } }), true),
            ("deliverable_register", json!({ "name": "a", "source": json!({ "kind": "node", "node": node, "path": file }).to_string() }), true),
            ("deliverable_register", json!({ "deliverable": del, "outcome": "out_1" }), true),
            ("deliverable_register", json!({ "name": "a", "source": { "kind": "artifact", "attachment": kept } }), false),
            ("deliverable_register", json!({ "name": "a", "source": null, "deliverable": "" }), false),
            ("deliverable_commit_revision", json!({ "deliverable": del, "content_ref": { "kind": "attachment", "attachment": kept } }), true),
            ("thread_send_attached", json!({ "thread": "thr_1", "files": [{ "path": file }] }), true),
            ("thread_send_attached", json!({ "thread": "thr_1", "files": json!([{ "path": file }]).to_string() }), true),
            ("thread_send_attached", json!({ "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") }), true),
            ("thread_send_attached", json!({ "thread": "thr_1", "text": format!("See [[pill:att:{kept}:a.png]]"), "files": [], "attachments": [kept] }), false),
            ("thread_send_attached", json!({ "thread": "thr_1", "text": "hi", "files": null }), false),
            ("thread_send_attached", json!({ "thread": "thr_1", "text": "hi", "files": [{ "path": "" }] }), false),
            ("thread_send", json!({ "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") }), true),
            ("thread_send", json!({ "thread": "thr_1", "text": format!("See [[pill:file:{node}:{file}]]") }), true),
            ("thread_send", json!({ "thread": "thr_1", "text": format!("See [[pill:att:{kept}:a.png]]") }), false),
            ("thread_send", json!({ "thread": "thr_1", "text": format!("Write `[[pill:file::{file}]]` to name one") }), false),
            ("thread_send", json!({ "thread": "thr_1", "text": format!("See {file}") }), false),
            ("thread_steer", json!({ "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") }), true),
            ("thread_steer", json!({ "thread": "thr_1", "text": "hi" }), false),
            ("ask_raise", json!({ "title": "t", "blocks": [media(file)] }), true),
            ("ask_raise", json!({ "title": "t", "blocks": json!([media(file)]).to_string() }), true),
            ("ask_raise", json!({ "title": "t", "blocks": [{ "kind": "gallery", "items": [media("https://pill.dev/a.png"), media(file)] }] }), true),
            ("ask_raise", json!({ "title": "t", "blocks": [{ "kind": "compare", "items": [{ "label": "a", "block": media(file) }] }] }), true),
            ("ask_raise", json!({ "title": "t", "parts": [{ "kind": "choice", "options": [{ "id": "a", "blocks": [{ "kind": "html_view", "path": "a.html" }] }] }] }), true),
            ("ask_raise", json!({ "title": "t", "parts": [{ "spec": { "kind": "choice", "options": [{ "id": "a", "blocks": [media(file)] }] } }] }), true),
            ("ask_raise", json!({ "title": "t", "attachments": [{ "kind": "file", "at": "report.pdf" }] }), true),
            ("ask_raise", json!({ "title": "t", "attachments": [{ "kind": "picture", "at": kept }, { "kind": "file", "at": format!("pill-att://{kept}") }, { "kind": "link", "at": file }] }), false),
            ("ask_raise", json!({ "title": "t", "blocks": [media("sha256:00"), { "kind": "html_view", "html": "<p>1</p>" }, { "kind": "diff", "path": "src/a.rs", "patch": "x" }] }), false),
            ("ask_raise", json!({ "title": "t", "parts": [{ "kind": "approve" }], "blocks": [], "attachments": null }), false),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": [media(file)] }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": json!([media(file)]).to_string() }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "add_parts": [{ "kind": "choice", "options": [{ "id": "a", "blocks": [{ "kind": "html_view", "path": "a.html" }] }] }] }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "replace_parts": [{ "id": "p", "spec": { "kind": "choice", "options": [{ "id": "a", "blocks": [media(file)] }] } }] }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "replace_parts": json!([{ "id": "p", "spec": { "kind": "choice", "options": [{ "id": "a", "blocks": [media(file)] }] } }]).to_string() }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": [media("sha256:00"), media(" "), { "kind": "html_view", "html": "<p>1</p>" }], "add_parts": [{ "kind": "approve" }] }), false),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": null, "add_parts": [], "replace_parts": "[]", "remove_parts": ["p"] }), false),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "title": "t" }), false),
            ("deliverable_patch", json!({ "deliverable": del, "base_revision": "rev_1", "summary": "s" }), true),
            ("deliverable_patch", json!({}), true),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "file", "path": "icon.svg" } }), true),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": "{\"kind\":\"file\",\"path\":\"icon.svg\"}" }), true),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "file", "path": " " } }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "svg", "svg": "<svg/>" } }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "brand", "brand": "x" } }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "picture", "at": "sha256:00" } }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "title": "Prices", "custom_icon": null }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "title": "Prices" }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "path": "out/prs.json" }), true),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "data": { "path": "out/prs.json" } }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "data": [1], "path": null }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "attachment": kept, "path": " " }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "error": "timed out", "path": "" }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page.dataset_put", "args": { "page": "spg_1", "name": "prs", "path": "out/prs.json" } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": " sidebar_page_dataset_put ", "args": { "page": "spg_1", "name": "prs", "path": "out/prs.json" } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page_dataset_put", "args": json!({ "name": "prs", "path": "out/prs.json" }).to_string() }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page_dataset_put", "args": { "name": "prs", "data": [1], "path": " " } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page_dataset_put", "args": { "name": "prs", "attachment": kept } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page_dataset_put", "path": "out/prs.json", "args": null }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread.send", "args": { "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread_send", "args": { "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread_send", "args": { "thread": "thr_1", "text": format!("See [[pill:att:{kept}:a.png]]") } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread_steer", "args": { "thread": "thr_1", "text": format!("See [[pill:file::{file}]]") } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "board.read", "args": { "wait": 60 } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "files_read_from_node", "args": { "path": file } }), false),
            ("sidebar_page_call", json!({ "page": "spg_1" }), false),
            ("deliverable_pin", json!({ "path": file }), false),
        ]
    }

    /// A file named where the thread runs is read from there; content given
    /// inline, a file the hub keeps, or a field that is absent, blank,
    /// `null` or empty is not.
    #[test]
    fn a_call_reads_from_the_folder_when_it_names_a_file_there() {
        for (tool, args, reads) in folder_reads() {
            assert_eq!(reads_from_folder(tool, &args), reads, "{tool} {args}");
        }
    }

    /// A View's call is read as the one it carries, by either of its names;
    /// one the hub never holds, and any other tool's, is none.
    #[test]
    fn a_views_call_is_read_as_the_held_call_it_carries() {
        let args = json!({ "channel": "ops/", "wait": 60 });
        for said in ["board.read", "board_read", " board_read "] {
            let call = json!({ "page": "spg_1", "tool": said, "args": args });
            assert_eq!(through_view("sidebar_page_call", &call), Some(("board_read", Cow::Borrowed(&args))), "{said}");
            assert_eq!(through_view("sidebar_page_action_run", &call), None, "{said}");
        }
        for call in [json!({ "tool": "board_task_claim", "args": { "wait": 60 } }), json!({ "tool": "board_read" }), json!({ "args": { "wait": 60 } }), json!({ "tool": 3, "args": {} }), json!(null)] {
            assert_eq!(through_view("sidebar_page_call", &call), None, "{call}");
        }
    }
}
