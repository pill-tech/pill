//! Every command, as data.
//!
//! One list names each command, its arguments, what it does and who may run
//! it. The MCP tools, the TypeScript client and the command line are made
//! from this list, so nothing can exist in one of them and not the others.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ask::{AnswerValue, AskSecretLeaseStatus, AskSpendStatus, AskUnlockKind, Attachment, NewPart};
use crate::event::CommandId;
use crate::ids::*;
use crate::rank::Rank;
use crate::places::*;
use crate::board::*;
use crate::rows::*;
use crate::wiki::*;
use crate::skills_mcp::*;
use crate::integrations::*;
use crate::node_files::ThreadAllowPaths;

mod account;
mod ask;
mod channel;
mod project;
mod sandbox;
mod thread;

pub use account::*;
pub use ask::*;
pub use channel::*;
pub use project::*;
pub use sandbox::*;
pub use thread::*;

// ------------------------------------------------------------- left out

// A tool caller working from a command's schema may send `null` for a field
// it leaves unset. A field with a default reads that `null` as left out: the
// default, never an error (B100). Each such field names one of these as its
// `deserialize_with`; its schema is unchanged. `Option` fields keep `null` as
// their own value, and `Value` fields already read `null` as their default.
//
// Never on a `#[serde(flatten)]` field. A flattened field has no key of its
// own, so it is never `null`; and serde reads an `Option` there as "this
// type, or `None` on any error", so the helper would turn every error in it
// into a silent default. Put the helper on the flattened type's own fields
// instead (as `ask::Brief` does). The test
// `every_defaulted_field_reads_null_and_no_flatten_field_does` holds both.

pub(crate) fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// An optional id a harness fills with `""` (or only spaces) where it means
/// to leave it out: none, as a blank `path` is. Any other text is read as
/// the id it should be, and refused in that id's own words. The field's
/// schema is unchanged.
pub(crate) fn blank_as_none<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    let text = Option::<String>::deserialize(d)?.filter(|text| !text.trim().is_empty());
    text.map(|text| T::deserialize(serde::de::IntoDeserializer::into_deserializer(text))).transpose()
}

/// A switch left out of what is sent while it is off.
fn is_false(b: &bool) -> bool {
    !*b
}

/// As `null_as_default`, for a field whose default is a function of its own.
macro_rules! null_as {
    ($($name:ident: $ty:ty = $default:ident;)*) => {$(
        fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<$ty, D::Error> {
            Ok(Option::<$ty>::deserialize(d)?.unwrap_or_else($default))
        }
    )*};
}

/// Reads whatever is there, `null` or any other value, and keeps none of it:
/// for a field the hub alone sets, which a caller sends back as it read it.
fn null_as_discarded<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| ())
}

null_as! {
    null_as_default_lease: Millis = default_lease;
    null_as_plain_rule: RuleKind = plain_rule;
    null_as_on: bool = on;
    null_as_yes: bool = yes;
    null_as_channel_kind: String = channel_kind;
    null_as_completed: HowEnded = completed;
}

// ------------------------------------------------------------- the list

/// Who may run a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Caller {
    /// A member, an agent, or an outside caller with a grant.
    Anyone,
    /// A member alone. An agent that wants it raises a `change` ask.
    Member,
    /// The hub alone: something it records about what it did itself. Not
    /// offered through the interface, MCP or the command line.
    Hub,
}

/// One command, described.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CommandSpec {
    /// For example `project.create`.
    pub name: &'static str,
    pub description: &'static str,
    pub caller: Caller,
    /// True when the command is a member's alone.
    pub member_only: bool,
    /// For a command that is a member's alone only in some cases: which.
    pub member_only_when: Option<&'static str>,
    /// A JSON schema of its arguments.
    pub args: Value,
}

impl CommandSpec {
    /// The part before the dot: what the command acts on.
    pub fn group(&self) -> &'static str {
        self.name.split('.').next().unwrap_or(self.name)
    }
    /// The part after the dot: what it does.
    pub fn verb(&self) -> &'static str {
        self.name.split_once('.').map(|(_, verb)| verb).unwrap_or("")
    }
    /// The lowest tier whose core list advertises it under the tiered tool
    /// surface ([`COMMAND_CORE`]); None: it is never advertised there, and
    /// a thread allowed it finds it (`tool_find`) and calls it by name.
    pub fn core(&self) -> Option<Core> {
        command_core(self.name)
    }
    /// Whether it is advertised to every caller allowed it and never run
    /// through `tool_run` ([`FLAT_ONLY`], which says the one exception: a
    /// Hive Review of the wiki).
    pub fn flat_only(&self) -> bool {
        FLAT_ONLY.contains(&self.name)
    }
}

/// The tiers of the tiered tool surface, each advertising its own core list
/// and every lower tier's: a project's worker (and a worker whose role
/// writes outside), a project's Hive, and Home (the owner's own assistant
/// and threads outside every project). A tool's core tier is said for it by
/// name ([`COMMAND_CORE`], `reads::READ_CORE`), never by a prefix: a tool
/// added later is advertised nowhere until it is named. Advertising is not
/// authorization: what a caller may call is the hub's `allowed`, and only
/// a tool it is allowed is ever advertised to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Core {
    Worker,
    Hive,
    Home,
}

/// Each command in a core list, with the lowest tier it is core for. Kept
/// small: every tool in a core list is sent to that tier's model in full on
/// every turn, within the tier's count and byte quotas
/// (`hub/tests/tool_budgets.rs`). Gated outward commands are [`FLAT_ONLY`]
/// instead, advertised to every caller allowed them.
pub const COMMAND_CORE: &[(&str, Core)] = &[
    // A worker's everyday work: its items claimed, kept, handed on, closed
    // or said blocked; the board posted and answered on; a peer asked and
    // answered. (`item.hold` took the place of `board.task_move` in
    // Hill-Climb 5B: some 485 calls of it in 84 hours against none.)
    ("item.claim", Core::Worker),
    ("item.renew", Core::Worker),
    ("item.close", Core::Worker),
    ("item.stuck", Core::Worker),
    ("item.hold", Core::Worker),
    ("board.post", Core::Worker),
    ("board.reply", Core::Worker),
    ("thread.ask_peer", Core::Worker),
    ("thread.answer_peer", Core::Worker),
    // The Hive's orchestration: work filed under its outcome, threads
    // started and told, board tasks seeded (a playbook is a wiki page in
    // `playbooks/`, no tool's: `playbook.file` is no thread's). Stopping a
    // thread or a job is rare for a coordinator: found with `tool_find` when
    // needed. (`thread.register` and `threads.index` do not fit the Hive's
    // core quota of 48 KB with `ask.raise`, `item.file` and `thread.create`
    // listed: both are said in its prompt and run through `tool_run`.)
    ("item.file", Core::Hive),
    ("outcome.propose", Core::Hive),
    ("thread.create", Core::Hive),
    ("thread.send", Core::Hive),
    ("board.task_create", Core::Hive),
    // Home: projects, and a project's first discussion; and the owner's
    // own assistant's answer to every agent-to-agent message (only the
    // owner is allowed it, so only the owner is listed it).
    ("project.create", Core::Home),
    ("discussion.create", Core::Home),
    ("assistant.a2a.reply", Core::Home),
];

/// The tools a thread's turn reaches for first, most used first, by
/// command or read name: the schemas Antigravity read before its first
/// call over its last 40 sessions, then the rest of the work every thread
/// is asked to do (claim, close, post, file). A harness that loads tool
/// schemas lazily is told these first, in this order, before the core lists
/// (`node::lazy_tools`), whichever surface the thread is on: a project's
/// worker these, its Hive [`HIVE_FIRST_REACHED`], a thread outside every
/// project [`HOME_FIRST_REACHED`] ([`first_reached`]). `threads.index`
/// and `item.file` are large: they come after the small ones they would
/// otherwise keep out of the budget.
pub const FIRST_REACHED: &[&str] = &[
    "thread.register",
    "wiki.read",
    "record.rows",
    "recall.ask",
    "board.read",
    "wiki.index",
    "item.claim",
    "item.close",
    "board.post",
    "board.reply",
    "thread.send",
    "thread.create",
    "item.renew",
    "wiki.search",
    "recall.search",
    "board.list_channels",
    "threads.index",
    "item.file",
];

/// The tool whose offer marks a project's thread as its Hive for what a
/// lazily loading harness is told first ([`HIVE_FIRST_REACHED`]): Hive core
/// under both surfaces, and never a worker's, whatever else a worker is
/// given (`thread.create` and `thread.send` are a worker's too, for its own
/// helpers).
pub const HIVE_TIER_MARKER: &str = "outcome.propose";

/// What a project's Hive (a thread offered [`HIVE_TIER_MARKER`]) reaches
/// for first, ahead of [`FIRST_REACHED`]'s worker order. Said in this order
/// while each fits; one that does not is passed over and the next tried. So
/// that first-fit packing never trades an everyday tool for a large schema,
/// the order is by size class as well as use:
///
/// - the everyday tools it coordinates by, each small: the board it hands
///   off and merges on, its helpers told and answered, the record, the
///   wiki and its own items;
/// - `thread.create`, said slim (`LAZY_SLIM_OVER`, [`lazy_slim`]);
/// - what only the full surface lists (registering, a second opinion, the
///   threads' index, the wiki's, the board's tasks and search, an item let
///   go), so the tiered list's packing never sees them;
/// - the small tail of its core (stuck, an item handed on, an outcome
///   proposed, the outward edits), ahead of every large schema;
/// - `item.file`, said slim;
/// - the rest the full surface lists, then the large ones by how often a
///   Hive reaches for them (`job.start`, `ask.raise`, ...), last so none
///   keeps out a tool before it.
///
/// `board.post` and `board.reply` (everyday), `item.file` (slim) and
/// `ask.raise` (large) are always here, each in its own group: the
/// handoffs, tasks and owner asks a Hive coordinates by
/// (`hub/tests/tool_budgets.rs`, `HIVE_ALWAYS_FIRST_REACHED`).
///
/// Pi's bare tools are ranked by the whole of it after [`PI_FIRST_REACHED`];
/// a lazy harness's opening passes over those in [`HIVE_NOTE_LAZY`].
///
/// Held by `node::lazy_tools`'s and `hub/tests/tool_budgets.rs`'s golden
/// tests: the tools a Hive's opening says, on both surfaces, `item.file`
/// and `job.start` too on the tiered one, but for a check-in's, which says
/// [`HIVE_CHECK_IN_FIRST_REACHED`] in the room of `job.start`.
pub const HIVE_FIRST_REACHED: &[&str] = &[
    "board.read",
    "board.post",
    "board.reply",
    "thread.send",
    "record.rows",
    "wiki.read",
    "item.claim",
    "item.close",
    "item.renew",
    "thread.ask_peer",
    "thread.answer_peer",
    "thread.create",
    "thread.register",
    "consult.model",
    "threads.index",
    "wiki.index",
    "board.tasks",
    "item.release",
    "board.search",
    "item.stuck",
    "item.hold",
    "outcome.propose",
    "channel.react",
    "channel.edit",
    "channel.unsend",
    "item.file",
    "job.output",
    "recall.ask",
    "wiki.check_watch_paths",
    "board.list_channels",
    "wiki.search",
    "job.start",
    "ask.raise",
    "board.task_create",
    "channel.send",
];

/// What a Hive's check-in reaches for first beyond [`HIVE_FIRST_REACHED`]:
/// the ledger it writes and the state it reads. A tiered lazy opening
/// (`node::lazy_tools::note`) says them in this order, ranked just before
/// [`HIVE_CHECK_IN_BEFORE`], whole, in the room `job.start` is given in any
/// other Hive's. Only a check-in is listed them there
/// (`hub::tools::CHECK_IN_LISTED`), so no other thread's opening changes.
///
/// `outcome.hand_over` is listed to a check-in too and is not one of them: no
/// check-in called it in two measured runs (266 sessions), and its room goes
/// to `integration.exec`, which check-ins call. Ranked nowhere, it is said
/// only in room nothing else takes.
///
/// A list of its own, and never part of [`HIVE_FIRST_REACHED`]: that one
/// ranks the full surface's opening too, where every Hive is listed these.
pub const HIVE_CHECK_IN_FIRST_REACHED: &[&str] = &["project.set_check_in_ledger", "project.check_in_state"];

/// The tool of [`HIVE_FIRST_REACHED`] that [`HIVE_CHECK_IN_FIRST_REACHED`]
/// is ranked just before: a place in that order, whether or not an opening
/// says the tool itself (it is in [`HIVE_NOTE_LAZY`]).
pub const HIVE_CHECK_IN_BEFORE: &str = "item.stuck";

/// What a Hive's lazy opening (`node::lazy_tools::note`) never says, however
/// much room is left: each stays listed and callable, its schema read when
/// needed. The opening alone: Pi's bare tools ([`HIVE_FIRST_REACHED`]) and
/// every other tier's opening are as they were.
///
/// - the outward edits (`channel.*`), which a Hive did not call in 14 hours
///   of sessions while it read `job.start`'s schema file 32 times;
/// - `ask.raise`, whose slim schema (2.7 KB) would take the room
///   `job.start` is given, and which a Hive reads whole before it asks;
/// - `board.task_create` and `channel.send`, so the room left stays spare
///   for the schemas said to grow in;
/// - `item.stuck` and `outcome.propose`, which no Hive called in two measured
///   runs (333 sessions): with them left out, a check-in's opening has room
///   for `integration.exec` whole. `outcome.propose` still marks a Hive
///   ([`HIVE_TIER_MARKER`]), which is read from the thread's list, never
///   from its opening.
pub const HIVE_NOTE_LAZY: &[&str] = &["channel.edit", "channel.react", "channel.unsend", "ask.raise", "board.task_create", "channel.send", "item.stuck", "outcome.propose"];

/// What the lazy opening of Home or the owner's own assistant never says,
/// however much room is left, as [`HIVE_NOTE_LAZY`] is a Hive's: each stays
/// listed and callable, its schema read when needed, and Pi's bare tools are
/// as they were.
///
/// - the outward edits (`channel.*`) and `project.create`, which no such
///   thread called in a week measured, while their 3.4 KB kept the owner's
///   `assistant.a2a.reply` out of its opening;
/// - `job.start`, never said there for want of room: [`FLAT_ONLY`], so ranked
///   before Home's own core, its 4 KB would take all the room those leave.
///
/// `ask.raise` stays said: how such a thread reaches its person.
///
/// A contact's conversation, outside every project too, is told the outward
/// edits it is listed ([`note_lazy_for`]): contacts reacted in 3 of 28
/// sessions in a week and 7 of 71 in 22 days (to 2027-01-01; no edit or
/// unsend), and its few tools leave room for all three.
pub const HOME_NOTE_LAZY: &[&str] = &["channel.edit", "channel.react", "channel.unsend", "project.create", "job.start"];

/// The tool whose absence marks a thread outside every project as a
/// contact's conversation: Home and the owner's assistant are always offered
/// it, on both surfaces, and a contact's never is, whatever its access
/// (`hub::tools::allowed`).
pub const HOME_MARKER: &str = "ask.raise";

/// What a lazy opening of a thread of this tier never says
/// ([`HIVE_NOTE_LAZY`], [`HOME_NOTE_LAZY`]); nothing of a worker's. A
/// contact's is read with [`note_lazy_for`].
pub const fn note_lazy(tier: Core) -> &'static [&'static str] {
    match tier {
        Core::Home => HOME_NOTE_LAZY,
        Core::Hive => HIVE_NOTE_LAZY,
        Core::Worker => &[],
    }
}

/// [`note_lazy`] for a thread offered `tools` (by tool name): nothing of a
/// contact's conversation, one outside every project without
/// [`HOME_MARKER`].
pub fn note_lazy_for<'a>(tier: Core, mut tools: impl Iterator<Item = &'a str>) -> &'static [&'static str] {
    let marker = HOME_MARKER.replace('.', "_");
    if tier == Core::Home && !tools.any(|name| name == marker) {
        return &[];
    }
    note_lazy(tier)
}

/// What a Pi thread in a project (a worker or a Hive) is given bare first
/// (`node::lazy_tools::pi_eager_tools`), in this order while each fits: the
/// tools such threads called most over Pi's two meta-tools (Hill-Climb 5B).
/// One its list does not hold is passed over; its tier's
/// [`first_reached`] follow in the room left. `item.file` stays behind the
/// meta-tools whatever its size. Pi's bare tools alone: no lazy harness's
/// opening reads it, and Home, with no project, never does.
pub const PI_FIRST_REACHED: &[&str] = &[
    "thread.send",
    "item.claim",
    "item.close",
    "board.post",
    "record.rows",
    "job.output",
    "project.set_check_in_ledger",
    "thread.register",
    "project.check_in_state",
    "threads.index",
    "board.read",
    "wiki.read",
    "item.hold",
    "wiki.index",
    "wiki.search",
    "items.closed",
];

/// What a thread outside every project (Home, the owner's own assistant)
/// reaches for first: helpers started, told and found, a second opinion,
/// the record and Memory, the owner's channels, a project offered, and its
/// machines' files and jobs. Never a project's items, board or wiki: it has
/// no project of its own, so those stay lazy (read when needed). Said in
/// this order while each fits the budget; one that does not is passed over,
/// and so is one a lazy opening never says ([`HOME_NOTE_LAZY`]).
pub const HOME_FIRST_REACHED: &[&str] = &[
    "thread.create",
    "thread.send",
    "consult.model",
    "threads.index",
    "thread.register",
    "record.rows",
    "recall.ask",
    "recall.search",
    "channel.send",
    "project.create",
    "discussion.create",
    "files.read_from_node",
    "job.output",
    "sandboxes.list",
];

/// The tools a thread of this tier reaches for first, most used first.
pub fn first_reached(tier: Core) -> &'static [&'static str] {
    match tier {
        Core::Worker => FIRST_REACHED,
        Core::Hive => HIVE_FIRST_REACHED,
        Core::Home => HOME_FIRST_REACHED,
    }
}

/// The most the schemas in one lazy opening may take, in compact JSON
/// (`node::lazy_tools::BUDGET`). Kept here, as the four after it are, so the
/// node that packs an opening and the hub's tests that weigh its own schemas
/// against it read the one number.
pub const LAZY_BUDGET: usize = 16 * 1024;

/// The largest input schema a lazy opening says, in compact JSON
/// (`node::lazy_tools::PER_TOOL_MAX`).
pub const LAZY_PER_TOOL_MAX: usize = 6 * 1024;

/// What the tools Pi registers bare may take (`node::lazy_tools::PI_EAGER_BUDGET`).
pub const PI_EAGER_BUDGET: usize = 12 * 1024;

/// The largest tool Pi registers bare (`node::lazy_tools::PI_EAGER_PER_TOOL_MAX`).
pub const PI_EAGER_PER_TOOL_MAX: usize = 3 * 1024;

/// The most tools Pi registers bare (`node::lazy_tools::PI_EAGER_MAX_TOOLS`).
pub const PI_EAGER_MAX_TOOLS: usize = 16;

/// An input schema larger than this, in compact JSON, is said slim in a
/// Hive's lazy opening ([`lazy_slim`], [`Core::Hive`] alone); one this size
/// or smaller, and every schema said to Home or a worker, is said exactly
/// as the tool server serves it.
pub const LAZY_SLIM_OVER: usize = 2 * 1024;

/// A large input schema as a Hive's lazy opening says it
/// (`node::lazy_tools::note`, for [`Core::Hive`] alone): every property name, `type`, `enum`,
/// `const`, `oneOf`/`anyOf`, `items`, `default` and `required` list kept;
/// the `description` and `pattern` of the input itself and of a required
/// top-level field kept; and an opaque object's description (one with no
/// shape of its own, which its words alone say: `item_file`'s `waits_on`).
/// Every other description and pattern (an optional field's, and any below
/// a field) is left out. Display only: the tool server serves the schema
/// whole, a call is read by it as ever, and the model may still read the
/// schema file for the words left out. A property named `description` or
/// `pattern` is a name, never dropped.
pub fn lazy_slim(input: &Value) -> Value {
    let Some(root) = input.as_object() else { return input.clone() };
    let required: Vec<&str> = root.get("required").and_then(Value::as_array).map(|names| names.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let slim = root
        .iter()
        .map(|(key, value)| {
            let value = match (key.as_str(), value) {
                ("properties", Value::Object(fields)) => Value::Object(fields.iter().map(|(name, field)| (name.clone(), unsaid(field, required.contains(&name.as_str())))).collect()),
                ("description" | "pattern", _) => value.clone(),
                _ => unsaid_under(key, value),
            };
            (key.clone(), value)
        })
        .collect();
    Value::Object(slim)
}

/// The keywords that give a schema a shape of its own: one with none of
/// them (an object said in its words alone) keeps its description in
/// [`lazy_slim`].
const SHAPED_BY: [&str; 10] = ["properties", "patternProperties", "additionalProperties", "items", "oneOf", "anyOf", "allOf", "enum", "const", "$ref"];

/// A schema with no description or pattern anywhere in it but an opaque
/// object's description, or, `own` (a required top-level field), with its
/// own description and pattern kept ([`lazy_slim`]).
fn unsaid(schema: &Value, own: bool) -> Value {
    match schema {
        Value::Object(map) => {
            let object = match map.get("type") {
                Some(Value::String(kind)) => kind == "object",
                Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "object"),
                _ => false,
            };
            let opaque = object && !SHAPED_BY.iter().any(|key| map.contains_key(*key));
            Value::Object(
                map.iter()
                    .filter(|(key, value)| match key.as_str() {
                        "description" => !value.is_string() || own || opaque,
                        "pattern" => !value.is_string() || own,
                        _ => true,
                    })
                    .map(|(key, value)| (key.clone(), unsaid_under(key, value)))
                    .collect(),
            )
        }
        Value::Array(list) => Value::Array(list.iter().map(|inner| unsaid(inner, false)).collect()),
        other => other.clone(),
    }
}

/// A keyword's value with nothing [`unsaid`] leaves out in any schema it
/// holds: a map of names to schemas (`properties`, `$defs`...) keeps every
/// name; a value that is data, not a schema (`enum`, `const`, `default`,
/// `examples`, `required`), is kept as it is.
fn unsaid_under(key: &str, value: &Value) -> Value {
    match (key, value) {
        ("enum" | "const" | "default" | "examples" | "required", _) => value.clone(),
        ("properties" | "patternProperties" | "$defs" | "definitions", Value::Object(named)) => Value::Object(named.iter().map(|(name, schema)| (name.clone(), unsaid(schema, false))).collect()),
        _ => unsaid(value, false),
    }
}

/// The commands advertised to every caller allowed them, whatever its tier,
/// and refused through `tool_run`: what asks a person, runs a job, or speaks
/// outside for the owner. A model calls them by their own name, so each call
/// reads as what it is wherever it is gated or allowlisted.
///
/// One thread is not listed them all: a Hive Review of the wiki, listed a
/// core of its own under the tiered surface (the hub's `WIKI_REVIEW_CORE`),
/// `ask.raise` alone among these. There `job.start` is found and run through
/// `tool_run`, checked by the hub as called by its name, though what matches
/// tool names outside the hub sees `tool_run`; and the `channel.*` ones it
/// neither finds with `tool_find` nor runs through `tool_run`.
pub const FLAT_ONLY: &[&str] = &["ask.raise", "job.start", "channel.send", "channel.react", "channel.edit", "channel.unsend"];

/// A command's core tier ([`COMMAND_CORE`]).
pub fn command_core(name: &str) -> Option<Core> {
    COMMAND_CORE.iter().find(|(command, _)| *command == name).map(|(_, core)| *core)
}

fn schema_of<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// A command's advertised schema: its arguments' own, or, for a command
/// written `Args as Shown`, `Shown`'s (a smaller schema the same arguments
/// read under; `board.reply`).
macro_rules! args_schema {
    ($args:ty) => {
        schema_of::<$args>()
    };
    ($args:ty as $schema:ty) => {
        schema_of::<$schema>()
    };
}

macro_rules! commands {
    ($( $name:tt => $variant:ident($args:ty $(as $schema:ty)?), $caller:ident, $when:expr, $description:tt; )*) => {
        /// A command: its name and its arguments.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "name", content = "args")]
        pub enum Command {
            $( #[serde(rename = $name)] $variant($args), )*
        }

        impl Command {
            pub fn name(&self) -> &'static str {
                match self { $( Command::$variant(_) => $name, )* }
            }

            pub fn caller(&self) -> Caller {
                match self { $( Command::$variant(_) => Caller::$caller, )* }
            }
        }

        /// Every command, in the order of the record's own list.
        pub fn registry() -> Vec<CommandSpec> {
            vec![
                $( CommandSpec {
                    name: $name,
                    description: $description,
                    caller: Caller::$caller,
                    member_only: matches!(Caller::$caller, Caller::Member),
                    member_only_when: $when,
                    args: args_schema!($args $(as $schema)?),
                }, )*
            ]
        }

        /// The names of every command.
        pub const COMMAND_NAMES: &[&str] = &[ $( $name, )* ];

        impl Command {
            /// The command `name` with `args` read as its own arguments'
            /// type by `reader`, not through the tagged `Command` (which
            /// buffers them and loses where in them a value went wrong).
            /// None: no command has that name.
            pub fn read_with<R: ReadArgs>(name: &str, args: Value, reader: &mut R) -> Option<Result<Command, R::Error>> {
                match name {
                    $( $name => Some(reader.read::<$args>(args).map(Command::$variant)), )*
                    _ => None,
                }
            }
        }
    };
}

/// Reads one command's arguments as their own type, for
/// [`Command::read_with`]: so a caller may read them its own way, as the
/// hub does to say where in them a value is wrong (B114).
pub trait ReadArgs {
    type Error;
    fn read<T: serde::de::DeserializeOwned>(&mut self, args: Value) -> Result<T, Self::Error>;
}

commands! {
    "project.create" => ProjectCreate(ProjectCreate), Anyone, Some("it chooses what its Hive or its workhorse runs on"), "Create a project: roles `hive` (the member's thread; coordinates) and `workhorse` (does the work) on the member's models. The member's yes makes it: then hand them to `setup_thread`, its setup discussion.";
    "project.propose" => ProjectPropose(ProjectPropose), Anyone, None, "Propose a new project to the member in one ask they can edit: its name, icon and the models of its Hive and workhorse. All you learned goes in `metadata`: said yes to, it opens the project's \"Project setup\" discussion, where its Hive settles the rest with them.";
    "project.rename" => ProjectRename(ProjectRename), Anyone, None, "Rename a project.";
    "project.set_icon" => ProjectSetIcon(ProjectSetIcon), Anyone, None, "Set or clear a project's icon: a picture or a glyph.";
    "project.set_description" => ProjectSetDescription(ProjectSetDescription), Anyone, None, "Set or clear what a project is for, in one line of at most 300 characters: what the workspace's other threads are told of it. The member or the project's own Hive.";
    "project.rank" => ProjectRank(ProjectRank), Anyone, None, "Move a project in the list of projects.";
    "project.set_places" => ProjectSetPlaces(ProjectSetPlaces), Anyone, None, "Set where a project's tasks (`threads` or `tasks`) and jobs may run, in order, with a switch each.";
    "project.set_discussion_target" => ProjectSetDiscussionTarget(ProjectSetDiscussionTarget), Member, None, "Set where a project's new discussions with Hive run (`sandbox:<provider>`; `sandbox:auto` or `sandbox:<provider>,<provider>,...` for sandboxes tried in order; `vm:<node>` or `node:<node>`), unless their starter names another target or asks for the tasks' with `anywhere`; or none, for where its tasks run. A node is named only where its place reaches the project.";
    "project.set_rule" => ProjectSetRule(ProjectSetRule), Anyone, None, "Set the owner's placement rule for a project, as text.";
    "project.set_sent" => ProjectSetSent(ProjectSetSent), Anyone, None, "Set what is sent with a project's work, whole each time: `folders` (paths, or `{path, node}`), `credentials` (kept secrets' names, never values) and `connections` (ids).\n\nSet what is sent with a project's work: folders, credentials by name, connections.";
    "project.set_folder_access" => ProjectSetFolderAccess(ProjectSetFolderAccess), Member, None, "Set what a project's threads read and write on machines: `all_folders`, or `fine_grained` (its folders and paths the member allowed; elsewhere folders are only listed). `node`: that machine alone. No `mode`: cleared.";
    "project.set_gates" => ProjectSetGates(ProjectSetGates), Member, None, "Set the kinds of action that are checked in a project and who decides each.";
    "project.set_stuck_if_silent" => ProjectSetStuckIfSilent(ProjectSetStuckIfSilent), Anyone, None, "Set Stuck if silent for: how many minutes a running thread may make no progress before it is nudged, and if still quiet, called stuck. A role may set its own. Left out, the hub's own.";
    "project.set_hive_heartbeat" => ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat), Anyone, None, "Set Hive check-in: how many minutes apart the hub wakes the project's Hive to place ready items and look over running work. `skip_when_inactive` (default on) skips an inactive project; given alone, `minutes` stays.";
    "project.set_repos" => ProjectSetRepos(ProjectSetRepos), Anyone, None, "Set the repositories a project's work is in, each with the Git account that reaches it.";
    "project.set_compartment" => ProjectSetCompartment(ProjectSetCompartment), Member, None, "Put a project in a compartment, or take it out. It then uses what reaches its compartment. Refused while one of its threads runs or is bound to something the new compartment would put out of reach, naming them.";
    "project.set_memory" => ProjectSetMemory(ProjectSetMemory), Anyone, None, "Turn a project's memory off or on, by the member or the project's Hive. Off, its transcripts are not indexed for recall, a question to memory does not find its sessions, and its threads get no memory; it goes through a change ask that says how many threads would be forgotten. On, it indexes from then, or from the start with `from_start`: at once for the member, through a change ask for Hive.";
    "project.set_memory_filters" => ProjectSetMemoryFilters(ProjectSetMemoryFilters), Anyone, None, "Set a project's memory filters, soft defaults only. `default_excluded`: other projects, projectless threads, the Assistant and the member leave its sessions out of recall unless they name it (or `all`). `interests`: where its threads look when they name no project (`all`, or `only`/`except` the projects named and `projectless`). Neither stops indexing nor turns memory on or off.\n\nSet a project's memory filters, soft defaults only. `default_excluded`: other projects, threads outside any project, the Assistant and the member leave its sessions out of `recall_search` and `recall_ask` unless they name it (or `all`); its own threads always find them. `interests`: what its threads look in when they name no project (`all`, `only` or `except` the projects named and `projectless`), always itself too. Neither stops its sessions being indexed, nor keeps out a project named, and memory stays on or off as it is.";
    "project.pause" => ProjectPause(ProjectPause), Anyone, Some("the caller is not the project's Hive"), "Pause a project, with a reason and what keeps going. Running turns finish; nothing new starts.";
    "project.resume" => ProjectResume(OnProject), Anyone, Some("the caller is not the one who paused it"), "Resume a paused project. Wakes that came due while it was paused fire.";
    "project.stop" => ProjectStop(ProjectPause), Member, None, "Stop a project: its threads are interrupted and parked and its claims released, except what is kept. Ask the owner first (`ask_raise`) unless just confirmed.";
    "project.start" => ProjectStart(OnProject), Member, None, "Start a stopped project again.";
    "project.archive" => ProjectArchive(OnProject), Anyone, None, "Archive a project. Check impact first with `lifecycle_preflight`. Confirm via `ask_raise` before archiving existing records (even if told \"go\"); skip only for a throwaway you just created.";
    "project.set_target" => ProjectSetTarget(ProjectSetTarget), Member, None, "Set where a project's threads run (`sandbox:<provider>`; `sandbox:auto` or `sandbox:<provider>,<provider>,...` for sandboxes tried in order; `vm:<node>` or `node:<node>`), unless a thread names its own; or none, for where the workspace's new runs start. A node is named only where its place reaches the project.";
    "project.set_vm_network" => ProjectSetVmNetwork(ProjectSetVmNetwork), Member, None, "Set how a project's threads' Isolated VMs reach the network (`on`, `lan`, `tailnet`), unless a thread names its own; or none, for the node's default. It only narrows the node's default.";
    "project.set_check_in_ledger" => ProjectSetCheckInLedger(ProjectSetCheckInLedger), Anyone, None, "What Hive carries between check-ins: holds, commitments, `pending_asks`, efficiency marks; long text cut, stale holds skipped. The member or its Hive.";
    "project.set_check_in_policy" => ProjectSetCheckInPolicy(ProjectSetCheckInPolicy), Anyone, None, "Set a project's check-in policy: lane WIP limits (new starts only; claims already over one stay until they end or are reclaimed), nudge and reclaim timers, stale-item days (0 turns a timer off), micro check-ins, stale-work pushes, path-exempt roles. Only the fields named change. The member or its Hive.";
    "project.set_notifications" => ProjectSetNotifications(crate::notifications::ProjectSetNotifications), Member, None, "Set whether a project notifies the member (`can_notify`, *Can notify you*) and whether its agents may ping him with `notify_user` (`agent_pings_enabled`). Only the fields named change. A thread's call is asked of the member, and his alone to answer.";
    "card.set_public_links" => CardSetPublicLinks(crate::cards::CardSetPublicLinks), Member, None, "Turn a project's (or, with no `project`, the member's own Assistant's) blanket approval for public pill.link card shares on or off: on, its agents make a card a public link without asking each time. A thread's call applies at once on the member's direct word; else, or from an Isolated VM, he is asked, his alone to answer.";
    "picture.upload" => PictureUpload(PictureUpload), Anyone, None, "Upload a base64 image and get its stored ref. Pass `data` (PNG, JPEG, GIF, WebP <= 1 MiB); returns `at: sha256:...` for icons and inline pictures. A thread's file: `thread_send_attached`.";
    "attachment.upload" => AttachmentUpload(AttachmentUpload), Member, None, "Upload a file for a message to carry: any file, of any size, in base64 in `data`, with its `name` and, optionally, its declared `mime`. A file over 25 MiB goes in pieces: the same `upload_id` on each, `offset` where each begins, `done: false` on all but the last (each answered `done`). The hub keeps it, sniffs its type and answers with its id (`att_…`), name, type, size, class and a picture's width and height. `thread.send_attached` carries it by that id, in `attachments` or inline in its words as `[[pill:att:<id>:<name>]]`: a picture goes to a model that takes pictures as one, natively, and every file is staged onto the turn's machine, or, past what a turn copies (25 MiB a file, 8 files, 50 MiB together), handed to it by its path.";

    "outcome.propose" => OutcomePropose(OutcomePropose), Anyone, None, "Propose a new top-level outcome from a discussion, as its project's Hive: a title and a first statement (raises the `change` ask itself; accepted, creates and links it; declined, won't re-offer the same title there). If direction or done-criteria are open, raise a `choice` ask first; spend or destructive acts still need an `approve`/`spend` ask.";
    "outcome.create" => OutcomeCreate(OutcomeCreate), Anyone, None, "Create an outcome, or with a parent a part of one. An agent makes a new top-level one here only on the member's direct word to make it now, else proposes it (`outcome_propose`). A part is made by the project's Hive alone.";
    "outcome.rename" => OutcomeRename(OutcomeRename), Anyone, None, "Rename an outcome.";
    "outcome.rank" => OutcomeRank(OutcomeRank), Anyone, None, "Move one outcome among its siblings: `rank` is a sort key compared as text, between its new neighbours' (in `record_rows`). To set an order by ids: `outcome_reorder`.";
    "outcome.reorder" => OutcomeReorder(OutcomeReorder), Anyone, None, "Set the order of a project's sibling outcomes by their ids, first first (one alone: `outcome_rank`). It is their priority: when a role has no room, its queued threads start in that order.";
    "outcome.hand_over" => OutcomeHandOver(OutcomeHandOver), Anyone, None, "Make another open Hive discussion of its project (`to`, a thread id, never a role) an outcome's keeper, with why: sent by its keeper, the member or the project's Hive check-in. Naming the current keeper does nothing; a hidden check-in is refused: start a fresh Hive thread for a stalled or split outcome. Metadata only: events about it go to a hidden Hive check-in, never its keeper.";
    "outcome.move" => OutcomeMove(OutcomeMove), Anyone, None, "Move an outcome under another, or to the top level.";
    "outcome.park" => OutcomePark(OutcomePark), Anyone, None, "Put an outcome off until a time, or until resumed. To freeze items together behind one hold, use `hold_set`/`hold_release`.";
    "outcome.resume" => OutcomeResume(OnOutcome), Anyone, None, "Bring a parked outcome back.";
    "outcome.state" => OutcomeState(OutcomeStatement), Anyone, None, "Write the statement of where an outcome stands.";
    "outcome.close" => OutcomeClose(OnOutcome), Anyone, None, "Mark an outcome done. Refused while anything under it is still owed. Ask the owner first (`ask_raise`) unless just confirmed.";

    "item.file" => ItemFile(ItemFile), Anyone, None, "File one task (`touches` paths); fold 2-5 small related fixes into one call (never split; bulk: `item_batch`). Joins open. Never file gated, spend or destructive work before an `approve`/`spend` ask's yes.";
    "item.claim" => ItemClaim(ItemClaim), Anyone, None, "Claim an item, with a lease, for the calling thread: leave `thread` out. To start a worker on it, pass `claim_item` to `thread_create`.\n\nClaim an item, with a lease, for the calling thread: leave `thread` out. To start a worker on it, pass `claim_item` to `thread_create`. An item whose `gate` is not empty is refused until its gate ask is approved or active standing approvals cover every gate on it, which lifts them as it is claimed; its live holder claims it again all the same.";
    "item.renew" => ItemRenew(ItemClaim), Anyone, None, "Renew the lease on a claimed item, never shortening it; a thread leaves `thread` out. A lapsed lease is not renewed.";
    "item.release" => ItemRelease(ItemRelease), Anyone, None, "Give up your claim; the holder stays for another thread to claim. Not needed after `item_hold`, which clears it.";
    "item.hold" => ItemHold(ItemHold), Anyone, None, "Hand an item on, clearing any claim. Member: also `ask_raise`. Outside: `item_park`, `wake_set` or a watcher routine (no project: `wake_set`). Brief its worker: `handoff` (handoff@1, <=6 KiB) or board `handoff_post`.";
    "item.wait" => ItemWait(ItemWait), Anyone, None, "Set several waits on an item (`on`: items, times, events, room, holds; `replace` drops the others). A single one: `wait_add`.";
    "item.stuck" => ItemStuck(ItemStuck), Anyone, None, "Say an item is stuck, with the reason in words. Its holder or the project's Hive says so; the reason is shown as the cause until the item next moves.";
    "item.update" => ItemUpdate(ItemUpdate), Anyone, None, "Edit an open or parked item's title or body: write a spec into the item or amend it. The member, the project's Hive, the thread that owes it, the thread holding its active claim (or a helper), or Home.";
    "item.rank" => ItemRank(ItemRank), Anyone, None, "Move an item within its outcome.";
    "item.park" => ItemPark(ItemPark), Anyone, None, "Put an item off until a time or an event. Give `until` (epoch ms; an outside wait's recheck date), `event` or both, whichever comes first: at least one required. Name an event by id: `ask.answered:<ask>`, `job.ended:<job>`, `item.closed:<item>`; bare names are refused. `item_resume` brings it back early. Parking again replaces its earlier park and any `wake_set`. To freeze several: `hold_set`.";
    "item.resume" => ItemResume(OnItem), Anyone, None, "Bring a parked item (`item_park`) back to open now. To take off one wait: `wait_remove`.";
    "item.close" => ItemClose(ItemClose), Anyone, None, "Close an item with its `proof`, an object of its `closes_on` kind (`{kind:\"manual\",note}`).";
    "item.reopen" => ItemReopen(ItemNote), Anyone, None, "Reopen a closed or dropped item as a new round.";
    "item.drop" => ItemDrop(ItemNote), Anyone, None, "Drop an item no longer owed, with a note why; its open asks no other item needs are withdrawn; reopening restores none. Ask the owner first (`ask_raise`) to drop several, unless just confirmed.";
    "item.move" => ItemMove(ItemMove), Anyone, None, "Move an item to another outcome or another project.";
    "item.set_scope" => ItemSetScope(ItemSetScope), Anyone, None, "Set an item's lanes (for the project's lane WIP limits) and what its work touches (never started beside work that meets it). The member, the project's Hive, or the thread holding its claim.";
    "item.batch" => ItemBatch(ItemBatch), Anyone, None, "One action on up to 32 items already filed, in one call, each on its own: `dispatch`, `reclaim`, `close_stale` or `hold` (one shared hold: `hold_set`; new items: `item_file`). The member or the project's Hive.\n\n`dispatch` starts a worker on each ready item (lane limits, role room and overlaps checked), `reclaim` takes back idle claims, `close_stale` closes items untouched past the stale age, `hold` keeps items from the hub (with `reason` and `recheck_condition`, held in the check-in ledger). A `dispatch` with `target` runs its workers there (`places_targets`), ahead of each item's own target and its role's, never changing the role. Each item answers `ok`, or a `code` and why.";
    "item.decide_overlap" => ItemDecideOverlap(ItemDecideOverlap), Anyone, None, "Decide an overlap of two items about one thing, which holds both from dispatch (`overlap_undecided`) until decided: `parallel` (side by side; explicit waits kept; across projects, `item`'s side only), `queue` (`item` waits on `other`) or `yield` (`item` dropped for `other`, `note` its drop note). `thing` narrows it to one shared thing. The member or the item's project's Hive.";

    "playbook.create" => PlaybookCreate(PlaybookCreate), Anyone, None, "Create a legacy playbook row: how this project handles one kind of work, as guidance and its usual steps (each with its role, proof, gate, whether it loops, and what it waits on). The member's, and older records': no thread is offered it, as a project's playbooks are wiki pages in `playbooks/` now.";
    "playbook.update" => PlaybookUpdate(PlaybookUpdate), Anyone, None, "Change a legacy playbook row's name, guidance or steps (the member's; playbooks are wiki pages in `playbooks/` now). Outcomes started from it keep the items they have.";
    "playbook.remove" => PlaybookRemove(OnPlaybook), Member, None, "Remove a playbook. Outcomes started from it keep their items and the record of where they started.";
    "playbook.copy" => PlaybookCopy(PlaybookCopy), Member, None, "Copy a playbook into another project of the workspace: a copy, not a link. A playbook is a project's, made, changed and used there.";
    "playbook.file" => PlaybookFile(PlaybookFile), Anyone, None, "Start an outcome from a playbook, as a Hive thread of its project or the member: its steps are filed as items under the outcome, each waiting on the steps it names (the one before, when it names none). The outcome records the playbook; each change to its plan after is a line in its history.";
    "hold.set" => HoldSet(HoldSet), Anyone, None, "Freeze or park a selection of items behind one hold, released by an item, a time or a member's go. A `go` hold can only be released by a member directly; use `time` or `item` when a thread may release it early.";
    "hold.release" => HoldRelease(OnHold), Anyone, Some("the hold is released by a member's go"), "Release a hold and every item waiting on it. Only `time` or `item` holds can be released by a thread; `go` holds require the member.";
    "wait.add" => WaitAdd(WaitAdd), Anyone, None, "Add one wait on an item or routine (paired with `wait_remove`): an item, place, connection, account, or event (`ask.answered:<ask>`, `job.ended:<job>`, `item.closed:<item>`). Several at once: `item_wait`. Place/connection/account waits stay open while down.";
    "wait.remove" => WaitRemove(WaitRemove), Anyone, None, "Take a wait off an item or a routine.";

    "thing.upsert" => ThingUpsert(ThingUpsert), Anyone, None, "Record a thing work is about, or update it. Its key is normalized so two reports of one thing match.";
    "thing.link" => ThingLink(ThingLink), Anyone, None, "Say an item is about a thing.";
    "thing.unlink" => ThingUnlink(ThingUnlink), Anyone, None, "Say an item is no longer about a thing.";
    "thing.report" => ThingReport(ThingReport), Anyone, None, "Report a thing's state, its version, an event, or the result of a check on it.";

    // `ask.raise`: its refusal hint is a second paragraph on purpose, so the
    // tool, which says its first paragraph alone, spends its 4 KB on the
    // parts and restraint (AB-3A); the refusal itself says what is missing.
    "ask.raise" => AskRaise(AskRaise), Anyone, None, "Ask in parts, one per question: `choice` for forks, `approve`/`spend` before gated acts. Not if settled, delegated or asked. Bundle setting/rule/project/role: `settings_propose`; goal: `outcome_propose`.\n\nOne lacking something is refused with what is missing and an example.";
    "ask.answer" => AskAnswer(AskAnswer), Anyone, None, "Answer one part of an ask: the member (or owner's assistant), or the project's Hive if raised to it (never `audience: member`, a draft, spend or standing approval).\n\nOf settings a thread asked to change, Hive answers only a sandbox `job_start` raised to it: its yes starts the job.";
    "ask.answer_many" => AskAnswerMany(AskAnswerMany), Anyone, None, "Answer several parts of asks at once.";
    "ask.take_back" => AskTakeBack(AskTakeBack), Anyone, None, "Take an answer back. Refused once it has been used. The member, or the owner's own assistant thread.";
    "ask.update" => AskUpdate(AskUpdate), Anyone, None, "Change your open ask while it waits, saying why in `reason`: title, brief, blocks, or unanswered parts added, replaced or removed. Answered parts stay as they are; an ask for a gate is never changed.";
    "ask.combine" => AskCombine(AskCombine), Anyone, None, "Write the one message a merged To send ask is sent as: Hive folds the drafts, or the member edits it. Empty: each draft's own text again.";
    "ask.edit" => AskEdit(AskEdit), Anyone, None, "Rewrite a draft before it is answered, as one message or several in order: the yes sends exactly that. A folded message of a merged ask is cleared. The member, or the owner's own assistant thread. A proposal's fields (`patch` of kind `change`) are the member's alone to edit.";
    "ask.split" => AskSplit(AskSplit), Anyone, None, "Take a merged draft back out of a To send ask into its own ask; with no part named, every draft that can be. The first draft always stays, and so does one whose thread was removed: naming it is refused. The member, or the owner's own assistant thread.";
    "ask.escalate" => AskEscalate(AskEscalate), Anyone, None, "Pass an open ask raised to Hive on to the Inbox: a Hive thread of its project may; the member answers it then, not Hive. `to` names the member; `note` says why.";
    "ask.withdraw" => AskWithdraw(AskWithdraw), Anyone, None, "Withdraw an open ask: its asker, a thread above it, its project's Hive, the owner's assistant, or a member. Not an answer: what waits is released and told. A member's or that assistant's `note` (words, files, references) wakes each asker; none, no wake. Any other thread withdrawing a blocking ask tells its asker.";
    "notice.post" => NoticePost(NoticePost), Anyone, None, "Tell a person something that needs no answer. Post one for a finished request, artifact or major milestone; its `deliverables` (documents, files, UI images) arrive with it, web pages go in `links`. A repeated key is dropped. Check active notices first (`record_rows` `notices`): name each replaced one in `supersedes`.";
    "notice.dismiss" => NoticeDismiss(NoticeDismiss), Anyone, None, "Dismiss a notice: marked past, it leaves the active notices. The member, or the owner's own assistant thread; a security notice, the member alone.";
    "notice.withdraw" => NoticeWithdraw(NoticeWithdraw), Anyone, None, "Withdraw an active notice gone stale, as feedback or newer work makes it: the thread that posted it, a thread that started that thread, the Hive of that thread's project, the owner's assistant thread, or a member may; never one the member or the hub posted, unless you are the owner's assistant (a security notice: the member alone). `note` says why.";

    "rule.add" => RuleAdd(RuleAdd), Anyone, Some("the rule is a standing approval"), "Add a lasting project or workspace rule; for messaging channel reply or tone rules use `channel_rule_set` and `channel_style_set`. A way of working (`kind: way`) is told to threads. Learned rules take no `origin`; quoting the member, `origin` names their message/ask with exact words. Answers open asks.";
    "rule.edit" => RuleEdit(RuleEdit), Anyone, Some("the rule is a standing approval"), "Change a rule. Only what is given changes. A thread changes a way of working a thread wrote down on its own; one the member said needs his words in `origin`.";
    "rule.remove" => RuleRemove(OnRule), Member, None, "Remove a rule, in one step. An agent that wants one gone raises a change ask.";
    "rule.mark" => RuleMark(RuleMark), Member, None, "Mark a use of a rule as wrong.";
    "rule.used" => RuleUsed(RuleUsed), Hub, None, "Log a use of a rule: the judge let a thread's action go ahead on it. A standing approval's limits are enforced here.";

    "role.create" => RoleCreate(RoleCreate), Anyone, Some("it sets the role's model, harness, effort or fallbacks, where its threads run, how many of its threads run at once, what the role may do, or how much its harness asks first"), "Create a role in a project. Pass `scope` (`{kind: \"project\", project}`), `name` and `text` (when to use it); threads omit member-only `model`/`harness`/`effort`/`reads_only`/`picks_up`.\n\nCreate a role in a project. Pass `scope: {kind: \"project\", project}`, `name`, and `text` (when to use it, written for the other agents who hand work to it). Roles are a project's; the workspace keeps only the five that do the system's own work. Setting `model`, `harness`, `effort`, `reads_only`, `picks_up` or concurrency is member-only (threads omit those fields).";
    "role.update" => RoleUpdate(RoleUpdate), Anyone, Some("it sets or empties the role's model, harness, effort or fallbacks, where its threads run, how many of its threads run at once, what the role may do, or how much its harness asks first"), "Change a role's given fields. A thread's change to a member-only field asks the member just what changes; their yes applies it.";
    "role.remove" => RoleRemove(OnRole), Anyone, None, "Remove a role. Confirm via `ask_raise` before removing existing records (even if told \"go\"); skip only for a throwaway you just created.";

    "model.add" => ModelAdd(ModelAdd), Anyone, None, "Add a model: `name`, the `names` each harness or provider calls it by, its `efforts`, and the `accounts` that serve it, by name (`accounts_list`).";
    "model.update" => ModelUpdate(ModelUpdate), Anyone, None, "Change a model's names, efforts, or accounts. Only given fields change; update harness or provider aliases via `names` while `model` stays the lookup key for updates and `model_remove`.";
    "model.remove" => ModelRemove(OnModel), Anyone, None, "Remove a model.";

    "account.add" => AccountAdd(AccountAdd), Member, None, "Add a sign-in or a key with a model provider. A provider has one sign-in: a second is refused, and the one there is signed in again (`account.sign_in`) to change it.";
    "account.sign_in" => AccountSignIn(AccountSignIn), Member, None, "Start a sign-in for an account.";
    "account.finish_sign_in" => AccountFinishSignIn(AccountFinishSignIn), Anyone, Some("the caller is not the hub, sending what the helper named in the sign-in caught"), "Finish a sign-in with what the person pasted, or what a helper caught. With neither, the return one of the member's machines caught is used, where one was. Sent by the member, or by the hub for the helper named in the sign-in. What is handed in goes to the provider and is kept in no row.";
    "account.turn_off" => AccountTurnOff(OnAccount), Member, None, "Switch an account off. Its threads move to another account that serves the same model.";
    "account.turn_on" => AccountTurnOn(OnAccount), Member, None, "Switch an account back on.";
    "account.spend_reset" => AccountSpendReset(AccountSpendReset), Member, None, "Spend one saved reset. A repeat of the same command spends nothing more.";
    "account.spend_when_best" => AccountSpendWhenBest(AccountSpendWhenBest), Member, None, "Let the hub spend a saved reset at the time it advises (`hub_reset_plan`): only when its account was read in the last 10 minutes and the provider says it can be spent.";
    "account.warm_up" => AccountWarmUp(AccountWarmUp), Member, None, "Switch warm-up on or off: a small request just after a window ends, so the next starts early.";
    "account.remove" => AccountRemove(OnAccount), Member, None, "Remove an account.";
    "account.update" => AccountUpdate(AccountUpdate), Member, None, "Change an account's plan, address, format, credential or billing. To add, map, edit or toggle a single model on an account, use `account_set_model`.";
    "account.cancel_sign_in" => AccountCancelSignIn(OnAccount), Member, None, "Call off a sign-in under way: what the hub kept for it (its PKCE verifier, its device code) is let go, and polling for it stops. A sign-in already with the provider is not called off.";
    "account.discover_models" => AccountDiscoverModels(OnAccount), Member, None, "Ask an account's subscription (Claude, ChatGPT, Antigravity, the Gemini CLI) or API provider for its models now. A subscription's are indexed and on; a provider's are offered, off. The hub also asks on sign-in, every 6 hours, and when a harness is added or upgraded.";
    "account.set_model" => AccountSetModel(AccountSetModel), Member, None, "Turn one of an account's models on or off, set what it can do (tools, reasoning, vision, context window, small and fast), or add one by hand (never to an AI lab's sign-in).";
    "account.remove_model" => AccountRemoveModel(AccountRemoveModel), Member, None, "Remove a model added to an account by hand. One its subscription lists is turned off instead.";
    "api_provider.add" => ApiProviderAdd(ApiProviderAdd), Member, None, "Add an API provider: a preset (Anthropic API, OpenAI API, OpenRouter, OpenCode Zen) or a custom base URL and wire (`anthropic`, `openai_compatible` or `gemini`), model ids and harnesses. Key kept by hub (`secret_ref`, or member pastes). Call directly; hub raises the approval ask.";
    "api_provider.update" => ApiProviderUpdate(ApiProviderUpdate), Member, None, "Change an API provider: its label, a custom one's base URL or wire, its models (the whole list), its harnesses, or its key (pasted in Settings, or a kept secret named by `secret_ref`; the old one is let go).";
    "api_provider.set_model" => ApiProviderSetModel(ApiProviderSetModel), Member, None, "Add a model an API provider serves, or give one it serves a new id there.";
    "api_provider.remove_model" => ApiProviderRemoveModel(ApiProviderRemoveModel), Member, None, "Stop an API provider serving a model.";
    "api_provider.test" => ApiProviderTest(OnApiProvider), Member, None, "Try an API provider's key at its base URL now, and keep how it fared on the provider.";
    "api_provider.remove" => ApiProviderRemove(OnApiProvider), Member, None, "Remove an API provider: the key the hub kept for it is let go, and routing no longer names it.";
    "pill_router.connect" => PillRouterConnect(PillRouterConnect), Member, None, "Connect the workspace's pill-router at its address. Its key is pasted in Settings, or named by a kept secret (`secret_ref`), and kept by the hub, never in the record. Harnesses run on it once put on it with `harness.set_auth` (`pill_router`).";
    "pill_router.update" => PillRouterUpdate(PillRouterUpdate), Member, None, "Change pill-router: its address, on or off, or its key (pasted in Settings, named by `secret_ref`, or let go with `clear_key`). Switched off, turns on it are refused, never run on anything else.";
    "pill_router.sync" => PillRouterSync(PillRouterSync), Member, None, "Ask the hub to look at pill-router again and sync the models it routes (it also looks every five minutes while connected and on).";
    "pill_router.set_model" => PillRouterSetModel(PillRouterSetModel), Member, None, "Turn a model pill-router routes on or off, among those the hub synced: off, no harness runs it on pill-router.";
    "pill_router.disconnect" => PillRouterDisconnect(PillRouterDisconnect), Member, None, "Disconnect pill-router: its key is let go, and each harness on it is left on API with no provider chosen, its turns refused until another is chosen.";
    "harness.add" => HarnessAdd(HarnessAdd), Member, None, "Add a harness the workspace runs. After adding, change settings like `models.default` with `harness_set`, picture or icon with `harness_set_icon`, and auth with `harness_set_auth`. One shipped as a default stays available until added.";
    "harness.set" => HarnessSet(HarnessSet), Member, None, "Change a harness's settings after it is added (`models.default` and the rest), merged into what it has; a key given an empty value is removed. Every node is sent them again.";
    "harness.set_icon" => HarnessSetIcon(HarnessSetIcon), Member, None, "Set or clear a harness's picture.";
    "harness.set_version" => HarnessSetVersion(HarnessSetVersion), Member, None, "Set the version of a harness every node should have.";
    "harness.remove" => HarnessRemove(OnHarness), Member, None, "Remove a harness.";
    "harness.set_auth" => HarnessSetAuth(HarnessSetAuth), Member, None, "Choose how a harness signs in: its own account (Claude, ChatGPT, Antigravity, Muse, OpenCode; signed in once at the hub, which hands each turn a grant), one API provider whose key the hub holds (the harness reaches the hub with the thread's token, never the key), or `pill_router`, the workspace's pill-router once connected. One auth per harness: no pool, no routing between accounts.\n\nChoose how a harness is signed in: its own account (Claude, ChatGPT, Antigravity; signed in once at the hub, which renews it and hands the turn's node or cloud sandbox a grant before each turn: Claude and ChatGPT get the access token alone, never the refresh token; Antigravity gets its own token file, refresh token included, as its server renews mid-turn) or one API provider the hub holds the key of (the harness is pointed at the hub with the thread's token, never the key), or `pill_router`, the workspace's pill-router once connected (no provider). One auth per harness: there is no pool and nothing routes between accounts. A harness whose API provider is removed stays on API with none chosen, its turns refused, until another provider or its account is chosen. Muse is an account harness too: signed in once at the hub, each turn gets a key the hub mints, or the sign-in its node keeps until the hub holds one. OpenCode is an account harness too: signed in once at the hub with its console's device code (and the org it acts for), each turn gets the access token alone, never the refresh token, or the sign-in its node keeps until the hub holds one; it may also take an Anthropic or OpenAI-compatible API provider or pill-router. Only Pi runs on API providers alone and never takes `account`. A harness a member added (not Pi) takes `account` too: back on the sign-in its node keeps. Muse may also take an OpenAI-compatible API provider or pill-router (it sends OpenAI's Responses API through the gateway).";
    "harness.set_sources" => HarnessSetSources(HarnessSetSources), Member, None, "Put OpenCode or Pi on several sources at once (its `account`, `pill_router`, `providers`), each with its own models. A thread picks one by `source`; else the first serving its model. AI lab harnesses take one source (`harness.set_auth`).";
    "harness.set_model" => HarnessSetModel(HarnessSetModel), Member, None, "Turn one model on or off for one harness alone, on one source (`account`, `pill_router` or `api:<provider>`; left out, the one it runs on now), or `enabled: null` to follow the source's switch again. Harnesses sharing a provider each keep their own subset; the provider's own switch, credentials and catalog stay shared and untouched.";
    "harness.set_models" => HarnessSetModels(HarnessSetModels), Member, None, "Turn several models on or off for one harness alone, on one source (as `harness.set_model`), all or none: 1 to 500 at once, each checked before any is set.";
    "harness.sign_in" => HarnessSignIn(HarnessSignInChange), Member, None, "Start, call off or sign out a harness's own sign-in (Muse) on one machine. A thread sends it through `harness_sign_in`, which reads how it stands too.";
    "harness.update" => HarnessUpdate(HarnessUpdateChange), Member, None, "Update a harness's CLI on one machine to its newest release, or call its update off: the workspace's owner alone. A thread sends it through `harness_updates`, which reads how it stands and checks for a release too.";

    "thread.create" => ThreadCreate(ThreadCreate), Anyone, None, "Create a thread, in a project or outside any. A thread starts another only in its own role or one that may do no more (none named: its own); a project's Hive, in any project role. It may name the new thread's `model`, `harness` and `effort`; else the role's or the workspace default runs. `handoff` (handoff@1, <=6 KiB) or `handoff_post` (a board seq): told as data.\n\nCreate a thread, in a project or outside any. A thread in a project that leaves out `project` starts it in its own project; a project's role is for that project's threads only. The member picks no role: a thread he starts outside a project has none, and one he starts in a project is a discussion with Hive; naming a role, he is refused. A thread starts another only in its own role or in one that may do no more; a project's Hive starts its project's threads in any role. With no role named, a thread a thread starts is in its starter's role. A thread may choose the `model`, `harness` and `effort` of a thread it starts, checked as a member's choice is. In a harness that runs nothing without a model, one naming none gets its role's or the workspace default where that harness runs it, or is refused naming the models it runs.";
    "thread.send" => ThreadSend(ThreadText), Anyone, None, "Queue a message for a thread's next turn (`thread_steer` enters a running one). `mentions` may tag roles (of that project or the workspace), models (name, harness, effort) or projects (`{kind: project, project}`), which the turn's agent honors when it coordinates or delegates. A file `attachment_upload` kept, named in the words as `[[pill:att:<id>:<name>]]`, goes with it.\n\nSend a message to a thread. It waits in the thread's pending list until the thread's next turn takes it, never put into one that runs (`thread.steer` does that): consecutive messages other threads sent, alike in where they run and whose word they carry, are taken together by one turn, oldest first, each under its sender and when it was sent. The answer says how the thread stands and how many wait. It may tag roles (in a project's thread: a role of that project or of the workspace), models (by name, with a harness and an effort) or projects it can see in `mentions`: the turn's agent is told to honor them when it coordinates or delegates the work. A file `attachment.upload` kept, named in the words as `[[pill:att:<id>:<name>]]`, goes with the message as `thread.send_attached` carries it. A member writing in an archived (settled) thread brings it back, as `thread.unarchive` does, and the message is queued in the same command (`thread.unarchived`, then an untitled thread's `thread.renamed`, then `thread.message_queued`); a thread of an archived project stays settled and the message is refused. Anyone else is refused while the thread is archived.";
    "thread.send_attached" => ThreadSendAttached(crate::attach::SendAttached), Anyone, None, "Send a thread a message with extras: comments, record `refs` (`[{kind,id}]`, never files), view events, node `files` (`[{path}]`, no upload needed), and kept `attachments` (`att_...` via `attachment_upload`, not `picture_upload`'s `sha256:...`). Inline chips: `[[pill:ref:<kind>:<id>]]`, `[[pill:att:<id>:<name>]]`, `[[pill:file:<node>:<path>]]`. `steer`: into running turn.\n\nSend a thread one message with what it carries besides words: comments pinned to what an agent brought (lines of a diff, a region of a picture, a PDF page, a moment of a video, an element of a page, a failing check or review comment), references (a thread, discussion, project, outcome, item, ask, notice, page, routine, wiki page or board message), events an interactive view sent, files the hub keeps (`attachments`, ids `attachment.upload` gave) and files on nodes (`files`). The words may carry chips where they stand: `[[pill:ref:<kind>:<id>]]`, `[[pill:att:<id>:<name>]]`, `[[pill:file:<node or empty>:<path>]]`. Each reference is resolved to what the receiving thread may see, never across a sealed compartment. The thread reads the words with each chip as a link where it stood, a plain list of the rest, and the whole structure in a `pill-attached` block. With `steer`, into the running turn. Without `steer`, a member writing in an archived (settled) thread brings it back as `thread.send` does (`thread.unarchived`, then any auto-title's `thread.renamed`, then `thread.message_queued`, in one command); anyone else is refused while it is archived.";
    "thread.steer" => ThreadSteer(ThreadText), Anyone, None, "Send a message into the turn that is running, without stopping what it does. Refused when no turn runs: send it instead. Its `mentions`, and a kept file named in its words, are those of `thread.send`.";
    "thread.interrupt" => ThreadInterrupt(OnThread), Anyone, None, "Stop a thread's turn and everything it started; the thread stays warm. A turn only wanted or waiting for room is dropped at once.";
    "thread.respond" => ThreadRespond(ThreadRespond), Member, None, "Answer a request the thread's agent made: `request` is the ask's id; `response` is one answer when one part is open (an answer, or words), or the answers by part.";
    "thread.ask_peer" => ThreadAskPeer(ThreadAskPeer), Anyone, None, "Ask another thread of the workspace a question directly. It reaches that thread at its next step, as a steer does (waking it if asleep). With `blocking`, your turn waits up to `wait` for the answer (none: until answered; a later one still arrives); without, it comes at your next step. Ask your own project's Hive with an ask; another project's Hive asks it here (never across a sealed compartment).\n\nAsk another thread of any project of the workspace a question directly, from the thread asking. It reaches that thread at its next step, as a steer does (an asleep thread is woken), and the answer comes back to the asker: with `blocking`, the asking turn waits for it up to `wait` (any length; left out, until it is answered, comes back or the turn ends), then goes on told there is no answer yet (a later answer still arrives); one call is held at most twenty minutes and then answers `waiting` while the turn still waits: the same question asked again (same thread, same words) waits on it again, never asked twice, or with `blocking: false` stops waiting; without, it reaches the asker at its next step. A question to a thread that ends, is removed or cannot answer comes back with why. Hive is not told. A project's own threads ask its Hive with an ask, never this way; another project's Hive (or the owner's thread outside projects) asks a project's Hive directly here, never one across a sealed compartment, nor its hidden check-in.";
    "thread.answer_peer" => ThreadAnswerPeer(ThreadAnswerPeer), Anyone, None, "Answer a question another thread asked this one, in a line or two. It goes back into the asking turn, or to the asking thread as a message when that turn has ended.";
    "thread.rename" => ThreadRename(ThreadRename), Anyone, None, "Rename a thread.";
    "thread.link" => ThreadLink(ThreadLink), Anyone, None, "Link a thread to an outcome, or with `on: false` remove the link.\n\nLink a thread to an outcome, or remove the link.";
    "thread.move" => ThreadMove(ThreadMove), Anyone, Some("it moves a contact's conversation or the owner's own, or a thread into or out of sealed work"), "Move a thread to a project, or outside any. One with no role coming in is a discussion with its Hive; one with Hive leaving has no role. A thread moves one it manages; a project's thread none out to Home nor in with another's Hive, its worker none out of it; none leaves isolation.";
    "thread.handoff" => ThreadHandoff(ThreadHandoff), Anyone, None, "Continue this same thread on another model, harness, effort or place from its next turn (`thread_create` is for new work); refused while a turn runs or waits. The member, the thread, a thread that started it or its project's Hive may hand it off, to a place its role may use; a contact's model is the member's. Name the harness with a model 2+ harnesses run; a thread that has run keeps its harness.\n\nContinue a thread on another model, harness, effort or place from its next turn; refused while a turn runs or waits. The member, the thread, a thread that started it or its project's Hive may hand it off, to a place its role may use; a contact's conversation's model is the member's. Name the harness with a model 2+ harnesses run; a thread that has run keeps its harness.";
    "thread.compact" => ThreadCompact(ThreadCompact), Anyone, None, "Compact a thread's context before its next turn, in the same session (`thread_rotate`: a fresh one); refused while a turn runs or waits. `handoff` says what it must keep. The member, the thread itself or a thread that started it (when its role compacts `auto`), or its project's Hive.\n\nCompact a thread's context before its next turn; refused while a turn runs or waits. `handoff` says what it must keep. The member, the thread itself or a thread that started it (when its role compacts `auto`), or its project's Hive.";
    "thread.rotate" => ThreadRotate(ThreadRotate), Anyone, None, "Rotate a thread's harness session in place: same thread, fresh session from its next turn, opened with a brief (your `handoff`, the last messages, where full history is). `include_recent: false` clears context instead: no message replayed, only your `handoff`. Waits for a running turn; nothing is stopped. The thread itself, the member, the hub, a thread that started it, or its project's Hive.";
    "thread.restore" => ThreadRestore(ThreadRestore), Anyone, None, "Undo what a thread's turns changed, back to a point a `changes` entry in its transcript offers (an archived thread: `thread_unarchive`); refused while a turn runs or waits. The member, the thread itself, a thread that started it or its project's Hive.";
    "thread.pin_place" => ThreadPinPlace(ThreadPinPlace), Anyone, None, "Pin a thread to a place it moves to, or unpin.";
    "thread.allow_paths" => ThreadAllowPaths(ThreadAllowPaths), Member, None, "Add folders to a task's own: `paths` (absolute, or under the home folder; never `..`) it works in and hands on, saying `why` in a line. Reading files on a node (`files_list_on_node`, `files_read_from_node`) needs this only where folder access there is fine-grained, or on a node too old to read past a task's folders. A thread's call is always asked of the member.";
    "thread.pin" => ThreadPin(ThreadPin), Anyone, None, "Pin a thread, or unpin it.";
    "thread.set_auto_settle" => ThreadSetAutoSettle(ThreadSetAutoSettle), Anyone, None, "Keep a thread from being auto settled, or let it settle by itself again. `auto_settle: false` is the member's Don't auto settle; `true` lets it settle when quiet, from a fresh window. Settling it by hand still works.";
    "thread.set_prompt_cache_ttl" => ThreadSetPromptCacheTtl(ThreadSetPromptCacheTtl), Anyone, None, "Set a thread's own Claude prompt cache lifetime, over its role's: `5m` or `1h` (cache writes cost more for `1h`, so only the member sets it; reads after a long pause stay warm). Null goes back to its role's, else the CLI's own choice. Other harnesses ignore it.";
    "thread.reorder" => ThreadReorder(ThreadReorder), Member, None, "Put discussions of one project, or with no project the Home threads, in a new order, first first: the member's own order. Ones left out keep their places among them; ones not placed (new, or written in by the member since) show above, the last made or written in first.";
    "thread.snooze" => ThreadSnooze(ThreadSnooze), Anyone, None, "Snooze a thread until a time, or end the snooze.";
    "thread.wait_helpers" => ThreadWaitHelpers(ThreadWaitHelpers), Anyone, None, "Wait on your helpers or threads you started (left out: you), never your own commands: `mode` `each` (default), `all` or `any`; `helpers` names them, one already done is reported at once; `wake_on_blocked` wakes on an ask holding one up, stuck item or failure; `timeout_ms` wakes with their status; `indefinite` parks until `clear`. Reports list verified files, items, deliverables and Git state.";
    "thread.fork" => ThreadFork(ThreadFork), Member, None, "Fork a thread into a new one of its own (same project, role, model and place) that begins with a copy of its conversation: whole, or up to a transcript piece (`upto`, inclusive) of the version shown (`version`). A settled thread may be forked; the fork starts active. Nothing the source holds or waits on comes with it. A contact's conversation is never forked.";
    "thread.rewind" => ThreadRewind(ThreadRewind), Anyone, None, "Rewind a thread to a member's message: the conversation from it on is set aside as an earlier version and it goes on from just before, its harness started afresh; with `restore_files`, files its turns touched since are put back from its git checkpoints, refused where changed outside the thread unless `confirm_conflicts`. The member, the thread itself, one that started it or its project's Hive.\n\nRewind a thread to a member's message: the conversation from it on is set aside as an earlier version and the thread goes on from just before it, its harness started afresh; with `restore_files`, the files its turns touched since are put back from its git checkpoints, refused where changed outside the thread unless `confirm_conflicts`. The member, the thread itself, a thread that started it or its project's Hive.";
    "thread.edit" => ThreadEdit(ThreadEdit), Member, None, "Edit a message the member sent and run the thread again from it, as a new version in the same thread: the turn running is stopped (its transcript stays under the old version), the old version's open asks are withdrawn, and its tasks and outcomes are left for Hive to keep or close.";
    "thread.queued_edit" => ThreadQueuedEdit(QueuedEdit), Anyone, None, "Edit a message that is queued to be sent.";
    "thread.queued_move" => ThreadQueuedMove(QueuedMove), Anyone, None, "Move a queued message to another place in line.";
    "thread.queued_cancel" => ThreadQueuedCancel(QueuedOne), Anyone, None, "Cancel a message that is queued to be sent.";
    "thread.queued_clear" => ThreadQueuedClear(QueuedClear), Anyone, None, "Cancel several queued messages at once: those `messages` names, those queued by `before_at`, or both together (one is needed). Never the one a running turn is taking. A thread clears its own queue or one it manages; elsewhere, only messages it sent. Read them first with `thread_queued_list`.";
    "thread.archive" => ThreadArchive(OnThread), Anyone, None, "Archive a thread: kept, back with `thread_unarchive` (`thread_remove` is for good). Its claims, board schedules, watches and open asks end; unarchiving does not bring those back.";
    "thread.unarchive" => ThreadUnarchive(OnThread), Member, None, "Bring an archived thread back, asleep: it takes messages again. Refused while its project is archived.";
    "thread.remove" => ThreadRemove(ThreadRemove), Member, None, "Remove a thread for good, with what it holds (messages, asks, wakes, claims, helpers); running turns stop, log stays. To keep it: `thread_archive`. Ask the owner first (`ask_raise`) unless just confirmed.";
    "thread.seen" => ThreadSeen(ThreadSeen), Member, None, "Record the revision a member has seen a thread at.";
    "thread.integration_choose" => ThreadIntegrationChoose(IntegrationChoose), Member, None, "Say which integration of a kind a thread uses, among the equally matched ones of that kind that cover it: no ask need come first, and a later choice changes an earlier one.";
    "thread.register" => ThreadRegister(ThreadRegister), Anyone, None, "Register what this thread is doing (it is registered from its first message; call this to name its paths or when its focus shifts). A field left out is kept. Its title becomes the thread's unless the member named it. Others find it with `threads_index`.\n\nA thread is registered from its first message; call this to name the paths it touches or when its focus shifts: a title (one line, at most 80 characters; needed only the first time), a description (one line, at most 180; needed only the first time; longer is cut at a word boundary and the answer's `note` says so) and paths (at most 12; left out or `null`, the paths registered stay as they are; `[]` clears them; a list replaces them). `reason: finish` says its work is done: that stays the registration's latest reason until it is registered again under another reason with changed fields or (but for `hourly_refresh`) its `focus_paths` given, even the same; where giving the paths it keeps would have reopened it, the answer's `note` says so. The record works its lineage out itself. The first call over an automatic registration is a new revision, the caller's; after that the same fields only confirm it. Its title becomes the thread's unless the member named it. Others find it with `threads_index`, and Memory by any title or description it ever had.";
    "thread.set_target" => ThreadSetTarget(ThreadSetTarget), Anyone, None, "Set where a thread runs from its next turn: `node:<node>`, `vm:<node>`, `sandbox:<provider>`, `sandbox:auto` or `sandbox:<p1>,<p2>`; none for its role's, project's or workspace's. A thread moves itself and threads under it to any machine or sandbox that reaches it (`places_targets`), conversation carried; one in an Isolated VM stays in one. `continue_with` goes on there once this turn ends.";
    "thread.set_vm_network" => ThreadSetVmNetwork(ThreadSetVmNetwork), Anyone, None, "Set how a thread's Isolated VM reaches the network from its next turn (`on`, `lan`, `tailnet`), or none for its project's, else the node's default. It only narrows the node's default. A thread sets it only for itself and the threads under it, and only narrower: widening it is the member's.";
    "thread.cua_stop" => ThreadCuaStop(ThreadCuaStop), Member, None, "Stop a thread's computer use now: its call in flight is refused, its desktop hold or queue place let go.";
    "threads.settle_idle" => ThreadsSettleIdle(ThreadsSettleIdle), Member, None, "Settle every idle thread in Home (`project` left out) or one project's discussions now, as auto-settle would, leaving out the `exclude`d threads and any with something open or waiting (asks, background work, jobs, helpers, peers, claims, replies, watches, wakes, routines). Gives the threads settled.";
    "discussion.create" => DiscussionCreate(DiscussionCreate), Anyone, None, "Start a discussion with a project's Hive, from a thread of any project (or by the member); sealed work opens one only in its own compartment. It links back to the thread it came from, says who started it and where, and opens with `first_message`, queued for that Hive, tagging the roles or projects in `mentions`.";

    "wake.set" => WakeSet(WakeSet), Anyone, None, "Wake an item or a thread at `due_at` or on `event`, whichever comes first; at least one is required. `job.ended:<job>`, `ask.answered:<ask>`, `item.closed:<item>` fire at once if already so; never poll by time.";
    "wake.cancel" => WakeCancel(OnWake), Anyone, None, "Cancel a wake.";

    "routine.propose" => RoutinePropose(RoutineCreate), Anyone, None, "Propose a routine: Hive for a project, Home for workspace (`change` ask; accepted, made on; declined, not re-offered). `when`: `{kind:\"at\",at:{times:[540],days:[\"mon\"]}}` (540=09:00) or `{kind:\"every\",interval}` (ms). `does`: `{kind:\"turn\",text}`, optional `to` (`{kind:\"same_thread\"}`) and, outside a project only, `role` (`rol_...`). Polling: `gate`. Report updates where the member reads them.";
    "routine.create" => RoutineCreate(RoutineCreate), Member, None, "Make a routine, on. `when`: `{kind:\"at\",at:{times:[540],days:[\"mon\"]}}` (540=09:00). `does`: `{kind:\"turn\",text}`, optional `to` (`{kind:\"same_thread\"}`) and, outside a project only, `role` (`rol_...`). Agents: `routine_propose`.";
    "routine.update" => RoutineUpdate(RoutineUpdate), Member, None, "Change a routine.";
    "routine.turn_on" => RoutineTurnOn(OnRoutine), Member, None, "Turn a routine on.";
    "routine.turn_off" => RoutineTurnOff(OnRoutine), Member, None, "Turn a routine off.";
    "routine.test" => RoutineTest(OnRoutine), Anyone, None, "Put a routine in test: it runs, records what it would have done, and changes nothing. The member or its project's Hive.";
    "routine.run_now" => RoutineRunNow(OnRoutine), Anyone, None, "Run a routine now, once. The member or its project's Hive; never a routine.";
    "routine.reset_position" => RoutineResetPosition(OnRoutine), Member, None, "Forget where a routine stopped reading.";
    "routine.remove" => RoutineRemove(OnRoutine), Member, None, "Remove a routine. Its runs stay in the log.";
    "settings.propose" => SettingsPropose(SettingsPropose), Anyone, None, "Propose several settings to the member as one ask, a part each with why: roles made or changed, rules, a project's name, icon, gates, places, repositories, shared work, targets, memory, check-ins, quiet timeout, and new routines or outcomes. 1 to 32 changes, in one or more projects, the workspace, or both. Together (default), the yeses are made at once or not at all.";

    "connection.make" => ConnectionMake(ConnectionMake), Anyone, None, "Make an integration: requires `name`, `kind`, `runs_on`, `summary`, and one backend (`reader` `#!` script, `cli`, or `mcp`), plus `use_when`. Audit open source before building one. It runs in test first.";
    "connection.update" => ConnectionUpdate(ConnectionUpdate), Anyone, None, "A new version of an integration: its reader, backend, summary, `use_when` (empty clears it) or declarations. It runs in test again unless only words change while ok.";
    "connection.test" => ConnectionTest(OnConnection), Anyone, None, "Test a connection: ids last between reads, reading twice returns nothing twice, the position only moves forward.";
    "connection.sign_in" => ConnectionSignIn(OnConnection), Member, None, "Sign in to a connection.";
    "connection.remove" => ConnectionRemove(ConnectionRemove), Member, None, "Remove a connection. While routines read through it, say what becomes of them: `purge` removes them (their runs stay in the log), `keep` keeps them, off. Either way they stop, and roles no longer may use it. Refused while open work waits on it.";
    "git_account.add" => GitAccountAdd(GitAccountAdd), Member, None, "Add a Git account: its forge (GitHub, GitLab, Forgejo, or another by its address), host, login, and how it signs in: a CLI already signed in on a node, which keeps its own login, or through pill.dev, naming the secret kept for it (`git:...`).";
    "git_account.update" => GitAccountUpdate(GitAccountUpdate), Member, None, "Change a Git account's login or how it signs in.";
    "git_account.remove" => GitAccountRemove(OnGitAccount), Member, None, "Remove a Git account. Refused while a project's repository or an open pull request uses it.";
    "pr.link" => PrLink(PrLinkAdd), Anyone, None, "Tie a pull request to an item or a thread, so its checks and reviews are kept with it.";
    "pr.unlink" => PrUnlink(OnPrLink), Anyone, None, "Untie a pull request.";
    "source.add" => SourceAdd(SourceAdd), Member, None, "Add a folder of past sessions on a node, read in place, in a harness's own format or the open one. It starts out indexing.";
    "source.remove" => SourceRemove(SourceRemove), Member, None, "Remove a folder of past sessions. The sessions stay where they are.";
    "source.rescan" => SourceRescan(SourceRescan), Member, None, "Read a folder of past sessions again, as it is now: one that could not be read (a permission since given, a disk put back) is read from the start. `full` reads every file again, not only those changed.";

    "resource.add" => ResourceAdd(ResourceAdd), Anyone, None, "Add something only so many threads may hold at once.";
    "resource.update" => ResourceUpdate(ResourceUpdate), Anyone, None, "Change a resource.";
    "resource.remove" => ResourceRemove(OnResource), Anyone, None, "Remove a resource.";
    "resource.take" => ResourceTake(ResourceTake), Anyone, None, "Take a resource. With no room, the taker waits in the queue.";
    "resource.give_back" => ResourceGiveBack(ResourceGiveBack), Anyone, None, "Give a resource back.";

    "place.add" => PlaceAdd(PlaceAdd), Member, None, "Add a place work can run, with how much may run there at once, how long an idle thread is kept there, and how a harness there is updated (by itself, ask first, never).";
    "place.update" => PlaceUpdate(PlaceUpdate), Member, None, "Change a place: its name, its limit, what happens when it is full, whether it is on, how long it keeps an idle thread, and how a harness there is updated.";
    "place.remove" => PlaceRemove(OnPlace), Anyone, None, "Remove a place.";
    "provider.install" => ProviderInstall(ProviderInstall), Anyone, None, "Install a provider plugin.";
    "provider.add" => ProviderAdd(ProviderAdd), Member, None, "Add a decisions provider by its https address: kind `decisions` speaks OpenRouter's decisions standard (for model API endpoints, use `api_provider_add` or `account_add`). Its key is named by the secret the member kept (`key_ref`), never given.";
    "provider.remove" => ProviderRemove(OnProvider), Member, None, "Remove a provider: decisions provider or plugin.";

    "queue.run_next" => QueueRunNext(OnQueued), Anyone, None, "Run a waiting thread or job next. A sandbox job waiting for a slot goes first in its line.";
    "queue.move" => QueueMove(QueueMove), Anyone, None, "Make a waiting thread or job wait for something else. A job waits only for a resource.";
    "queue.cancel" => QueueCancel(OnQueued), Anyone, None, "Take a thread or job out of the queue. A job not started yet is stopped, as `job_stop`.";

    "job.start" => JobStart(JobStart), Member, None, "Run a command in a thread's folder or on `node`; `sandbox: {}` in a new cloud sandbox (sent its folder, no `.git`; destroyed after), reusing a <24h pass on that tree/cmd/base. Wakes you at its end: end your turn, never poll; `job_output` reads more. Unasked: own, approvals asking nothing, no volume/login folder; read-only: throwaway, no pull/secrets; `pull` to own/working folder; else asked.\n\nRun a command for a thread on its machine, in its folder, as the member's Play or terminal does; `job_output` reads what it printed. A thread's call is asked of the member first. With `sandbox` it runs in a provider's sandbox instead: `sandbox: {}` makes one on the workspace's provider for heavy jobs, sends the thread's folder (or `folder`), runs the command with `sh -c` and destroys the sandbox once it ends (`keep` keeps it; `sandbox` names one already running); `job_stop` stops it. A sandbox job that sends its folder to a new sandbox, is given no secrets, brings no files back and is no routine's run is not run again when the newest run of the same command on the same tree (its files' paths, modes and contents) and base, in its project, passed under a day ago: it ends done at once, naming that run (`job_find_verified` reads receipts). This assumes its result depends on the folder sent alone: a command that fetches code by a moving ref, reads the network or measures time says `reuse_verified: false`, and `force: true` runs it once anyway. A thread's sandbox job runs unasked when it is its own (or, for a project's Hive that does not only read, a thread's under it that does not only read), it makes a new sandbox it lets be destroyed, sends any folder a task may name but a whole volume or a folder holding logins (or its own folder/task paths), lands any `pull` (`pull.to`, else the folder sent, else its own) inside its own folder, the folder it was given or its cloud sandbox's workspace, never a read-only `paths` folder, and its approvals ask nothing first. A thread runs so, when it only reads or it helps one that does, only its own job in a new sandbox destroyed once it ends, that brings no files back and is given no secrets: one it keeps or reuses, that pulls files or is given a secret is asked. Otherwise it is asked first, of the Hive for a thread under its project's Hive whose approvals ask nothing first, else of the member: told where it runs, what it sends, whether the sandbox is kept, and how long it may run.";
    "job.stop" => JobStop(OnJob), Anyone, None, "Stop a job that runs: its process and everything it started. The member, the thread it runs for, or a thread over it. Your own stop ending it doesn't wake you; an end that came first does.";
    "hub.job_state" => HubJobState(JobStateSet), Hub, None, "A job's node started it, or it ended: with its exit code, or why it failed or stopped.";
    "hub.sandbox_destroying" => HubSandboxDestroying(SandboxDestroying), Hub, None, "The hub is destroying a sandbox a job kept, or its destroy failed: no job starts in it meanwhile, and none queued or running in it lets it be marked.";
    "hub.job_observed" => HubJobObserved(JobObserved), Hub, None, "A thread read the output of a job that ended: its wake on that end is let go.";
    "hub.peer_reading" => HubPeerReading(PeerObserved), Hub, None, "A thread's wait is about to answer it with a peer's answer still queued for it: the turn that reads it is marked as whose doing the answer is, and the message stays queued until the wait's answer is had.";
    "hub.peer_observed" => HubPeerObserved(PeerObserved), Hub, None, "A thread's wait answered it what came back for a question it asked a peer: the message that would have told it, still queued, is let go.";
    "hub.card_action" => HubCardAction(CardActionTold), Hub, None, "What a card's viewers sent, queued as a message to the card's thread. One the hub auto-settled is brought back for it; one settled by hand or in an archived project refuses it.";
    "hub.cancel_peer" => HubCancelPeer(CancelPeer), Hub, None, "A thread withdrew a question it asked a peer: it leaves the peer's open questions and comes back unanswered, never told to the asker.";

    "consult.cancel" => ConsultCancel(ConsultCancel), Anyone, None, "Cancel a running `consult_model` by `consult_id`, or every consult running for a `thread` (any other operation: `op_cancel`). Stops the model's run, settles its card as cancelled and frees its slot; answers with the ids it cancelled. The member, the thread that asked, a thread over it, or its project's Hive.";
    "consult.pause" => ConsultPause(ConsultPause), Anyone, None, "Pause a running `consult_model` by `consult_id`: its machine stops its turn where it stands and keeps its session for a follow-up, its card settled as paused with what it said so far. With `turn`, only that turn. Answers with the id once paused; refused, nothing stopped, where it is not running, before its turn began, or where it keeps no session. The member, the thread that asked, a thread over it, or its project's Hive.";

    "page.create" => PageCreate(PageCreate), Anyone, None, "Create an evidence document with its content in a project or thread (a report, log, plan, or ask evidence), distinct from living wiki docs (`wiki_write`) and sidebar Views (`sidebar_page_upsert`).";
    "page.add_version" => PageAddVersion(PageAddVersion), Anyone, None, "Add a version to a page, with its content. A sign-off holds for the version it named.";
    "page.sign_off" => PageSignOff(PageSignOff), Member, None, "Sign off a version of a page.";
    "note.add" => NoteAdd(NoteAdd), Anyone, None, "Add a note to a page version.";
    "note.address" => NoteAddress(NoteAddress), Anyone, None, "Address or dismiss a page note.";
    "board.create_channel" => BoardCreateChannel(BoardCreateChannel), Anyone, None, "Create a channel on a project's agent board ahead of its first post, so a watcher has something to follow: a lowercase slash path (`dev/billing`, up to 4 levels, each at most 32 characters), unique and immutable, with an optional topic. A member, the hub or the project's Hive; posting to a path the board has not seen also makes it.";
    "board.channel_update" => BoardChannelUpdate(BoardChannelUpdate), Anyone, None, "Set a board channel's topic, or archive or restore it. An archived channel leaves the tree and the firehose and stays readable by its path. A member, the hub or the project's Hive.";
    "board.post" => BoardPost(BoardPostArgs), Anyone, None, "Post on your project's agent board: a new thread in a channel (made if new), or with `thread` a reply. `labels` is a JSON object of key to value (`{\"kind\": \"bug\"}`), not `key=value` strings; `data` may check a `schema`. Settled decisions: `decision_record`/`decision_retract`.\n\nPost a message on your project's agent board: a new thread in a channel (made if new), or with `thread` a reply in that thread. `labels` (a JSON object of key to value, `{\"kind\": \"bug\"}`, not a list of `key=value` strings), a JSON `data` payload checked against a `schema` (`bench@1`, `test-run@1`, `pr@1`, `deploy@1`) and up to 10 attachments ride along; `after` makes it land only if that message is still the newest there; `@handle` mentions are resolved. Answers with the new `#seq`. Agents only: a member steers an agent in its thread, never on the board. Posting wakes nobody unless a watch or schedule asked for it.";
    "board.reply" => BoardReply(BoardPostArgs as BoardReplyArgs), Anyone, None, "Reply in a board thread: `thread` is the seq of its root or of any message in it, `reply_to` the exact message answered; `labels` a JSON object of key to value (`{\"kind\": \"bug\"}`), not a list of `key=value` strings. Other fields as `board_post`; agents only.";
    "board.post_many" => BoardPostMany(BoardPostMany), Anyone, None, "Post up to 100 board messages in one write, all or none, each as `board_post` takes it. For a chatty agent or a sync flush; agents only.";
    "board.edit" => BoardEdit(BoardEdit), Anyone, None, "Edit your own board message, if it is still at `if_revision`: else `revision_conflict`. Editing a task's brief that someone else seeded holds the task for its owner (`edited`).";
    "board.delete" => BoardDelete(BoardDelete), Anyone, None, "Tombstone a board message (words, labels, data and acks go; replies and seq stay). Your own, or anyone's for member/hub. Ask the owner first (`ask_raise`) unless just confirmed.";
    "board.label" => BoardLabel(BoardLabelArgs), Anyone, None, "Set and unset labels on a board message at once (`set`, `unset`), with checks that make it a compare-and-set (`if` values, `if_unset` keys): else `label_conflict`. One value per key. Reserved keys (`task`, `claim`, `claim.*`, `sched`, `pill.*`) are the hub's: use the `board_task_*` tools. `wake=<handle>` wakes that thread once.";
    "board.react" => BoardReact(BoardReact), Anyone, None, "Ack a board message with a short name (`seen`, `on-it`, `done`, `+1`), once per agent per name; `off` takes it back. Agents only.";
    "board.task_create" => BoardTaskCreate(BoardTaskCreate), Anyone, None, "Seed one board task (for multiple dependent tasks, use `board_task_plan`): a thread whose root is the brief and replies are the work. `labels` (a JSON object of key to value), routing (`for` role, `for_thread`), `needs` (seqs) and lease go with it. Starts `ready`, or `waiting` on `needs`. Member, hub or Hive.";
    "board.task_plan" => BoardTaskPlan(BoardTaskPlan), Anyone, None, "Seed a plan: up to 100 tasks in one channel at once, all or none, each with a local `key` that others' `needs` may name. Answers with each key's seq. A member, the hub or the project's Hive.";
    "board.task_claim" => BoardTaskClaim(BoardTaskClaim), Anyone, None, "Claim a board task: one by `seq`, or with `ready` the oldest ready one in a channel or subtree that has every given label, yours first (reserved for you, then your role, then anyone's). Only tasks seeded by a member, the hub, your Hive or the threads you name in `from`. Answers with the seq, the claim's epoch and token and when its lease ends; renew it before then. Agents only.";
    "board.task_renew" => BoardTaskRenew(BoardFence), Anyone, None, "Renew your lease on a board task, to now plus `lease` seconds. A lease that ended answers `claim_lost`.";
    "board.task_complete" => BoardTaskComplete(BoardFence), Anyone, None, "Complete a board task you hold, with what came of it in `text`. Tasks waiting only on it become ready.";
    "board.task_fail" => BoardTaskFail(BoardFence), Anyone, None, "Fail a board task you hold, saying why in `text`. Tasks that need it stay waiting.";
    "board.task_block" => BoardTaskBlock(BoardFence), Anyone, None, "Hold a board task you hold for a member (`kind`: `awaiting_approval` or `needs_input`), saying why in `text`. Your claim ends at once: a question holds no worker. A member unblocks or cancels it.";
    "board.task_release" => BoardTaskRelease(BoardFence), Anyone, None, "Give a board task back: it is ready again for the next claim. The holder with its token, or a member, the hub or the project's Hive for a stuck lease.";
    "board.task_unblock" => BoardTaskUnblock(BoardTaskSettle), Anyone, None, "Settle a held board task: it is ready again (or waiting, if what it needs is not done). The member's yes on a verified surface, never a message. A member, the hub or the project's Hive.";
    "board.task_cancel" => BoardTaskCancel(BoardTaskSettle), Anyone, None, "Cancel a board task, ending any claim on it. `board_task_reopen` brings it back. A member, the hub or the project's Hive.";
    "board.task_reopen" => BoardTaskReopen(BoardTaskSettle), Anyone, None, "Reopen a finished or canceled board task: it is ready again. Held for a member: `board_task_unblock`. A member, the hub or the project's Hive.";
    "board.task_move" => BoardTaskMove(BoardTaskMove), Anyone, None, "Move a board task to a state you name (`to`), `note` saying what came of it: complete, fail, cancel, reopen, block, unblock or release it. Does all of these in one call; the single-step `board_task_*` tools do the same.\n\nMove a board task on. A held task's claim is filled in for you; tasks waiting only on a completed one become ready. Agents only.";
    "board.task_assign" => BoardTaskAssign(BoardTaskAssign), Anyone, None, "Route a board task again: `for` a role, `for_thread` one thread, or neither for the first to claim. A live claim on it ends. A member, the hub or the project's Hive.";
    "board.schedule" => BoardSchedule(BoardScheduleArgs), Anyone, None, "Schedule a board post as yourself, naming a `channel` or a `thread` and its `body`: `in` seconds or `at` a time, once or `every` seconds (at least 60) `for` a while, `times` times or `until` a time. Each send wakes you with what it posted; `wake_only` only wakes you (neither). Missed sends are not caught up. Agents only.\n\nSchedule a board post as yourself: `in` seconds or `at` a time, once or `every` seconds (at least 60) `for` a while, `times` times or `until` a time. In a channel it starts a new thread each time; in a `thread` it replies there. Each send wakes you with what it posted: a self follow-up. `wake_only` wakes you, posts nothing and needs no `channel` or `thread`. Missed sends are not caught up. Agents only.";
    "board.schedule_cancel" => BoardScheduleCancel(OnBoardSchedule), Anyone, None, "Cancel a board schedule: your own, or any for a member, the hub or the project's Hive.";
    "board.watch" => BoardWatch(BoardWatchArgs), Anyone, None, "Ask to be woken when something on your project's board matches: `on` posts, replies, labels, tasks or acks, in a channel or subtree (`scope`), with filters. A burst of matches is one wake, which says how many matched and the read that shows them. Your own posts never wake you. `once` removes it after it fires; `until_closed` once that item or outcome closes. At most 32 a thread.";
    "board.unwatch" => BoardUnwatch(OnBoardWatch), Anyone, None, "Remove a board watch: your own, or any for a member.";
    "board.mark_read" => BoardMarkRead(BoardMarkRead), Anyone, None, "Mark a project's board read up to a seq, in one channel or across the board, for the caller alone.";
    "board.channel_pref" => BoardChannelPref(BoardChannelPref), Anyone, None, "Pin or mute a board channel for the caller alone. Muted channels count no unread.";
    "board.grant_set" => BoardGrantSet(BoardGrantSet), Member, None, "Set what a thread, a role, every thread or an outside caller may do on a pattern of a project's board channels (`*`, `dev/`, `deploy/prod`): read, post, label, claim, admin. The most specific pattern wins, then the closest principal. No permissions narrows it to nothing; `remove` takes the grant away.";
    "board.schema_register" => BoardSchemaRegister(BoardSchemaRegister), Anyone, None, "Register a schema for board data, named `name@version`. A version never changes: the same definition again does nothing, a different one is `schema_immutable`.";

    "wiki.write" => WikiWrite(WikiWrite), Anyone, None, "Write a page of your project's wiki, or with `contact` a contact's (one topic, lowercase slug, folders ≤6 deep; each area's spec in its own subwiki): the whole Markdown body (~16 KB; replace stale facts, never append) and a one-line `summary` (≤120 chars). A new page needs a `title`; a rewrite, a change summary and the `expected_version` read. A pinned page asks the member first, except `rules`.\n\nWrite a page of your project's wiki: its living knowledge, one topic a page under a lowercase slug (`architecture`, `gotchas`), in folders up to six deep (`product/spec/api`; `<folder>/index` is its overview). Give the whole new body in Markdown (about 16 KB at most; replace what is no longer true, never append), a one-line `summary` of at most 120 characters (longer is cut at a word; left out, a new page's is made from its first heading or sentence, and a rewrite keeps its own), a `change_summary` (a line saying what this write changes: required, not empty, to rewrite a page; a new page may leave it out) and in `superseded` what it replaces. A new page needs a `title`; rewriting one needs `expected_version`, the version you read: if the page moved on, the refusal gives it as it is now, to merge and write again. A pinned page is an agreed decision: an agent's write to it asks the member first, except the `rules` page, which a project's threads keep up to date on their own.";
    "wiki.flag_stale" => WikiFlagStale(WikiFlagStale), Anyone, None, "Flag a wiki page as out of date, saying what is wrong in `reason`, the moment you spot it: cheap, and the page shows stale until someone rewrites or verifies it.";
    "wiki.verify" => WikiVerify(WikiVerify), Anyone, None, "Mark a wiki page checked and still true, without changing it: its stale flag and review mark clear and it is fresh again.";
    "wiki.pin" => WikiPin(WikiPin), Member, None, "Pin or unpin a wiki page by its `slug` (a project's, or with `contact` a contact's). A pinned page is an agreed decision or constraint: agents' writes to it are asked of the member.";
    "wiki.archive" => WikiArchive(WikiOnPage), Anyone, None, "Archive a dead wiki page (leaves index and turn-start list; history stays readable). Confirm via `ask_raise` before archiving existing records (even if told \"go\"); skip only for a throwaway you just created.";
    "wiki.unarchive" => WikiUnarchive(WikiOnPage), Anyone, None, "Bring an archived wiki page back into the index.";
    "wiki.review_start" => WikiReviewStart(WikiReviewStart), Anyone, None, "Start a Hive Review of a project's wiki now: the project's Hive goes through stale and flagged pages and what closed recently, cross-checks against Memory and the work under way, merges duplicates, rewrites or removes what is wrong, verifies what is right and archives dead pages. A review already under way is not started twice; the answer names its thread.";
    "wiki.review_schedule_set" => WikiReviewScheduleSet(WikiReviewScheduleSet), Anyone, None, "Set how often a project's wiki Hive Review runs by itself (every project starts `off`); `skip_when_inactive` (default on) skips an inactive project. One now: `wiki_review_start`.";
    "wiki.check_watch_paths" => WikiCheckWatchPaths(WikiCheckWatchPaths), Anyone, None, "Say which paths a change touched, with its commit: every wiki page of the project that watches one of them is marked for review. In a project of several repositories, say `repo`.";
    "wiki.clear_review" => WikiClearReview(WikiClearReview), Anyone, None, "Withdraw review marks a mistaken `wiki_check_watch_paths` made (another repository's paths, an unmerged commit), by `slug`, `paths` or `repo`: the page is not verified, nor its stale flag cleared. A page with 32 marks (older ones are dropped) stays marked until cleared by `slug` alone. Checked it and it is true: `wiki_verify`.";
    "wiki.move" => WikiMove(WikiMove), Anyone, None, "Move a wiki page to a new slug, or with `recursive` a whole folder, in one step: history and freshness kept, links in live pages rewritten. Regroups a flat or mixed root into subwikis as disciplines join. Refused for a project's `rules`, onto any page's slug (archived too) and into its own folder. A thread's move of a pinned page, or one rewriting a pinned page's links, asks the member first.\n\nMove a wiki page to a new slug, or with `recursive` a whole folder (archived pages too), in one step: ids, history, sources and freshness kept, a revision saying it moved, and links to it in live pages rewritten (never inside code). Refused for a project's `rules`, onto any page's slug (archived too) and into its own folder. A thread's move of a pinned page, or one rewriting a pinned page's links, asks the member first.";
    "wiki.asset_upload" => WikiAssetUpload(WikiAssetUpload), Anyone, None, "Upload a picture to your wiki (your project's, or with `contact` a contact's) from a `path` on your machine, `data_base64` with a `filename`, or a kept `attachment` id: PNG, JPEG, GIF, WebP, AVIF (8 MiB) or SVG named `.svg` (2 MiB). The same bytes give the same asset. Answers its `uri` (an ask's `src` takes it, never its hash) and `markdown` for `wiki_write`: diagrams, mockups, logos.";
    "wiki.split" => WikiSplit(WikiSplit), Anyone, None, "Split an oversized wiki page into subpages, one per section copied word for word, then make it their overview at `overview_slug` (left out: archive it). All or none.\n\nSplit one oversized wiki page into focused subpages in one step: each part a section of it (named as `wiki_read`'s `section` names one) copied word for word to its own new slug, its headings raised so the section's own heading is the new page's first; then the page moved to `overview_slug` (its id and history kept; links to it rewritten) and rewritten as their overview, or archived when `overview_slug` is left out, naming the live pages still linking to it. All of it or none, checked first: refused for a project's `rules`, a pinned page, a page an open ask is about, a stale `expected_version`, a section the page lacks, or a slug that is taken.";
    "outward.record" => OutwardRecord(crate::outward::OutwardRecord), Anyone, None, "Record an outward action with its correlation ids, or update one by `id`: a charge, email, booking, ticket, order or deploy a reply may follow.";
    "decision.record" => DecisionRecord(crate::decision::DecisionRecord), Anyone, None, "Record a settled project decision (a choice or constraint) apart from rules; `supersedes` replaces an active one with a new decision. Pill itself tells the threads it finds this bears on (idle ones on their next turn): don't message those to repeat it. To withdraw, reverse or cancel a decision, use `decision_retract`.";
    "decision.retract" => DecisionRetract(crate::decision::DecisionRetract), Anyone, None, "Retract an active decision of your project (leaves recall and pulse). Ask the owner first (`ask_raise`) unless just confirmed.";
    "snippet.save" => SnippetSave(crate::composer::SnippetSave), Anyone, None, "Save a prompt snippet the composer's `/` list puts in: a new one, or with `id` a change. Your project's, or Home's outside projects. `record_rows` with `collection: \"snippets\"` lists them.";
    "snippet.remove" => SnippetRemove(crate::composer::SnippetRemove), Anyone, None, "Remove a prompt snippet from the composer's `/` list.";
    "composer_draft.put" => ComposerDraftPut(crate::composer::ComposerDraftPut), Member, None, "Keep what one of the member's composers holds now, not sent yet, for every device of his. Nothing in it lets the draft go. One older than the draft kept (`client_updated_at`) is skipped as `stale`; one no later than when the draft there was let go, as `cleared`: say what was typed since again, stamped anew.";
    "composer_draft.clear" => ComposerDraftClear(crate::composer::ComposerDraftClear), Member, None, "Let the member's draft in one composer go, on every device of his: sent, or thrown away. One changed after `client_updated_at` stays.";
    "composer_draft.transfer" => ComposerDraftTransfer(crate::composer::ComposerDraftTransfer), Member, None, "Move the member's draft of a new thread whole to another place's composer that holds none (`new:home`, `new:prj_...`).";
    "sidebar_page.upsert" => SidebarPageUpsert(crate::sidebar_page::SidebarPageUpsert), Anyone, None, "Publish a persistent sidebar View the owner returns to, never a throwaway diff, test or review: one linted `index.html` (read `sidebar_page_guide` first), or pin a `deliverable` or `wiki_page`. Needs a `slug`; the same: new version. `status: draft` suggests it once. Pick a fitting icon: a service's brand or your own file (`custom_icon`), else a standard `icon`.";
    "sidebar_page.update_meta" => SidebarPageUpdateMeta(crate::sidebar_page::SidebarPageUpdateMeta), Anyone, None, "Rename a View or pinned deliverable or wiki doc, change its icon, layout or slug, move it to another project (`project`) or Home (`home`; never a wiki doc), or reorder it (`before`/`after` another). Pick a fitting icon: a service's brand or your own file (`custom_icon`), else a standard `icon`.";
    "sidebar_page.archive" => SidebarPageArchive(crate::sidebar_page::SidebarPageOn), Anyone, None, "Hide a View or pinned deliverable or wiki doc from the sidebar, kept with its history.";
    "sidebar_page.unarchive" => SidebarPageUnarchive(crate::sidebar_page::SidebarPageOn), Anyone, None, "Put a hidden or draft View or pinned deliverable or wiki doc back on the sidebar.";
    "sidebar_page.delete" => SidebarPageDelete(crate::sidebar_page::SidebarPageOn), Member, None, "Delete a View with its store, datasets and diagnostics, or unpin a deliverable or wiki doc (kept itself).";
    "sidebar_page.revert" => SidebarPageRevert(crate::sidebar_page::SidebarPageRevert), Anyone, None, "Publish a kept earlier version of a View again, as a new version (left out: its last good one).";
    "sidebar_page.ready_ack" => SidebarPageReadyAck(crate::sidebar_page::SidebarPageReadyAck), Member, None, "Say a View's version ran and was ready: it becomes the View's last good version.";
    "sidebar_page.report_error" => SidebarPageReportError(crate::sidebar_page::SidebarPageReportError), Member, None, "Report what went wrong when a View's version ran: its error, stack and console tail, kept for `sidebar_page_diagnostics`.";
    "sidebar_page.store_set" => SidebarPageStoreSet(crate::sidebar_page::SidebarPageStoreSet), Anyone, None, "Set one key of a View's store (`null` removes it); with `expected_rev`, only if the key is still at that revision.";
    "sidebar_page.dataset_put" => SidebarPageDatasetPut(crate::sidebar_page::SidebarPageDatasetPut), Anyone, None, "Fill a View's named dataset with JSON, 1 MiB at most (`data`, a file's `path` in your folder, or an `attachment`), or say an attempt to fill it failed (`error`); the View shows it with its freshness.";
    "sidebar_page.badge_set" => SidebarPageSetBadge(crate::sidebar_page::SidebarPageSetBadge), Anyone, None, "Set a View's status badge on the sidebar: a `count` waiting on the owner (`attention`, or an `icon`), or a quiet `neutral` total. Left out or `count: 0` clears it.";
    "sidebar_page.customize" => SidebarPageCustomize(crate::sidebar_page::SidebarPageCustomize), Anyone, None, "Change a View's settings for everyone who sees it (`set`, by id), without editing the View: no new version, and a built-in View stays built in. `sidebar_page_read` gives the settings it has and what is chosen (`customize`).";
    "sidebar_page.action_approve" => SidebarPageActionApprove(crate::sidebar_page::SidebarPageActionApprove), Member, None, "Approve a View action, as it was shown (`expected_closure_sha256`, `expected_schedule_ms`), to run on its target node: the node's owner alone. Refused once the live one is another. Kept with the View, so bringing an earlier version back never asks again.";
    "sidebar_page.allow_paths" => SidebarPageAllowPaths(crate::sidebar_page::SidebarPageAllowPaths), Member, None, "Let a View read more folders on a machine (`node`, `paths`) beside its project's own, or take them back (`remove`). Always asked of that machine's owner. Keys, logins and Pill's own data are never opened by it.";
    "sidebar_page.auth_disconnect" => SidebarPageAuthDisconnect(SidebarPageAuthDisconnect), Member, None, "Let go of one of your own sign-ins for Views: a View's own (`page`), or every View's (`scope: workspace`). A thread sends it through `sidebar_page_auth`, which reads how they stand too.";
    "hub.sidebar_page_refresh" => HubSidebarPageRefresh(crate::sidebar_page::SidebarPageRefreshMark), Hub, None, "The hub marks a View dataset's refresh under way, waiting for its node, or called off.";
    "hub.sidebar_page_called" => HubSidebarPageCalled(crate::sidebar_page::SidebarPageCallNoted), Hub, None, "The hub notes a command a View sent through its bridge, as the member viewing it.";
    "deliverable.register" => DeliverableRegister(crate::deliverable::DeliverableRegister), Anyone, None, "Register a file as a deliverable (`name`, `media_type`, `source: { kind: \"node\", node: \"nod_...\", path }`; `nod_` id via `places_list`, not machine name); `source` alone fetches existing.";
    "deliverable.commit_revision" => DeliverableCommitRevision(crate::deliverable::DeliverableCommitRevision), Anyone, None, "Add a revision after disk edits (text/bytes: `deliverable_commit`; show it: `deliverable_pin`). `expect_head` commits; lineage: `deliverables_revisions`.\n\nAdd a deliverable revision after disk edits. `expect_head` commits; check lineage via `deliverables_revisions` before diff/pin.";
    "deliverable.resolve_proposal" => DeliverableResolveProposal(crate::deliverable::DeliverableResolveProposal), Anyone, None, "Accept a proposed revision (committed: the head moves to it), reject it, or mark it superseded by a later committed revision that merged it.";
    "deliverable.note_add" => DeliverableNoteAdd(crate::deliverable::DeliverableNoteAdd), Anyone, None, "Add a note to a deliverable's revision (the head when left out), anchored by a selector (`{ kind: \"whole\" }` or `{ kind: \"text\", exact: \"...\" }`; also cells, slide, page, time, geometry, model, dom, code, record). A draft in your pending tray until sent, unless `send`.";
    "deliverable.note_update" => DeliverableNoteUpdate(crate::deliverable::DeliverableNoteUpdate), Anyone, None, "Change a deliverable note: its body (its author's), `status` open or resolved, its anchor carried onto a later revision (`remap`), or add a `reply`. Addressed: `reply` + `status: resolved`; to discuss: `reply` alone.";
    "deliverable.note_send_batch" => DeliverableNoteSendBatch(crate::deliverable::DeliverableNoteSendBatch), Anyone, None, "Send your draft notes on a deliverable (all, or those named) together to a thread in one structured turn.";
    "deliverable.note_discard" => DeliverableNoteDiscard(crate::deliverable::DeliverableNoteDiscard), Anyone, None, "Discard one of your own draft notes from your pending tray.";
    "deliverable.archive" => DeliverableArchive(crate::deliverable::DeliverableArchive), Anyone, None, "Archive a deliverable, or restore it (`archived: false`). Ask the owner first (`ask_raise`) before archiving unless just confirmed.";
    "deliverable.promote" => DeliverablePromote(crate::deliverable::DeliverablePromote), Anyone, None, "Promote a working asset (a stem, a clip, a frame a render made on the way) to a Deliverable: listed, on the Deliverables rail and the More menu. Optionally renamed.";
    "deliverable.pin" => DeliverablePinRefs(crate::deliverable::DeliverablePinRefs), Anyone, None, "Pin deliverables (documents, files, UI images) at a revision (head if omitted) on a notice or ask sent; a new one (`notice_post`, `ask_raise`) takes `deliverables`. Replaces pins; on a sidebar: `sidebar_page_upsert`.";
    "deliverable.answer_review" => DeliverableAnswerReview(crate::deliverable::DeliverableAnswerReview), Anyone, None, "After `ask_answer` on an ask that shows deliverables, say what that answer carried: the revision you edited one to (`edited_revision`) and the notes you attached.";

    "channel.add" => ChannelAdd(ChannelAdd), Member, None, "Add a channel, with what the assistant is called there and how long a conversation rests before it starts fresh.";
    "channel.update" => ChannelUpdate(ChannelUpdate), Member, None, "Change a channel's settings, the names of its secrets, whether it is the member's assistant line, and its addresses, or move one stopped at a place back to the hub, which runs every channel (`clear_place`).";
    "channel.check" => ChannelCheck(ChannelCheck), Member, None, "Try a channel's settings and keys before saving them (a thread names kept secrets by `secret_ref`, never values): the hub runs the plugin on its own, signs in and answers how the channel would be (ok, degraded, needs setup, failing or invalid), what kind of trouble it is and which fields, the account and its lines. Nothing is kept, in the record or the key store.";
    "channel.remove" => ChannelRemove(OnChannel), Member, None, "Remove a channel. Refused while open work or a routine needs it, or a contact has an address on it.";
    "channel.style_set" => ChannelStyleSet(ChannelStyleSet), Member, None, "Set how the agent writes on a channel: texting (several short messages, casual; the default), casual (one message), direct (as in a thread) or custom (the member's own instructions). Any preset on any channel; instructions are added to any of them.";
    "channel.send" => ChannelSend(ChannelSend), Anyone, None, "Send a message on a channel, the only way anything reaches one. `to` left out: whoever the thread's last channel message came from; `member`: the member on his assistant line; a contact (id or name) goes outside, so the role must write outward and the project's `outside` gate may ask the member first. At most 8 sends to one contact before the member writes again, 30 an hour.\n\nSend a message on a channel: the only way anything reaches a channel, since what a turn ends with is never sent by itself. Left out, `to` is whoever the thread's last channel message came from (reply there, or stay silent by not sending); `member` writes to the member on his assistant line. A contact by id or name, which is also how to ask another person's agent for something (their first answer within a day comes back to this thread), goes outside: the thread's role must write outward, nothing a private rule says may be in it, and the project's `outside` gate decides; where it asks the member, an approval is raised and nothing is sent until he says yes and it is sent again; `always` covers that contact on that channel from this project alone, and a no to the same words is kept. At most 8 sends naming one contact before the member writes in the thread again, and 30 an hour to one contact; replies in the contact's own conversation are held only by the hour's limit. Written in the recipient's style on that channel, in their voice where it has voices; `texting` sends each message on its own, every other style sends them as one. Refused for a contact the record does not know, one with no address on the channel, or one the channel's rule has switched off.";
    "channel.edit" => ChannelEdit(ChannelEdit), Anyone, None, "Change the words (and choices) of a message this thread sent on a channel, where its plugin edits messages there: named by an id `channel.send` answered with (`message_ids`). Never another thread's or another person's message.";
    "channel.unsend" => ChannelUnsend(ChannelUnsend), Anyone, None, "Take back a message this thread sent on a channel, where its plugin deletes messages there: named by an id `channel.send` answered with (`message_ids`). Never another thread's or another person's message.";
    "channel.pair_start" => ChannelPairStart(OnChannel), Member, None, "Start pairing a channel whose plugin pairs (a bot claimed by its owner): the hub asks the plugin for what to show the member, a link, a code or a QR, fresh each time (no secret is in it), and waits for the claim for 10 minutes by itself.";
    "channel.pair_finish" => ChannelPairFinish(OnChannel), Member, None, "How pairing a channel started with `channel.pair_start` stands: the hub waits for the claim itself and, paired, keeps the member's address the plugin found (and the channel's own) on the channel and on the owner contact. Answered within about 20 s: not paired yet means ask again.";
    "channel.pair_cancel" => ChannelPairCancel(OnChannel), Member, None, "Stop pairing a channel: the hub stops waiting for the claim, so tapping the link later pairs nothing, and the plugin voids its link. Answers how pairing stands, `paired: false`, or the pairing kept if a claim came in first; nothing to cancel is answered the same.\n\nA plugin that does not know how to void its link lets it run out by itself. It names only the channel, so told again it cancels whatever pairing is then waiting, a newer one too: send it again only in order with the starts around it.";
    "channel.in_app_send" => ChannelInAppSend(ChannelInAppSend), Member, None, "Text your assistant on your In-app channel: the message lands in your assistant thread at once, as one on any of your lines does, with its files and the message it answers. Only your own In-app channel, while it is on; words or files, or both.";
    "channel.in_app_react" => ChannelInAppReact(ChannelInAppReact), Member, None, "Put a tapback on a message of your In-app channel, or take it off (`remove`): `love`, `like`, `dislike`, `laugh`, `emphasize` or `question`. Your assistant is told of one put on, as a reaction on any of your lines.";
    "channel.react" => ChannelReact(ChannelReact), Anyone, None, "React to a message on a channel (a tapback on iMessage), where its plugin sends reactions. To whom and on which channel as `channel.send`, under the same checks; `message_id` left out is the last message that came in from whoever the thread answers.";
    "channel.location_request" => ChannelLocationRequest(ChannelLocationRequest), Anyone, None, "Ask someone to share their location with a channel's line (1:1 only, never a group), where its plugin requests locations. To whom and on which channel as `channel.send`, under the same checks; left out, whoever the thread answers, else the member. Read what they share with `channel_location`.";
    "channel.rule_set" => ChannelRuleSet(ChannelRuleSet), Member, None, "Set who a channel answers and where messages go: known contacts or unknown senders, routed to a project's Hive or the channel's assistant.";
    "contact.add" => ContactAdd(ContactAdd), Member, None, "Add a contact: a person reached through a channel who is not the member, with an address on each channel they are reached on.";
    "contact.update" => ContactUpdate(ContactUpdate), Member, None, "Change a contact.";
    "contact.remove" => ContactRemove(OnContact), Member, None, "Remove a contact.";
    "contact_channel.style_set" => ContactChannelStyleSet(ContactChannelStyleSet), Member, None, "Set how the agent writes to one contact on a channel they have an address on, over the channel's style. Left out, the channel's holds.";
    "contact_channel.voice_set" => ContactChannelVoiceSet(ContactChannelVoiceSet), Member, None, "Set the voice one contact is spoken to in on a channel whose plugin lists voices.";
    "contact_channel.cards_set" => ContactChannelCardsSet(ContactChannelCardsSet), Member, None, "Set how public pill.link cards reach one contact on a channel, by `cards_mode`: `auto` (the default), `native_card` (drawn in the chat, where the line does that) or `plain_link` (the link, with its preview).";
    "plugin.install" => PluginInstall(PluginInstall), Member, None, "Install a plugin package from a file, a git URL, a URL, or one a thread wrote: its manifest's id, name, version and hash, the folder it is in, and the permissions approved. Applies at once on the member's direct word; else, or from an Isolated VM or most cloud sandboxes, he is asked.";
    "plugin.attach" => PluginAttach(PluginAttach), Member, None, "Attach a member-built plugin: a cloud sandbox (program or folder with `pill-plugin.json`) or a channel folder. Call directly; the hub checks it like `plugin_validate`. A channel's applies at once on the member's direct word; else he is asked: always for a sandbox's, one with a key, or from an Isolated VM or most cloud sandboxes.\n\nAttach a plugin the member built: a cloud sandbox's (its program, or its folder with a `pill-plugin.json` of kind `sandbox`) or a channel's (its folder with a `pill-plugin.json` of kind `channel`). The hub checks it first, as `plugin.validate` does: its manifest's fields, its program (inside the folder, a file that can be run), and a probe with a deadline. Refused with every check that failed, in words; attached, it is a sandbox provider or an installed channel plugin like any.";
    "plugin.update" => PluginUpdate(PluginUpdate), Member, None, "Bring an installed plugin to a new version. What it asks for that it did not before is named.";
    "plugin.remove" => PluginRemove(OnPlugin), Member, None, "Remove a plugin. Refused while a channel uses it, naming the channels.";
    "compartment.create" => CompartmentCreate(CompartmentCreate), Member, None, "Create a compartment: a company's or a client's projects kept together. Sealed, its projects use only accounts, places, connections, Git accounts and lines whose reach names it or them.";
    "compartment.update" => CompartmentUpdate(CompartmentUpdate), Member, None, "Rename a compartment, or seal or unseal it. Sealing is refused while one of its threads runs or is bound to something whose reach does not name it, naming them.";
    "compartment.remove" => CompartmentRemove(OnCompartment), Member, None, "Remove a compartment (refused while a project or reach names it). Ask the owner first (`ask_raise`) unless just confirmed.";
    "reach.set" => ReachSet(ReachSet), Member, None, "Set who may use an account, place, connection, Git account, line, resource, machine's Isolated VM (`node_vm`) or sandbox provider (`sandbox_provider`): projects (none, all, some, or some compartments'), threads outside projects, assistant lines, projects left out. A sealed compartment is reached only when named. Narrowing past threads on it is refused, naming them, unless forced.\n\nSet who may use an account, a place, a connection, a Git account, a line, a resource, a machine's Isolated VM (`node_vm`; `inherit` follows its machine's reach again) or a sandbox provider (`sandbox_provider`; `inherit` serves every work again): projects (none, all, some, or the projects of some compartments), threads outside projects (none, all, or some by their root), assistant lines, and projects left out. A sealed compartment is reached only by a reach that names it or its projects. Work out of reach is not offered it, never placed on it and never served by it; narrowing past threads that stand on it is refused, naming them, unless forced.";

    "workspace.rename" => WorkspaceRename(Named), Anyone, None, "Rename the workspace.";
    "workspace.name_assistant" => WorkspaceNameAssistant(Named), Anyone, None, "Choose the assistant's one name, used in every channel (System). Any non-empty name, trimmed; empty, `Pill-E`.";
    "workspace.set_assistant_picture" => WorkspaceSetAssistantPicture(SetAssistantPicture), Anyone, None, "Set the assistant's picture, shown in the app and on every channel whose provider can show one (System): `picture` is the `at` that `picture.upload` gave. Left out or null, the picture is taken off, and the app shows its own. A JPEG reaches every channel that shows one; Telegram takes no other kind, and some providers no GIF or WebP.";
    "workspace.set_read_aloud" => WorkspaceSetReadAloud(SetReadAloud), Member, None, "Set how a reply or an ask is read aloud when Play is pressed (never on its own): the voice by name, its speed, and whether it then listens for a spoken answer. Call directly; asks the owner unless he said so.";
    "workspace.set_timezone" => WorkspaceSetTimezone(SetTimezone), Member, None, "Set the workspace's time zone. The days and clock times in a rule's limits and a routine's schedule are read in it. Call directly; asks the owner unless he said so.";
    "workspace.set_rules_budget" => WorkspaceSetRulesBudget(SetRulesBudget), Member, None, "Set how many words of rules one thread is given at most, the same for every project and role. Call directly; asks the owner unless he said so.";
    "workspace.set_asks_first" => WorkspaceSetAsksFirst(SetAsksFirst), Member, None, "Set how much every thread's harness asks before it acts, for each role that does not say: `nothing` (accept everything, the default), `escalated`, `commands` or `everything`. Running threads take it from their next turn. Call directly; asks the owner unless he said so, and always to ask less than now.";
    "workspace.set_decision_model" => WorkspaceSetDecisionModel(SetDecisionModel), Member, None, "Set the decision model the hub asks what only needs deciding (can Hive answer an ask, which role takes an item, is a thread stuck, does this need the member now), through a decisions provider. Empty clears it: a small chat model answers instead. Call directly; asks the owner unless he said so.";
    "workspace.set_drafts_window" => WorkspaceSetDraftsWindow(SetDraftsWindow), Member, None, "Set how close together drafts to one person are merged into one To send ask. Call directly; asks the owner unless he said so.";
    "workspace.set_auto_settle" => WorkspaceSetAutoSettle(SetAutoSettle), Member, None, "Settle quiet discussions and threads by themselves after `after_ms` of inactivity, only when nothing of theirs is open or waiting (asks, background work, jobs, helpers, peers, claims, replies, watches, wakes, routines). `after_ms` is required; null turns it off, the default. Call directly; asks the owner unless he said so.";
    "workspace.set_idle_compact" => WorkspaceSetIdleCompact(SetIdleCompact), Member, None, "Compact idle threads not settled shortly before their prompt cache expires, every harness alike: `mode` `off` (default), `waiting` (only threads waiting on jobs, helpers, peers or wakes) or `idle` (every idle thread). Optional `lead_ms` (10-180 s before expiry, default 30 s) and `min_tokens` (10,000 or more, default 30,000).";
    "workspace.set_session_rotation" => WorkspaceSetSessionRotation(SetSessionRotation), Member, None, "Set how long channel and assistant threads keep one session before rotating in place (`after_ms`) and how often a busy one is nudged (`nudge_ms`), for the workspace or one `channel`. Sets both each time. The assistant follows the workspace's; conversations, their channel's. Call directly; asks the owner unless he said so.";
    "workspace.move_hub" => WorkspaceMoveHub(HubMoveTo), Member, None, "Move the hub to another machine: a node's machine (`dest: {kind: node}`), whose node keeps its identity, or a new machine (`dest: {kind: new}`), standalone or with a new node; `old_node` says what becomes of the node the hub leaves. Answered with the move's token (24 hours), once, and the `pill-hub move-in` line to run there after `pill-hub snapshot export`. Older callers name an https address in `to`. With neither `dest` nor `to`, a move under way is called off. The member's alone.";
    "workspace.set_hub_node" => WorkspaceSetHubNode(HubSetNode), Member, None, "Switch the node on the hub's own machine on or off. Off, no thread runs on that machine; the hub keeps running. Call directly; asks the owner unless he said so.";
    "workspace.set_default_model" => WorkspaceSetDefaultModel(SetDefaultModel), Member, None, "Set the model, and its harness and effort, that a project made with none for its Hive or its workhorse is given. Name the harness where 2+ added ones run the model. Call directly; asks the owner unless he said so.";
    "workspace.set_assistant_model" => WorkspaceSetAssistantModel(SetDefaultModel), Member, None, "Set the model, and its harness and effort, the Assistant runs on: its own thread and every contact's conversation, from their next turn. Name the harness where 2+ added ones run the model. An empty model clears it, and the Assistant runs on the default model. Call directly; asks the owner unless he said so.";
    "workspace.pause_hub" => WorkspacePauseHub(NoArgs), Member, None, "Pause the hub. Nothing runs without it: the node on its machine and every other node finish their running turns and take no new one, until it resumes.";
    "workspace.resume_hub" => WorkspaceResumeHub(NoArgs), Member, None, "Resume a paused hub: every node takes work again as it did before.";
    "workspace.turn_off_hub" => WorkspaceTurnOffHub(NoArgs), Member, None, "Turn off the hub: no node takes work and the hub's process stops. It can only be started again on its machine.";
    "workspace.set_connection" => WorkspaceSetConnection(SetConnection), Member, None, "Set how screens reach the hub: Tailscale on or off, whether a pairing link prefers the tailnet, an address of the owner's own, and the pill.link relay on or off (`relay`), through pill.link or a relay of the owner's own (`relay_url`). Call directly; asks the owner unless he said so.";
    "workspace.set_release_channel" => WorkspaceSetReleaseChannel(crate::fleet::SetReleaseChannel), Member, None, "Set the release channel the whole fleet follows: the hub looks for releases on it, and a rollout updates every node to its version. `stable` (public releases) or `redpill` (internal dogfood builds). Call directly; asks the owner unless he said so.";
    "workspace.set_auto_update" => WorkspaceSetAutoUpdate(crate::fleet::SetAutoUpdate), Member, None, "Set automatic updates, a patch: which verified releases on its track the hub rolls out by itself (`off` by default, `non_interrupting`: none that stop running threads, `all`), when, and whether it downloads them ahead. Call directly; asks the owner unless he said so.";
    "workspace.set_folder_access" => WorkspaceSetFolderAccess(SetFolderAccess), Member, None, "Set what threads read and write on machines where neither the project nor the machine says: `all_folders` (default) or `fine_grained` (a project's folders and paths the member allowed; elsewhere folders are only listed).";
    "workspace.set_target" => WorkspaceSetTarget(SetTarget), Member, None, "Set where new runs start: a sandbox provider (`sandbox:<provider>`), a node's Isolated VM (`vm:<node>`) or a node directly (`node:<node>`), as `places.targets` lists them; or none, for wherever the places and the queue send them. A project or a thread that names its own target keeps it. Call directly; asks the owner unless he said so.";
    "fleet.update_start" => FleetUpdateStart(crate::fleet::FleetUpdateStart), Member, None, "Update the fleet to a release (the verified one found, or a `version`): every persistent node in waves (a canary, then 10%, 25%, the rest), then the hub with its own node unless `include_hub` is false. Each node checks the signature and SHA-256 and keeps its running work; more than 5% failing halts it. An away node updates when back; a sandbox's never. Follow it with `fleet_status`.\n\nUpdate the fleet to a release (the one the hub found and verified, or a `version`): every persistent node, in waves (a canary of one or two, then 10%, then 25%, then the rest), then the hub with the node on its machine as one unless `include_hub` is false. Each node checks the release's signature and SHA-256 itself and keeps its running work through the swap. More than 5% of the nodes tried failing or rolling back halts it. A node that is away is updated when it is back. Nodes a sandbox provider started are never updated in place. Read how it goes with `fleet_status`.";
    "fleet.update_pause" => FleetUpdatePause(NoArgs), Member, None, "Pause a rollout: nodes mid-update finish, no new one starts.";
    "fleet.update_resume" => FleetUpdateResume(NoArgs), Member, None, "Resume a paused rollout, or one the circuit breaker halted once you have looked at why.";
    "fleet.update_cancel" => FleetUpdateCancel(NoArgs), Member, None, "Call off a rollout. Nodes already updated stay on the new version; the others stay where they are.";
    "fleet.desktop_restart" => FleetDesktopRestart(NoArgs), Member, None, "Restart the desktop app that runs the hub into the update it has downloaded and checked: the hub and its machine's node stop and come back on the new version. The owner's alone, from a screen of his. Refused while no update is ready, or while the version running is still settling.";
    "fleet.desktop_update" => FleetDesktopUpdate(NoArgs), Member, None, "Update the desktop app that runs the hub, and the hub with it: it downloads and checks the newer version it found, then restarts into it 30 seconds later unless that is called off. The owner's alone, from a screen of his. Refused while there is none to download.";
    "fleet.desktop_cancel_restart" => FleetDesktopCancelRestart(NoArgs), Member, None, "Call off the restart the desktop app that runs the hub counts down to. The update stays ready, and auto-update does not restart into that version by itself. The owner's alone, from a screen of his.";
    "usage.set_settings" => UsageSetSettings(UsageSetSettings), Member, None, "Change the usage settings: the time zone usage days are read in, a price of the owner's own for a model, or a monthly plan, through the same store as the usage screen. The owner's alone; read them with `usage_settings`.";

    "member.rename" => MemberRename(MemberRename), Anyone, None, "Rename a member.";
    "member.seen" => MemberSeen(MemberSeen), Member, None, "Mark a list (the Inbox, `needs_you`) read up to a revision, for every device of the member's. `what_changed` is a legacy wire key no screen writes.";
    "member.whats_new_seen" => MemberWhatsNewSeen(MemberWhatsNewSeen), Member, None, "Mark the What's New of a release dismissed, for every device of the member's: the member's own mark, never another's. A release version (semver); the mark only moves forward, an older release is skipped.";
    "member.mark_in_app_read" => MemberMarkInAppRead(MemberMarkInAppRead), Member, None, "Mark the member's In-app chat with his assistant read up to a time, for every device of his: his unread count and badge clear everywhere and the chat's notifications leave his other devices. His own mark, never another's; it only moves forward.";
    "member.set_ui_prefs" => MemberSetUiPrefs(crate::ui_prefs::MemberSetUiPrefs), Member, None, "Change the member's own UI preferences, for every device of his, never another member's: Search's category order and folding, the sidebar's section order and folding, starred models, whether Settled outcomes, threads and discussions are hidden (Search still finds them), which sidebar sections show (Waiting, Working, Snoozed), and answers only in threads. A patch: a field left out stays.\n\nFolding merges by key; an order names each entry once, the rest following in the default order; starred models are the whole list (at most 100). `appearance` is how the app looks to him (theme, accent, fonts, code line wrap, terminal colors and at most 16 themes of his own): a patch itself, where `null` goes back to the default. `locale` is the language of the app's own words (`en`, `zh-CN`, `zh-TW`; `null` or `auto` follows each device's own), never the one agents answer in.";
    "member.set_notification_prefs" => MemberSetNotificationPrefs(crate::notifications::MemberSetNotificationPrefs), Member, None, "Change the member's own notification choices, for every device of his, never another member's: `enabled`, `categories`, `quiet_hours`, `suppress_when_focused_elsewhere` (quiet while another device is in use), `badge_source`, `preview_privacy`, `sound`, `category_sounds`, and per-device and per-project overrides (`null` lets one go). A patch: a field left out stays as it was.\n\nCategories `inbox_notices`, `inbox_asks_blocking`, `thread_done`, `discussion_done` (discussions listed under the member's Discussions, Hive's he took up included) and `agent_pings` are on unless chosen off; `inbox_asks_nonblocking`, `agent_activity` (discussions still under the project's Agent Activity, told quietly once settled) and `task_done` are off unless chosen on. `in_app_assistant` (the assistant's In-app messages) is on by default and Home's alone, never a project's; `quiet_hours.allow_in_app_assistant` lets it through quiet hours. `in_app` and `push`, the member's and each device's, tune in-app toasts and pushes apart, each over the choices both share.";
    "device.pair" => DevicePair(DevicePair), Member, None, "Pair a device as the member's own: its name and `public_key` (`sha256:` and the digest of its token, in hex).";
    "device.rename" => DeviceRename(DeviceRename), Member, None, "Rename a device.";
    "device.set_node" => DeviceSetNode(DeviceSetNode), Member, None, "Say which machine (`node`) a device runs on, or none (left out). While linked, the device is active when either is, and last active when the later of the two was. A member links only their own devices; the owner, any.";
    "device.revoke" => DeviceRevoke(OnDevice), Member, None, "Remove a device's access. Its row stays, revoked. A member revokes only their own devices.";
    "device.pair_link" => DevicePairLink(DevicePairLink), Member, None, "Make a link another screen pairs with, once, within 15 minutes: the hub's address (the tailnet's when on and preferred) with the hub's key and a one-time token after the `#`; with `via: \"relay\"`, through the relay. With `replaces`, the member's earlier link is revoked unless it was used or a screen waits on it. Answered with the link and the token, once.\n\nMake a link another screen pairs with, once, within 15 minutes: the hub's address (the tailnet's when it is on and preferred), with the hub's key and a one-time token after the `#`; with `via: \"relay\"`, `<relay>/pair/<hub_id>#k=<hub's Ed25519 key>&t=<token>`. With `replaces`, the member's link it takes the place of is revoked, unless it was used or a screen waits on it. Answered with the link and the token, once.";
    "device.approve_pairing" => DeviceApprovePairing(OnPairing), Member, None, "Let in a screen that showed a pairing link and waits: it is paired as a device of the member who made the link, and the link is spent. Only that member approves it.";
    "device.deny_pairing" => DeviceDenyPairing(OnPairing), Member, None, "Turn away a screen that showed a pairing link and waits: it is not paired, and the link is revoked. Any member denies it.";
    "device.set_push_meta" => DeviceSetPushMeta(crate::notifications::DeviceSetPushMeta), Member, None, "Turn a device's pushes on or off (`enabled`), or let its push registration go (`clear`). The registration itself (`meta`) is the hub's to keep as the device registers on its own line; never a token or a key. A member's own devices only.";
    "secret.save" => SecretSave(crate::vault::SecretSave), Member, None, "Keep a typed secret in the vault (a card, a password, a TOTP key, an API key, the member's own fields), or write over one with `replace`. Its value goes to the hub's key store alone, checked for its kind (a card's number by Luhn); only safe metadata is told. The owner's alone.";
    "secret.delete" => SecretDelete(crate::vault::SecretDelete), Member, None, "Let a vaulted secret go, with its metadata and its policy. The owner's alone.";
    "secret.set_policy" => SecretSetPolicy(crate::vault::VaultPolicy), Member, None, "Set who may use a vaulted card without being asked each time: the owner's assistant and each project (`ask_each_time` or `blanket`, with an optional cap), and whether the assistant may approve a use on the owner's word in a channel. The owner's alone.";
    "secret.store" => SecretStore(crate::vault::SecretStore), Anyone, None, "Keep a credential in the owner's vault (a login, an API key, a TOTP key), or with `replace` rotate one agents of this project (or Home) made. This project (or Home) uses it at once; others ask the owner. Never a payment card, nor over a secret the owner or a password manager keeps. Answers its name and version, never the value. To ask the owner for a secret: `secret_intake_link`.";
    "secret.restore_version" => SecretRestoreVersion(crate::vault::SecretRestoreVersion), Member, None, "Put an earlier version of an agent-made secret back, as its newest version. The owner's alone.";
    "secret.set_owner" => SecretSetOwner(crate::vault::SecretSetOwner), Member, None, "Set who reaches a kept secret: the workspace, Home alone or one project. The owner's alone.";
    "secret.intake_link" => SecretIntakeLink(crate::vault::SecretIntakeLink), Anyone, None, "Make a one-use end-to-end encrypted form link (15 minutes, at most 60) for the owner to type a secret into: for an ask's `secret` part (`ask`, `part`) or a new one by `name`. Send the link, never ask for a secret in chat.";
    "secret.totp_code" => SecretTotpCode(crate::vault::SecretTotpCode), Anyone, None, "The current 6-digit code of a vaulted TOTP key the thread reaches, and how long it stays good. Never the key.";
    "secret.card_fill" => SecretCardFill(crate::vault::SecretCardFill), Anyone, None, "Type one field of a vaulted card (number, expiry, code, holder) into a browser page on a machine, as a blanket grant, or an approved `spend` or `card_save` naming the card, allows. Answers the card's last four, never a value.";
    "secret.login_fill" => SecretLoginFill(crate::vault::SecretLoginFill), Anyone, None, "Type one field of a vaulted login (username, password, or its current TOTP code) on the owner's machine: into a secure browser page (`target`), or a native app or system prompt (`via: \"cua\"`), on a blanket grant or an approved ask naming the login; only on the sites its owner keeps it to, if any. Never answers a value.";
    "vault.source_probe" => VaultSourceProbe(crate::vault::VaultSourceProbe), Member, None, "Find which password managers the hub and the owner's machines online have, and whether each is ready to sync. The owner's alone.";
    "vault.source_add" => VaultSourceAdd(crate::vault::VaultSourceAdd), Member, None, "Connect a password manager as a vault source: its provider, label, sync mode, direction, schedule, where it syncs (the hub, or a pool of the owner's machines), scope and default access (`ask_each_time`). Its credential goes to the hub's key store alone. The owner's alone.";
    "vault.source_update" => VaultSourceUpdate(crate::vault::VaultSourceUpdate), Member, None, "Change a vault source: each field given replaces the one kept, a new credential written over the one kept. The owner's alone.";
    "vault.source_delete" => VaultSourceDelete(crate::vault::VaultSourceDelete), Member, None, "Disconnect a vault source: its credential goes, and every item it synced. With `keep_items` they stay as the owner's own, except those deleted already (here or upstream) or fetched live. The owner's alone.";
    "vault.source_sync" => VaultSourceSync(crate::vault::VaultSourceSync), Member, None, "Sync a vault source now: pull, push its pending write-backs, or both. The owner's alone.";
    "vault.conflict_resolve" => VaultConflictResolve(crate::vault::VaultConflictResolve), Member, None, "Settle a synced item changed both here and upstream: keep upstream's version, or push this one over it. The owner's alone.";
    "vault.item_retake" => VaultItemRetake(crate::vault::VaultItemRetake), Member, None, "Take a synced item whose provenance can't be read again from its manager, under its name and with the access it has. Answers what to agree to first where a change made here may be lost, or the manager has no such item. The owner's alone.";
    "vault.lock_status" => VaultLockStatus(crate::vault::VaultLockStatus), Member, None, "Whether a Vault password locks the vault, whether a channel link may unlock it, and whether Settings is unlocked now. The owner's alone.";
    "vault.password_enable" => VaultPasswordEnable(crate::vault::VaultPasswordEnable), Member, None, "Lock the vault with a password: every item is sealed under it, and each use is unlocked one at a time. Answers a recovery key, once. The owner's alone.";
    "vault.password_change" => VaultPasswordChange(crate::vault::VaultPasswordChange), Member, None, "Change the Vault password, with the current one or the recovery key, and make a new recovery key if asked. Ends every unlock. The owner's alone.";
    "vault.password_disable" => VaultPasswordDisable(crate::vault::VaultPasswordDisable), Member, None, "Turn the Vault password off, with the password or the recovery key: each item goes back to how it was kept. The owner's alone.";
    "vault.password_set_options" => VaultPasswordSetOptions(crate::vault::VaultPasswordSetOptions), Member, None, "Set whether a one-use link may unlock a vault item from a channel. The owner's alone.";
    "vault.settings_unlock" => VaultSettingsUnlock(crate::vault::VaultSettingsUnlock), Member, None, "Unlock Settings' Vault with the Vault password or the recovery key, until 15 minutes pass unused. Unlocks nothing for a thread. The owner's alone.";
    "vault.settings_lock" => VaultSettingsLock(crate::vault::VaultSettingsLock), Member, None, "Lock Settings' Vault again now. The owner's alone.";
    "vault.unlock_for_ask" => VaultUnlockForAsk(crate::vault::VaultUnlockForAsk), Member, None, "Say yes to a `vault_unlock` part, or to a spend naming a card, with the Vault password in the same step, for one use by the asking thread within 4 hours; or say no. The owner's alone.";
    "vault.replace_secret_for_ask" => VaultReplaceSecretForAsk(crate::vault::VaultReplaceSecretForAsk), Member, None, "Answer a `secret` part with a login written over the one the Vault password locks, with that password in the same step: its label, addresses, notes and TOTP key are kept, and its username where that is left blank; the vault stays locked. The owner's alone.";
    "hub.vault_policy_first" => HubVaultPolicyFirst(crate::vault::VaultPolicy), Hub, None, "The hub gives a secret an agent just made the policy it starts with: the project's (or Home's) that made it uses it, everyone else asks. Never one the owner set.";
    "hub.vault_lock" => HubVaultLock(crate::vault::VaultLockSettings), Hub, None, "The hub notes whether a Vault password locks the vault, and whether a channel link may unlock it. Never the password.";
    "hub.vault_source_status" => HubVaultSourceStatus(crate::vault::VaultSourceStatusSet), Hub, None, "The hub notes how a vault source's sync stands: when it last pulled and pushed, what is due, pending, failed or in conflict, and its last error's code. Never a value.";
    "notifications.test" => NotificationsTest(crate::notifications::NotificationsTest), Member, None, "Send the member's devices a test notification through every way a real one would go: live to a connected screen and as an end-to-end encrypted push. The member's own.";
    "node.pair" => NodePair(NodePair), Member, None, "Pair a node: its name and `public_key` (`sha256:` and the digest of its key, in hex).";
    "node.rename" => NodeRename(NodeRename), Member, None, "Rename a node.";
    "node.revoke" => NodeRevoke(OnNode), Member, None, "Remove a node's access. Its row stays, revoked; the turns it ran are interrupted by the hub. Ask the owner first (`ask_raise`) unless just confirmed.";
    "node.set_skills" => NodeSetSkills(NodeSetSkills), Member, None, "Set the skills of one node: every harness on that node is given them, and no other node is. Name `node` or `place`. The whole list, each with where it comes from, whether it is on, and `projects`: the projects whose threads alone get it (empty: every thread). Keep each entry's `projects` as it is unless changing it: an entry sent without them becomes every thread's.";
    "node.set_mcp_servers" => NodeSetMcpServers(NodeSetMcpServers), Member, None, "Set the MCP servers of one node, given to every harness on it and no other node: name `node` or `place`; send the whole list, each with its command or https address, whether it is on, and `projects` (only those projects' threads get it; empty: every thread). Keep each entry's `projects` unless changing it: an entry sent without them becomes every thread's.\n\nSet the MCP servers of one node: every harness on that node is given them, and no other node is. The whole list, each with its command or https address, whether it is on, and `projects`: the projects whose threads alone get it (empty: every thread; one named for projects is named `[A-Za-z0-9_-]`, never `pill` or `zeron`, and an http(s) address of one is a whole one, a host right after the scheme, reached from the node's host over Streamable HTTP POST only: no GET stream, custom headers or legacy HTTP+SSE). An address carries no user name or password (`https://user:token@...` is refused): a key goes in a secret header of an MCP server the hub keeps (`mcp_server.add`). Keep each entry's `projects` as it is unless changing it: an entry sent without them becomes every thread's.";
    "node.pause" => NodePause(OnNode), Member, None, "Pause a node: the turns running on it finish, and it takes no new one until it is resumed.";
    "node.resume" => NodeResume(OnNode), Member, None, "Resume a paused node, or turn on one that is off: it takes work again.";
    "node.turn_off" => NodeTurnOff(OnNode), Member, None, "Turn off a node: the turns running on it are interrupted now, and it takes no new one until it is turned on again. Ask the owner first (`ask_raise`) unless just confirmed.";
    "node.enable_on_hub" => NodeEnableOnHub(NodeEnableOnHub), Member, None, "Run a node on the hub's own machine: a standalone hub becomes a hub with a node. Refused when the hub was started with no node program.";
    "node.disable_on_hub" => NodeDisableOnHub(NodeDisableOnHub), Member, None, "Stop the node on the hub's own machine taking work, paused or off: the hub keeps running, standalone.";
    "node.vm_configure" => NodeVmConfigure(NodeVmConfigure), Member, None, "Set a node's Isolated VM: on or off, `idle_sleep_ms` before an idle VM sleeps (1 to 60 minutes), the `memory_mb` one VM may grow to, and `network` (`on`, `lan`, `tailnet`; never host loopback or cloud metadata) unless a project or thread narrows it. Turned off, its VMs stop; targets naming it are kept, failing loudly. The node is sent the settings at once.\n\nSet a node's Isolated VM: on or off, how long a VM with nothing to do waits before it sleeps (`idle_sleep_ms`, 1 to 60 minutes; asleep it holds no CPU and no memory), the memory one VM may grow to (`memory_mb`; what it does not use goes back to the machine), and how its VMs reach the network unless a project or thread narrows it (`network`: `on`, `lan`, `tailnet`; host loopback and cloud metadata never). Turned off, the VMs it runs stop, and every target that names it is kept as it is: what would run there is refused with the reason, never moved elsewhere, until it is turned on again or another is chosen. The node is sent the settings at once.";
    "node.vm_stop" => NodeVmStop(NodeVmStop), Member, None, "Stop one VM a node runs, by its id in `places.list` (`microvm.active_vms`). Its thread's next command starts it again.";
    "node.cua_configure" => NodeCuaConfigure(NodeCuaConfigure), Member, None, "Set a node's computer use: on or off, live frames (`pip_enabled`, `pip_fps` 1-5), the agent's cursor (`cursor_highlight`), folding frames when idle (`auto_minimize_pip_on_idle`).";
    "node.remote_commands_configure" => NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure), Member, None, "Allow or block remote commands and threads on a paired machine: threads at other places running `job_start` with `node` there (each still asked unless a standing approval covers it), starting threads there or moving threads onto it. On by default.";
    "node.set_folder_access" => NodeSetFolderAccess(NodeSetFolderAccess), Member, None, "Set what threads read and write on one machine: `all_folders`, or `fine_grained` (a project's folders and paths the member allowed; elsewhere folders are only listed). No `mode`: as the workspace says.";
    "node.cua_restart" => NodeCuaRestart(OnNode), Member, None, "Restart a node's computer-use driver, so OS permissions granted since apply.";
    "node.cua_release_lease" => NodeCuaReleaseLease(OnNode), Member, None, "Let a node's desktop go, whoever holds it: its call in flight is refused; the next waiting thread takes it.";
    "node.cua_refresh" => NodeCuaRefresh(OnNode), Member, None, "Ask a node for a fresh report of its OS permissions.";
    "node.cua_permission_open" => NodeCuaPermissionOpen(NodeCuaPermission), Member, None, "Open an OS permission's settings pane on a node.";
    "node.cua_permission_request" => NodeCuaPermissionRequest(NodeCuaPermission), Member, None, "Have a node ask the system for an OS permission.";
    "node.retention_configure" => NodeRetentionConfigure(NodeRetentionConfigure), Member, None, "Set a machine's disk cleanup over its own settings: on its schedule or not, a sessions cap, and how long idle threads keep their work (0: off).";
    "node.storage_refresh" => NodeStorageRefresh(OnNode), Member, None, "Ask a machine to measure its Pill folder again and report what it holds and what a cleanup would free.";
    "node.gc_run" => NodeGcRun(NodeGcRun), Member, None, "Run a machine's disk cleanup now, whether or not it runs on its schedule (`dry_run`: only report what it would free): active, unpushed and resumable work is never taken.";
    "node.spotlight_configure" => NodeSpotlightConfigure(NodeSpotlightConfigure), Member, None, "Set which folders a Mac keeps out of Spotlight: on or off (off by default; off gives back all Pill excluded), folders added to those it finds, and found ones kept indexed.";
    "node.spotlight_refresh" => NodeSpotlightRefresh(OnNode), Member, None, "Ask a Mac to look at its Spotlight exclusions again, bring them to its settings and report how they stand.";
    "node.join_token" => NodeJoinToken(NodeJoinToken), Member, None, "Make a token a machine joins as a node with (`pill-node join --join-stdin`): for one machine within 15 minutes, or with `multi` for any number (or `max_uses`) within 1 or 24 hours, until revoked. Answered with the token, once, and the commands to run.";
    "node.detach_agent_managed" => NodeDetachAgentManaged(AgentNodeDetach), Member, None, "Disconnect and revoke an Agent-Managed node, from Places: its tunnel closed, the node revoked. The server itself is the integration's to delete.";
    "agent_node.attach" => AgentNodeAttach(AgentNodeAttach), Member, None, "Attach a server you made via a Cloud/VPS integration to your project: `ssh_tunnel` (it lets in the hub's key from `agent_node_list`) or `outbound_join` (answered with a join command). Asked first unless its profile allows it. Run threads there with `node:<id>`.\n\nAttach a server an agent made through a Cloud/VPS integration (a VPS, a VM, a container) as an Agent-Managed node of the calling thread's project. With `ssh_tunnel` the hub dials it over SSH with the key it keeps for the calling thread's project alone (its public half from `agent_node_list`), never the hub user's own SSH setup, puts in a `pill-node` of its release and has it join back through the tunnel: no port opened on the hub. With `outbound_join` it is answered with a one-use join command and a cloud-init snippet to run on the server. The member is asked first unless the integration profile allows Agent-Managed nodes. An Agent-Managed node is never a machine of the workspace: no place, no target picker, no `sandbox:auto` or heavy job; only threads of its project run there, each naming `node:<id>` as its own target, and no skill, MCP server or integration reaches it unless named for it.";
    "agent_node.detach" => AgentNodeDetach(AgentNodeDetach), Anyone, None, "Detach an Agent-Managed node of your project: its tunnel closed, the node revoked. Answered with whether its server is still running at its provider, to delete with the integration's CLI.";
    "skill.create" => SkillCreate(SkillCreate), Member, None, "Add a skill the hub keeps: a `slug`, a `name` and its files, `SKILL.md` among them, each as `utf8` or `base64`.";
    "skill.update" => SkillUpdate(SkillUpdate), Member, None, "Change a skill's metadata or switch. For access: `skill_set_access`.";
    "skill.put_files" => SkillPutFiles(SkillPutFiles), Member, None, "Change a skill's files in one step: `upserts` add or replace, `deletes` take out, `replace_all` makes them the whole skill.";
    "skill.set_access" => SkillSetAccess(SkillSetAccess), Member, None, "Set whose threads get a skill (`audience`) and where (`runtime`), and optionally switch it on or off.";
    "skill.delete" => SkillDelete(SkillDelete), Member, None, "Delete a skill the hub keeps. Ask the owner first (`ask_raise`) unless just confirmed.";
    "mcp_server.add" => McpServerAdd(McpServerAdd), Member, None, "Add an MCP server the hub keeps, run on its `host_node` as a `stdio` command or reached there at an `http` address; other runtimes use it through the hub. Its `access` says whose threads get it and where; left out, every project, on its host alone. Secret values are the member's to paste.";
    "mcp_server.update" => McpServerUpdate(McpServerUpdate), Member, None, "Change an MCP server's name, host node, transport, secrets, switch or access. A secret left without a new value keeps the one kept.";
    "mcp_server.set_access" => McpServerSetAccess(McpServerSetAccess), Member, None, "Set whose threads get an MCP server (`audience`) and where (`runtime`: nodes, sandboxes, VMs), and optionally switch it on or off.";
    "mcp_server.remove" => McpServerRemove(McpServerRemove), Member, None, "Remove an MCP server the hub keeps, and the secrets kept for it.";
    "mcp_server.test" => McpServerTest(McpServerTest), Member, None, "Try an MCP server the hub keeps on its host node (`initialize`, then `tools/list`) and keep what it found: its status, tool count and error. A server that is off, or whose host is offline or runs a pill.dev without the hub's MCP servers, is kept as such, saying so. What it found is the hub's to say: never send `result`.";
    "integration.connect" => IntegrationConnect(IntegrationConnect), Member, None, "Connect an integration from the catalog by its id (`github`, `aws`, `docker`), with the machine that keeps it for profiles that name none. One connection for each integration.";
    "integration.update" => IntegrationUpdate(IntegrationUpdate), Member, None, "Change a connected integration's machine, way in, vault lock or switch; only the owner sets whether threads elsewhere may reach it (`proxy_allowed`).";
    "integration.disconnect" => IntegrationDisconnect(IntegrationDisconnect), Member, None, "Disconnect an integration: its profiles, every place's access to it and every Allow once grant of it go with it, and its open access requests are answered no.";
    "integration.profile_add" => IntegrationProfileAdd(IntegrationProfileAdd), Member, None, "Add a named profile to a connected integration: account, machine keeping its sign-in (one per machine for a local tool like Docker), tier and, for a forge, clone mode. Slug is unique per integration. Signed-in profiles start unchecked and unused until `integration.profile_test` (Test connection in Settings) passes.";
    "integration.profile_update" => IntegrationProfileUpdate(IntegrationProfileUpdate), Member, None, "Change a profile's name, slug, account, server, machine, tier or Git settings. A new slug signs it out on its machines, unless Pill keeps its sign-in.";
    "integration.profile_remove" => IntegrationProfileRemove(IntegrationProfileRemove), Member, None, "Remove a profile: every place's grant of it and every Allow once grant of it go with it.";
    "integration.set_access" => IntegrationSetAccess(IntegrationSetAccess), Member, None, "Set what one place (a project, or Personal & Home) may use of one integration, whole: named profiles, each at a tier never past its own, or with `all_profiles` every profile, those added later too, at one tier. Nothing given takes its access away.";
    "integration.revoke_once" => IntegrationRevokeOnce(IntegrationRevokeOnce), Member, None, "End an Allow once grant now.";
    "integration.install" => IntegrationInstall(IntegrationInstall), Member, None, "Install a catalog integration's program on a machine (`node_id`), as its manifest pins it. Asked of the owner first.";
    "integration.profile_secret_set" => IntegrationProfileSecretSet(IntegrationProfileSecretSet), Member, None, "Keep one of a profile's secrets (`field`, its manifest name) on the profile's machine, from a secret the hub keeps (`secret_ref`); left out, the owner is asked for it. Never a secret's value.";
    "integration.profile_secret_clear" => IntegrationProfileSecretClear(IntegrationProfileSecretClear), Member, None, "Forget a profile's secrets on its machine: the `keys` named, or every one. Asked of the owner first.";
    "integration.plugin_add" => IntegrationPluginAdd(IntegrationPluginAdd), Member, None, "Add one of the owner's plugin files (`pill-plugin.json`) on one of his machines, in test: no agent uses it until it is approved. Check it first with `integration_plugin_check`. The owner's alone to answer.";
    "integration.plugin_approve" => IntegrationPluginApprove(IntegrationPluginApprove), Member, None, "Approve one of the owner's plugins in test, by its id: connected on its machine, so access can be given. The owner's alone to answer.";
    "integration.plugin_remove" => IntegrationPluginRemove(IntegrationPluginNamed), Member, None, "Remove one of the owner's plugins, by its id, with its connection and every profile, access and grant of it; its file stays. The owner's alone to answer.";
    "integration.resolve_access_request" => IntegrationResolveAccessRequest(IntegrationResolveAccessRequest), Anyone, None, "Answer a thread's request for an integration (the member, or the owner's own assistant thread acting for him): `grant_to_project` gives its place the profile (or the whole integration) at the tier asked from now on, `allow_once` lets that thread alone use it for up to 24 hours and changes no place's access, `deny` tells it no.";
    "integration.session_stop" => IntegrationSessionStop(crate::integration_sessions::IntegrationSessionStop), Member, None, "Stop a running cloud simulator, cloud browser or open vault now, from its chip: the hub stops it at its provider; a vault is locked at once.";
    "integration.suggest_dismiss" => IntegrationSuggestDismiss(IntegrationSuggestDismiss), Member, None, "Not now on a Connect card in a thread: the integrations it offers are not suggested in that thread again. Kept on the thread alone: no message is written and no turn starts.";

    "token.revoke" => TokenRevoke(OnEnrollment), Member, None, "Revoke a join or pairing token at once: nothing more joins with it.";
    "sandbox_provider.add" => SandboxProviderAdd(SandboxProviderAdd), Member, None, "Add a sandbox provider: an integrated one by its id with the name of its kept secret, or a CLI plugin on the Pill Sandbox Plugin API by its path, which must answer `describe` first. Only the fields it reports are shown.";
    // Its tool says the first paragraph alone, to stay within its 2 KB; a
    // call's label is read from the second (`hub::tools::label_in`).
    "sandbox_provider.update" => SandboxProviderUpdate(SandboxProviderUpdate), Member, None, "Change a sandbox provider: its name, kept secret, whether heavy jobs go to it, its limits (`max_sandboxes`, `max_threads`, `max_jobs`, `overflow`, minute budgets), its `routing` and its Linux max job size (`max_size`, `max_vcpu`, `max_ram_gb`: owner approves in Inbox).\n\nChange a sandbox provider in place: its name, the kept secret it is given (a new key pasted in Settings replaces the old one, which the hub drops), whether every heavy job goes to it (`use_for_heavy_jobs`), its limits (`max_sandboxes`, `max_threads`, `max_jobs`, `overflow`, minute budgets), whether only jobs that name it run there (`routing`: `pinned_only`, for `pinned_for_s` seconds or until turned off), and the most one Linux heavy job may ask for (`max_size`, `max_vcpu`, `max_ram_gb`: always the owner's to approve, in Inbox). While one or more providers take heavy jobs, every thread is told each turn to run them there and never on its own machine.";
    "sandbox_provider.reorder" => SandboxProviderReorder(SandboxProviderReorder), Member, None, "Put the sandbox providers in a new order: `providers` names every provider once, first to last, and the `_at_once` limits hold across them. A heavy job with no provider named goes to the first one that takes heavy jobs, and when it cannot take the job (out of capacity, paused, unreachable) fails over to the next, in this order; never to the thread's own machine.";
    "sandbox_provider.remove" => SandboxProviderRemove(OnSandboxProvider), Member, None, "Remove a sandbox provider. Its sandboxes are left as they are, and the key the hub kept for it alone is dropped from the key store.";
    "sandbox.stop" => SandboxStop(SandboxStop), Member, None, "Stop a sandbox of a provider that offers it: a thread's sandbox checkpoints before sleeping; a job's sandbox stops at the provider without syncing (and is erased if created without background snapshots). With `kill`, it is destroyed now: a job in it ends and unsynced work is lost.";
    "sandbox.wake" => SandboxWake(SandboxWake), Member, None, "Wake a sleeping sandbox of a provider that can wake a stopped one: a thread's sandbox is reached again and ready for its next turn.";

    "hub.local_node" => HubLocalNode(HubLocalNode), Hub, None, "The node the hub runs on its own machine, once paired. The place that is the hub's machine runs its threads on it, and only while that place is on.";
    "hub.moved" => HubMoved(HubMoved), Hub, None, "The hub started at the address a move was under way to, or with the move's token: the move is done. The machine it left stays a node, no longer the hub's, when the move kept it; otherwise that node is paused or switched off. Refused on a demoted copy. At any other address nothing changes.";
    "hub.node_joined" => HubNodeJoined(NodeJoined), Hub, None, "A machine joined with a node token the hub checked: it is paired as a node, the token counts one use, and a single-use one is spent.";
    "hub.device_joined" => HubDeviceJoined(DeviceJoined), Hub, None, "A screen paired with a pairing link the hub checked: it is paired as the device of the member who made the link, and the link is spent.";
    "hub.pairing_requested" => HubPairingRequested(PairingRequested), Hub, None, "A screen showed a pairing link the hub checked: it waits, for three minutes at most, for a member to approve or deny it, and the link is held for it so no other screen uses it.";
    "hub.review_pairing" => HubReviewPairing(ReviewPairing), Hub, None, "A hub started in review mode says its reviewer pairing link: up to `max_uses` screens over `days` days, each paired at once as `member` (no owner), with nobody asked. A link said before with another token is revoked. With no `digest` (a hub not in review mode), every reviewer link is revoked.";
    "hub.pairing_ended" => HubPairingEnded(PairingEnded), Hub, None, "A pairing request nobody answered in time, or whose screen went away: it is not let in, and its link is revoked. With `gone: true` (the screen never took its token), one approved already has its device revoked, unless that device has connected since, is the last one paired, or was approved before the hub kept when a device was last seen.";
    "hub.device_seen" => HubDeviceSeen(DeviceSeen), Hub, None, "A paired device connected to the hub, left it, or is still in use there: when it was last seen moves on, never back.";
    "hub.node_seen" => HubNodeSeen(NodeSeen), Hub, None, "A paired machine connected to the hub, left it, or is still connected there: when it was last seen moves on, never back.";
    "hub.connection_found" => HubConnectionFound(ConnectionFound), Hub, None, "What the hub found at start, or when it was asked to look again (`refresh`): its machine's name and system, its loopback address and its address on the tailnet. A hub that was turned off runs again at its start.";
    "hub.node_reported" => HubNodeReported(NodeReported), Hub, None, "What a node said of its machine when it connected: its system.";
    "hub.node_vm_reported" => HubNodeVmReported(NodeVmReported), Hub, None, "What a node said of its Isolated VM: whether its machine can run one (and if not, why), what runs it, and the VMs it has now, running or asleep.";
    "hub.node_cua_reported" => HubNodeCuaReported(NodeCuaReported), Hub, None, "What a node said of its computer use: whether its machine has the bundled driver and it runs, who the OS charges its permissions to, how they stand, and who holds the desktop.";
    "hub.node_storage_reported" => HubNodeStorageReported(NodeStorageReported), Hub, None, "What a node said its folder holds: by kind and by harness, what a cleanup would free, the disk's free space, and its last cleanup.";
    "hub.node_spotlight_reported" => HubNodeSpotlightReported(NodeSpotlightReported), Hub, None, "How a Mac said its Spotlight exclusions stand: whether it can exclude folders, each folder and its state, and when it looked.";
    "hub.fleet_progress" => HubFleetProgress(crate::fleet::FleetProgress), Hub, None, "How the hub's rollout stands: its wave, rolling, halted by the circuit breaker (and why) or done, and its nodes counted by state.";
    "hub.fleet_auto_start" => HubFleetAutoStart(crate::fleet::FleetAutoStart), Hub, None, "The hub starts a rollout of the update it found, as the workspace's auto-update allows: checked again against the workspace row before it starts.";
    "hub.update_checked" => HubUpdateChecked(crate::fleet::UpdateChecked), Hub, None, "What the hub found when it looked for a release on its channel: a newer one it verified, or none, and the version it runs.";
    "hub.desktop_update" => HubDesktopUpdate(crate::fleet::HubDesktopUpdate), Hub, None, "Where the update of the desktop app that runs the hub stands: downloading, ready to go in at a restart, or why it did not go; none while there is nothing to say. How far a download has come moves nothing.";
    "hub.sandbox_counted" => HubSandboxCounted(SandboxCounted), Hub, None, "How many sandboxes a provider has active, as the hub last read it.";
    "hub.sandbox_described" => HubSandboxDescribed(SandboxDescribed), Hub, None, "What a provider's plugin says of itself now (`describe`), as the hub last read it: the fields it reports and what its sandboxes can do. Skipped when they are those already; its setup page and plan are left as they are.";
    "hub.sandbox_paused" => HubSandboxPaused(SandboxPaused), Hub, None, "Which sandbox providers the hub takes as paused by their operator now, every one: said at each start and as that changes. Skipped when the workspace says those already; one it does not have is left out.";
    "hub.sandbox_routing_expire" => HubSandboxRoutingExpire(SandboxRoutingExpire), Hub, None, "A pinned-only sandbox provider's time is up: it takes every heavy job again. Skipped when it has no end, was given more time meanwhile, or is normal already.";
    "hub.sandbox_status" => HubSandboxStatus(SandboxStatusSet), Hub, None, "A running turn's cloud sandbox is being made (`starting`), woken (`waking`) or given a newer `pill-node` (`updating`) before the turn reaches it, or no longer is (`status` left out). Skipped for a turn that is not the thread's running one.";
    "hub.turn_sandbox_wait" => HubTurnSandboxWait(TurnSandboxWait), Hub, None, "A running turn that reached no cloud sandbox yet, as no more may be awake now: it waits in the queue for room, its place in it kept, and frees its role's room.";
    "hub.sandbox_admit" => HubSandboxAdmit(OnThread), Hub, None, "Room was kept for the cloud sandbox a waiting thread needs: its turn starts now, unless something else holds it.";
    "hub.lease_wait" => HubLeaseWait(LeaseWaitSet), Hub, None, "A running turn waits for its harness's account to be leased (every account at its quota, the broker unreachable, or none free now), with when the hub asks again, or no longer does (`wait` left out). Skipped for a turn that is not the thread's running one, or when it says that already.";
    "hub.legacy_asks_first" => HubLegacyAsksFirst(NoArgs), Hub, None, "Said at each start: every role's own `asks_first` of `escalated` written before a role's setting was optional (always written then, and never a member's choice) is cleared, so the role follows System > Approvals. Done once per record; a role set to `escalated` after that keeps it.";
    "hub.servers_let_go" => HubServersLetGo(NoArgs), Hub, None, "Said at each start: every thread whose row still names an Agent-Managed server that refuses its work (as the machine it lives on, its own target or a folder there it may read), written before a move let go of them or left so as the server's project or a wall changed, lets go of it as a move would, its background work there with it. One whose turn runs there keeps all of it until that turn ends. The events never name the server; skipped where there is none.";
    "hub.legacy_joined_at" => HubLegacyJoinedAt(NoArgs), Hub, None, "Said at each start: every discussion an agent or the hub opened whose last turn a member's message took (`turn_by` a member) and that has no `joined_at`, a row from before `joined_at` was kept, is given it, as of when its last turn ended (else its last activity, else now), so a list that reads the row cut to what it draws (no `turn_by` at rest) lists it among the member's Discussions as the hub does. Done once per record (`Workspace::threads_joined_at_settled`, set on a new workspace); skipped after, or with no workspace yet.";
    "hub.threads_relined" => HubThreadsRelined(ThreadsRelined), Hub, None, "Said at a start that read some threads' last lines again from their transcripts, where an older hub had kept a wrong one: each row is marked changed, nothing on it, so a client that has it already is sent it with the line as it is now. A thread that is gone is passed over; no event is written. Skipped when none is left.";
    "hub.antigravity_broker" => HubAntigravityBroker(AntigravityBroker), Hub, None, "Whether the hub is told of pill-router's grant broker, said at each start. With one, Antigravity's account is leased from it turn by turn: one sign-in row marked `leased`, with no credential, serving Antigravity's models; without, that row is removed as an account is. While the workspace's pill-router leases Antigravity's account itself and Antigravity is put on it, no row is made and one made before is removed: Antigravity has one account, pill-router's.";
    "hub.demoted" => HubDemoted(HubDemoted), Hub, None, "The snapshot a move goes with was made: this copy is demoted and paused in one step. It names where the hub went and the export, takes no member command, lets no node or screen in and starts no turn.";
    "hub.turn_wanted" => HubTurnWanted(TurnWanted), Hub, None, "A thread asks for a turn. It starts if its place and its role have room and its model is up; otherwise it waits in the queue. A thread with an open ask that blocks it takes no turn. Asked only to move up (`move_up_only_if_queued`), a thread waiting in the queue is moved up and one that no longer waits is refused, never started or queued again. Asked so for no person (`person_waiting` false), it is not moved: its order in the queue stays, and the queue is weighed again, so it starts if a place has room.";
    "hub.turn_begun" => HubTurnBegun(TurnBegun), Hub, None, "A thread's node began a turn by itself, which the record did not start. It starts as `hub.turn_wanted` would; where room is all it lacks (its role or its place at `at_once`), it is let in over that room and counted, so what waits behind it waits until the count is under the limit again. A paused hub, project, place or node, a model that is not up, work out of reach or an ask that blocks it still keep it out, as for any turn.";
    "hub.helper_wanted" => HubHelperWanted(HelperWanted), Hub, None, "A harness wants to start a helper from a thread. The helper's row is made under its parent and its first run starts, if its role may do no more than its parent's and its role and place have room; otherwise it is refused with the reason and no row is left. A later task for a helper that is there is asked for the same way: it starts, or waits in the queue until there is room. In a harness that runs nothing without a model, a helper naming none gets its parent's (in that harness) or the workspace default where it runs there, or is refused naming the models it runs.";
    "hub.turn_started" => HubTurnStarted(TurnStart), Hub, None, "Where a turn the queue let in runs: its node, its harness and its model, which the thread's row takes, and for a turn in a cloud sandbox of its own the sandbox's provider (kept only where the thread's target, or a contact's pin, allows it). Skipped for a turn that is not the thread's turn now.";
    "hub.turn_taken" => HubTurnTaken(OnTurn), Hub, None, "The node or sandbox a running turn was sent to has begun it: the thread's harness session is launched where that turn was placed, so one placed isolated makes the session known to be. Until then a session is not: a start that fails on the way may leave the harness from before up, on the machine. Skipped for a turn that is not the thread's running one, one not placed isolated, or a session known to be already.";
    "hub.turn_stranded" => HubTurnStranded(TurnStranded), Hub, None, "A running turn was let in at a place whose machine is away, and every other place it may run at, each on a connected machine, is full. It waits in the queue again, in the order it had there, and the first of those places with room takes it. Skipped for a turn that is not the thread's running one, or one at another place by now.";
    "hub.turn_ended" => HubTurnEnd(TurnEnd), Hub, None, "A turn ended, and how: completed, interrupted or failed, with the reason. Room appears for the first in the queue. An end for a turn that is not the thread's turn now changes nothing, so a late report never ends a newer turn.";
    "hub.turn_cut" => HubTurnCut(TurnCut), Hub, None, "A turn was cut short by a crash where it ran. It ends as interrupted with the reason, the asks raised in that turn that block the thread and its harness's own requests are withdrawn with that reason (a non-blocking ask of pill's stays open), and a turn is wanted again for whom the cut one was, which the queue admits like any other; a thread waiting in the queue for a resource wants it only once that wait is over, still for the member when the cut turn was his, in the turn that takes its carry-on.";
    "hub.progress" => HubProgress(TurnProgress), Hub, None, "What a running turn last did: its last line, the time and number of its last piece, and its context in use. At most once a second for a thread.";
    "hub.check_in_scored" => HubCheckInScored(CheckInScored), Hub, None, "A project's check-in turn ended: its scorecard (time taken, tool calls and reads, free role slots before and after, items placed, released and closed, asks raised) is kept on the project, the last ten.";
    "hub.sandbox_job_failed" => HubSandboxJobFailed(SandboxJobFailed), Hub, None, "One of a project's sandbox jobs failed: kept on the project (the last ten), and three within 15 minutes open a micro check-in with its Hive, at most once every 15 minutes.";
    "hub.thread_holds_work" => HubThreadHoldsWork(ThreadHoldsWork), Hub, None, "Whether a thread's harness holds background work now (commands or tool calls left running, or agents of its own), as its node said. Its work ending starts its auto-settle inactivity again.";
    "hub.turn_abandoned" => HubTurnAbandoned(TurnAbandoned), Hub, None, "A thread's last turn, ended for now (interrupted) as its message waited for its cloud sandbox and never began, is given up for good: its sandbox stayed away past its time to live. It is told again as failed with the reason, so a parent waiting on it as a helper and a routine whose turn it was hear it failed. Skipped unless the thread is at rest and that turn is its last, ended interrupted.";
    "hub.thread_compacted" => HubThreadCompacted(HubThreadCompacted), Hub, None, "A thread's context was compacted where it runs: its tokens before and after, and what set it off. The thread's context in use is the after.";
    "hub.session_rotation" => HubSessionRotation(SessionRotationStep), Hub, None, "A step of a thread's session rotation: nudged to rotate, due to rotate, or a fresh session started.";
    "hub.nudged" => HubNudged(OnTurn), Hub, None, "A running turn made no progress for its Stuck if silent for (its role's, else its project's) and was nudged.";
    "hub.registry_nudged" => HubRegistryNudged(RegistryNudged), Hub, None, "The hub reminded a thread its registration is stale (or missing) in the message its next turn starts with: the reminder is stamped so it is not repeated within the hour.";
    "hub.delegation" => HubDelegation(Delegation), Hub, None, "What the hub observed of delegated work: a thread's turn settled with what it verifiably left behind, a waited thread is blocked, or a parent's wait on its threads timed out.";
    "hub.stuck" => HubStuck(OnTurn), Hub, None, "A nudged turn stayed quiet. The thread's claims are released and each item it held is stuck, with the cause in words.";
    "hub.turn_ended_unnamed" => HubTurnEnded(OnThread), Hub, None, "Kept until the hub names its turns: ends whatever turn the thread has now, as completed.";
    "hub.answer_used" => HubAnswerUsed(AnswerUse), Hub, None, "An answer is about to be acted on. Refused if what it was given on has moved, or it was already used.";
    "hub.queued_sent" => HubQueuedSent(QueuedOne), Hub, None, "A queued message was delivered to its thread.";
    "hub.directed_step" => HubDirectedStep(DirectedStep), Hub, None, "A thread's integration setup step the hub ran at once, as the member, on his direct instruction its turn carried: the record keeps its `setting.changed` line, saying which thread, who asked, the thread he asked in and how far down his word was carried.";
    "hub.steer_folded" => HubSteerFolded(SteerFolded), Hub, None, "Messages sent into a thread's turn that did not reach it (its turn had ended, or its node could not take them) wait in its queue: ahead of what was queued after them, behind the message its running turn took and those folded before. One the hub puts back (`front`) goes first, ahead of everything that waits; one that failed before its harness could answer it (`failed`) waits under an id of its own, and nothing later joins it. The hub's own carry-on put back first for a member's turn cut short while it waited for a resource (`hub.turn_cut`) is that turn's carry-on: the message it waits as, or joins, is the one whose turn goes on as his. Skipped for an archived thread.";
    "hub.steer_queued_channels" => HubSteerQueuedChannels(SteerQueuedChannels), Hub, None, "Messages lines brought that wait in a thread's queue are steered into the turn its node has just taken, as if each came while it ran: never one queued in the app or by the hub, an agent or a routine, one folded back, put back after its turn failed or still held, a member's while a workspace routine holds the thread off channels, nor one behind such a message of the same sender. Skipped when no turn runs, the turn named is not the one that runs, it tries again a message put back after its turn failed, or nothing such waits.";
    "hub.account_learned" => HubAccountLearned(AccountLearned), Hub, None, "What an answer showed about an account: it cannot serve a model for now, it is limited, or its credential was refused. An account that needs signing in again raises one ask, not one per thread.";
    "hub.account_read" => HubAccountRead(AccountRead), Hub, None, "What an account's provider reported: its plan, its limits and its saved resets.";
    "hub.reset_spend" => HubResetSpend(AccountSpendReset), Hub, None, "The hub spends a saved reset the member let it spend when best, at the time its plan says.";
    "hub.sign_in_result" => HubSignInResult(SignInResult), Hub, None, "How a sign-in ended once the provider had what was handed in: the account is signed in, or it failed and why.";
    "hub.api_provider_tested" => HubApiProviderTested(ApiProviderTested), Hub, None, "How an API provider's key fared when the hub tried it at its base URL.";
    "hub.pill_router_synced" => HubPillRouterSynced(HubPillRouterSynced), Hub, None, "How pill-router answered when the hub looked, and the models it routes: merged, a member's choice of each kept.";
    "hub.models_discovered" => HubModelsDiscovered(ModelsDiscovered), Hub, None, "The models an account's subscription or provider listed, merged into its catalog, or why they could not be read.";
    "hub.harness_models_discovered" => HubHarnessModelsDiscovered(HarnessModelsDiscovered), Hub, None, "The models a harness signed in on a node's own machine listed (Muse, ChatGPT or Claude): added, their efforts and limits kept, and those it no longer lists removed. A model a member, an account or pill-router keeps is never taken over.";
    "hub.thread_bound" => HubThreadBound(ThreadBound), Hub, None, "A thread was put on an account, or moved to another.";
    "hub.recalled" => HubRecalled(Recalled), Hub, None, "Memory answered a question the member or a thread asked: the question, who asked, the answer and what it came from, kept and listed newest first.";
    "hub.source_read" => HubSourceRead(SourceRead), Hub, None, "What the hub found when it read a folder of past sessions: how many it holds, how many are indexed, how many the hub holds whole (`ingested`), how many its node could not read whole (`unreadable`) and how many of its folders it could not open (`unreadable_folders`), and whether it is indexing, ready, offline or failed, with the reason.";
    "hub.model_state" => HubModelState(ModelStateSet), Hub, None, "What the hub found when it probed a model or looked at its accounts: up, down, limited, sign-in needed, or off.";
    "hub.run_started" => HubRunStarted(RunStart), Hub, None, "A routine's run starts: due, asked for, or set off by an event. Refused while one runs, within a minute of its last start, for an event a routine's run made, for a routine off or proposed unless asked, and through a connection not yet `ok` unless in test.";
    "hub.run_ended" => HubRunEnded(RunEnd), Hub, None, "A routine's run ended: ok or failed, with its counts, a one-line summary, the items it touched and where it stopped. A run past ten minutes ends as failed, cut.";
    "hub.run_missed" => HubRunMissed(RunMissed), Hub, None, "A slot a routine could not run, with why.";
    "hub.run_held" => HubRunHeld(RunHeldBack), Hub, None, "A routine's run fell due while one of its waits was open: it is held, not skipped, and runs once when the waits clear. Ticks missed while held make that one run.";
    "hub.routine_trigger_event" => HubRoutineTriggerEvent(RoutineTriggerEvent), Hub, None, "A record event an `on` routine names, or a line its watcher printed, sets it off. Refused for an event a routine's run made. Within its debounce, or while a run goes, events fold into one run that starts once the debounce is out (or are dropped when it does not coalesce). In its quiet hours, over its wakes for the day, or while the task from its last run is open when it skips then, it is skipped. With a gate the run waits for `hub.routine_gate_finished`; a script waits for `hub.routine_script_finished`.";
    "hub.routine_gate_finished" => HubRoutineGateFinished(RoutineGateFinished), Hub, None, "A run's gate ended: triggered, the routine goes ahead with what the gate printed; skipped, the run ends `skipped`, wakes nobody and uses no wake; an error fails the run. One flagged `infra` (its node or the hub failed it) is kept `failed` but never counts toward failures in a row, its runs or its limits, and wakes nobody, unless already past its stage's cut.";
    "hub.routine_script_finished" => HubRoutineScriptFinished(RoutineScriptFinished), Hub, None, "A run's script ended: exit 0 ends it `ok`; anything else fails it, and wakes whom its `on_error` names, outside its quiet hours. One flagged `infra` (its node or the hub failed it) is kept `failed` but never counts toward failures in a row, its runs or its limits, and wakes nobody, unless already past its stage's cut.";
    "hub.routine_watch_state_changed" => HubRoutineWatchStateChanged(RoutineWatchStateChanged), Hub, None, "How a routine's watcher stands: starting, running, failed or stopped. Failures back off; five within five minutes of the first and it has crashed: the routine turns off and asks.";
    "assistant.contact.approve" => AssistantContactApprove(crate::assistant::ContactApprove), Anyone, None, "Approve a waiting request (a new 1:1 sender or a group) as a contact on its line: Read only, Trusted, or Fine-tune with explicit capabilities, and where it runs. Held messages go to its new conversation. The owner or their assistant (an SMS: the owner).\n\nApprove a waiting request (a new 1:1 sender or a group) as a contact on its line: Read only, Trusted, or Fine-tune with explicit capabilities, and where it runs (a target from Places; left out, the safest isolated one). Its held messages are released to its new conversation, which runs only where it runs. A request a pre-approval may be is approved by it only with `confirm_preapproval` (`preapproval`: which), and where it runs being gone, only with another `runs_at` beside `preapproval`. The owner or their assistant; one that lets an SMS in as someone's who does more than chat, the owner alone.";
    "assistant.contact.set_tier" => AssistantContactSetTier(crate::assistant::ContactSetTier), Anyone, None, "Change a contact's access: Read only, Trusted (each a fixed preset), Fine-tune with explicit capabilities (auto-reply, public lookups, memory off/read/store/read and store, run tools, agent-to-agent), or Blocked. A preset with other capabilities is refused. The owner or their assistant.";
    "assistant.contact.update" => AssistantContactUpdate(crate::assistant::ContactAssistantUpdate), Anyone, None, "Change a contact's name, where it runs (a Places target), linked agent or addresses, name a group's people (`member_names`), or let in SMS in their name (`sms`; on: the owner alone). The owner or their assistant.";
    "assistant.contact.block" => AssistantContactBlock(crate::assistant::ContactBlock), Anyone, None, "Block a contact or a waiting request: what they send is dropped quietly, nothing answered or stored. The owner or their assistant.";
    "assistant.contact.add_owner_line" => AssistantContactAddOwnerLine(crate::assistant::OwnerLineAdd), Anyone, None, "Add one of the owner's own handles (You) on a line: what he sends from it reaches his assistant. He may be You on any number of lines. The owner alone.";
    "assistant.contact.remove_owner_line" => AssistantContactRemoveOwnerLine(crate::assistant::OwnerLineRemove), Anyone, None, "Remove one of the owner's own handles (You) on a line. The owner alone.";
    "assistant.contact.preapprove" => AssistantContactPreapprove(crate::assistant::PreapprovalCreate), Anyone, None, "Pre-approve someone on one line (never all lines) before they write: their handle as that line takes it and/or a name hint, a note, an expiry, access and where it runs. By name only it grants nothing: their first message waits for the owner to confirm the handle. The owner or their assistant.\n\nPre-approve someone on one line (never all lines) before they write: their handle as that line takes it (iMessage: phone or Apple ID; WhatsApp: phone; Telegram: @username; Email: address) and/or a name hint, a note, an expiry, and the same access and where-it-runs as an approved contact. A name-only pre-approval never grants anything by itself: their first message waits for the owner to confirm the handle. The owner or their assistant.";
    "assistant.contact.update_preapproval" => AssistantContactUpdatePreapproval(crate::assistant::PreapprovalUpdate), Anyone, None, "Change a waiting pre-approval: handle (a new one lifts Not them), name, note, expiry, access or place; null clears first 4. The owner or their assistant.";
    "assistant.contact.revoke_preapproval" => AssistantContactRevokePreapproval(crate::assistant::OnPreapproval), Anyone, None, "Revoke a waiting pre-approval. The owner or their assistant.";
    "assistant.request.reply_once" => AssistantRequestReplyOnce(crate::assistant::RequestReplyOnce), Anyone, None, "Send one reply to a waiting sender without approving them: they stay waiting. The owner or their assistant.";
    "assistant.request.dismiss_match" => AssistantRequestDismissMatch(crate::assistant::RequestDismissMatch), Member, None, "Say a waiting sender is not the person a pre-approval names (Not them): the match goes, and that pre-approval, until given a new handle, never lets them in by itself. Said of an SMS alone, it holds for SMS alone. The pre-approval stays waiting.";
    "assistant.request.reveal" => AssistantRequestReveal(crate::assistant::RequestReveal), Member, None, "Show one held attachment from a waiting sender: the owner's explicit choice. Until then it is never fetched or shown; once chosen the hub fetches it through the line's plugin into quarantine.";
    "assistant.policy.set_unknown" => AssistantPolicySetUnknown(crate::assistant::PolicySetUnknown), Anyone, None, "Set what happens to messages from unknown senders, 1:1 and groups alike: hold them and text the owner a fixed notice (quiet hours, bundling; no agent is told), hold in Requests (optional daily digest), or ignore. Never answered. `owner_sms`: SMS from the owner's own number counts as theirs, else is held; left out, unchanged. The owner or their assistant; `owner_sms` on: the owner alone.";
    "assistant.line.update" => AssistantLineUpdate(crate::assistant::LineUpdate), Anyone, None, "Change a line's own unknown-sender policy over the default, or pause it. `debounce` (none, 1.5s, 2s waiting while typing, 5s): only for a line with no plugin, others wait as their plugin's manifest says (`channels_catalog`). The owner or their assistant.";
    "assistant.routine.upsert" => AssistantRoutineUpsert(crate::assistant::RoutineUpsert), Anyone, None, "Make or change an Assistant routine owned by one person: You, or one approved contact (their agent included). Any other routine: `routine_propose`. It runs where its owner runs, with its owner's tier and memory. The owner or their assistant.";
    "assistant.routine.toggle" => AssistantRoutineToggle(crate::assistant::RoutineToggle), Anyone, None, "Turn an Assistant routine on or off. The owner or their assistant.";
    "assistant.a2a.send" => AssistantA2aSend(crate::assistant::A2aSend), Anyone, None, "Send an agent-to-agent message to the owner's assistant: a request you cannot do yourself (reading his messages or email, his Mac, spending), a spend or approval (always routed here), a handoff you were asked for, or an urgent alert. Not for other projects: Hives coordinate directly, and a project's thread asks its own Hive. The assistant decides what to do.\n\nSend an agent-to-agent message to the owner's assistant: a request for something you cannot do yourself (reading his messages or email, his Mac, spending), a spend or approval (always routed here, never per contact), a handoff you were asked for, or an urgent alert you raise yourself. The owner's assistant decides whether to handle it, answer you, or tell the owner; it is never passed straight to him. It is not for coordinating with another project of the workspace, which is internal: a project's Hive coordinates with another project's Hive directly (`thread_ask_peer`, `thread_send`, `discussion_create`), and a project's own thread asks its own Hive (`ask_raise`). Any task, job, discussion or thread may send; a contact's agent only where agent-to-agent is on for them. The owner's assistant may also send to them.";
    "assistant.a2a.reply" => AssistantA2aReply(crate::assistant::A2aReply), Anyone, None, "The owner's assistant records its decision on an agent-to-agent message: `handled` (silently), `replied` (answered to its sender), or `escalated` (a record only, never sent to the owner: tell him with `channel_send`). The owner or their assistant.";
    "assistant.subscription.upsert" => AssistantSubscriptionUpsert(crate::assistant::SubscriptionUpsert), Anyone, None, "Have the owner's assistant watch a task, a project's tasks, a thread, a discussion, a job, or the Inbox, with what to watch for. Only what its reach sees. The owner or their assistant.";
    "assistant.subscription.remove" => AssistantSubscriptionRemove(crate::assistant::OnSubscription), Anyone, None, "Stop the owner's assistant watching something. The owner or their assistant.";
    "assistant.audit.undo" => AssistantAuditUndo(crate::assistant::AuditUndo), Anyone, None, "Undo one change to the assistant's people, lines or rules, as one change of its own. Refused when what it changed has changed again since. The owner or their assistant.";
    "assistant.note.write" => AssistantNoteWrite(crate::assistant::AssistantNoteWrite), Anyone, None, "Keep a short note for the conversations sharing the assistant's hive mind: `owner_only`, `trusted_circle` or `with_owner` (one contact). `supersedes` replaces an active note of the same scope (a contact's: one it wrote or kept with it). The owner, their assistant, or a contact's conversation within its hive mind.";
    "assistant.note.resolve" => AssistantNoteResolve(crate::assistant::AssistantNoteResolve), Anyone, None, "Settle an active shared assistant note: done with, it is told no more. The owner, their assistant, or a contact's conversation for a note it wrote or one kept with its own contact.";
    "hub.assistant_revealed" => HubAssistantRevealed(crate::assistant::RequestRevealed), Hub, None, "A held attachment the owner chose to see was fetched by its line's plugin into quarantine: its stored attachment.";
    "hub.line_counted" => HubLineCounted(crate::assistant::LineCounted), Hub, None, "Messages that went out on a line, counted in its traffic.";
    "hub.assistant_attached" => HubAssistantAttached(crate::assistant::AssistantAttached), Hub, None, "A file a released sender's held message carried was fetched where their assistant runs: it is put on their conversation, beside the message it came with.";
    "hub.assistant_flush" => HubAssistantFlush(crate::assistant::AssistantFlush), Hub, None, "The hub's minute tick: the owner is told of new senders held back by quiet hours or bundling once those end, without waiting for another to write. The hub texts him the notice itself; no thread is told.";
    "hub.git_account_checked" => HubGitAccountChecked(GitAccountChecked), Hub, None, "How a Git account was found: its CLI signed in on its node, or its secret good.";
    "hub.pr_checked" => HubPrChecked(PrChecked), Hub, None, "A pull request as the forge has it now: its state, its checks with their failing lines, and its reviews.";
    "hub.channel_received" => HubChannelReceived(ChannelReceived), Hub, None, "A message a channel received, in words. From the member on his assistant line it goes to his assistant thread; from a contact with that address on the channel, to the open thread that wrote to them there last, else their conversation there. The thread answers with `channel.send`; nothing it ends a turn with is sent.";
    "hub.integration_ask" => HubIntegrationAsk(IntegrationAsk), Hub, None, "Several integrations of one kind could serve a thread, none scoped closer than another: the record asks the member once, on the thread, which it uses. A new one of the kind is asked about again.";
    "hub.integration_request_access" => HubIntegrationRequestAccess(IntegrationRequestAccess), Hub, None, "A thread asks for an integration, or one profile of it, its place cannot use: the record keeps the request with the thread's own place and a tier never past the profile's own, for the member to answer.";
    "hub.ask_secret_lease_status" => HubAskSecretLeaseStatus(AskSecretLeaseStatus), Hub, None, "A `secret_lease` part's vault lock or lease moved on (unlocked, locked, minted, used, expired, revoked): kept on the part, never a secret's value.";
    "hub.ask_unlock_kind" => HubAskUnlockKind(AskUnlockKind), Hub, None, "The vault item a waiting `vault_unlock` part names was saved as another kind: the part says that one from now on.";
    "hub.ask_spend_status" => HubAskSpendStatus(AskSpendStatus), Hub, None, "A payment provider's request an ask's spend part names moved on (Stripe Link's spend request): its status and step-up kept on the part; approved, it is answered yes, denied, expired or cancelled, no, through the provider, and the asker is woken.";
    "hub.integration_profile_checked" => HubIntegrationProfileChecked(IntegrationProfileChecked), Hub, None, "How a profile's sign-in was found: signed in, signed out, locked, or a machine's permission taken back.";
    "hub.integration_grants_expire" => HubIntegrationGrantsExpire(IntegrationGrantsExpire), Hub, None, "End every Allow once grant past its time, or whose thread is archived or gone.";
    "hub.retention_purge" => HubRetentionPurge(RetentionPurge), Hub, None, "What the record keeps of a retention-bound integration's data goes: every wiki page, revision, board message and decision a thread wrote after calling it (with that profile, or none, when one is named; taken in at or before `before`, when set) is tombstoned in place and leaves every search and Memory, with the Assistant's memory of the threads named. Counts only in its event.";
    "hub.integration_migrate_proxy_default" => HubIntegrationMigrateProxyDefault(IntegrationMigrateProxyDefault), Hub, None, "Said at each start: connected integrations are reachable from other machines and sandboxes by default (`#26009`). No connection is written: one its owner said nothing of reads as on, and one its owner turned off (`proxy_allowed: false`) stays off. The connections the hub names (`turned_on`: enabled, nothing said, unreachable from elsewhere before) and those kept off go in one `SettingChanged` entry, only when it names any. Done once per record (`Workspace::integrations_proxy_default_migrated`, set on a new workspace); skipped after, or with no workspace yet.";
    "hub.integration_migrate_git" => HubIntegrationMigrateGit(IntegrationMigrateGit), Hub, None, "Move every Git account not moved yet to a profile of its forge's integration, with the places that reach it or bind its repositories: nothing of the account is lost, and a second run changes nothing.";
    "hub.integration_sync_catalog" => HubIntegrationSyncCatalog(IntegrationSyncCatalog), Hub, None, "Said at a start that finds a connected built-in whose manifest changed: its connection and profiles brought to what the manifest says now (its tier, its levels, no machine for a hosted server, no way in it no longer names), and every level given past those offered held down. Said too as the owner updates a plugin of his own in place (`plugin_sha256`): that connection's levels alone; no other of his plugins is ever touched. A second run changes nothing, but an update is said each time.";
    "hub.integration_session_upsert" => HubIntegrationSessionUpsert(crate::integration_sessions::IntegrationSessionUpsert), Hub, None, "A metered integration session the hub saw start (a cloud simulator, a cloud browser, a vault opened for a while), or saw again: kept so it outlives a restart and every screen sees it. Never a secret or a CDP address.";
    "hub.integration_session_heartbeat" => HubIntegrationSessionHeartbeat(crate::integration_sessions::IntegrationSessionHeartbeat), Hub, None, "Something was done with a running integration session: its idle time starts again.";
    "hub.integration_session_stop" => HubIntegrationSessionStop(crate::integration_sessions::IntegrationSessionEnd), Hub, None, "A step of an integration session's stop as the hub takes it: stopping, then stopped, reaped (by its idle or hard limit, or its thread's end) or teardown_failed (its provider did not take it, said scrubbed).";
    "hub.integration_vault_lock" => HubIntegrationVaultLock(crate::integration_sessions::IntegrationVaultLock), Hub, None, "A vault opened for a while is locked again, and the session that kept it open ends.";
    "hub.reply_sent" => HubReplySent(ReplySent), Hub, None, "Kept for records that hold it: a turn's answer was marked sent on the channel its thread replies on. The hub no longer sends what a turn ends with; a thread sends with `channel.send`.";
    "hub.channel_delivered" => HubChannelDelivered(ChannelDelivered), Hub, None, "A message recorded as sent on a channel (`channel.send`) went out, all of it: said on the thread that sent it.";
    "hub.channel_send_failed" => HubChannelSendFailed(ChannelSendFailed), Hub, None, "A message recorded as sent on a channel (`channel.send`) did not go out in full: how many went out of how many, the ones that did not, and why, on the thread that sent it. When none went out, what the send noted of its recipient is undone.";
    "hub.plugin_built_in" => HubPluginBuiltIn(PluginInstall), Hub, None, "A plugin shipped with pill.dev, installed or brought to the version this hub ships, with its manifest's permissions and what it offers (whom it reaches, its kinds of address, its voices, what it does in each kind of conversation and the parts it sends): brought up to date when those change, its manifest the same.";
    "hub.health_checked" => HubHealthChecked(HealthChecked), Hub, None, "What the hub found of a place, an account or a connection: good, degraded, down or signed out. Down and signed out hold the work that needs it; it recovers on the second good check in a row.";
    "hub.connection_checked" => HubConnectionChecked(ConnectionChecked), Hub, None, "What the hub found of a connection (its reader, CLI or MCP server) at a version: from a test, `ok`, `broken` or `sign_in`; later, also `failing`. It keeps when it checked and, unless `ok`, why (cleaned, at most 500 characters). A broken one leaves `broken` only by a new version.";
    "hub.device_push" => HubDevicePush(crate::notifications::DeviceSetPushMeta), Hub, None, "A device registered for pushes on its own line, or its registration went (the relay said its token is no longer good, or the device unregistered): the record keeps what it is (`meta`), never its token nor its key, which the hub keeps sealed.";
    "dictation.set_transcription" => DictationSetTranscription(crate::dictation::SetTranscription), Member, None, "Set how the hub writes speech down: `off`, a verified `local` model the hub downloaded (`local_model`), or a cloud `api` provider (`provider` preset, `base_url`, `wire_format` of `audio_transcriptions` or `chat_input_audio`, any `model` id it takes, and `key_ref`, the name of a secret the hub keeps for it), with an optional `language` hint. Each field given replaces the one kept.";
    "dictation.set_cleanup" => DictationSetCleanup(crate::dictation::SetCleanup), Member, None, "Set dictation cleanup model: pass `enabled: true` together with account-served `harness`+`model` when unset, plus optional `effort` (empty: lowest), `prompt` (`reset_prompt` restores default), and `skip_short`/`short_max_words` (1-500; on, 40 default): shorter speech stays as spoken.";
    "dictation.vocab_add" => DictationVocabAdd(crate::dictation::VocabAdd), Member, None, "Add a term to the dictation vocabulary, or change one kept (matched whatever its case; `was` renames one): how it is written, how it may sound (`aliases`), and a `note`. Both the transcription and the cleanup model are given it.";
    "dictation.vocab_remove" => DictationVocabRemove(crate::dictation::VocabRemove), Member, None, "Remove a term from the dictation vocabulary, matched whatever its case.";
    "dictation.vocab_import_csv" => DictationVocabImportCsv(crate::dictation::VocabImportCsv), Member, None, "Import dictation vocabulary from CSV text: `term` or `term,aliases,note` a line (aliases split by `;`), an optional header, quoted fields. `merge` keeps the terms there and changes those named again; `replace` makes the import the vocabulary. Says how many were added, updated and skipped.";
    "dictation.local_model_download" => DictationLocalModelDownload(crate::dictation::LocalModelArgs), Member, None, "Download a verified local transcription model onto the hub (`dictation.status` lists the catalog): each file is checked against its pinned SHA-256 before it is kept, and so is the runner the hub installs for it where it has none. With `activate`, the model is used once both are in place. `dictation.status` shows how it goes.";
    "dictation.local_model_remove" => DictationLocalModelRemove(crate::dictation::LocalModelArgs), Member, None, "Remove a downloaded local transcription model from the hub, or stop its download. Refused while it is the one in use: choose another first. With `runner_only`, only the install of the runner it waits on stops, and the model is kept.";
    "tts.set_config" => TtsSetConfig(crate::tts::SetTtsConfig), Member, None, "Set how replies and asks are read aloud; only the fields given change. `mode`: `device` (nothing sent to the hub), `local` (a downloaded `local_model` and its `local_voice`) or `api` (`provider` `openai`, `elevenlabs` or `custom`, `base_url`, `wire_format`, `api_model`, `api_voice`, `key_ref`: a `tts:` secret's name). Device voice and pace: `workspace.set_read_aloud`.";
    "tts.local_model_download" => TtsLocalModelDownload(crate::tts::TtsLocalModelArgs), Member, None, "Download a verified local speech model onto the hub (`tts_status` lists the catalog): each file is checked against its pinned SHA-256 before it is kept, and so is the runner the hub installs for it where it has none. With `activate`, the model is used once both are in place.";
    "tts.local_model_remove" => TtsLocalModelRemove(crate::tts::TtsLocalModelArgs), Member, None, "Remove a downloaded local speech model from the hub, or stop its download. Refused while it is the one in use: choose another first. With `runner_only`, only the install of the runner it waits on stops, and the model is kept.";
}

/// What a caller saw: a row and its revision. Zero means the row did not
/// exist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Expect {
    pub row: RowRef,
    pub rev: Revision,
}

/// A command as it is sent: the caller's id for it, who sends it, the
/// command, and optionally what the caller saw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Envelope {
    /// Chosen by the caller, so that a retry is harmless.
    pub id: CommandId,
    pub actor: Actor,
    #[serde(flatten)]
    pub command: Command,
    /// Rows and the revisions the caller saw. If any has moved on, the
    /// command changes nothing and the current rows come back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expect>,
    /// What its sender showed the hub: the hub's own word, set where the
    /// command comes in. Never read from a line, nor written anywhere.
    #[serde(skip)]
    pub shown: Shown,
}

/// What a command's sender showed the hub to be let in ([`Envelope::shown`]).
/// A member's commands say the same `Actor` however they came, and some
/// ask for more than the hub's local key. Of a thread's command the hub acts
/// on first, what the hub did with it at its door.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// Nothing of note: the hub's own doing, a thread's, or a member's by a
    /// way that proved them.
    #[default]
    Unsaid,
    /// The hub's local key and nothing more, which any program of the same
    /// user on the hub's machine can read.
    LocalKey,
    /// The token of one of the member's paired devices.
    Device(DeviceId),
    /// A thread's command the hub acts on first (`hub_acts_first`), acted
    /// on already at its door, on the member's direct word: the record
    /// applies it on that word or refuses it, and never asks him for what
    /// is done. It names no member: what the hub does first
    /// (`places::before`) is the same whoever's word it was, and the record
    /// weighs whose holds now. Should that ever depend on the member, name
    /// him here and have the record hold it to him.
    HubActed,
    /// One the hub held off from, the door seeing no word of the member's
    /// to act on: the record asks him, and never applies it on a word that
    /// came meanwhile, since the hub's part of it would be left undone.
    HubHeldOff,
    /// A thread's View (`sidebar_page.upsert`) that came in while the thread
    /// was kept off the owner's machines (in a cloud sandbox, an Isolated VM
    /// or on an Agent-Managed server, itself or through one it helps). The
    /// hub checks a View before the record is told of it, and the thread may
    /// be on a machine by then: what it publishes is still held as from where
    /// it was sent. `on`: the sandbox's or server's node it lived on then,
    /// whose actions alone it may approve by itself.
    KeptOff { on: Option<NodeId> },
    /// The job by which the hub itself makes the sandbox of a screen a thread
    /// starts (`sandbox_screen_start`), and destroys with that screen: kept
    /// for a bounded time, it is not asked for where only its built-in
    /// provider's stopping it, not destroying it, as that time runs out would
    /// have it asked. A thread's own `job.start` never says so, whatever its
    /// words are.
    ForScreen,
}

impl Envelope {
    pub fn new(id: impl Into<CommandId>, actor: Actor, command: Command) -> Envelope {
        Envelope {
            id: id.into(),
            actor,
            command,
            expect: Vec::new(),
            shown: Shown::Unsaid,
        }
    }

    pub fn expecting(mut self, row: RowRef, rev: Revision) -> Envelope {
        self.expect.push(Expect { row, rev });
        self
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod kept_ask_media;
