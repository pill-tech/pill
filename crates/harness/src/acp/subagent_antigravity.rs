//! Antigravity subagent visualization on the ACP path.
//!
//! `agy_acp_server` runs `invoke_subagent` as ONE opaque parent tool call
//! (`toolCallId` `<parent_session_id>:<n>`, title `Running start_subagent`,
//! empty `rawInput`) that completes at once, and then streams every spawned
//! child's tool calls straight onto the parent's `session/update` stream
//! under the CHILD's conversation id (`<32-hex child id>:<step>`). Nothing on
//! the wire says who the children are; that lives in Antigravity's brain
//! directory (`<GEMINI_HOME>/antigravity-acp/brain/<conversation>/
//! .system_generated/logs/transcript[_full].jsonl`): the parent's
//! `PLANNER_RESPONSE` step holds the `invoke_subagent` `Subagents` specs
//! (`Role`, `TypeName`, `Model`, `Prompt`), and the `INVOKE_SUBAGENT` step
//! that executed it lists the created `conversationId`s in the same order.
//! Steps are written when they SETTLE, not in `step_index` order: a
//! `PLANNER_RESPONSE` lands after its own tool steps (the `INVOKE_SUBAGENT`
//! among them), so pairing sorts by `step_index` first.
//!
//! So the tracker maps synchronously (like Devin's): the opaque wrapper is
//! held back and, once it completes and every child's spec is readable,
//! replaced by one spawn chip per child (`Agent: <Role>`, stable id
//! `antigravity-subagent:<child>`); every wire tool call whose id carries a
//! child's prefix is re-tagged as that child's [`AgentEvent::Subagent`]
//! traffic, so the chips are always out before their children's traffic. A
//! child whose spec isn't on disk by its first wire frame still gets a chip
//! (`Agent: Subagent`) and never leaks flat into the parent feed. A prefix
//! nothing corroborates (no wrapper waiting, no transcript naming this
//! session or a known child as its sender) stays the parent's own. A failed
//! wrapper stays visible. Each owner's transcript is read incrementally
//! (byte offset, marker lines only), never rescanned whole.
//!
//! The child's prose (thinking, replies, errors, the report it sends its
//! parent and the messages its parent sends it) only exists on disk, so each
//! child also gets a soft-fail tail task (Grok's style) over its own
//! transcript. The tail never emits tool calls, which the wire already
//! carries; it settles the chip with a tagged `Done` when a child's turn ends
//! after it reported to its parent, or `Errored` when a system error ends its
//! transcript. A turn ending WITHOUT a report is the child waiting on its own
//! background work (measured on real transcripts: those turns are woken by
//! the child's own task messages), not finishing. A parent's
//! `manage_subagents` kill settles the children it names `Interrupted`. Any
//! later activity of a settled child reopens its chip with a tagged
//! `Steered` first. Children outlive the parent's turn that ends of itself;
//! only [`AntigravityTracker::finish_open`] (session teardown) and the
//! parent's `session/cancel` ([`AntigravityTracker::on_session_cancel`]:
//! agy_acp_server 1.5.2 cancels its running subagents with the prompt,
//! saying nothing) settle the ones still running; where the turn's own end
//! beat that cancel, only those still open a slowest tail poll later
//! ([`AntigravityTracker::on_stray_cancel`]). Every other settle and
//! reopen is also said to the session loop
//! at once ([`SubagentLifecycle`]): the children still at work are the
//! runtime's background agents ([`AntigravityTracker::active_agents`]), and
//! a direct child finishing while the parent is parked wakes it.
//!
//! The whole design recurses: a child's own `start_subagent` arrives on the
//! wire under the child's prefix, and its grandchildren are tagged under the
//! child (`Subagent { child, Subagent { grandchild, .. } }`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead as _, Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use zeron_proto::{AgentEvent, DoneStatus, ToolCall};

use crate::HarnessError;
use crate::jsonl_tail::TailReader;

use super::normalize::map_update;

/// Cadence of an active child's transcript tail (Antigravity appends one
/// line per settled step).
const TAIL_POLL: Duration = Duration::from_millis(250);
/// The slowest a quiet tail backs off to (doubling from [`TAIL_POLL`]).
const TAIL_POLL_MAX: Duration = Duration::from_secs(2);
/// How long after a cancel of ours that reached the session idle (the
/// turn's own end beat it) the children still open then are looked at again
/// ([`AntigravityTracker::on_stray_cancel`]): past two slowest tail polls
/// ([`TAIL_POLL_MAX`]), so a child that really finished has been read
/// settled by then, even one whose end landed just after a backed-off poll
/// and whose notice the session loop takes up a beat later.
pub(crate) const STRAY_CANCEL_RECHECK: Duration = Duration::from_millis(4_500);
const _: () = assert!(STRAY_CANCEL_RECHECK.as_millis() >= 2 * TAIL_POLL_MAX.as_millis());
/// The cadence floor once a child has settled: it only wakes again when its
/// parent messages it or its own background work reports.
const SETTLED_POLL: Duration = Duration::from_secs(1);
/// A child's tail stops after this long without a sign of it (a step read,
/// or a tagged wire frame): once it settled of itself, or when its
/// transcript never appeared (settling it `Interrupted`, so it wakes
/// nothing). A tail that reads a transcript of an unsettled child (or one
/// the session loop let go, [`AntigravityTracker::prune_stale`]) polls on:
/// its report may still come.
const TAIL_IDLE_STOP: Duration = Duration::from_secs(30 * 60);
/// How long a tailed, unsettled child may stay silent before the session
/// loop lets it go, by default and at most: the engine's own reap of a
/// silent subagent (`subagent_silence`, 4 h), never outlasted.
const SILENCE_MAX: Duration = Duration::from_secs(4 * 60 * 60);
/// An untailed child (no brain directory, past [`MAX_LIVE_TAILS`]) shows only
/// its wire calls, so it is let go after this much silence at most.
const UNTAILED_SILENCE: Duration = Duration::from_secs(5 * 60);
/// At most this many tails poll at once; past it the oldest settled one
/// stops, else the new child goes untailed (its wire traffic is still
/// tagged).
const MAX_LIVE_TAILS: usize = 64;
/// Antigravity `call_*` reads retired at once (B132), at most: the oldest
/// is let go first, so a week-long session stays bounded.
const MAX_RETIRED_CALLS: usize = 4096;
/// A system error that ends a child's transcript settles it `Errored` once
/// the transcript stays quiet this long (a retry would have written on).
const ERROR_QUIET: Duration = Duration::from_secs(5);
/// Polls to wait for `transcript_full.jsonl` (untruncated) before tailing
/// the truncated `transcript.jsonl` instead.
const FULL_WAIT_POLLS: u32 = 4;
/// Lines of a child's transcript read to find who spawned it.
const SENDER_SCAN_LINES: usize = 8;
/// An unknown prefix nothing corroborated is re-checked after this long.
const NEGATIVE_TTL: Duration = Duration::from_secs(5);
/// After a `manage_subagents` call completes, its owner's transcript is
/// re-read on every frame for this long (its `PLANNER_RESPONSE` and its
/// result line can land after the wire completion).
const KILL_WATCH: Duration = Duration::from_secs(60);
/// The longest role a chip names, in characters.
const ROLE_CAP: usize = 80;
const ERROR_CAP: usize = 2000;
/// How a child's spawn chip id opens (the quota banner gate reads a chip
/// as background child traffic too).
pub(crate) const SPAWN_ID_PREFIX: &str = "antigravity-subagent:";
const FALLBACK_ROLE: &str = "Subagent";
const TRANSCRIPT_FULL: &str = "transcript_full.jsonl";
const TRANSCRIPT: &str = "transcript.jsonl";
/// Raw-line substrings of the only steps the spawn index parses; a long
/// session's transcript runs to megabytes.
const MARKERS: [&str; 5] = [
    "INVOKE_SUBAGENT",
    "invoke_subagent",
    "start_subagent",
    "manage_subagents",
    "Successfully killed",
];

/// The stable chip id of the child conversation `conversation_id`.
pub(crate) fn spawn_tool_id(conversation_id: &str) -> String {
    format!("{SPAWN_ID_PREFIX}{conversation_id}")
}

/// A child's lifecycle as it changes, said to the session loop at once
/// (beside its tagged feed, which goes straight to the consumer): the loop
/// keeps the runtime's background agents in step
/// (`TurnControl::set_background_agents`) and wakes a parked parent when
/// its own child finishes. The child's `settled` flag is already updated
/// when one is sent, so [`AntigravityTracker::active_agents`] reads the new
/// state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SubagentLifecycle {
    /// It settled: its turn ended after it reported (`Completed`), a system
    /// error or a failed turn ended it (`Errored`), or a kill or the
    /// session's end did (`Interrupted`).
    Settled {
        /// Its conversation id.
        id: String,
        /// The conversation that spawned it: the session, or a child.
        owner: String,
        /// Its chip's label (its role, else its type, else `Subagent`).
        label: String,
        status: DoneStatus,
    },
    /// A settled child is at work again (its parent messaged it, or it
    /// started a new call).
    Reopened { id: String, owner: String },
}

/// Where a tracker says its children's lifecycle ([`SubagentLifecycle`]).
pub(crate) type LifecycleTx = mpsc::UnboundedSender<SubagentLifecycle>;

/// What came of the session loop taking up a lifecycle notice
/// ([`AntigravityTracker::acknowledge`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Acknowledged {
    /// Taken up: the runtime's view follows it.
    Taken,
    /// A `Reopened` of a child the parent's `session/cancel` settled
    /// ([`AntigravityTracker::on_session_cancel`]): said before the cancel,
    /// or by its tail racing it. Never a real reopen (one on the wire clears
    /// the mark first), so it changes nothing. `Some` where the race did
    /// reopen it: the tagged `Interrupted` Done that settles its chip again,
    /// to send.
    Cancelled(Option<AgentEvent>),
}

/// A child the parent's `session/cancel` took with it
/// ([`AntigravityTracker::on_session_cancel`]): what its parent is told of
/// it on its next prompt.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CancelledSubagent {
    /// Its conversation id.
    pub(crate) id: String,
    /// The conversation that spawned it: the session, or a child.
    pub(crate) owner: String,
    /// Its chip's label (its role, else its type, else `Subagent`).
    pub(crate) label: String,
    /// The transcript it left (`transcript_full.jsonl`, else
    /// `transcript.jsonl`), when one is on disk.
    pub(crate) transcript: Option<PathBuf>,
}

/// `<brain>/<conversation>/.system_generated/logs`.
fn logs_dir(brain: &Path, conversation_id: &str) -> PathBuf {
    brain
        .join(conversation_id)
        .join(".system_generated")
        .join("logs")
}

/// Wrap `event` under every spawn id of `path`, outermost first.
///
/// Antigravity is the one driver that CHAINS a grandchild's traffic under
/// its child (`Subagent { child, Subagent { grandchild, .. } }`) instead of
/// tagging it flat: the engine routes only chained traffic into the child's
/// doc (a flat grandchild id is foreign to `is_chat_spawn`, so its chip
/// would never settle there), and the node's `entries.rs` resolves both.
fn wrap(path: &[String], event: AgentEvent) -> AgentEvent {
    path.iter()
        .rev()
        .fold(event, |event, parent| AgentEvent::Subagent {
            parent_tool_use_id: parent.clone(),
            event: Box::new(event),
        })
}

fn done(status: DoneStatus) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error: None,
        session_id: None,
    }
}

/// The turn boundary that reopens a settled child's chip and doc.
fn reopen() -> AgentEvent {
    AgentEvent::Steered {
        assistant_message_id: None,
        next_assistant_message_id: None,
        message_id: None,
    }
}

/// Antigravity's child conversation ids: 32 lowercase hex digits (the parent
/// ACP session id is a hyphenated UUID).
pub(super) fn is_conversation_id(prefix: &str) -> bool {
    prefix.len() == 32
        && prefix
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether a tool call names one of `tools` (title or tool name).
fn names_tool(update: &Value, tools: &[&str]) -> bool {
    let named = |v: Option<&Value>| {
        v.and_then(Value::as_str).is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            tools.iter().any(|tool| t.contains(tool))
        })
    };
    named(update.get("title")) || named(update.get("_meta").and_then(|m| m.get("toolName")))
}

/// The opaque `invoke_subagent` wrapper call (`Running start_subagent`).
fn is_spawn_wrapper(update: &Value) -> bool {
    names_tool(update, &["start_subagent", "invoke_subagent"])
        || update
            .get("rawInput")
            .is_some_and(|raw| raw.get("Subagents").is_some())
}

/// An Antigravity file read (`view_file`, a `call_<digits>` id) is said as a
/// `tool_call` with no terminal status, and `agy_acp_server` 1.3.0 never
/// says it completed (1,642 of 1,642 across 150 journals, B132): it stays
/// open until the turn ends, or is said `failed` by a later, unrelated
/// error, and an open call holds every steer behind it. It has already run
/// by the time it is said, so it is resolved at once.
///
/// `Some` when `events` (the update, mapped) say such a read: with the
/// result to add, or `None` inside when the update already resolved it
/// (kept as said). Either way the id is to be retired, so a late flush
/// (`failed` at the turn's end) is no false failure.
fn eager_read(id: &str, events: &[AgentEvent]) -> Option<Option<AgentEvent>> {
    let is_read = id.starts_with("call_")
        && events.iter().any(|event| {
            matches!(
                event,
                AgentEvent::ToolCall { id: call, call: ToolCall::ReadFile { .. } } if call == id
            )
        });
    if !is_read {
        return None;
    }
    let resolved = events
        .iter()
        .any(|event| matches!(event, AgentEvent::ToolResult { id: result, .. } if result == id));
    Some((!resolved).then(|| AgentEvent::ToolResult {
        id: id.to_owned(),
        is_error: false,
        output: None,
        diff: None,
        preview_paths: Vec::new(),
        image_payloads: Vec::new(),
        exit_code: None,
    }))
}

/// A tool call that is over: completed, failed or cancelled (either
/// spelling), as `normalize::resolved_result` reads it.
fn is_terminal(update: &Value) -> bool {
    matches!(
        update.get("status").and_then(Value::as_str),
        Some("completed" | "failed" | "cancelled" | "canceled")
    )
}

/// A tool call reporting failure (`status: failed`, or cancelled, which never
/// ran to its end, or an `isError` output).
fn reports_failure(update: &Value) -> bool {
    matches!(
        update.get("status").and_then(Value::as_str),
        Some("failed" | "cancelled" | "canceled")
    ) || ["isError", "is_error"].iter().any(|key| {
        update
            .get("rawOutput")
            .and_then(|out| out.get(*key))
            .and_then(Value::as_bool)
            == Some(true)
    })
}

/// A transcript string value: `transcript.jsonl` stores tool args JSON-encoded
/// (`"\"text\""`), `transcript_full.jsonl` stores them plain.
fn decode_str(value: &Value) -> Option<String> {
    let raw = value.as_str()?;
    let text = if raw.starts_with('"') {
        serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned())
    } else {
        raw.to_owned()
    };
    (!text.trim().is_empty()).then_some(text)
}

fn field(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| value.get(*k).and_then(decode_str))
}

/// A JSON array argument, or that array JSON-encoded (possibly twice, in
/// the truncated transcript).
fn array_arg(args: &Value, keys: &[&str]) -> Vec<Value> {
    let Some(mut value) = keys.iter().find_map(|k| args.get(*k)).cloned() else {
        return Vec::new();
    };
    for _ in 0..3 {
        match value {
            Value::Array(items) => return items,
            Value::String(text) => match serde_json::from_str::<Value>(&text) {
                Ok(decoded) => value = decoded,
                Err(_) => return Vec::new(),
            },
            _ => return Vec::new(),
        }
    }
    Vec::new()
}

/// `text` on one line, at most `cap` characters.
fn one_line(text: &str, cap: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= cap {
        return collapsed;
    }
    let mut cut: String = collapsed.chars().take(cap.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn step_index(step: &Value) -> Option<i64> {
    step.get("step_index").and_then(Value::as_i64)
}

/// One spawned child as its parent's transcript describes it.
#[derive(Debug, Clone, Default, PartialEq)]
struct SpawnMeta {
    conversation_id: String,
    /// The `INVOKE_SUBAGENT` step that created it.
    step: Option<i64>,
    /// Its `invoke_subagent` spec was paired (the `PLANNER_RESPONSE` is on
    /// disk); without it the chip could only say `Subagent`.
    has_spec: bool,
    role: Option<String>,
    type_name: Option<String>,
    model: Option<String>,
    prompt: Option<String>,
}

impl SpawnMeta {
    fn bare(conversation_id: &str) -> Self {
        Self {
            conversation_id: conversation_id.to_owned(),
            ..Self::default()
        }
    }

    fn from_spec(conversation_id: &str, step: Option<i64>, spec: Option<&Value>) -> Self {
        let Some(spec) = spec else {
            return Self {
                step,
                ..Self::bare(conversation_id)
            };
        };
        Self {
            conversation_id: conversation_id.to_owned(),
            step,
            has_spec: true,
            role: field(spec, &["Role", "role", "Name", "name"]),
            type_name: field(spec, &["TypeName", "typeName", "type_name", "Type", "type"]),
            model: field(spec, &["Model", "model"]),
            prompt: field(spec, &["Prompt", "prompt"]),
        }
    }

    /// The chip's label: the role, else the subagent type, else `Subagent`;
    /// one line, capped.
    fn label(&self) -> String {
        [&self.role, &self.type_name]
            .into_iter()
            .flatten()
            .map(|text| one_line(text, ROLE_CAP))
            .find(|text| !text.is_empty())
            .unwrap_or_else(|| FALLBACK_ROLE.to_owned())
    }

    /// The spawn chip: `Agent: <label>`, its input naming the child (the
    /// model only when it is not inherited, so `subagent_model()` answers
    /// exactly for an override).
    fn call(&self) -> ToolCall {
        let label = self.label();
        let mut input = serde_json::Map::new();
        input.insert("role".into(), label.as_str().into());
        if let Some(type_name) = &self.type_name {
            input.insert("subagent_type".into(), type_name.as_str().into());
        }
        if let Some(model) = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("inherit"))
        {
            input.insert("model".into(), model.into());
        }
        if let Some(prompt) = &self.prompt {
            input.insert("prompt".into(), prompt.as_str().into());
        }
        input.insert(
            "conversation_id".into(),
            self.conversation_id.as_str().into(),
        );
        ToolCall::Unknown {
            name: format!("Agent: {label}"),
            input: Some(Value::Object(input)),
        }
    }
}

/// Every `"conversationId": "<id>"` in an `INVOKE_SUBAGENT` step's text, in
/// order (the text is pretty-printed JSON objects, one per child).
fn conversation_ids(content: &str) -> Vec<String> {
    const KEY: &str = "\"conversationId\"";
    let mut ids = Vec::new();
    let mut rest = content;
    while let Some(at) = rest.find(KEY) {
        rest = &rest[at + KEY.len()..];
        let Some(value) = rest
            .trim_start()
            .strip_prefix(':')
            .map(str::trim_start)
            .and_then(|v| v.strip_prefix('"'))
        else {
            continue;
        };
        let Some(end) = value.find('"') else {
            break;
        };
        let id = &value[..end];
        if !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !ids.iter().any(|known| known == id)
        {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// Which of an owner's children a `manage_subagents` kill ended.
#[derive(Debug, Clone, PartialEq)]
enum KillTarget {
    /// `{"Action": "kill", "ConversationIds": [..]}`.
    Ids(Vec<String>),
    /// `{"Action": "kill_all"}`.
    All,
    /// The kill's result line (`Successfully killed N subagent(s)` …
    /// `Killed roles: A, B`), which can land before the call's own
    /// `PLANNER_RESPONSE`: the raw list (matched per role) and `N`. Role
    /// names repeat across batches, so it only applies while exactly `N`
    /// open children match; the call's own arguments supersede it once
    /// they land.
    Roles { list: String, count: Option<usize> },
}

#[derive(Debug, Clone, PartialEq)]
struct Kill {
    step: i64,
    /// Its place among the kills at `step` (one response can kill twice).
    ordinal: usize,
    target: KillTarget,
}

/// What an owner's marker steps say: the children it spawned (specs paired
/// by `step_index`, not file order) and the kills it ran.
fn parse_index(steps: &[Value]) -> (Vec<SpawnMeta>, Vec<Kill>) {
    let mut ordered: Vec<&Value> = steps.iter().collect();
    // Stable: steps without an index keep their file order, last.
    ordered.sort_by_key(|step| step_index(step).unwrap_or(i64::MAX));
    let mut pending: VecDeque<Vec<Value>> = VecDeque::new();
    let mut spawns: Vec<SpawnMeta> = Vec::new();
    let mut kills: Vec<Kill> = Vec::new();
    // Kill calls on disk whose result line hasn't been read yet: that line
    // is theirs, and their exact arguments supersede it.
    let mut unreported_kills = 0usize;
    for step in ordered {
        let index = step_index(step);
        match step.get("type").and_then(Value::as_str) {
            Some("PLANNER_RESPONSE") => {
                let calls = step
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let batches: VecDeque<Vec<Value>> = calls
                    .iter()
                    .filter(|call| {
                        matches!(
                            call.get("name").and_then(Value::as_str),
                            Some("invoke_subagent" | "start_subagent")
                        )
                    })
                    .map(|call| {
                        call.get("args")
                            .map(|args| array_arg(args, &["Subagents", "subagents"]))
                            .unwrap_or_default()
                    })
                    .collect();
                // A newer spawning response REPLACES what is still queued:
                // an unpaired batch is an older call that never ran
                // (denied, cancelled) and would shift every pairing after.
                if !batches.is_empty() {
                    pending = batches;
                }
                for call in calls {
                    if call.get("name").and_then(Value::as_str) != Some("manage_subagents") {
                        continue;
                    }
                    let args = call.get("args").unwrap_or(&Value::Null);
                    let target = match field(args, &["Action", "action"]).as_deref() {
                        Some("kill_all") => KillTarget::All,
                        Some("kill") => KillTarget::Ids(
                            array_arg(args, &["ConversationIds", "conversationIds"])
                                .iter()
                                .filter_map(|id| id.as_str().map(str::to_owned))
                                .collect(),
                        ),
                        _ => continue,
                    };
                    if let Some(step) = index {
                        let ordinal = kills.iter().filter(|k| k.step == step).count();
                        kills.push(Kill {
                            step,
                            ordinal,
                            target,
                        });
                        unreported_kills += 1;
                    }
                }
            }
            Some("INVOKE_SUBAGENT") => {
                let specs = pending.pop_front();
                if step.get("status").and_then(Value::as_str) == Some("ERROR") {
                    continue;
                }
                let content = step
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                for (i, id) in conversation_ids(content).iter().enumerate() {
                    if !spawns.iter().any(|s| &s.conversation_id == id) {
                        let spec = specs.as_ref().and_then(|s| s.get(i));
                        spawns.push(SpawnMeta::from_spec(id, index, spec));
                    }
                }
            }
            Some("GENERIC") => {
                let content = step
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !is_kill_result(content) {
                    continue;
                }
                if unreported_kills > 0 {
                    unreported_kills -= 1;
                    continue;
                }
                let roles = content
                    .lines()
                    .find_map(|line| line.trim().strip_prefix("Killed roles:"))
                    .map(str::trim)
                    .unwrap_or_default();
                let count = content
                    .split("Successfully killed")
                    .nth(1)
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|n| n.parse::<usize>().ok());
                if let (Some(step), false) = (index, roles.is_empty()) {
                    let ordinal = kills.iter().filter(|k| k.step == step).count();
                    kills.push(Kill {
                        step,
                        ordinal,
                        target: KillTarget::Roles {
                            list: roles.to_owned(),
                            count,
                        },
                    });
                }
            }
            _ => {}
        }
    }
    (spawns, kills)
}

/// A `manage_subagents` kill's result text.
fn is_kill_result(content: &str) -> bool {
    content.contains("Successfully killed") && content.contains("subagent")
}

/// Whether `role` is one entry of a `Killed roles:` list (roles may hold
/// commas themselves, so the list isn't split).
fn role_listed(list: &str, role: &str) -> bool {
    !role.is_empty() && format!(", {list}, ").contains(&format!(", {role}, "))
}

/// Read complete lines appended to `path` since `offset`, byte-safe: a
/// partial trailing line carries over, a shrunk file starts over, and a
/// line that isn't UTF-8 or JSON is skipped without stopping the read.
/// `keep` filters raw lines before they're parsed.
struct LineReader {
    path: PathBuf,
    offset: u64,
    carry: Vec<u8>,
}

impl LineReader {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            offset: 0,
            carry: Vec::new(),
        }
    }

    /// New parsed lines, and whether the file was truncated (all earlier
    /// lines are void).
    fn read(&mut self, keep: impl Fn(&[u8]) -> bool) -> (Vec<Value>, bool) {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return (Vec::new(), false);
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut reset = false;
        if len < self.offset {
            self.offset = 0;
            self.carry.clear();
            reset = true;
        }
        if len == self.offset || file.seek(std::io::SeekFrom::Start(self.offset)).is_err() {
            return (Vec::new(), reset);
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.read_to_end(&mut bytes) else {
            return (Vec::new(), reset);
        };
        self.offset += read as u64;
        self.carry.extend_from_slice(&bytes);
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(nl) = self.carry[start..].iter().position(|b| *b == b'\n') {
            let line = &self.carry[start..start + nl];
            start += nl + 1;
            if keep(line)
                && let Ok(value) = serde_json::from_slice::<Value>(line)
            {
                lines.push(value);
            }
        }
        self.carry.drain(..start);
        (lines, reset)
    }
}

/// The first `count` lines of a transcript that parse, byte-safe.
fn first_steps(path: &Path, count: usize) -> Vec<Value> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    std::io::BufReader::new(file)
        .split(b'\n')
        .take(count)
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_slice::<Value>(&line).ok())
        .collect()
}

fn has_marker(line: &[u8]) -> bool {
    let text = String::from_utf8_lossy(line);
    MARKERS.iter().any(|marker| text.contains(marker))
}

/// One transcript file's marker steps, kept as they're appended.
struct MarkerFile {
    reader: LineReader,
    steps: Vec<Value>,
}

impl MarkerFile {
    fn new(path: PathBuf) -> Self {
        Self {
            reader: LineReader::new(path),
            steps: Vec::new(),
        }
    }

    /// Whether the kept steps changed. Only the step types the index reads
    /// are kept: a command's output or a viewed file that merely mentions
    /// a marker (common while working on this very code) is dropped.
    fn refresh(&mut self) -> bool {
        let (lines, reset) = self.reader.read(has_marker);
        if reset {
            self.steps.clear();
        }
        let before = self.steps.len();
        self.steps.extend(lines.into_iter().filter(|step| {
            match step.get("type").and_then(Value::as_str) {
                Some("PLANNER_RESPONSE" | "INVOKE_SUBAGENT") => true,
                Some("GENERIC") => is_kill_result(
                    step.get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                ),
                _ => false,
            }
        }));
        reset || self.steps.len() != before
    }
}

/// One conversation's spawn index over both of its transcripts, read
/// incrementally (the full transcript wins where both describe a child).
struct OwnerIndex {
    full: MarkerFile,
    plain: MarkerFile,
    spawns: Vec<SpawnMeta>,
    kills: Vec<Kill>,
    /// The highest marker step seen: children opened from now on are newer.
    latest: Option<i64>,
}

impl OwnerIndex {
    fn new(dir: &Path) -> Self {
        Self {
            full: MarkerFile::new(dir.join(TRANSCRIPT_FULL)),
            plain: MarkerFile::new(dir.join(TRANSCRIPT)),
            spawns: Vec::new(),
            kills: Vec::new(),
            latest: None,
        }
    }

    fn refresh(&mut self) {
        let full = self.full.refresh();
        let plain = self.plain.refresh();
        if !full && !plain {
            return;
        }
        let (mut spawns, mut kills) = parse_index(&self.full.steps);
        let (plain_spawns, plain_kills) = parse_index(&self.plain.steps);
        for meta in plain_spawns {
            match spawns
                .iter_mut()
                .find(|s| s.conversation_id == meta.conversation_id)
            {
                Some(known) if !known.has_spec && meta.has_spec => *known = meta,
                Some(_) => {}
                None => spawns.push(meta),
            }
        }
        for kill in plain_kills {
            if !kills.contains(&kill) {
                kills.push(kill);
            }
        }
        self.latest = self
            .full
            .steps
            .iter()
            .chain(&self.plain.steps)
            .filter_map(step_index)
            .max();
        self.spawns = spawns;
        self.kills = kills;
    }
}

/// `[Message] timestamp=… sender=<id> priority=… content=<text>` blocks of a
/// `SYSTEM_MESSAGE` step, as `(sender, content)`.
pub(super) fn system_messages(content: &str) -> Vec<(String, String)> {
    const MARK: &str = "[Message] ";
    const CLOSE: &str = "</SYSTEM_MESSAGE>";
    let mut out = Vec::new();
    let mut rest = content;
    while let Some(at) = rest.find(MARK) {
        rest = &rest[at + MARK.len()..];
        let end = [rest.find(MARK), rest.find(CLOSE)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(rest.len());
        let block = &rest[..end];
        let Some((header, body)) = block.split_once("content=") else {
            continue;
        };
        let sender = header
            .split_whitespace()
            .find_map(|token| token.strip_prefix("sender="))
            .unwrap_or_default();
        let body = body.trim();
        if !sender.is_empty() && !body.is_empty() {
            out.push((sender.to_owned(), body.to_owned()));
        }
    }
    out
}

/// An `ERROR_MESSAGE` step's text: its `error`, else its content without
/// the `Created At:` / `Completed At:` header lines.
fn error_text(step: &Value) -> Option<String> {
    if let Some(error) = step.get("error").and_then(decode_str) {
        return Some(error);
    }
    let content = step.get("content").and_then(Value::as_str)?;
    let body = content
        .lines()
        .filter(|line| !line.starts_with("Created At:") && !line.starts_with("Completed At:"))
        .collect::<Vec<_>>()
        .join("\n");
    let body = body.trim();
    (!body.is_empty()).then(|| body.to_owned())
}

/// One parsed transcript step's effect on its child's tagged feed.
#[derive(Debug, PartialEq)]
enum TailOut {
    Event(AgentEvent),
    /// A message from the parent: re-opens a settled child itself.
    Reopen(AgentEvent),
    Done(DoneStatus),
}

/// The per-child transcript reader's state (pure, so testable off-disk).
struct TailState {
    parent: String,
    seen: HashSet<i64>,
    /// The current turn sent its report to the parent.
    reported: bool,
    /// The last step read was a system error (the model unreachable): the
    /// child stopped unless it writes on.
    system_error: bool,
}

impl TailState {
    fn new(parent: &str) -> Self {
        Self {
            parent: parent.to_owned(),
            seen: HashSet::new(),
            reported: false,
            system_error: false,
        }
    }

    fn step(&mut self, step: &Value) -> Vec<TailOut> {
        // A step read twice (Antigravity writes each step once; this guards
        // a reader restarted over the same file) is never re-emitted.
        if let Some(index) = step_index(step)
            && !self.seen.insert(index)
        {
            return Vec::new();
        }
        let status = step
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let content = step
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let kind = step.get("type").and_then(Value::as_str).unwrap_or_default();
        self.system_error =
            kind == "ERROR_MESSAGE" && step.get("source").and_then(Value::as_str) == Some("SYSTEM");
        let mut out = Vec::new();
        match kind {
            "SYSTEM_MESSAGE" => {
                for (sender, text) in system_messages(content) {
                    if sender == self.parent {
                        out.push(TailOut::Reopen(AgentEvent::UserMessage { text }));
                    }
                }
            }
            "ERROR_MESSAGE" => {
                if let Some(message) = error_text(step) {
                    out.push(TailOut::Event(AgentEvent::Error {
                        message: one_line(&message, ERROR_CAP),
                    }));
                }
            }
            "PLANNER_RESPONSE" => {
                if let Some(thinking) = step.get("thinking").and_then(decode_str) {
                    out.push(TailOut::Event(AgentEvent::ReasoningDelta {
                        text: format!("{}\n\n", thinking.trim_end()),
                    }));
                }
                if !content.trim().is_empty() {
                    out.push(TailOut::Event(AgentEvent::TextDelta {
                        text: format!("{}\n\n", content.trim_end()),
                    }));
                }
                let calls = step
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                for call in calls {
                    let args = call.get("args").unwrap_or(&Value::Null);
                    if call.get("name").and_then(Value::as_str) == Some("send_message")
                        && field(args, &["Recipient", "recipient"]).as_deref()
                            == Some(self.parent.as_str())
                    {
                        self.reported = true;
                        if let Some(message) = field(args, &["Message", "message"]) {
                            out.push(TailOut::Event(AgentEvent::TextDelta {
                                text: format!("{}\n\n", message.trim_end()),
                            }));
                        }
                    }
                }
                if status == "ERROR" {
                    self.reported = false;
                    out.push(TailOut::Done(DoneStatus::Errored));
                } else if calls.is_empty() && status == "DONE" {
                    // The turn ended: finished only if it reported; otherwise
                    // it is waiting on its own background work.
                    if std::mem::take(&mut self.reported) {
                        out.push(TailOut::Done(DoneStatus::Completed));
                    }
                }
            }
            "GENERIC" if content.contains(&format!("Message sent to \"{}\"", self.parent)) => {
                self.reported = true;
            }
            _ => {}
        }
        out
    }
}

/// A spawned conversation (at any depth) the tracker knows.
struct Node {
    /// The conversation that spawned it (the session or a child).
    owner: String,
    /// Spawn chip ids from the root feed down to (and including) this one.
    path: Vec<String>,
    /// Its spec's role, for a kill that names roles.
    role: Option<String>,
    /// Its chip's label ([`SpawnMeta::label`]), for what the runtime says it
    /// waits on.
    label: String,
    /// The owner step it is newer than (its `INVOKE_SUBAGENT`, else the
    /// owner's latest step when it was seen): older kills never reach it.
    since: Option<i64>,
    /// Shared with the tail: a tagged Done was emitted (cleared on reopen).
    settled: Arc<AtomicBool>,
    /// Shared with the tail: it is settled only because the session loop
    /// let it go for silence ([`AntigravityTracker::prune_stale`]), set
    /// before its settle and cleared on any reopen (the wire's too). Only
    /// such a child's tail reads on once idle, and only its bare turn end
    /// reopens it: one its tail settled, or a kill ended, is reopened only
    /// by new activity (a parent's message, its prose, a new call), never
    /// by a late end alone.
    let_go: Arc<AtomicBool>,
    /// Shared with the tail: when it was last heard from (a tail step or a
    /// tagged wire frame), in ms since the tracker's epoch.
    last_activity: Arc<AtomicU64>,
    /// The session loop's view: its last settle it took up
    /// ([`AntigravityTracker::acknowledge`]) left it done. Until then a
    /// settled child is still listed at work ([`AntigravityTracker::active_agents`]),
    /// so nothing the loop says of the runtime drops it before the loop has
    /// held the wake its finish may bring.
    acked_settled: bool,
    /// Settled by the parent's `session/cancel`
    /// ([`AntigravityTracker::on_session_cancel`]), with no lifecycle notice:
    /// a `Reopened` the session loop takes up only after it is stale (said
    /// before the cancel) and never lists it at work again. Cleared when it
    /// really is back at work (a new call on the wire).
    cancelled: bool,
    /// Dropping it stops the tail.
    stop: Option<oneshot::Sender<()>>,
}

impl Node {
    fn tail_live(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| !stop.is_closed())
    }
}

/// A held-back `start_subagent` wrapper call.
struct Wrapper {
    /// The conversation that ran it (the session or a child).
    owner: String,
    opening: Value,
    completion: Option<Value>,
    /// Children it spawned already have chips: it never renders.
    consumed: bool,
    /// Its end is the parent's `session/cancel`'s doing
    /// ([`AntigravityTracker::on_session_cancel`]): consumed by the cancel
    /// itself, or adopted by its children's own traffic before a cancel that
    /// then settled them. Its late end, failed or not, is retired unsaid
    /// (never a failed call beside the children's `Interrupted` chips). One
    /// adopted with no cancel since still shows a late failure: never
    /// swallowed. Or, not consumed, one let go by the time the cancel
    /// settled, its end not in or its failure held: a failed `completion` is
    /// the cancel's doing, however late, and its children on disk still get
    /// their chips.
    by_cancel: bool,
    /// The failed end it reported between a `session/cancel` of ours going
    /// out and the prompt settling ([`AntigravityTracker::on_cancel_sent`]):
    /// held, unsaid, until the settle tells whose doing it was.
    late_failure: Option<Value>,
    /// Children its owner had spawned before it ran (a resumed session's
    /// transcript holds earlier runs' spawns).
    before: HashSet<String>,
    /// When it opened, or completed: one never adopted is let go a while
    /// after ([`AntigravityTracker::prune_stale`]).
    since: tokio::time::Instant,
    /// Let go unadopted ([`AntigravityTracker::prune_stale`]): no longer at
    /// work for the runtime, nor said, but kept for teardown
    /// ([`AntigravityTracker::finish_open`]) to give its children their
    /// chips or render it: never swallowed.
    stale: bool,
}

impl Wrapper {
    /// Held back and possibly still spawning: neither adopted nor let go.
    fn pending(&self) -> bool {
        !self.consumed && !self.stale
    }

    /// It completed, not failed: it did spawn.
    fn completed(&self) -> bool {
        self.completion.as_ref().is_some_and(|end| !reports_failure(end))
    }

    /// Let go, then failed with no cancel of ours to blame: it spawned
    /// nothing, so no child is its own and its failure is shown.
    fn failed_itself(&self) -> bool {
        !self.by_cancel && self.late_failure.is_none() && self.completion.as_ref().is_some_and(reports_failure)
    }
}

/// What a held wrapper takes of its owner's children with no chip yet
/// ([`AntigravityTracker::claim_spawns`]).
#[derive(Default)]
struct Claim {
    /// The children to give their chips now.
    spawns: Vec<SpawnMeta>,
    /// One of them is its own: the call did spawn, so it never renders.
    own: bool,
}

/// The oldest step of `spawns` a wrapper can have run: not one that spawned
/// only children its owner had `before` it, nor one already `taken`. (The
/// inner `None` is a step with no index.)
fn oldest_step(spawns: &[SpawnMeta], before: &HashSet<String>, taken: &HashSet<i64>) -> Option<Option<i64>> {
    spawns
        .iter()
        .filter(|m| !before.contains(&m.conversation_id))
        .map(|m| m.step)
        .filter(|step| step.is_none_or(|step| !taken.contains(&step)))
        .min_by_key(|step| step.unwrap_or(i64::MAX))
}

pub(crate) struct AntigravityTracker {
    session_id: String,
    event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    /// Where each child's settling and reopening is said
    /// ([`SubagentLifecycle`]).
    lifecycle: LifecycleTx,
    /// What children's activity stamps count from.
    epoch: tokio::time::Instant,
    /// How long a child may stay silent before it is let go
    /// ([`Self::prune_stale`], its tail's idle stop).
    silence: Duration,
    /// `<GEMINI_HOME>/antigravity-acp/brain`; `None` when it cannot be
    /// resolved (chips and wire tagging still work, without transcripts).
    brain_root: Option<PathBuf>,
    nodes: HashMap<String, Node>,
    /// Node conversation ids in creation order.
    order: Vec<String>,
    wrappers: HashMap<String, Wrapper>,
    wrapper_order: Vec<String>,
    /// Wrappers replaced by their children's chips: any later update for
    /// one is dropped (it was never rendered, so it has nothing to update).
    retired: HashSet<String>,
    /// `call_*` file reads resolved as soon as they were said (B132), and
    /// in what order, to let the oldest go past [`MAX_RETIRED_CALLS`]: any
    /// later update for one is dropped.
    retired_calls: HashSet<String>,
    retired_calls_order: VecDeque<String>,
    /// Per owner conversation, its incrementally read spawn index.
    indexes: HashMap<String, OwnerIndex>,
    /// Unknown prefixes nothing corroborated, and when.
    negative: HashMap<String, std::time::Instant>,
    /// Open `manage_subagents` calls by tool-call id, with their owner.
    manage_calls: HashMap<String, String>,
    /// Owners whose transcript is watched for a kill, since when.
    kill_watch: HashMap<String, std::time::Instant>,
    /// Kills already applied, by owner, step and ordinal.
    applied_kills: HashSet<(String, i64, usize)>,
    /// The tailed children still open when a cancel of ours reached the
    /// session idle ([`Self::on_stray_cancel`]), to look at again
    /// ([`Self::settle_stray_cancelled`]); each lifecycle notice of one
    /// takes it off.
    stray: HashSet<String>,
    /// A `session/cancel` of ours is out and what it ended is not yet known
    /// ([`Self::on_cancel_sent`]).
    cancel_sent: bool,
}

impl AntigravityTracker {
    pub(crate) fn new(
        session_id: String,
        event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
        brain_root: Option<PathBuf>,
        lifecycle: LifecycleTx,
    ) -> Self {
        Self {
            session_id,
            event_tx,
            lifecycle,
            epoch: tokio::time::Instant::now(),
            silence: SILENCE_MAX,
            brain_root,
            nodes: HashMap::new(),
            order: Vec::new(),
            wrappers: HashMap::new(),
            wrapper_order: Vec::new(),
            retired: HashSet::new(),
            retired_calls: HashSet::new(),
            retired_calls_order: VecDeque::new(),
            indexes: HashMap::new(),
            negative: HashMap::new(),
            manage_calls: HashMap::new(),
            kill_watch: HashMap::new(),
            applied_kills: HashSet::new(),
            stray: HashSet::new(),
            cancel_sent: false,
        }
    }

    /// How long a tailed child may stay silent before [`Self::prune_stale`]
    /// lets it go ([`SILENCE_MAX`] by default and at most; an untailed one
    /// within [`UNTAILED_SILENCE`], a tail with no transcript within
    /// [`TAIL_IDLE_STOP`], whichever is shorter).
    pub(crate) fn with_silence(mut self, silence: Duration) -> Self {
        self.silence = silence.min(SILENCE_MAX);
        self
    }

    fn stamp(&self, at: tokio::time::Instant) -> u64 {
        stamp(self.epoch, at)
    }

    /// Lets go what only inference keeps at work, so a lost signal never
    /// pins the runtime. The session loop calls it only while the parent is
    /// parked: a turn's own silence is the turn watchdog's. Every unsettled
    /// child silent past the bound ([`Self::with_silence`]; an untailed one,
    /// which shows only its wire calls, past [`UNTAILED_SILENCE`] at most)
    /// is settled `Interrupted` (said like any settle, it wakes nothing; its
    /// later traffic or report reopens it, its tail polling on: marked let
    /// go, [`Node::let_go`]), and every spawn wrapper never adopted within
    /// [`KILL_WATCH`] (or the bound, if shorter) goes stale unseen: rendered
    /// now, with no turn open, it would read as the parent's own new output.
    /// Teardown still renders it ([`Self::finish_open`]). The tagged events
    /// to send.
    pub(crate) fn prune_stale(&mut self, now: tokio::time::Instant) -> Vec<AgentEvent> {
        let silent: Vec<String> = self
            .order
            .iter()
            .filter(|conversation| {
                self.nodes.get(*conversation).is_some_and(|node| {
                    let bound = if node.tail_live() {
                        self.silence
                    } else {
                        self.silence.min(UNTAILED_SILENCE)
                    };
                    let heard = self.epoch + Duration::from_millis(node.last_activity.load(Ordering::SeqCst));
                    !node.settled.load(Ordering::SeqCst) && now.saturating_duration_since(heard) >= bound
                })
            })
            .cloned()
            .collect();
        let events = self.settle_as(silent, DoneStatus::Interrupted, true);
        let wrapper_bound = KILL_WATCH.min(self.silence);
        for wrapper in self.wrappers.values_mut() {
            if wrapper.pending() && now.saturating_duration_since(wrapper.since) >= wrapper_bound {
                wrapper.stale = true;
            }
        }
        events
    }

    /// Whether a subagent may still be at work: a spawn wrapper whose
    /// children have no chips yet, or a child not settled. agy_acp_server
    /// mostly holds the parent's prompt open while its children run, so the
    /// parent's answer is no turn end then (the end-turn drain holds off);
    /// but it can also settle the prompt (`end_turn`) with children still
    /// running, which then outlive the turn as the runtime's background
    /// agents ([`Self::active_agents`]).
    pub(crate) fn has_active(&self) -> bool {
        self.wrappers.values().any(Wrapper::pending)
            || self
                .nodes
                .values()
                .any(|node| !node.settled.load(Ordering::SeqCst))
    }

    /// Every subagent that may still be at work, at any depth, as the
    /// runtime's background agents (`TurnControl::set_background_agents`):
    /// each spawn wrapper whose children have no chips yet and that was not
    /// let go (by its call id),
    /// then each child in creation order (by its chip id, labelled as its
    /// chip) that is unsettled, or settled with its settle not yet taken up
    /// by the session loop ([`Self::acknowledge`]).
    pub(crate) fn active_agents(&self) -> Vec<zeron_proto::WaitingOn> {
        let wrappers = self
            .wrapper_order
            .iter()
            .filter(|id| self.wrappers.get(*id).is_some_and(Wrapper::pending))
            .map(|id| zeron_proto::WaitingOn {
                id: id.clone(),
                kind: zeron_proto::WaitingKind::Agent,
                label: FALLBACK_ROLE.to_owned(),
            });
        let children = self
            .order
            .iter()
            .filter_map(|conversation| {
                let node = self.nodes.get(conversation)?;
                let at_work = !node.settled.load(Ordering::SeqCst) || !node.acked_settled;
                at_work.then(|| zeron_proto::WaitingOn {
                    id: spawn_tool_id(conversation),
                    kind: zeron_proto::WaitingKind::Agent,
                    label: node.label.clone(),
                })
            });
        wrappers.chain(children).collect()
    }

    /// The session loop took up `notice`: a settled child is no longer
    /// listed at work, a reopened one is again. A `Reopened` of a child the
    /// parent's `session/cancel` settled ([`Self::on_session_cancel`]) is
    /// never real: a reopen on the wire clears [`Node::cancelled`] before it
    /// is said. It was said before the cancel, or by the child's tail racing
    /// it (its reopen CAS after the cancel's settle, before it saw its stop).
    /// Either way it changes nothing, and where the race left the child
    /// reopened it is settled again, quietly: the tagged `Interrupted` Done
    /// that closes its chip again is returned to send
    /// ([`Acknowledged::Cancelled`]).
    pub(crate) fn acknowledge(&mut self, notice: &SubagentLifecycle) -> Acknowledged {
        let (id, settled) = match notice {
            SubagentLifecycle::Settled { id, .. } => (id, true),
            SubagentLifecycle::Reopened { id, .. } => (id, false),
        };
        // Settled of itself, or back at work after a settle: either way not
        // a child the stray cancel left hanging ([`Self::on_stray_cancel`]).
        self.stray.remove(id);
        let Some(node) = self.nodes.get_mut(id) else {
            return Acknowledged::Taken;
        };
        if !settled && node.cancelled {
            node.let_go.store(false, Ordering::SeqCst);
            let resettle =
                (!node.settled.swap(true, Ordering::SeqCst)).then(|| wrap(&node.path, done(DoneStatus::Interrupted)));
            return Acknowledged::Cancelled(resettle);
        }
        node.acked_settled = settled;
        Acknowledged::Taken
    }

    /// Map one `session/update` payload's `update` object.
    pub(crate) fn map(&mut self, update: &Value) -> Vec<AgentEvent> {
        let mut out = self.watch_kills();
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !matches!(kind, "tool_call" | "tool_call_update") || id.is_empty() {
            out.extend(map_update(update));
            return out;
        }
        let owner = match self.foreign_conversation(id) {
            Some(conversation) => {
                out.extend(self.adopt(&conversation));
                conversation
            }
            None => self.session_id.clone(),
        };
        if let Some(node) = self.nodes.get(&owner) {
            node.last_activity
                .store(self.stamp(tokio::time::Instant::now()), Ordering::SeqCst);
        }
        if self.retired.contains(id) || self.retired_calls.contains(id) {
            return out;
        }
        if let Some(wrapper) = self.wrappers.get_mut(id)
            && wrapper.stale
        {
            // Let go unseen: said now, with the parent parked, it would read
            // as the parent's own output. Its end is kept for teardown, or,
            // its children adopted since, it is retired. Failed with a
            // cancel of ours out, whose doing it was is known later.
            if is_terminal(update) {
                if wrapper.consumed {
                    self.drop_wrapper(id);
                    self.retired.insert(id.to_owned());
                } else if self.cancel_sent && reports_failure(update) {
                    wrapper.late_failure = Some(update.clone());
                } else {
                    wrapper.completion = Some(update.clone());
                }
            }
            return out;
        }
        if self.wrappers.contains_key(id) || is_spawn_wrapper(update) {
            out.extend(self.on_wrapper(&owner, id, update));
            return out;
        }
        if self.manage_calls.contains_key(id) || names_tool(update, &["manage_subagents"]) {
            self.manage_calls.insert(id.to_owned(), owner.clone());
            if is_terminal(update)
                && let Some(owner) = self.manage_calls.remove(id)
            {
                self.kill_watch
                    .insert(owner.clone(), std::time::Instant::now());
                out.extend(self.apply_kills(&owner));
            }
        }
        let path = self.path_of(&owner);
        // A settled child starting a new call is awake again: reopen its
        // chip first, or the engine drops the traffic as a straggler. (An
        // update to a call it started before settling doesn't count.)
        if kind == "tool_call"
            && let Some(node) = self.nodes.get_mut(&owner)
            && node
                .settled
                .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            node.let_go.store(false, Ordering::SeqCst);
            node.cancelled = false;
            let _ = self.lifecycle.send(SubagentLifecycle::Reopened {
                id: owner.clone(),
                owner: node.owner.clone(),
            });
            out.push(wrap(&path, reopen()));
        }
        let events = map_update(update);
        let eager = eager_read(id, &events);
        out.extend(events.into_iter().map(|e| wrap(&path, e)));
        if let Some(result) = eager {
            out.extend(result.map(|e| wrap(&path, e)));
            self.retire_call(id);
        }
        out
    }

    /// Retire a `call_*` read: no later update for it is passed on.
    fn retire_call(&mut self, id: &str) {
        if !self.retired_calls.insert(id.to_owned()) {
            return;
        }
        self.retired_calls_order.push_back(id.to_owned());
        while self.retired_calls_order.len() > MAX_RETIRED_CALLS {
            if let Some(old) = self.retired_calls_order.pop_front() {
                self.retired_calls.remove(&old);
            }
        }
    }

    /// Settle every child still open when the session ends (interrupt,
    /// crash, teardown), deepest first, and stop the tails. A completed
    /// wrapper whose children never sent a frame (one let go unseen too)
    /// gets their chips now (bare when their spec never landed); one with
    /// none on disk renders as the call it was, a failed one as failed:
    /// never swallowed. One that failed of itself ([`Wrapper::failed_itself`])
    /// spawned nothing, so it takes no child: one on disk is another's.
    /// One whose failed end is held under a cancel
    /// ([`Self::on_cancel_sent`]) is the cancel's: its children on disk get
    /// their chips, and one already adopted is left unsaid. Several held at
    /// once take the children of one call each ([`Self::claim_spawns`]).
    pub(crate) fn finish_open(&mut self, status: DoneStatus) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        for id in self.claim_order(|_, w| !w.consumed && w.failed_itself()) {
            if let Some(wrapper) = self.drop_wrapper(&id) {
                events.extend(self.render_wrapper(&wrapper, wrapper.completion.as_ref(), true));
            }
        }
        let (ended, open): (Vec<String>, Vec<String>) = self
            .claim_order(|_, w| !w.consumed)
            .into_iter()
            .partition(|id| self.wrappers.get(id).is_some_and(|w| w.late_failure.is_some() || w.completion.is_some()));
        for (at, id) in ended.iter().enumerate() {
            let claim = self.claim_spawns(id, &ended[at + 1..]);
            let Some(wrapper) = self.drop_wrapper(id) else {
                continue;
            };
            for meta in claim.spawns {
                events.extend(self.open_child(&wrapper.owner, meta, false));
            }
            if !claim.own {
                let end = wrapper.late_failure.as_ref().or(wrapper.completion.as_ref());
                events.extend(self.render_wrapper(&wrapper, end, end.is_some_and(reports_failure)));
            }
        }
        for id in open {
            if let Some(wrapper) = self.drop_wrapper(&id) {
                events.extend(self.render_wrapper(&wrapper, None, false));
            }
        }
        self.wrapper_order.clear();
        self.wrappers.clear();
        self.stray.clear();
        let open: Vec<String> = self.order.clone();
        events.extend(self.settle(open, status));
        for node in self.nodes.values_mut() {
            node.stop.take();
        }
        events
    }

    /// A `session/cancel` of ours just went out. agy_acp_server 1.5.2 closes
    /// the calls the cancel cut as `failed` (the prompt's `finally`,
    /// `server.py:6727`) before it answers the prompt `cancelled`
    /// (`server.py:6765`), so a spawn wrapper's end arrives ahead of
    /// [`Self::on_session_cancel`]. From here to the settle a wrapper's
    /// failed end is held ([`Wrapper::late_failure`]), then resolved: the
    /// cancel's doing ([`Self::on_session_cancel`], or a teardown,
    /// [`Self::finish_open`]), or its own, where the cancel missed the turn
    /// ([`Self::on_cancel_missed`]).
    pub(crate) fn on_cancel_sent(&mut self) {
        self.cancel_sent = true;
    }

    /// The cancel sent ([`Self::on_cancel_sent`]) ended nothing: the turn
    /// ended of itself first. Each failed end held since was the wrapper's
    /// own, so it renders now (never swallowed); one let go before
    /// ([`Wrapper::stale`]) keeps it for teardown, adopted since or not. The
    /// events to send.
    pub(crate) fn on_cancel_missed(&mut self) -> Vec<AgentEvent> {
        self.cancel_sent = false;
        let mut events = Vec::new();
        for id in self.wrapper_order.clone() {
            let Some(wrapper) = self.wrappers.get_mut(&id) else {
                continue;
            };
            let Some(failure) = wrapper.late_failure.take() else {
                continue;
            };
            if wrapper.stale {
                wrapper.completion = Some(failure);
                // A child that spoke meanwhile took it for its own; it
                // spawned nothing, and teardown skips a consumed one.
                wrapper.consumed = false;
                continue;
            }
            if let Some(wrapper) = self.drop_wrapper(&id) {
                events.extend(self.render_wrapper(&wrapper, Some(&failure), true));
            }
        }
        events
    }

    /// The parent's `session/cancel` (a preempt, a stop, the cancel of a
    /// self-continued turn) took its subagents with it: agy_acp_server
    /// 1.5.2 cancels every running `invoke_subagent` with the prompt's
    /// context and drops it from `manage_subagents`, with no step on the
    /// wire or in a transcript to say so. So every child still open is
    /// settled `Interrupted` here, deepest first, and its tail stopped (as a
    /// kill's): nothing it said after is news, nor a reopen. A spawn wrapper
    /// still held gives its children on disk their chips first (settled
    /// with the rest); one with none on disk is let go ([`Wrapper::stale`]:
    /// teardown still renders it), or, its failed end already in
    /// ([`Self::on_cancel_sent`]), renders failed. Several held at once take
    /// the children of one call each ([`Self::claim_spawns`]).
    ///
    /// Why every open child, not only the cancelled prompt's: agy_acp_server
    /// 1.5.2's `cancel(session_id)` (`server.py:4681`) calls
    /// `agent.conversation.cancel()` whenever the agent is started, whether
    /// or not a `session/prompt` is open, and that sends
    /// `InputEvent(halt_request=True)` (`local_connection.py:628-632`): a
    /// session-wide `LocalAgentExecutor.Halt()` that retires every
    /// descendant. So the cancel of a self-continued turn (no prompt of ours
    /// open) takes them too.
    ///
    /// No [`SubagentLifecycle`] is said: a cancelled child wakes nobody, and
    /// each it settles is taken as acknowledged at once, so the moment this
    /// returns nothing is at work ([`Self::has_active`] false). A child that
    /// settled of itself before the cancel, its settle not yet taken up,
    /// stays listed ([`Self::active_agents`]) until the session loop takes
    /// it up, so a wake it brings never dips the runtime's model work. Each
    /// tail is stopped before its child is settled (as a kill's), and a
    /// reopen its tail still says racing the cancel is set aside
    /// ([`Self::acknowledge`]). Returns the tagged events to send and the
    /// children it settled, in creation order (with the transcript each
    /// left, when one is on disk), for the parent to be told of them.
    pub(crate) fn on_session_cancel(&mut self) -> (Vec<AgentEvent>, Vec<CancelledSubagent>) {
        self.cancel_sent = false;
        let mut events = Vec::new();
        // Adopted by its children's traffic, its failed end held since the
        // cancel went out: the cancel's doing, retired unsaid.
        let ended: Vec<String> = self
            .wrapper_order
            .iter()
            .filter(|id| self.wrappers.get(*id).is_some_and(|w| w.consumed && w.late_failure.is_some()))
            .cloned()
            .collect();
        for id in ended {
            self.drop_wrapper(&id);
            self.retired.insert(id);
        }
        // One let go before the cancel failed it: unsaid until teardown, as
        // any let go, and the cancel's doing there too. So is a failure
        // still to come: the settle can beat it here.
        for wrapper in self.wrappers.values_mut().filter(|w| w.stale) {
            if let Some(failure) = wrapper.late_failure.take() {
                wrapper.completion = Some(failure);
                wrapper.by_cancel = true;
            } else if wrapper.completion.is_none() {
                wrapper.by_cancel = true;
            }
        }
        let held = self.claim_order(|_, w| w.pending() || w.late_failure.is_some());
        for (at, id) in held.iter().enumerate() {
            // One that failed before the cancel went out is not here:
            // `on_wrapper` rendered and dropped it at once.
            let Some((owner, failure, completed)) = self.wrappers.get(id).map(|w| {
                (
                    w.owner.clone(),
                    w.late_failure.clone(),
                    w.completion.is_some() || w.late_failure.is_some(),
                )
            }) else {
                continue;
            };
            let claim = self.claim_spawns(id, &held[at + 1..]);
            for meta in claim.spawns {
                events.extend(self.open_child(&owner, meta, false));
            }
            if !claim.own {
                if let Some(failure) = failure {
                    if let Some(wrapper) = self.drop_wrapper(id) {
                        events.extend(self.render_wrapper(&wrapper, Some(&failure), true));
                    }
                } else if let Some(wrapper) = self.wrappers.get_mut(id) {
                    // (Its failure, should one still come, is the cancel's.)
                    wrapper.stale = true;
                    wrapper.by_cancel = true;
                }
                continue;
            }
            if completed {
                self.drop_wrapper(id);
                self.retired.insert(id.clone());
            } else if let Some(wrapper) = self.wrappers.get_mut(id) {
                // Its completion, should it still come, is retired then
                // (failed too: the cancel's doing).
                wrapper.consumed = true;
                wrapper.by_cancel = true;
            }
        }
        // One its children's traffic adopted before the cancel: those
        // children are settled by it below, so its late end (a failure too)
        // is the cancel's doing as well, retired unsaid.
        for wrapper in self.wrappers.values_mut().filter(|w| w.consumed) {
            wrapper.by_cancel = true;
        }
        // It settles everything still open: nothing is left to look at again.
        self.stray.clear();
        let targets: Vec<String> = self
            .order
            .iter()
            .filter(|c| self.nodes.get(*c).is_some_and(|n| !n.settled.load(Ordering::SeqCst)))
            .cloned()
            .collect();
        let (settled_events, cancelled) = self.settle_cancelled(targets);
        events.extend(settled_events);
        (events, cancelled)
    }

    /// A cancel of ours reached the session idle: the parent's turn ended of
    /// itself (`end_turn`) before it. agy_acp_server 1.5.2 still halts the
    /// whole session on it (`InputEvent(halt_request=True)`, see
    /// [`Self::on_session_cancel`]), so a child genuinely still running then
    /// is ended with no word; but the usual cause of such a race is a child
    /// that just finished, its tail not yet having read its end, which must
    /// not read `Interrupted`. So nothing settles now: the tailed children
    /// still open are noted, to look at again after
    /// [`STRAY_CANCEL_RECHECK`] ([`Self::settle_stray_cancelled`]). An
    /// untailed child can never be read finished, so it is left to the
    /// silence bound ([`Self::prune_stale`]). Whether any was noted.
    pub(crate) fn on_stray_cancel(&mut self) -> bool {
        self.stray = self
            .order
            .iter()
            .filter(|c| {
                self.nodes
                    .get(*c)
                    .is_some_and(|n| n.tail_live() && !n.settled.load(Ordering::SeqCst))
            })
            .cloned()
            .collect();
        !self.stray.is_empty()
    }

    /// [`STRAY_CANCEL_RECHECK`] after a stray cancel
    /// ([`Self::on_stray_cancel`]): a child noted then that really finished
    /// has settled since (its tail read its end, and its notice took it off
    /// the note). One still open was ended by the cancel's halt: settled
    /// `Interrupted` as the cancel's own ([`Self::on_session_cancel`]: no
    /// lifecycle notice, its tail stopped) and returned to be told to its
    /// parent. Children spawned since, or back at work since, are not
    /// touched.
    pub(crate) fn settle_stray_cancelled(&mut self) -> (Vec<AgentEvent>, Vec<CancelledSubagent>) {
        let noted = std::mem::take(&mut self.stray);
        let targets: Vec<String> = self
            .order
            .iter()
            .filter(|c| {
                noted.contains(*c)
                    && self.nodes.get(*c).is_some_and(|n| !n.settled.load(Ordering::SeqCst))
            })
            .cloned()
            .collect();
        self.settle_cancelled(targets)
    }

    /// Settle `targets` as the cancel's ([`Self::on_session_cancel`]),
    /// deepest first: each tail stopped first, no lifecycle notice, taken as
    /// acknowledged at once. The tagged events to send and the children it
    /// settled, in creation order.
    fn settle_cancelled(&mut self, mut targets: Vec<String>) -> (Vec<AgentEvent>, Vec<CancelledSubagent>) {
        let mut events = Vec::new();
        targets.sort_by_key(|c| std::cmp::Reverse(self.nodes.get(c).map_or(0, |n| n.path.len())));
        let mut settled: HashSet<String> = HashSet::new();
        for conversation in targets {
            let Some(node) = self.nodes.get_mut(&conversation) else {
                continue;
            };
            // Its tail first (as a kill's): once it sees the stop it says
            // nothing more, so no reopen of its follows the settle.
            node.stop.take();
            if node
                .settled
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                node.let_go.store(false, Ordering::SeqCst);
                node.cancelled = true;
                node.acked_settled = true;
                events.push(wrap(&node.path, done(DoneStatus::Interrupted)));
                settled.insert(conversation);
            }
        }
        let mut cancelled = Vec::with_capacity(settled.len());
        for conversation in &self.order {
            let Some(node) = self.nodes.get(conversation) else {
                continue;
            };
            if !settled.contains(conversation) {
                continue;
            }
            cancelled.push(CancelledSubagent {
                id: conversation.clone(),
                owner: node.owner.clone(),
                label: node.label.clone(),
                transcript: self.transcript_on_disk(conversation),
            });
        }
        (events, cancelled)
    }

    /// The transcript `conversation` left on disk: the untruncated one, else
    /// the truncated one (`None` without a brain directory, or neither).
    fn transcript_on_disk(&self, conversation: &str) -> Option<PathBuf> {
        let dir = logs_dir(self.brain_root.as_ref()?, conversation);
        [TRANSCRIPT_FULL, TRANSCRIPT]
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
    }

    /// Settle `conversations` (and nothing already settled), deepest first,
    /// each said to the session loop as it settles.
    fn settle(&self, conversations: Vec<String>, status: DoneStatus) -> Vec<AgentEvent> {
        self.settle_as(conversations, status, false)
    }

    /// [`Self::settle`], marking each child it settles let go for silence
    /// (`let_go`, [`Node::let_go`]): marked before the settle, so its tail
    /// never reads it settled and not let go, and unmarked when its tail
    /// settled it first.
    fn settle_as(&self, conversations: Vec<String>, status: DoneStatus, let_go: bool) -> Vec<AgentEvent> {
        let mut targets: Vec<(&String, &Node)> = conversations
            .iter()
            .filter_map(|c| self.nodes.get_key_value(c))
            .collect();
        targets.sort_by_key(|(_, node)| std::cmp::Reverse(node.path.len()));
        targets
            .into_iter()
            .filter(|(_, node)| {
                if let_go {
                    node.let_go.store(true, Ordering::SeqCst);
                }
                let settled = node
                    .settled
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok();
                if let_go && !settled {
                    node.let_go.store(false, Ordering::SeqCst);
                }
                settled
            })
            .map(|(id, node)| {
                let _ = self.lifecycle.send(SubagentLifecycle::Settled {
                    id: id.clone(),
                    owner: node.owner.clone(),
                    label: node.label.clone(),
                    status,
                });
                wrap(&node.path, done(status))
            })
            .collect()
    }

    /// A `<conversation>:<step>` id from a conversation other than this
    /// session: a child's (or grandchild's) traffic. An unknown 32-hex
    /// prefix counts only when something corroborates it — a wrapper
    /// waiting for its children, or a transcript that names this session or
    /// a known child as its sender (or lists it as a spawn) — else it stays
    /// the parent's own (re-checked after [`NEGATIVE_TTL`]). Without a brain
    /// directory nothing could corroborate, so any such prefix counts.
    fn foreign_conversation(&mut self, id: &str) -> Option<String> {
        let (prefix, _) = id.split_once(':')?;
        if prefix == self.session_id {
            return None;
        }
        if self.nodes.contains_key(prefix) {
            return Some(prefix.to_owned());
        }
        if !is_conversation_id(prefix) {
            return None;
        }
        if self.brain_root.is_none() {
            return Some(prefix.to_owned());
        }
        if self
            .negative
            .get(prefix)
            .is_some_and(|at| at.elapsed() < NEGATIVE_TTL)
        {
            return None;
        }
        let corroborated = self.wrappers.values().any(Wrapper::pending)
            || self.owner_on_disk(prefix).is_some()
            || self.listing_owner(prefix).is_some();
        if corroborated {
            self.negative.remove(prefix);
            Some(prefix.to_owned())
        } else {
            self.negative
                .insert(prefix.to_owned(), std::time::Instant::now());
            None
        }
    }

    fn path_of(&self, conversation: &str) -> Vec<String> {
        self.nodes
            .get(conversation)
            .map(|n| n.path.clone())
            .unwrap_or_default()
    }

    /// `owner`'s spawn index, brought up to date (`None` without a brain
    /// directory).
    fn index(&mut self, owner: &str) -> Option<&OwnerIndex> {
        let brain = self.brain_root.as_ref()?;
        let index = self
            .indexes
            .entry(owner.to_owned())
            .or_insert_with(|| OwnerIndex::new(&logs_dir(brain, owner)));
        index.refresh();
        Some(index)
    }

    fn spawns_of(&mut self, owner: &str) -> Vec<SpawnMeta> {
        self.index(owner)
            .map(|index| index.spawns.clone())
            .unwrap_or_default()
    }

    /// The spawn calls (`INVOKE_SUBAGENT` steps) of `owner` with a child that
    /// has its chip: the wrapper of each is accounted for, whichever of the
    /// call's children spoke first.
    fn chipped_steps(&mut self, owner: &str) -> HashSet<i64> {
        self.spawns_of(owner)
            .into_iter()
            .filter(|m| self.nodes.contains_key(&m.conversation_id))
            .filter_map(|m| m.step)
            .collect()
    }

    /// The wrappers `held` takes, in the order they claim their children
    /// ([`Self::claim_spawns`]): as they opened, those that completed first
    /// (they did spawn; one that failed may not have) and those let go last
    /// ([`Wrapper::stale`]: never a waiting one's children).
    fn claim_order(&self, held: impl Fn(&str, &Wrapper) -> bool) -> Vec<String> {
        let mut held: Vec<(&String, &Wrapper)> = self
            .wrapper_order
            .iter()
            .filter_map(|id| Some((id, self.wrappers.get(id)?)))
            .filter(|(id, w)| held(id, w))
            .collect();
        held.sort_by_key(|(_, w)| (w.stale, !w.completed()));
        held.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// The children with no chip yet that the held wrapper `id` gives theirs,
    /// `rivals` being the wrappers still to claim after it. The wire never
    /// says which call spawned which child, but each call that ran is one
    /// `INVOKE_SUBAGENT` step of its owner's transcript. So a wrapper takes
    /// the oldest step no other has, and with it only what no rival could
    /// take (one held alone takes everything): as many wrappers go unmatched,
    /// and so render, as calls spawned nothing.
    fn claim_spawns(&mut self, id: &str, rivals: &[String]) -> Claim {
        let Some((owner, before)) = self.wrappers.get(id).map(|w| (w.owner.clone(), w.before.clone())) else {
            return Claim::default();
        };
        let chipped = self.chipped_steps(&owner);
        let mut spawns = self.spawns_of(&owner);
        spawns.retain(|m| !before.contains(&m.conversation_id) && !self.nodes.contains_key(&m.conversation_id));
        // A step with a chip already is another wrapper's: its other
        // children are no sign that this one spawned.
        let own = oldest_step(&spawns, &before, &chipped);
        let rivals: Vec<&Wrapper> = rivals
            .iter()
            .filter_map(|rival| self.wrappers.get(rival))
            .filter(|w| w.owner == owner && !w.consumed)
            .collect();
        spawns.retain(|m| Some(m.step) == own || rivals.iter().all(|w| w.before.contains(&m.conversation_id)));
        Claim {
            spawns,
            own: own.is_some(),
        }
    }

    /// The held wrapper of `owner` whose call spawned a child just heard of,
    /// `step` being its `INVOKE_SUBAGENT` step (`None` until it is on disk).
    /// The steps with no chip yet are dealt out as [`Self::claim_spawns`]
    /// will deal them, so a child speaking never uses up the wrapper a silent
    /// one of another call is left to. Its step dealt to none, it takes the
    /// first wrapper left without one, else the first of all: one that
    /// completed, then the oldest, one let go only after those still waiting.
    /// One that failed of itself spawned nothing and is never taken.
    fn spawning_wrapper(&mut self, owner: &str, step: Option<i64>) -> Option<String> {
        let mut dealt = self.chipped_steps(owner);
        let mut spawns = self.spawns_of(owner);
        spawns.retain(|m| !self.nodes.contains_key(&m.conversation_id));
        let held = self.claim_order(|_, w| w.owner == owner && !w.consumed && !w.failed_itself());
        let mut spare = None;
        for id in &held {
            let Some(wrapper) = self.wrappers.get(id) else {
                continue;
            };
            match oldest_step(&spawns, &wrapper.before, &dealt) {
                Some(own) if step.is_some() && own == step => return Some(id.clone()),
                Some(Some(own)) => {
                    dealt.insert(own);
                }
                _ => spare = spare.or(Some(id)),
            }
        }
        spare.or(held.first()).cloned()
    }

    /// The session or known child whose transcript lists `conversation` as
    /// a spawn.
    fn listing_owner(&mut self, conversation: &str) -> Option<String> {
        let owners: Vec<String> = std::iter::once(self.session_id.clone())
            .chain(self.order.iter().cloned())
            .collect();
        owners.into_iter().find(|owner| {
            self.spawns_of(owner)
                .iter()
                .any(|m| m.conversation_id == conversation)
        })
    }

    /// Who spawned `conversation`, by the sender of the first message in its
    /// own transcript — when that is this session or a known child.
    fn owner_on_disk(&self, conversation: &str) -> Option<String> {
        let brain = self.brain_root.as_ref()?;
        let dir = logs_dir(brain, conversation);
        [TRANSCRIPT_FULL, TRANSCRIPT].iter().find_map(|name| {
            first_steps(&dir.join(name), SENDER_SCAN_LINES)
                .iter()
                .filter(|step| step.get("type").and_then(Value::as_str) == Some("SYSTEM_MESSAGE"))
                .flat_map(|step| {
                    system_messages(
                        step.get("content")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    )
                })
                .map(|(sender, _)| sender)
                .find(|sender| *sender == self.session_id || self.nodes.contains_key(sender))
        })
    }

    /// First wire traffic of an unknown child: give it its chip now (with
    /// its spec when the owner's transcript has it), under its owner.
    fn adopt(&mut self, conversation: &str) -> Vec<AgentEvent> {
        if self.nodes.contains_key(conversation) {
            return Vec::new();
        }
        let owner = self
            .owner_on_disk(conversation)
            .or_else(|| self.listing_owner(conversation))
            .or_else(|| {
                // The newest wrapper still waiting, else the newest let go.
                let unconsumed = || {
                    self.wrapper_order
                        .iter()
                        .rev()
                        .filter_map(|id| self.wrappers.get(id))
                        .filter(|w| !w.consumed)
                };
                unconsumed()
                    .find(|w| w.pending())
                    .or_else(|| unconsumed().next())
                    .map(|w| w.owner.clone())
            })
            .unwrap_or_else(|| self.session_id.clone());
        let meta = self
            .spawns_of(&owner)
            .into_iter()
            .find(|m| m.conversation_id == conversation)
            .unwrap_or_else(|| SpawnMeta::bare(conversation));
        // A sibling of the same call spoke first: that took its wrapper, and
        // another still held is not this child's.
        if meta.step.is_none_or(|step| !self.chipped_steps(&owner).contains(&step))
            && let Some(wrapper) = self.spawning_wrapper(&owner, meta.step)
        {
            self.consume_wrapper(wrapper);
        }
        self.open_child(&owner, meta, true)
    }

    /// Wrapper `id` spawned the children now getting chips: it never
    /// renders.
    fn consume_wrapper(&mut self, id: String) {
        let completed = match self.wrappers.get_mut(&id) {
            Some(w) => {
                w.consumed = true;
                w.completion.is_some()
            }
            None => false,
        };
        if completed {
            self.drop_wrapper(&id);
            self.retired.insert(id);
        }
    }

    /// The call ids of the spawn wrappers held back. No event said them, yet
    /// each may still render, as the call and its result at once
    /// ([`Self::render_wrapper`]).
    pub(crate) fn held_spawns(&self) -> Vec<String> {
        self.wrapper_order.clone()
    }

    fn drop_wrapper(&mut self, id: &str) -> Option<Wrapper> {
        self.wrapper_order.retain(|w| w != id);
        self.wrappers.remove(id)
    }

    fn on_wrapper(&mut self, owner: &str, id: &str, update: &Value) -> Vec<AgentEvent> {
        if !self.wrappers.contains_key(id) {
            let before = self
                .spawns_of(owner)
                .into_iter()
                .map(|m| m.conversation_id)
                .collect();
            self.wrapper_order.push(id.to_owned());
            self.wrappers.insert(
                id.to_owned(),
                Wrapper {
                    owner: owner.to_owned(),
                    opening: update.clone(),
                    completion: None,
                    consumed: false,
                    by_cancel: false,
                    late_failure: None,
                    before,
                    since: tokio::time::Instant::now(),
                    stale: false,
                },
            );
        }
        // Its failed end is in and held (`late_failure`): it is over.
        if self.wrappers.get(id).is_some_and(|w| w.late_failure.is_some()) {
            return Vec::new();
        }
        // Its children already have chips: its end is no news, and never
        // renders beside them. Where a cancel gave them those chips, that
        // goes for a failed end too (the cancel's doing, R2); where their
        // own traffic did (adopted), a failure still renders below.
        if self
            .wrappers
            .get(id)
            .is_some_and(|w| w.consumed && (w.by_cancel || !reports_failure(update)))
            && is_terminal(update)
        {
            self.drop_wrapper(id);
            self.retired.insert(id.to_owned());
            return Vec::new();
        }
        if self.cancel_sent && reports_failure(update) {
            // A cancel of ours is out: its doing, or the spawn's own
            // failure? Known once the prompt settles.
            if let Some(wrapper) = self.wrappers.get_mut(id) {
                wrapper.late_failure = Some(update.clone());
            }
            return Vec::new();
        }
        if reports_failure(update) {
            // A failed spawn stays visible: its error is never swallowed.
            let Some(wrapper) = self.drop_wrapper(id) else {
                return Vec::new();
            };
            return self.render_wrapper(&wrapper, Some(update), true);
        }
        if update.get("status").and_then(Value::as_str) != Some("completed") {
            return Vec::new();
        }
        // (A consumed one was retired above, or rendered failed.)
        let Some(w) = self.wrappers.get_mut(id) else {
            return Vec::new();
        };
        w.completion = Some(update.clone());
        w.since = tokio::time::Instant::now();
        // One of the owner's that completed before may still wait for its
        // children: what is on disk now can be theirs.
        let held = self.claim_order(|held, w| held == id || (w.owner == owner && w.pending()));
        let mut events = Vec::new();
        for (at, id) in held.iter().enumerate() {
            if self.wrappers.get(id).is_none_or(|w| w.completion.is_none()) {
                continue;
            }
            let claim = self.claim_spawns(id, &held[at + 1..]);
            // Not on disk yet, or the `INVOKE_SUBAGENT` is but its
            // `PLANNER_RESPONSE` (the specs) lands only after the call's other
            // tool steps settle: hold on, and let each child's first wire frame
            // adopt it with whatever has landed by then.
            if !claim.own || claim.spawns.iter().any(|m| !m.has_spec) {
                continue;
            }
            self.drop_wrapper(id);
            self.retired.insert(id.clone());
            for meta in claim.spawns {
                events.extend(self.open_child(owner, meta, true));
            }
        }
        events
    }

    /// The wrapper as the plain tool call it is (failure, or no children).
    /// A failure always settles as an error, whatever status it carried.
    fn render_wrapper(
        &self,
        wrapper: &Wrapper,
        last: Option<&Value>,
        failed: bool,
    ) -> Vec<AgentEvent> {
        let path = self.path_of(&wrapper.owner);
        let mut events: Vec<AgentEvent> = map_update(&wrapper.opening)
            .into_iter()
            .filter(|e| matches!(e, AgentEvent::ToolCall { .. }))
            .collect();
        if let Some(last) = last {
            let same = *last == wrapper.opening;
            events.extend(
                map_update(last)
                    .into_iter()
                    .filter(|e| !same || !matches!(e, AgentEvent::ToolCall { .. })),
            );
        }
        if failed {
            let id = wrapper
                .opening
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let mut resolved = false;
            for event in &mut events {
                if let AgentEvent::ToolResult { is_error, .. } = event {
                    *is_error = true;
                    resolved = true;
                }
            }
            if !resolved {
                events.push(AgentEvent::ToolResult {
                    id,
                    is_error: true,
                    output: None,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                });
            }
        }
        events.into_iter().map(|e| wrap(&path, e)).collect()
    }

    /// While an owner is watched after a `manage_subagents` call, apply any
    /// kill its transcript has gained.
    fn watch_kills(&mut self) -> Vec<AgentEvent> {
        if self.kill_watch.is_empty() {
            return Vec::new();
        }
        self.kill_watch
            .retain(|_, since| since.elapsed() < KILL_WATCH);
        let owners: Vec<String> = self.kill_watch.keys().cloned().collect();
        owners
            .iter()
            .flat_map(|owner| self.apply_kills(owner))
            .collect()
    }

    /// Settle `Interrupted` the children (and their descendants) each new
    /// kill in `owner`'s transcript ended, and stop their tails.
    fn apply_kills(&mut self, owner: &str) -> Vec<AgentEvent> {
        let kills = self
            .index(owner)
            .map(|index| index.kills.clone())
            .unwrap_or_default();
        let mut ended: Vec<String> = Vec::new();
        for kill in kills {
            let key = (owner.to_owned(), kill.step, kill.ordinal);
            if self.applied_kills.contains(&key) {
                continue;
            }
            let hits: Vec<String> = self
                .order
                .iter()
                .filter(|conversation| {
                    let Some(node) = self.nodes.get(*conversation) else {
                        return false;
                    };
                    if node.owner != owner {
                        return false;
                    }
                    let newer = node.since.is_some_and(|since| since >= kill.step);
                    match &kill.target {
                        KillTarget::Ids(ids) => ids.iter().any(|id| id == *conversation),
                        KillTarget::All => !newer,
                        KillTarget::Roles { list, .. } => {
                            !newer
                                && !node.settled.load(Ordering::SeqCst)
                                && node
                                    .role
                                    .as_deref()
                                    .is_some_and(|role| role_listed(list, role.trim()))
                        }
                    }
                })
                .cloned()
                .collect();
            // A roles line can't tell same-named siblings apart: only when
            // exactly the killed count of open children match. Otherwise
            // leave it, and the call's own arguments settle it once they
            // land (or teardown does).
            if let KillTarget::Roles { count, .. } = &kill.target
                && *count != Some(hits.len())
            {
                continue;
            }
            self.applied_kills.insert(key);
            for conversation in hits {
                if !ended.contains(&conversation) {
                    ended.push(conversation);
                }
            }
        }
        // "…and their descendants".
        let descendants: Vec<String> = self
            .order
            .iter()
            .filter(|c| !ended.contains(c))
            .filter(|c| {
                self.nodes.get(*c).is_some_and(|node| {
                    ended.iter().any(|e| {
                        self.nodes
                            .get(e)
                            .and_then(|n| n.path.last())
                            .is_some_and(|spawn| node.path.contains(spawn))
                    })
                })
            })
            .cloned()
            .collect();
        ended.extend(descendants);
        for conversation in &ended {
            if let Some(node) = self.nodes.get_mut(conversation) {
                node.stop.take();
            }
        }
        self.settle(ended, DoneStatus::Interrupted)
    }

    /// Register a child of `owner`, start its tail (when `tail`), and
    /// return its chip: the call plus its (eager) result, as a background
    /// spawn's tool returns at once — the child's lifecycle rides its tagged
    /// Done.
    fn open_child(&mut self, owner: &str, meta: SpawnMeta, tail: bool) -> Vec<AgentEvent> {
        let owner_path = self.path_of(owner);
        let spawn_id = spawn_tool_id(&meta.conversation_id);
        let mut path = owner_path.clone();
        path.push(spawn_id.clone());
        let settled = Arc::new(AtomicBool::new(false));
        let let_go = Arc::new(AtomicBool::new(false));
        let since = meta
            .step
            .or_else(|| self.indexes.get(owner).and_then(|index| index.latest));
        let label = meta.label();
        let last_activity = Arc::new(AtomicU64::new(self.stamp(tokio::time::Instant::now())));
        let stop = if tail {
            self.start_tail(
                &meta.conversation_id,
                owner,
                &path,
                &label,
                ChildFlags {
                    settled: &settled,
                    let_go: &let_go,
                    last_activity: &last_activity,
                },
            )
        } else {
            None
        };
        self.nodes.insert(
            meta.conversation_id.clone(),
            Node {
                owner: owner.to_owned(),
                path,
                role: meta.role.clone(),
                label,
                since,
                settled,
                let_go,
                last_activity,
                acked_settled: false,
                cancelled: false,
                stop,
            },
        );
        self.order.push(meta.conversation_id.clone());
        vec![
            wrap(
                &owner_path,
                AgentEvent::ToolCall {
                    id: spawn_id.clone(),
                    call: meta.call(),
                },
            ),
            wrap(
                &owner_path,
                AgentEvent::ToolResult {
                    id: spawn_id,
                    is_error: false,
                    output: None,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                },
            ),
        ]
    }

    fn start_tail(
        &mut self,
        conversation: &str,
        parent: &str,
        path: &[String],
        label: &str,
        flags: ChildFlags<'_>,
    ) -> Option<oneshot::Sender<()>> {
        let brain = self.brain_root.clone()?;
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        if self.nodes.values().filter(|n| n.tail_live()).count() >= MAX_LIVE_TAILS {
            // Make room: stop the oldest settled child's tail.
            let oldest = self.order.iter().find(|c| {
                self.nodes
                    .get(*c)
                    .is_some_and(|n| n.tail_live() && n.settled.load(Ordering::SeqCst))
            });
            let oldest = oldest.cloned()?;
            if let Some(node) = self.nodes.get_mut(&oldest) {
                node.stop.take();
            }
        }
        let (stop_tx, stop_rx) = oneshot::channel();
        runtime.spawn(tail_task(
            TailSpec {
                event_tx: self.event_tx.clone(),
                lifecycle: self.lifecycle.clone(),
                dir: logs_dir(&brain, conversation),
                conversation: conversation.to_owned(),
                parent: parent.to_owned(),
                label: label.to_owned(),
                path: path.to_vec(),
                settled: Arc::clone(flags.settled),
                let_go: Arc::clone(flags.let_go),
                last_activity: Arc::clone(flags.last_activity),
                epoch: self.epoch,
                idle_stop: TAIL_IDLE_STOP.min(self.silence),
            },
            stop_rx,
        ));
        Some(stop_tx)
    }
}

/// A child's state shared between the tracker and its tail ([`Node`]).
#[derive(Clone, Copy)]
struct ChildFlags<'a> {
    settled: &'a Arc<AtomicBool>,
    let_go: &'a Arc<AtomicBool>,
    last_activity: &'a Arc<AtomicU64>,
}

struct TailSpec {
    event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    lifecycle: LifecycleTx,
    dir: PathBuf,
    /// The child's conversation id.
    conversation: String,
    /// Its owner: the session, or a child.
    parent: String,
    label: String,
    path: Vec<String>,
    settled: Arc<AtomicBool>,
    /// Let go for silence by the session loop ([`Node::let_go`]).
    let_go: Arc<AtomicBool>,
    /// Its sign of life, shared with the tracker ([`Node::last_activity`]):
    /// bumped with every step read here and every tagged wire frame there.
    last_activity: Arc<AtomicU64>,
    epoch: tokio::time::Instant,
    /// How long it may stay silent before it stops ([`TAIL_IDLE_STOP`] by
    /// default).
    idle_stop: Duration,
}

/// `at` in ms since `epoch` (an activity stamp).
fn stamp(epoch: tokio::time::Instant, at: tokio::time::Instant) -> u64 {
    u64::try_from(at.saturating_duration_since(epoch).as_millis()).unwrap_or(u64::MAX)
}

/// What a tail says of one transcript step, in order: a tagged event (on
/// `event_tx`) or a lifecycle notice (to the session loop).
enum Say {
    Event(AgentEvent),
    Notice(SubagentLifecycle),
}

/// One child's transcript tail: thinking, replies, errors, its report and
/// its parent's messages into tagged events, and its settling Done. Sleeps
/// before every read, so the chip the tracker returned alongside starting
/// it is always sent first; backs off while quiet and stops once settled
/// and idle for [`TAIL_IDLE_STOP`]. Ends when the tracker stops it (a kill,
/// session teardown after `finish_open` settled it) or the consumer hangs
/// up.
async fn tail_task(spec: TailSpec, mut stop: oneshot::Receiver<()>) {
    let TailSpec {
        event_tx,
        lifecycle,
        dir,
        conversation,
        parent,
        label,
        path,
        settled,
        let_go,
        last_activity: heard,
        epoch,
        idle_stop,
    } = spec;
    // Said only after `settled` changed, so the session loop reads the new
    // state when it looks; and only after the tagged reopen it goes with is
    // on `event_tx` (R1): the loop's answer to a `Reopened` racing a cancel
    // (the re-settling `Interrupted` Done, [`AntigravityTracker::acknowledge`])
    // goes out on that same channel, so it always lands after the reopen.
    let reopened = || SubagentLifecycle::Reopened {
        id: conversation.clone(),
        owner: parent.clone(),
    };
    let settled_as = |status: DoneStatus| SubagentLifecycle::Settled {
        id: conversation.clone(),
        owner: parent.clone(),
        label: label.clone(),
        status,
    };
    let mut reader: Option<TailReader> = None;
    let mut waited = 0u32;
    let mut state = TailState::new(&parent);
    let mut cadence = TAIL_POLL;
    // Whether the child is settled only because the session loop let it go
    // for silence is the shared `let_go` bit, never this tail's own memory:
    // a reopen it never saw (a new call on the wire) clears it too. A quiet
    // settled child stops its tail unless let go; one let go is still read,
    // so its late report reopens and settles it. A reopen clears the bit.
    let reopen_flags = |was_settled: bool| {
        if was_settled {
            let_go.store(false, Ordering::SeqCst);
        }
        was_settled
    };
    let mut error_since: Option<tokio::time::Instant> = None;
    loop {
        let floor = if settled.load(Ordering::SeqCst) {
            SETTLED_POLL
        } else {
            TAIL_POLL
        };
        tokio::select! {
            _ = &mut stop => return,
            _ = tokio::time::sleep(cadence.max(floor)) => {}
        }
        if event_tx.is_closed() {
            return;
        }
        if reader.is_none() {
            let full = dir.join(TRANSCRIPT_FULL);
            let plain = dir.join(TRANSCRIPT);
            if full.is_file() {
                reader = Some(TailReader::new(full));
            } else if plain.is_file() {
                waited += 1;
                if waited > FULL_WAIT_POLLS {
                    reader = Some(TailReader::new(plain));
                }
            }
        }
        let steps = reader
            .as_mut()
            .map(TailReader::read_new)
            .unwrap_or_default();
        if steps.is_empty() {
            cadence = (cadence * 2).min(TAIL_POLL_MAX);
            // Quiet since its last sign of life, the wire's included.
            let last = epoch + Duration::from_millis(heard.load(Ordering::SeqCst));
            if tokio::time::Instant::now().saturating_duration_since(last) >= idle_stop {
                if reader.is_none() {
                    // Its transcript never appeared: let go, `Interrupted`,
                    // so it wakes nothing; its wire traffic reopens it.
                    if settled
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                    {
                        let _ = lifecycle.send(settled_as(DoneStatus::Interrupted));
                        let _ = event_tx
                            .send(Ok(wrap(&path, done(DoneStatus::Interrupted))))
                            .await;
                    }
                    return;
                }
                // Settled by itself or by a kill: done. Let go for
                // silence: read on, its report may still come.
                if settled.load(Ordering::SeqCst) && !let_go.load(Ordering::SeqCst) {
                    return;
                }
            }
        } else {
            cadence = TAIL_POLL;
            heard.store(stamp(epoch, tokio::time::Instant::now()), Ordering::SeqCst);
        }
        for step in steps {
            // Stopped (a kill, teardown) mid-batch: a later step of it is
            // no news, nor a reopen of a child just ended.
            if !matches!(stop.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
                return;
            }
            for out in state.step(&step) {
                // Stopped between outs (a cancel's settle landing while it
                // sends): nothing more of it, above all no reopen.
                if !matches!(stop.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
                    return;
                }
                // In order: each tagged event before the `Reopened` it brings
                // (R1), each `Settled` (as everywhere) before its Done.
                let mut said: Vec<Say> = Vec::with_capacity(4);
                match out {
                    TailOut::Event(event) => {
                        // Activity after a settle: reopen first, or the
                        // engine drops it as a straggler.
                        if reopen_flags(
                            settled
                                .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
                                .is_ok(),
                        ) {
                            said.push(Say::Event(reopen()));
                            said.push(Say::Notice(reopened()));
                        }
                        said.push(Say::Event(event));
                    }
                    TailOut::Reopen(event) => {
                        let was_settled = reopen_flags(settled.swap(false, Ordering::SeqCst));
                        said.push(Say::Event(event));
                        if was_settled {
                            said.push(Say::Notice(reopened()));
                        }
                    }
                    TailOut::Done(status) => {
                        // Let go for silence by the session loop: its own
                        // end is still news, said after a reopen. Settled
                        // by this tail or a kill: a late end is no news (a
                        // killed child's never wakes its parent).
                        if let_go.load(Ordering::SeqCst)
                            && reopen_flags(
                                settled
                                    .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_ok(),
                            )
                        {
                            said.push(Say::Event(reopen()));
                            said.push(Say::Notice(reopened()));
                        }
                        if settled
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok()
                        {
                            said.push(Say::Notice(settled_as(status)));
                            said.push(Say::Event(done(status)));
                        }
                    }
                }
                for say in said {
                    match say {
                        Say::Event(event) => {
                            if event_tx.send(Ok(wrap(&path, event))).await.is_err() {
                                return;
                            }
                        }
                        Say::Notice(notice) => {
                            let _ = lifecycle.send(notice);
                        }
                    }
                }
            }
        }
        // A system error that ends the transcript: once it stays quiet,
        // the child is not coming back on its own.
        if state.system_error {
            let since = *error_since.get_or_insert_with(tokio::time::Instant::now);
            if since.elapsed() >= ERROR_QUIET
                && settled
                    .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                let _ = lifecycle.send(settled_as(DoneStatus::Errored));
                if event_tx
                    .send(Ok(wrap(&path, done(DoneStatus::Errored))))
                    .await
                    .is_err()
                {
                    return;
                }
            }
        } else {
            error_since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write as _;

    /// A live 6-way batch.
    const PARENT: &str = "727dcf8c-5e5f-4da6-a8af-d09b8151e4b8";
    const CHILDREN: [&str; 6] = [
        "3b66c827f5cd911bb63dca61984985c7",
        "3d930b9902fd5875056b6d8ed9f47c2f",
        "6d77093b08e74f3217642ed907427213",
        "74c231dbc9b0e61cbe1fc11d75379dde",
        "5acfbb921ae8a79673f4bb2f15a4f876",
        "7c23de6a4aa3ed788d60b09e918aa03e",
    ];
    const ROLES: [&str; 6] = [
        "Pill Harness Architecture Auditor",
        "OpenCode Pi Crush ACP Researcher",
        "Cline Roo Kilo Continue Researcher",
        "Codex GeminiCLI Zed ACP Researcher",
        "Goose OpenHands Aider ADE Researcher",
        "LLM Routers & Gateways Researcher",
    ];

    type Rx = mpsc::Receiver<Result<AgentEvent, HarnessError>>;

    type LifecycleRx = mpsc::UnboundedReceiver<SubagentLifecycle>;

    fn tracker(brain: Option<&Path>) -> (AntigravityTracker, Rx) {
        let (t, rx, _lifecycle) = tracker_with_lifecycle(brain);
        (t, rx)
    }

    /// [`tracker`], with the lifecycle it says kept to read.
    fn tracker_with_lifecycle(brain: Option<&Path>) -> (AntigravityTracker, Rx, LifecycleRx) {
        let (tx, rx) = mpsc::channel(256);
        let (life_tx, life_rx) = mpsc::unbounded_channel();
        (
            AntigravityTracker::new(PARENT.into(), tx, brain.map(Path::to_path_buf), life_tx),
            rx,
            life_rx,
        )
    }

    fn append(brain: &Path, conversation: &str, file: &str, steps: &[Value]) {
        let dir = logs_dir(brain, conversation);
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(file))
            .unwrap();
        for step in steps {
            writeln!(f, "{step}").unwrap();
        }
    }

    fn spec(role: &str, model: &str) -> Value {
        json!({"Role": role, "TypeName": "self", "Model": model, "Prompt": format!("Audit as {role}")})
    }

    /// `PLANNER_RESPONSE` with an `invoke_subagent` call, as
    /// `transcript_full.jsonl` stores it (args decoded).
    fn planner(index: i64, specs: Vec<Value>) -> Value {
        json!({
            "step_index": index, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "invoke_subagent", "args": {
                "Subagents": specs,
                "toolAction": "Launching parallel research subagents",
                "toolSummary": "Launch research subagents",
            }}],
        })
    }

    /// `INVOKE_SUBAGENT`, in the real pretty-printed shape.
    fn invoke(index: i64, ids: &[&str]) -> Value {
        let mut content = String::from(
            "Created At: 2026-12-10T00:59:44+04:00\nCompleted At: 2026-12-10T00:59:45+04:00\nCreated the following subagents:\n",
        );
        for id in ids {
            content.push_str(&format!(
                "{{\n  \"conversationId\":  \"{id}\",\n  \"logAbsoluteUri\":  \"file:///b/brain/{id}/.system_generated/logs/transcript.jsonl\",\n  \"workspaceUris\":  [\n    \"file:///w\"\n  ]\n}}\n"
            ));
        }
        content.push_str("The subagents will send you a message when they have completed their task or require guidance. There is no need to poll for their responses.");
        json!({"step_index": index, "source": "MODEL", "type": "INVOKE_SUBAGENT", "status": "DONE", "content": content})
    }

    /// `manage_subagents` as the real transcripts hold it, and its result.
    fn manage(index: i64, args: Value) -> Value {
        json!({"step_index": index, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "manage_subagents", "args": args},
                {"name": "run_command", "args": {"CommandLine": "ls"}}]})
    }

    fn killed(index: i64, roles: &[&str]) -> Value {
        json!({"step_index": index, "source": "MODEL", "type": "GENERIC", "status": "DONE",
            "content": format!("Created At: 2026-12-07T18:59:06+04:00\nCompleted At: 2026-12-07T18:59:06+04:00\nSuccessfully killed {} subagent(s) and their descendants.\nKilled roles: {}", roles.len(), roles.join(", "))})
    }

    fn wrapper_open(conversation: &str, n: u32) -> Value {
        json!({
            "sessionUpdate": "tool_call", "toolCallId": format!("{conversation}:{n}"),
            "title": "Running start_subagent", "kind": "other", "status": "in_progress", "rawInput": {},
        })
    }

    fn wrapper_done(conversation: &str, n: u32) -> Value {
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("{conversation}:{n}"),
            "status": "completed", "rawOutput": {"isError": false},
        })
    }

    fn manage_call(n: u32, status: &str) -> Value {
        json!({
            "sessionUpdate": "tool_call", "toolCallId": format!("{PARENT}:{n}"),
            "title": "Running manage_subagents", "kind": "other", "status": status, "rawInput": {},
        })
    }

    fn child_call(conversation: &str, step: u32) -> Value {
        json!({
            "sessionUpdate": "tool_call", "toolCallId": format!("{conversation}:{step}"),
            "title": "Running run_command", "kind": "execute", "status": "in_progress",
            "rawInput": {"CommandLine": "git -C /w worktree list"},
        })
    }

    fn child_result(conversation: &str, step: u32) -> Value {
        json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("{conversation}:{step}"),
            "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": "ok"}}],
        })
    }

    fn system_message(index: i64, sender: &str, text: &str) -> Value {
        json!({
            "step_index": index, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": format!("The following is a <SYSTEM_MESSAGE> not actually sent by the user. It is provided by the system as important information to pay attention to.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-09T20:59:45Z sender={sender} priority=MESSAGE_PRIORITY_HIGH content={text}\n</SYSTEM_MESSAGE>"),
        })
    }

    /// The live 502 that ended child `82cdcb38…`.
    fn unreachable(index: i64) -> Value {
        json!({"step_index": index, "source": "SYSTEM", "type": "ERROR_MESSAGE", "status": "DONE",
            "error": "The model is currently unreachable.", "error_code": 502})
    }

    /// `(parent chain, leaf)` of a possibly nested tagged event.
    fn unwrap_tags(event: &AgentEvent) -> (Vec<&str>, &AgentEvent) {
        let mut chain = Vec::new();
        let mut leaf = event;
        while let AgentEvent::Subagent {
            parent_tool_use_id,
            event,
        } = leaf
        {
            chain.push(parent_tool_use_id.as_str());
            leaf = event;
        }
        (chain, leaf)
    }

    fn top_level_calls(events: &[AgentEvent]) -> Vec<(&str, &ToolCall)> {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolCall { id, call } => Some((id.as_str(), call)),
                _ => None,
            })
            .collect()
    }

    fn spawn_names(events: &[AgentEvent]) -> Vec<String> {
        top_level_calls(events)
            .into_iter()
            .filter(|(_, call)| call.is_subagent_spawn())
            .map(|(_, call)| match call {
                ToolCall::Unknown { name, .. } => name.clone(),
                _ => unreachable!(),
            })
            .collect()
    }

    /// The tagged Dones in `events`: `(owning chip, status)`.
    fn dones(events: &[AgentEvent]) -> Vec<(String, DoneStatus)> {
        events
            .iter()
            .filter_map(|event| match unwrap_tags(event) {
                (chain, AgentEvent::Done { status, .. }) if !chain.is_empty() => {
                    Some(((*chain.last().unwrap()).to_owned(), *status))
                }
                _ => None,
            })
            .collect()
    }

    /// Spawn the live batch: wrapper opens, the transcript gains the
    /// `INVOKE_SUBAGENT` step, the wrapper completes.
    fn spawn_batch(
        t: &mut AntigravityTracker,
        brain: &Path,
        file: &str,
        specs: Vec<Value>,
    ) -> Vec<AgentEvent> {
        let count = specs.len();
        append(brain, PARENT, file, &[planner(58, specs)]);
        let mut events = t.map(&wrapper_open(PARENT, 42));
        assert!(
            events.is_empty(),
            "the opaque wrapper is held back: {events:?}"
        );
        append(brain, PARENT, file, &[invoke(59, &CHILDREN[..count])]);
        events.extend(t.map(&wrapper_done(PARENT, 42)));
        events
    }

    async fn recv(rx: &mut Rx) -> AgentEvent {
        tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("tail emits")
            .expect("open")
            .expect("ok")
    }

    #[test]
    fn six_parallel_spawns_become_six_role_chips_and_child_traffic_is_tagged() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let specs = ROLES.iter().map(|r| spec(r, "inherit")).collect();
        let chips = spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, specs);

        let names = spawn_names(&chips);
        let expected: Vec<String> = ROLES.iter().map(|r| format!("Agent: {r}")).collect();
        assert_eq!(names, expected);
        for (i, (id, call)) in top_level_calls(&chips).into_iter().enumerate() {
            assert_eq!(id, spawn_tool_id(CHILDREN[i]));
            assert_eq!(call.subagent_model(), None, "Model inherit names no model");
            let ToolCall::Unknown {
                input: Some(input), ..
            } = call
            else {
                panic!("spawn chip input")
            };
            assert_eq!(input["conversation_id"], CHILDREN[i]);
            assert_eq!(input["role"], ROLES[i]);
            assert_eq!(input["subagent_type"], "self");
            assert_eq!(input["prompt"], format!("Audit as {}", ROLES[i]));
        }
        // A straggler update for the replaced wrapper stays dropped.
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty());
        // The wrapper never renders; each chip resolves eagerly.
        assert!(chips.iter().all(|e| !matches!(e,
            AgentEvent::ToolCall { id, .. } | AgentEvent::ToolResult { id, .. } if id.ends_with(":42"))));
        let results = chips
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    AgentEvent::ToolResult {
                        is_error: false,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(results, 6);

        // Every child's wire traffic lands under its own chip, never flat.
        for (i, child) in CHILDREN.iter().enumerate() {
            for update in [
                child_call(child, 1),
                child_result(child, 1),
                child_call(child, 2),
            ] {
                let events = t.map(&update);
                assert!(!events.is_empty());
                for event in &events {
                    let (chain, leaf) = unwrap_tags(event);
                    assert_eq!(chain, vec![spawn_tool_id(CHILDREN[i]).as_str()]);
                    assert!(matches!(leaf,
                        AgentEvent::ToolCall { id, .. } | AgentEvent::ToolResult { id, .. }
                            if id.starts_with(child)));
                }
            }
        }

        // The parent's own calls pass through untouched.
        let own = t.map(&json!({
            "sessionUpdate": "tool_call", "toolCallId": format!("{PARENT}:60"),
            "title": "Running schedule", "kind": "other", "status": "in_progress", "rawInput": {},
        }));
        assert!(
            matches!(own.as_slice(), [AgentEvent::ToolCall { id, .. }] if id == &format!("{PARENT}:60"))
        );
        let text = t.map(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Launched."}}));
        assert_eq!(
            text,
            vec![AgentEvent::TextDelta {
                text: "Launched.".into()
            }]
        );

        // Session teardown settles all six, once.
        let done = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(done.len(), 6);
        for event in &done {
            let (chain, leaf) = unwrap_tags(event);
            assert_eq!(chain.len(), 1);
            assert!(matches!(
                leaf,
                AgentEvent::Done {
                    status: DoneStatus::Interrupted,
                    ..
                }
            ));
        }
        assert!(t.finish_open(DoneStatus::Interrupted).is_empty());
    }

    #[test]
    fn inverted_file_order_and_a_stale_denied_call_still_pair_each_batch() {
        // The live shape (`c96f0372…`): step 82's INVOKE_SUBAGENT is written
        // before its own step-81 PLANNER_RESPONSE; a step-10 call that
        // never ran left its specs unpaired.
        let steps = vec![
            planner(10, vec![spec("Denied", "inherit")]),
            invoke(82, &CHILDREN[..2]),
            planner(81, vec![spec("A", "inherit"), spec("B", "inherit")]),
            planner(133, vec![spec("C", "gemini-3-pro")]),
            invoke(136, &CHILDREN[2..3]),
        ];
        let (spawns, kills) = parse_index(&steps);
        assert!(kills.is_empty());
        let paired: Vec<(&str, Option<&str>, Option<i64>)> = spawns
            .iter()
            .map(|m| (m.conversation_id.as_str(), m.role.as_deref(), m.step))
            .collect();
        assert_eq!(
            paired,
            vec![
                (CHILDREN[0], Some("A"), Some(82)),
                (CHILDREN[1], Some("B"), Some(82)),
                (CHILDREN[2], Some("C"), Some(136)),
            ]
        );
        assert!(spawns.iter().all(|m| m.has_spec));
        assert_eq!(spawns[2].model.as_deref(), Some("gemini-3-pro"));
    }

    #[test]
    fn specs_not_flushed_yet_hold_the_wrapper_until_the_child_speaks() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        // The INVOKE_SUBAGENT lands; its PLANNER_RESPONSE does not yet.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[invoke(82, &CHILDREN[..2])],
        );
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty(), "no bare chips");
        // It lands before the children's first frames: named chips, once.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[planner(
                81,
                vec![spec("Alpha", "inherit"), spec("Beta", "inherit")],
            )],
        );
        let first = t.map(&child_call(CHILDREN[0], 1));
        assert_eq!(spawn_names(&first), vec!["Agent: Alpha".to_owned()]);
        let second = t.map(&child_call(CHILDREN[1], 1));
        assert_eq!(spawn_names(&second), vec!["Agent: Beta".to_owned()]);
        assert!(spawn_names(&t.map(&child_call(CHILDREN[0], 2))).is_empty());
        // The wrapper was consumed: nothing renders at teardown but Dones.
        let end = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(dones(&end).len(), 2);
        assert!(top_level_calls(&end).is_empty());
    }

    #[test]
    fn a_child_speaking_before_its_wrapper_completes_gets_one_chip() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[planner(
                58,
                vec![spec("Alpha", "inherit"), spec("Beta", "inherit")],
            )],
        );
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[invoke(59, &CHILDREN[..2])],
        );
        let early = t.map(&child_call(CHILDREN[0], 1));
        assert_eq!(spawn_names(&early), vec!["Agent: Alpha".to_owned()]);
        // The completion is retired: no chip twice, no wrapper.
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty());
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty());
        let sibling = t.map(&child_call(CHILDREN[1], 1));
        assert_eq!(spawn_names(&sibling), vec!["Agent: Beta".to_owned()]);
        assert_eq!(dones(&t.finish_open(DoneStatus::Errored)).len(), 2);
    }

    #[test]
    fn manage_subagents_kill_and_kill_all_settle_their_children_interrupted() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let roles = [
            "Rust Core & Spec Analyst",
            "Packaging, CI & Docker Analyst",
            "Web Portal Analyst",
        ];
        let specs = roles.iter().map(|r| spec(r, "inherit")).collect();
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, specs);

        // `kill` by id: only that child.
        assert!(t.map(&manage_call(70, "in_progress")).len() == 1);
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[
                killed(71, &[roles[0]]),
                manage(
                    70,
                    json!({"Action": "kill", "ConversationIds": [CHILDREN[0]]}),
                ),
            ],
        );
        let done = t.map(&json!({"sessionUpdate": "tool_call_update",
            "toolCallId": format!("{PARENT}:70"), "status": "completed"}));
        assert_eq!(
            dones(&done),
            vec![(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]
        );
        // Its result still renders for the parent.
        assert!(done.iter().any(
            |e| matches!(e, AgentEvent::ToolResult { id, .. } if id == &format!("{PARENT}:70"))
        ));

        // `kill_all`, completing before its PLANNER_RESPONSE is on disk: the
        // result line (roles, one with a comma) settles them on a later frame.
        t.map(&manage_call(80, "in_progress"));
        let early = t.map(&json!({"sessionUpdate": "tool_call_update",
            "toolCallId": format!("{PARENT}:80"), "status": "completed"}));
        assert!(dones(&early).is_empty());
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[killed(81, &[roles[1], roles[2]])],
        );
        let later = t.map(&json!({"sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "Stopped them."}}));
        let mut settled = dones(&later);
        settled.sort_by(|a, b| a.0.cmp(&b.0));
        let mut expected = vec![
            (spawn_tool_id(CHILDREN[1]), DoneStatus::Interrupted),
            (spawn_tool_id(CHILDREN[2]), DoneStatus::Interrupted),
        ];
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(settled, expected);
        assert!(later.contains(&AgentEvent::TextDelta {
            text: "Stopped them.".into()
        }));
        // The PLANNER_RESPONSE landing late changes nothing; teardown has
        // nothing left to settle.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[manage(80, json!({"Action": "kill_all"}))],
        );
        assert!(dones(&t.map(&child_call(PARENT, 90))).is_empty());
        assert!(t.finish_open(DoneStatus::Errored).is_empty());
    }

    #[test]
    fn a_kill_older_than_a_child_never_reaches_it() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        // A resumed session's transcript: an earlier run's kill_all.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[
                manage(20, json!({"Action": "kill_all"})),
                killed(21, &["Old"]),
            ],
        );
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec("New", "inherit")],
        );
        t.map(&manage_call(30, "in_progress"));
        let events = t.map(&json!({"sessionUpdate": "tool_call_update",
            "toolCallId": format!("{PARENT}:30"), "status": "failed"}));
        assert!(dones(&events).is_empty());
        assert_eq!(dones(&t.finish_open(DoneStatus::Errored)).len(), 1);
    }

    #[test]
    fn a_roles_line_never_settles_a_same_named_sibling() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let specs = vec![spec("Researcher", "inherit"), spec("Researcher", "inherit")];
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, specs);
        t.map(&manage_call(70, "in_progress"));
        // The result line lands first: one killed, but two open children
        // carry that role, so it can't say which.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[killed(71, &["Researcher"])],
        );
        let done = t.map(&manage_call(70, "completed"));
        assert!(dones(&done).is_empty(), "{done:?}");
        assert!(dones(&t.map(&child_call(PARENT, 72))).is_empty());
        // The call's own arguments land: only the one it named.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[manage(
                70,
                json!({"Action": "kill", "ConversationIds": [CHILDREN[0]]}),
            )],
        );
        let settled = t.map(&child_call(PARENT, 73));
        assert_eq!(
            dones(&settled),
            vec![(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]
        );
        // The superseded roles line never comes back for the sibling.
        assert!(dones(&t.map(&child_call(PARENT, 74))).is_empty());
        assert_eq!(
            dones(&t.finish_open(DoneStatus::Errored)),
            vec![(spawn_tool_id(CHILDREN[1]), DoneStatus::Errored)]
        );
    }

    #[test]
    fn two_kill_calls_in_one_response_both_apply() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let specs = vec![
            spec("A", "inherit"),
            spec("B", "inherit"),
            spec("C", "inherit"),
        ];
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, specs);
        t.map(&manage_call(70, "in_progress"));
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[json!({"step_index": 70,
            "type": "PLANNER_RESPONSE", "status": "DONE", "tool_calls": [
                {"name": "manage_subagents", "args": {"Action": "kill", "ConversationIds": [CHILDREN[0]]}},
                {"name": "manage_subagents", "args": {"Action": "kill", "ConversationIds": [CHILDREN[2]]}},
            ]})],
        );
        let mut settled = dones(&t.map(&manage_call(70, "completed")));
        settled.sort_by(|a, b| a.0.cmp(&b.0));
        let mut expected = vec![
            (spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted),
            (spawn_tool_id(CHILDREN[2]), DoneStatus::Interrupted),
        ];
        expected.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(settled, expected);
    }

    #[test]
    fn the_index_keeps_only_the_steps_it_reads() {
        let brain = tempfile::tempdir().unwrap();
        let dir = logs_dir(brain.path(), PARENT);
        // A viewed file and a command output that mention the markers.
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[
                json!({"step_index": 1, "type": "VIEW_FILE", "content": "fn parse_index: INVOKE_SUBAGENT, invoke_subagent"}),
                json!({"step_index": 2, "type": "RUN_COMMAND", "content": "grep manage_subagents"}),
                json!({"step_index": 3, "type": "GENERIC", "content": "Message sent about start_subagent"}),
                planner(4, vec![spec("A", "inherit")]),
                invoke(5, &CHILDREN[..1]),
                killed(6, &["A"]),
            ],
        );
        let mut index = OwnerIndex::new(&dir);
        index.refresh();
        let kept: Vec<Option<i64>> = index.full.steps.iter().map(step_index).collect();
        assert_eq!(kept, vec![Some(4), Some(5), Some(6)]);
    }

    #[test]
    fn a_settled_child_starting_a_new_call_is_reopened_first() {
        let (mut t, _rx) = tracker(None);
        t.map(&child_call(CHILDREN[0], 1));
        t.nodes[CHILDREN[0]].settled.store(true, Ordering::SeqCst);
        // An update to a call from before the settle doesn't reopen.
        let update = t.map(&child_result(CHILDREN[0], 1));
        assert!(
            update
                .iter()
                .all(|e| !matches!(unwrap_tags(e).1, AgentEvent::Steered { .. }))
        );
        let woke = t.map(&child_call(CHILDREN[0], 9));
        assert!(matches!(
            unwrap_tags(&woke[0]).1,
            AgentEvent::Steered { .. }
        ));
        assert!(matches!(
            unwrap_tags(&woke[1]).1,
            AgentEvent::ToolCall { .. }
        ));
        let again = t.map(&child_call(CHILDREN[0], 10));
        assert_eq!(again.len(), 1, "reopened once");
    }

    #[test]
    fn single_spawn_reads_the_truncated_transcript_encoding() {
        // `transcript.jsonl`: Subagents JSON-encoded (here twice), other args
        // quoted; no `transcript_full.jsonl` yet.
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let encoded =
            serde_json::to_string(&json!([spec("Solo Researcher", "gemini-3-pro")])).unwrap();
        let encoded_twice = serde_json::to_string(&encoded).unwrap();
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT,
            &[json!({
                "step_index": 10, "type": "PLANNER_RESPONSE", "status": "DONE",
                "tool_calls": [{"name": "invoke_subagent", "args": {
                    "Subagents": encoded_twice, "toolAction": "\"Launching one\"",
                }}],
                "truncated_fields": ["tool_calls"],
            })],
        );
        assert!(t.map(&wrapper_open(PARENT, 7)).is_empty());
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT,
            &[invoke(11, &CHILDREN[..1])],
        );
        let chips = t.map(&wrapper_done(PARENT, 7));
        assert_eq!(
            spawn_names(&chips),
            vec!["Agent: Solo Researcher".to_owned()]
        );
        let (_, call) = top_level_calls(&chips)[0];
        assert_eq!(call.subagent_model(), Some("gemini-3-pro"));
    }

    #[test]
    fn spawn_model_is_named_only_when_overridden() {
        let call = |model: Option<&str>| {
            SpawnMeta {
                conversation_id: CHILDREN[0].into(),
                has_spec: true,
                role: Some("R".into()),
                model: model.map(str::to_owned),
                ..SpawnMeta::default()
            }
            .call()
        };
        assert_eq!(
            call(Some("claude-sonnet-5-5")).subagent_model(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(call(Some("inherit")).subagent_model(), None);
        assert_eq!(call(Some("Inherit")).subagent_model(), None);
        assert_eq!(call(Some("  ")).subagent_model(), None);
        assert_eq!(call(None).subagent_model(), None);
        assert!(call(None).is_subagent_spawn());
    }

    #[test]
    fn chip_labels_are_one_capped_line_falling_back_to_the_type() {
        let label = |role: Option<&str>, type_name: Option<&str>| {
            SpawnMeta {
                role: role.map(str::to_owned),
                type_name: type_name.map(str::to_owned),
                ..SpawnMeta::default()
            }
            .label()
        };
        assert_eq!(label(Some("  Deep\n\tDiver  "), None), "Deep Diver");
        let long = "x".repeat(200);
        let capped = label(Some(&long), None);
        assert_eq!(capped.chars().count(), ROLE_CAP);
        assert!(capped.ends_with('…'));
        assert_eq!(label(Some("   "), Some("explorer")), "explorer");
        assert_eq!(label(None, Some("explorer")), "explorer");
        assert_eq!(label(None, None), "Subagent");
    }

    #[test]
    fn a_missing_or_corrupt_transcript_still_tags_children_under_a_fallback_chip() {
        let brain = tempfile::tempdir().unwrap();
        // Corrupt: garbage lines and an INVOKE step with no ids.
        let dir = logs_dir(brain.path(), PARENT);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(TRANSCRIPT_FULL),
            "{not json\n\u{0}\u{1}\n{\"type\":\"INVOKE_SUBAGENT\",\"content\":7}\n",
        )
        .unwrap();
        // The second child's own transcript names the session as its sender.
        append(
            brain.path(),
            CHILDREN[1],
            TRANSCRIPT_FULL,
            &[system_message(0, PARENT, "Go")],
        );
        for brain_root in [Some(brain.path()), None] {
            let (mut t, _rx) = tracker(brain_root);
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            // Completed, but nothing readable: still held, awaiting children.
            assert!(t.map(&wrapper_done(PARENT, 42)).is_empty());

            // The waiting wrapper corroborates the first child.
            let first = t.map(&child_call(CHILDREN[0], 1));
            assert_eq!(spawn_names(&first), vec!["Agent: Subagent".to_owned()]);
            let tagged: Vec<_> = first
                .iter()
                .filter(|e| matches!(e, AgentEvent::Subagent { .. }))
                .collect();
            assert_eq!(tagged.len(), 1);
            let (chain, leaf) = unwrap_tags(tagged[0]);
            assert_eq!(chain, vec![spawn_tool_id(CHILDREN[0]).as_str()]);
            assert!(
                matches!(leaf, AgentEvent::ToolCall { id, .. } if id == &format!("{}:1", CHILDREN[0]))
            );
            assert!(
                top_level_calls(&first)
                    .iter()
                    .all(|(id, _)| id.starts_with(SPAWN_ID_PREFIX))
            );

            // A sibling after the wrapper was consumed: its own transcript
            // corroborates it.
            let second = t.map(&child_call(CHILDREN[1], 1));
            assert_eq!(spawn_names(&second), vec!["Agent: Subagent".to_owned()]);

            let done = t.finish_open(DoneStatus::Errored);
            assert_eq!(done.len(), 2);
            assert!(
                done.iter()
                    .all(|e| matches!(e, AgentEvent::Subagent { .. }))
            );
        }
    }

    #[test]
    fn an_uncorroborated_prefix_stays_the_parents_own() {
        let brain = tempfile::tempdir().unwrap();
        let stranger = "00000000000000000000000000000000";
        let (mut t, _rx) = tracker(Some(brain.path()));
        for step in [1, 2] {
            let events = t.map(&child_call(stranger, step));
            assert!(
                matches!(events.as_slice(), [AgentEvent::ToolCall { id, .. }] if id == &format!("{stranger}:{step}")),
                "flat, and remembered as no child: {events:?}"
            );
        }
        assert!(t.negative.contains_key(stranger));
        // Without a brain directory nothing could corroborate: it counts.
        let (mut t, _rx) = tracker(None);
        let events = t.map(&child_call(CHILDREN[3], 5));
        assert_eq!(spawn_names(&events), vec!["Agent: Subagent".to_owned()]);
        assert!(matches!(events.last(), Some(AgentEvent::Subagent { .. })));
        // Non-conversation prefixes are the parent's own.
        for id in ["main:31", "31", "tool-abc"] {
            let events = t.map(
                &json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": "Read", "kind": "read"}),
            );
            assert!(
                matches!(events.as_slice(), [AgentEvent::ToolCall { id: got, .. }] if got == id)
            );
        }
    }

    #[test]
    fn a_grandchild_is_tagged_under_its_child() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec(ROLES[0], "inherit")],
        );
        let child = CHILDREN[0];
        let grandchild = "0123456789abcdef0123456789abcdef";
        let late_grandchild = "fedcba9876543210fedcba9876543210";
        let child_chip = spawn_tool_id(child);

        // The child's own start_subagent arrives under its prefix.
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                system_message(0, PARENT, "Audit"),
                planner(3, vec![spec("Deep Diver", "gemini-3-flash")]),
            ],
        );
        assert!(t.map(&wrapper_open(child, 3)).is_empty());
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[invoke(4, &[grandchild])],
        );
        let chips = t.map(&wrapper_done(child, 3));
        assert!(
            top_level_calls(&chips).is_empty(),
            "nothing lands in the parent feed"
        );
        let (chain, leaf) = unwrap_tags(&chips[0]);
        assert_eq!(chain, vec![child_chip.as_str()]);
        assert!(matches!(leaf, AgentEvent::ToolCall { id, call }
            if id == &spawn_tool_id(grandchild)
                && call.is_subagent_spawn()
                && call.subagent_model() == Some("gemini-3-flash")));

        let traffic = t.map(&child_call(grandchild, 1));
        let (chain, leaf) = unwrap_tags(&traffic[0]);
        assert_eq!(
            chain,
            vec![child_chip.as_str(), spawn_tool_id(grandchild).as_str()]
        );
        assert!(
            matches!(leaf, AgentEvent::ToolCall { id, .. } if id == &format!("{grandchild}:1"))
        );

        // A grandchild the child's transcript doesn't list yet is placed by
        // the sender of its own first message.
        append(
            brain.path(),
            late_grandchild,
            TRANSCRIPT_FULL,
            &[system_message(0, child, "Go deeper")],
        );
        let late = t.map(&child_call(late_grandchild, 1));
        let (chain, leaf) = unwrap_tags(&late[0]);
        assert_eq!(chain, vec![child_chip.as_str()]);
        assert!(
            matches!(leaf, AgentEvent::ToolCall { id, call } if id == &spawn_tool_id(late_grandchild) && call.is_subagent_spawn())
        );
        let (chain, _) = unwrap_tags(late.last().unwrap());
        assert_eq!(
            chain,
            vec![child_chip.as_str(), spawn_tool_id(late_grandchild).as_str()]
        );

        // Teardown settles the deepest first.
        let done = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(done.len(), 3);
        assert_eq!(unwrap_tags(&done[0]).0.len(), 2);
        assert_eq!(unwrap_tags(&done[1]).0.len(), 2);
        assert_eq!(unwrap_tags(&done[2]).0, vec![child_chip.as_str()]);
    }

    #[test]
    fn killing_a_child_settles_its_descendants_too() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec("Lead", "inherit")],
        );
        let child = CHILDREN[0];
        let grandchild = "0123456789abcdef0123456789abcdef";
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[planner(3, vec![spec("Deep", "inherit")])],
        );
        t.map(&wrapper_open(child, 3));
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[invoke(4, &[grandchild])],
        );
        assert_eq!(t.map(&wrapper_done(child, 3)).len(), 2);
        t.map(&manage_call(70, "in_progress"));
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[manage(
                70,
                json!({"Action": "kill", "ConversationIds": format!("[\"{child}\"]")}),
            )],
        );
        let done = t.map(&manage_call(70, "completed"));
        let settled = dones(&done);
        assert_eq!(settled.len(), 2, "{done:?}");
        assert_eq!(settled[0].0, spawn_tool_id(grandchild), "deepest first");
        assert_eq!(settled[1].0, spawn_tool_id(child));
    }

    /// The end-turn drain holds off while a subagent may be at work: a
    /// held spawn wrapper, or a child not settled.
    #[test]
    fn a_held_wrapper_or_an_unsettled_child_is_active() {
        let (mut t, _rx) = tracker(None);
        assert!(!t.has_active(), "nothing spawned");
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        assert!(t.has_active(), "a held wrapper may still spawn");
        let _ = t.map(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("{PARENT}:9"),
            "status": "failed",
            "content": [{"type": "content", "content": {"type": "text", "text": "max_subagent_depth exceeded"}}],
        }));
        assert!(!t.has_active(), "a failed spawn rendered and is gone");

        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let chips = spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        assert!(!chips.is_empty(), "the child got its chip");
        assert!(t.has_active(), "a child at work");
        for node in t.nodes.values() {
            node.settled.store(true, Ordering::SeqCst);
        }
        assert!(!t.has_active(), "every child settled");
    }

    #[test]
    fn a_failed_start_subagent_stays_visible() {
        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        let failed = t.map(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("{PARENT}:9"),
            "status": "failed",
            "content": [{"type": "content", "content": {"type": "text", "text": "max_subagent_depth exceeded"}}],
        }));
        assert!(
            matches!(&failed[0], AgentEvent::ToolCall { id, .. } if id == &format!("{PARENT}:9"))
        );
        assert!(
            matches!(&failed[1], AgentEvent::ToolResult { id, is_error: true, output: Some(o), .. }
            if id == &format!("{PARENT}:9") && o.contains("max_subagent_depth"))
        );

        // A single terminal frame flagged isError renders once, too.
        let failed = t.map(&json!({
            "sessionUpdate": "tool_call", "toolCallId": format!("{PARENT}:11"),
            "title": "Running start_subagent", "status": "completed", "rawInput": {},
            "rawOutput": {"isError": true},
        }));
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert!(matches!(&failed[0], AgentEvent::ToolCall { .. }));
        assert!(matches!(
            &failed[1],
            AgentEvent::ToolResult { is_error: true, .. }
        ));
        assert!(t.finish_open(DoneStatus::Errored).is_empty());
    }

    /// A call agy says was cancelled, in either spelling.
    fn cancelled_update(id: &str, status: &str) -> Value {
        json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": status})
    }

    /// A cancelled `start_subagent` is over, as a failed one is: rendered at
    /// once as the failed call it is, never held as at work until teardown.
    #[test]
    fn a_cancelled_start_subagent_closes_at_once_as_failed() {
        for status in ["cancelled", "canceled"] {
            let (mut t, _rx) = tracker(None);
            let id = format!("{PARENT}:9");
            assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
            assert!(t.has_active(), "{status}: held while it may still spawn");
            let events = t.map(&cancelled_update(&id, status));
            assert_eq!(events.len(), 2, "{status}: {events:?}");
            assert!(
                matches!(&events[0], AgentEvent::ToolCall { id: call, .. } if *call == id),
                "{status}: {events:?}"
            );
            assert!(
                matches!(&events[1], AgentEvent::ToolResult { id: call, is_error: true, .. } if *call == id),
                "{status}: {events:?}"
            );
            assert!(!t.has_active(), "{status}: nothing left at work");
            assert!(t.wrappers.is_empty() && t.wrapper_order.is_empty(), "{status}");
            assert!(t.finish_open(DoneStatus::Interrupted).is_empty(), "{status}: said once");
        }
    }

    /// A wrapper already adopted by its children's traffic treats a late
    /// cancelled end as a late failure: shown when it came of itself,
    /// retired unsaid when a `session/cancel` of ours settled the children.
    #[test]
    fn an_adopted_wrappers_late_cancelled_end_is_a_late_failure() {
        for status in ["cancelled", "canceled"] {
            for ours in [false, true] {
                let (mut t, _rx) = tracker(None);
                let id = format!("{PARENT}:9");
                assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
                assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))), ["Agent: Subagent"]);
                if ours {
                    t.on_session_cancel();
                }
                let events = t.map(&cancelled_update(&id, status));
                let failed = events
                    .iter()
                    .any(|e| matches!(e, AgentEvent::ToolResult { id: call, is_error: true, .. } if *call == id));
                assert_eq!(failed, !ours, "{status}, ours {ours}: {events:?}");
                assert_eq!(events.is_empty(), ours, "{status}, ours {ours}: {events:?}");
                assert!(!t.wrappers.contains_key(&id), "{status}, ours {ours}: closed");
                assert_eq!(t.retired.contains(&id), ours, "{status}, ours {ours}");
            }
        }
    }

    /// A wrapper let go unadopted keeps its late cancelled end unsaid, then
    /// renders it failed at teardown.
    #[tokio::test(start_paused = true)]
    async fn a_stale_wrappers_late_cancelled_end_renders_failed_at_teardown() {
        for status in ["cancelled", "canceled"] {
            let (t, _rx, _life) = tracker_with_lifecycle(None);
            let mut t = t.with_silence(Duration::from_secs(3600));
            let id = format!("{PARENT}:9");
            assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
            tokio::time::advance(KILL_WATCH).await;
            assert!(t.prune_stale(tokio::time::Instant::now()).is_empty());
            assert!(t.wrappers[&id].stale, "{status}");
            assert!(t.map(&cancelled_update(&id, status)).is_empty(), "{status}: kept unsaid");
            assert!(t.wrappers[&id].completion.is_some(), "{status}: its end is kept");
            let teardown = t.finish_open(DoneStatus::Interrupted);
            assert!(
                teardown
                    .iter()
                    .any(|e| matches!(e, AgentEvent::ToolResult { id: call, is_error: true, .. } if *call == id)),
                "{status}: {teardown:?}"
            );
        }
    }

    /// A cancelled `manage_subagents` is over: it leaves the open calls, its
    /// result says so, and a kill it did land still settles the child.
    #[test]
    fn a_cancelled_manage_subagents_closes_and_applies_its_kill() {
        for status in ["cancelled", "canceled"] {
            let brain = tempfile::tempdir().unwrap();
            let (mut t, _rx) = tracker(Some(brain.path()));
            let specs = vec![spec("A", "inherit"), spec("B", "inherit")];
            spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, specs);
            let id = format!("{PARENT}:70");
            t.map(&manage_call(70, "in_progress"));
            assert!(t.manage_calls.contains_key(&id), "{status}: open");
            append(
                brain.path(),
                PARENT,
                TRANSCRIPT_FULL,
                &[manage(70, json!({"Action": "kill", "ConversationIds": [CHILDREN[0]]}))],
            );
            let events = t.map(&cancelled_update(&id, status));
            assert!(t.manage_calls.is_empty(), "{status}: closed");
            assert_eq!(
                dones(&events),
                [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)],
                "{status}: only the child it killed"
            );
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, AgentEvent::ToolResult { id: call, is_error: true, .. } if *call == id)),
                "{status}: {events:?}"
            );
        }
    }

    /// Review 1 (#17634) M-1: a held `start_subagent` wrapper agy fails
    /// after gluing its quota banner onto the reply renders as one frame
    /// (the call, then its failure), which the quota gate reads as agy
    /// closing a call it gave up on: the banner stays caught.
    #[test]
    fn a_held_wrapper_failing_after_a_glued_banner_keeps_it_caught() {
        use super::super::quota_banner::QuotaBannerGate;
        const LIVE: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. \
                            Your limit will reset in 51 minutes, 9 seconds.";
        let (mut t, _rx) = tracker(None);
        let mut gate = QuotaBannerGate::new(true);
        let mut out = gate.pass_frame(t.map(&wrapper_open(PARENT, 9)));
        for chunk in ["Spawning a helper.", LIVE] {
            out.extend(gate.pass_frame(t.map(&json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": chunk},
            }))));
        }
        out.extend(gate.pass_frame(t.map(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": format!("{PARENT}:9"),
            "status": "failed",
        }))));
        out.extend(gate.flush());
        let texts: String = out
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, "Spawning a helper.");
        assert_eq!(gate.banner().as_deref(), Some(LIVE));
        // The failed spawn still goes out, call and failure.
        assert!(
            out.iter().any(|e| matches!(e, AgentEvent::ToolCall { id, .. } if id == &format!("{PARENT}:9"))),
            "{out:?}"
        );
        assert!(
            out.iter().any(|e| matches!(e, AgentEvent::ToolResult { id, is_error: true, .. } if id == &format!("{PARENT}:9"))),
            "{out:?}"
        );
    }

    #[test]
    fn a_wrapper_whose_children_never_appear_renders_at_teardown() {
        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 5)).is_empty());
        assert!(t.map(&wrapper_done(PARENT, 5)).is_empty());
        let flushed = t.finish_open(DoneStatus::Errored);
        assert!(matches!(
            flushed.as_slice(),
            [
                AgentEvent::ToolCall { .. },
                AgentEvent::ToolResult {
                    is_error: false,
                    ..
                }
            ]
        ));
    }

    #[test]
    fn silent_children_whose_specs_never_landed_get_bare_chips_at_teardown() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[invoke(82, &CHILDREN[..1])],
        );
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty());
        let end = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(spawn_names(&end), vec!["Agent: Subagent".to_owned()]);
        assert_eq!(
            dones(&end),
            vec![(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]
        );
    }

    #[test]
    fn a_resumed_sessions_earlier_spawns_do_not_reappear() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        // An earlier run of this conversation spawned CHILDREN[0].
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[
                planner(10, vec![spec("Old", "inherit")]),
                invoke(11, &CHILDREN[..1]),
                planner(58, vec![spec("New", "inherit")]),
            ],
        );
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[invoke(59, &CHILDREN[1..2])],
        );
        let chips = t.map(&wrapper_done(PARENT, 42));
        assert_eq!(spawn_names(&chips), vec!["Agent: New".to_owned()]);
    }

    #[test]
    fn the_spawn_index_reads_only_what_was_appended_and_survives_bad_bytes() {
        let brain = tempfile::tempdir().unwrap();
        let dir = logs_dir(brain.path(), PARENT);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(TRANSCRIPT_FULL);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(format!("{}\n", planner(1, vec![spec("A", "inherit")])).as_bytes());
        // A line that is not UTF-8, and one that is noise.
        bytes.extend_from_slice(b"{\"content\":\"\xff\xfe INVOKE_SUBAGENT\"}\n");
        bytes
            .extend_from_slice(b"{\"step_index\":2,\"type\":\"RUN_COMMAND\",\"content\":\"ls\"}\n");
        bytes.extend_from_slice(format!("{}\n", invoke(3, &CHILDREN[..1])).as_bytes());
        // A partial line still being written.
        let partial = format!("{}\n", invoke(5, &CHILDREN[1..2]));
        let (head, tail) = partial.split_at(40);
        bytes.extend_from_slice(head.as_bytes());
        std::fs::write(&path, &bytes).unwrap();

        let mut index = OwnerIndex::new(&dir);
        index.refresh();
        assert_eq!(index.full.steps.len(), 2, "markers only, past the bad line");
        assert_eq!(index.spawns.len(), 1);
        assert_eq!(index.spawns[0].role.as_deref(), Some("A"));
        assert_eq!(index.latest, Some(3));

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(tail.as_bytes()).unwrap();
        drop(f);
        index.refresh();
        assert_eq!(index.full.steps.len(), 3, "the finished line, once");
        assert_eq!(index.spawns.len(), 2);
        assert!(!index.spawns[1].has_spec, "no spec for that batch yet");

        // Truncated (a rewritten file): read again from the start.
        std::fs::write(&path, format!("{}\n", invoke(9, &CHILDREN[2..3]))).unwrap();
        index.refresh();
        assert_eq!(index.full.steps.len(), 1);
        assert_eq!(index.spawns.len(), 1);
        assert_eq!(index.spawns[0].conversation_id, CHILDREN[2]);
    }

    #[test]
    fn child_transcript_steps_map_to_prose_and_a_reported_turn_end() {
        let child = CHILDREN[0];
        let mut s = TailState::new(PARENT);
        // The spawn prompt (from the parent) is the child's user entry.
        assert_eq!(
            s.step(&system_message(
                0,
                PARENT,
                "STRICTLY READ-ONLY RESEARCH AUDIT."
            )),
            vec![TailOut::Reopen(AgentEvent::UserMessage {
                text: "STRICTLY READ-ONLY RESEARCH AUDIT.".into()
            })]
        );
        // Tool steps ride the wire: nothing from disk.
        assert_eq!(
            s.step(
                &json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
                "thinking": "Plan the audit.",
                "tool_calls": [{"name": "run_command", "args": {"CommandLine": "ls"}}]})
            ),
            vec![TailOut::Event(AgentEvent::ReasoningDelta {
                text: "Plan the audit.\n\n".into()
            })]
        );
        assert!(
            s.step(&json!({"step_index": 2, "type": "RUN_COMMAND", "status": "RUNNING", "content": "x"}))
                .is_empty()
        );
        // A turn ending without a report is a wait on its own background
        // work, woken by its own task message: no Done, no user entry.
        assert!(
            s.step(&json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "DONE"}))
                .is_empty()
        );
        assert!(
            s.step(&system_message(
                4,
                &format!("{child}/task-2"),
                "Task finished"
            ))
            .is_empty()
        );
        // The report (encoded args, as transcript.jsonl has them), then the
        // delivery receipt and the closing turn.
        let report = s.step(
            &json!({"step_index": 5, "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "send_message", "args": {
                "Message": "\"# Audit\\n\\nAll green.\"", "Recipient": format!("\"{PARENT}\"")}}]}),
        );
        assert_eq!(
            report,
            vec![TailOut::Event(AgentEvent::TextDelta {
                text: "# Audit\n\nAll green.\n\n".into()
            })]
        );
        assert!(
            s.step(
                &json!({"step_index": 6, "type": "GENERIC", "status": "DONE",
            "content": format!("Message sent to \"{PARENT}\".")})
            )
            .is_empty()
        );
        let end = s.step(
            &json!({"step_index": 7, "type": "PLANNER_RESPONSE", "status": "DONE",
            "content": "Sent the report."}),
        );
        assert_eq!(
            end,
            vec![
                TailOut::Event(AgentEvent::TextDelta {
                    text: "Sent the report.\n\n".into()
                }),
                TailOut::Done(DoneStatus::Completed),
            ]
        );
        // A step read twice (a restarted reader) is never re-emitted.
        assert!(
            s.step(&json!({"step_index": 7, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "dup"}))
                .is_empty()
        );
        // Errors show; only a system one can end the child.
        assert_eq!(
            s.step(&json!({"step_index": 8, "source": "MODEL", "type": "ERROR_MESSAGE", "status": "ERROR",
                "content": "Created At: x\nCompleted At: y\nEncountered error in step execution: denied by pre-tool hook"})),
            vec![TailOut::Event(AgentEvent::Error {
                message: "Encountered error in step execution: denied by pre-tool hook".into()
            })]
        );
        assert!(!s.system_error);
        assert_eq!(
            s.step(&unreachable(9)),
            vec![TailOut::Event(AgentEvent::Error {
                message: "The model is currently unreachable.".into()
            })]
        );
        assert!(s.system_error);
        assert!(
            s.step(&json!({"step_index": 10, "type": "RUN_COMMAND", "status": "DONE"}))
                .is_empty()
        );
        assert!(!s.system_error, "it wrote on");
        // A failed model step ends it errored.
        assert_eq!(
            s.step(&json!({"step_index": 11, "type": "PLANNER_RESPONSE", "status": "ERROR"})),
            vec![TailOut::Done(DoneStatus::Errored)]
        );
    }

    #[test]
    fn system_message_blocks_split_by_sender() {
        let content = "<SYSTEM_MESSAGE>\n[Message] timestamp=t sender=a priority=P content=first\nline\n[Message] timestamp=t sender=b/task-1 priority=P content=second\n</SYSTEM_MESSAGE>";
        assert_eq!(
            system_messages(content),
            vec![
                ("a".to_owned(), "first\nline".to_owned()),
                ("b/task-1".to_owned(), "second".to_owned()),
            ]
        );
        assert!(system_messages("no blocks").is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_child_tail_streams_its_prose_and_settles_once() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, mut rx) = tracker(Some(brain.path()));
        let chips = spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec(ROLES[0], "inherit")],
        );
        assert_eq!(spawn_names(&chips).len(), 1);
        let child = CHILDREN[0];
        let chip = spawn_tool_id(child);
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                system_message(0, PARENT, "Audit the harness"),
                json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
                    "tool_calls": [{"name": "send_message", "args": {"Message": "Report body", "Recipient": PARENT}}]}),
                json!({"step_index": 2, "type": "GENERIC", "status": "DONE", "content": format!("Message sent to \"{PARENT}\".")}),
                json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Done auditing."}),
            ],
        );
        let mut got = Vec::new();
        while got.len() < 4 {
            let event = recv(&mut rx).await;
            let (chain, leaf) = unwrap_tags(&event);
            assert_eq!(chain, vec![chip.as_str()]);
            got.push(leaf.clone());
        }
        assert_eq!(
            got,
            vec![
                AgentEvent::UserMessage {
                    text: "Audit the harness".into()
                },
                AgentEvent::TextDelta {
                    text: "Report body\n\n".into()
                },
                AgentEvent::TextDelta {
                    text: "Done auditing.\n\n".into()
                },
                done(DoneStatus::Completed),
            ]
        );
        // Settled by its own report: teardown adds no second Done.
        assert!(t.finish_open(DoneStatus::Interrupted).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_system_error_settles_errored_and_a_recovery_reopens_first() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, mut rx) = tracker(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec("Worker", "inherit")],
        );
        let child = CHILDREN[0];
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[system_message(0, PARENT, "Work"), unreachable(1)],
        );
        let leaf = |event: AgentEvent| unwrap_tags(&event).1.clone();
        assert!(matches!(
            leaf(recv(&mut rx).await),
            AgentEvent::UserMessage { .. }
        ));
        assert_eq!(
            leaf(recv(&mut rx).await),
            AgentEvent::Error {
                message: "The model is currently unreachable.".into()
            }
        );
        // Quiet past the bound: settled errored.
        let started = tokio::time::Instant::now();
        assert_eq!(leaf(recv(&mut rx).await), done(DoneStatus::Errored));
        assert!(started.elapsed() >= ERROR_QUIET - TAIL_POLL_MAX);
        // It came back (a retry after the 502): reopened, then its words.
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[json!({"step_index": 2,
            "type": "PLANNER_RESPONSE", "status": "DONE", "thinking": "Retrying."})],
        );
        assert_eq!(leaf(recv(&mut rx).await), reopen());
        assert_eq!(
            leaf(recv(&mut rx).await),
            AgentEvent::ReasoningDelta {
                text: "Retrying.\n\n".into()
            }
        );
        // Open again, so teardown settles it.
        assert_eq!(dones(&t.finish_open(DoneStatus::Interrupted)).len(), 1);
    }

    #[test]
    fn brain_root_follows_the_runs_gemini_home() {
        use super::super::antigravity_paths::brain_root;
        use std::collections::BTreeMap;
        let unused = || -> Result<PathBuf, HarnessError> { panic!("run env names the home") };
        let env = BTreeMap::from([(
            "GEMINI_HOME".to_owned(),
            "/iso/node/homes/antigravity/.gemini".to_owned(),
        )]);
        assert_eq!(
            brain_root(&env, false, unused).unwrap(),
            Path::new("/iso/node/homes/antigravity/.gemini/antigravity-acp/brain")
        );
        // On google's CLI: its own brain, under the `--gemini-dir` given.
        assert_eq!(
            brain_root(&env, true, unused).unwrap(),
            Path::new("/iso/node/homes/antigravity/.gemini/antigravity-cli/brain")
        );
        let env = BTreeMap::from([
            ("GEMINI_HOME".to_owned(), "~/.gemini".to_owned()),
            ("HOME".to_owned(), "/iso/home".to_owned()),
        ]);
        assert_eq!(
            brain_root(&env, false, unused).unwrap(),
            Path::new("/iso/home/.gemini/antigravity-acp/brain")
        );
        assert_eq!(
            brain_root(&env, true, unused).unwrap(),
            Path::new("/iso/home/.gemini/antigravity-cli/brain")
        );
        // No run GEMINI_HOME: on the account's server, the spawn's default
        // home (HOME alone doesn't move it — the spawn sets GEMINI_HOME
        // explicitly); on the CLI, `--gemini-dir` is the run's HOME's.
        let env = BTreeMap::from([("HOME".to_owned(), "/elsewhere".to_owned())]);
        assert_eq!(
            brain_root(&env, false, || Ok(PathBuf::from("/default/.gemini"))).unwrap(),
            Path::new("/default/.gemini/antigravity-acp/brain")
        );
        assert_eq!(
            brain_root(&env, true, unused).unwrap(),
            Path::new("/elsewhere/.gemini/antigravity-cli/brain")
        );
        assert_eq!(
            brain_root(&BTreeMap::new(), true, || Ok(PathBuf::from("/default/.gemini"))).unwrap(),
            Path::new("/default/.gemini/antigravity-cli/brain")
        );
        let empty = BTreeMap::from([("GEMINI_HOME".to_owned(), String::new())]);
        assert_eq!(
            brain_root(&empty, false, || Ok(PathBuf::from("/d"))).unwrap(),
            Path::new("/d/antigravity-acp/brain")
        );
        // An explicit empty home on the CLI fails closed.
        assert!(brain_root(&empty, true, || Ok(PathBuf::from("/d"))).is_err());
    }

    /// `run_home` (the CLI's `--gemini-dir`) fails closed: an explicit empty
    /// `GEMINI_HOME` errors, a `HOME`-only run never reads the parent's home,
    /// and what it returns is absolute.
    #[test]
    fn run_home_fails_closed_and_never_leaks_the_parents_home() {
        use super::super::antigravity_paths::run_home;
        use std::collections::BTreeMap;
        let unused = || -> Result<PathBuf, HarnessError> { panic!("run env names the home") };
        let env = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
        };
        assert!(run_home(&env(&[("GEMINI_HOME", "")]), unused).is_err());
        assert!(run_home(&env(&[("GEMINI_HOME", ""), ("HOME", "/iso/home")]), unused).is_err());
        assert_eq!(
            run_home(&env(&[("GEMINI_HOME", "/iso/with space/.gemini")]), unused).unwrap(),
            Path::new("/iso/with space/.gemini")
        );
        assert_eq!(
            run_home(&env(&[("GEMINI_HOME", "~/g"), ("HOME", "/iso/home")]), unused).unwrap(),
            Path::new("/iso/home/g")
        );
        assert_eq!(
            run_home(&env(&[("HOME", "/iso/home")]), unused).unwrap(),
            Path::new("/iso/home/.gemini")
        );
        // A blank HOME is none: the spawn's default.
        assert_eq!(
            run_home(&env(&[("HOME", "")]), || Ok(PathBuf::from("/default/.gemini"))).unwrap(),
            Path::new("/default/.gemini")
        );
        // A relative GEMINI_HOME is anchored at the run's (absolute) home.
        let relative = run_home(&env(&[("GEMINI_HOME", "rel/.gemini"), ("HOME", "/iso/home")]), unused).unwrap();
        assert_eq!(relative, Path::new("/iso/home/rel/.gemini"));
        // A default that is not absolute is refused, never passed on.
        assert!(run_home(&BTreeMap::new(), || Ok(PathBuf::from("relative"))).is_err());
        for home in [
            run_home(&env(&[("GEMINI_HOME", "/a")]), unused).unwrap(),
            run_home(&env(&[("HOME", "/b")]), unused).unwrap(),
        ] {
            assert!(home.is_absolute(), "{}", home.display());
        }
    }

    /// A `view_file` as agy_acp_server 1.3.0 says it: `call_<digits>`,
    /// `kind: read`, no status.
    fn view_file(id: &str) -> Value {
        json!({
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "title": "view_file",
            "kind": "read",
            "status": "pending",
            "locations": [{ "path": "/w/a.rs" }],
            "rawInput": { "AbsolutePath": "/w/a.rs" },
        })
    }

    fn flushed(id: &str, status: &str) -> Value {
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status })
    }

    fn calls_and_results(events: &[AgentEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match unwrap_tags(e).1 {
                AgentEvent::ToolCall { id, call } => Some(format!(
                    "call:{id}:{}",
                    matches!(call, ToolCall::ReadFile { .. })
                )),
                AgentEvent::ToolResult { id, is_error, .. } => {
                    Some(format!("result:{id}:{is_error}"))
                }
                _ => None,
            })
            .collect()
    }

    /// B132: a `call_*` read is never said completed; it is resolved as it
    /// is said, and the flush at the turn's end (or a later unrelated error
    /// saying it `failed`) is dropped: no open call, no false failure.
    #[test]
    fn an_unclosed_call_read_is_resolved_at_once_and_its_late_flush_dropped() {
        let (mut t, _rx) = tracker(None);
        let events = t.map(&view_file("call_17"));
        assert_eq!(
            calls_and_results(&events),
            ["call:call_17:true", "result:call_17:false"]
        );
        assert!(matches!(
            &events[1],
            AgentEvent::ToolResult {
                output: None,
                diff: None,
                exit_code: None,
                ..
            }
        ));
        assert!(
            t.map(&flushed("call_17", "failed")).is_empty(),
            "the stale failure is dropped"
        );
        assert!(t.map(&flushed("call_17", "completed")).is_empty());
        assert!(
            t.map(&view_file("call_17")).is_empty(),
            "a refresh opens nothing again"
        );
    }

    /// A read the server does resolve inline keeps its own result (a later
    /// agy may say one), and is retired too.
    #[test]
    fn a_call_read_resolved_inline_keeps_its_own_result() {
        let (mut t, _rx) = tracker(None);
        let mut failed = view_file("call_5");
        failed["status"] = json!("failed");
        let events = t.map(&failed);
        assert_eq!(
            calls_and_results(&events),
            ["call:call_5:true", "result:call_5:true"]
        );
        assert!(t.map(&flushed("call_5", "completed")).is_empty());
        let mut done = view_file("call_6");
        done["status"] = json!("completed");
        assert_eq!(
            calls_and_results(&t.map(&done)),
            ["call:call_6:true", "result:call_6:false"]
        );
    }

    /// Only `call_*` reads: a read with agy's `<conversation>:<step>` id, or
    /// a `call_*` that runs a command, is left open as said.
    #[test]
    fn only_call_reads_are_resolved_at_once() {
        let (mut t, _rx) = tracker(None);
        let id = format!("{PARENT}:7");
        let events = t.map(&view_file(&id));
        assert_eq!(calls_and_results(&events), [format!("call:{id}:true")]);
        let command = json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_9",
            "title": "run_command",
            "kind": "execute",
            "rawInput": { "CommandLine": "sleep 60" },
        });
        let events = t.map(&command);
        assert_eq!(calls_and_results(&events), ["call:call_9:false"]);
        let events = t.map(&flushed("call_9", "completed"));
        assert_eq!(calls_and_results(&events), ["result:call_9:false"]);
    }

    /// A `call_*` first said without a shape is resolved once a refresh
    /// says it is a read.
    #[test]
    fn a_call_said_a_read_by_a_refresh_is_resolved_then() {
        let (mut t, _rx) = tracker(None);
        let bare = json!({ "sessionUpdate": "tool_call", "toolCallId": "call_3", "title": "tool" });
        assert_eq!(calls_and_results(&t.map(&bare)), ["call:call_3:false"]);
        let mut refresh = view_file("call_3");
        refresh["sessionUpdate"] = json!("tool_call_update");
        assert_eq!(
            calls_and_results(&t.map(&refresh)),
            ["call:call_3:true", "result:call_3:false"]
        );
        assert!(t.map(&flushed("call_3", "failed")).is_empty());
    }

    /// The retired reads are bounded: past [`MAX_RETIRED_CALLS`] the oldest
    /// is let go.
    #[test]
    fn retired_call_reads_are_bounded() {
        let (mut t, _rx) = tracker(None);
        for n in 0..MAX_RETIRED_CALLS + 10 {
            t.map(&view_file(&format!("call_{n}")));
        }
        assert_eq!(t.retired_calls.len(), MAX_RETIRED_CALLS);
        assert_eq!(t.retired_calls_order.len(), MAX_RETIRED_CALLS);
        assert!(!t.retired_calls.contains("call_0"), "the oldest went first");
        assert!(
            t.retired_calls
                .contains(&format!("call_{}", MAX_RETIRED_CALLS + 9))
        );
        assert!(
            t.map(&flushed(
                &format!("call_{}", MAX_RETIRED_CALLS + 9),
                "failed"
            ))
            .is_empty()
        );
    }

    fn lifecycle(rx: &mut LifecycleRx) -> Vec<SubagentLifecycle> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    async fn next_notice(life: &mut LifecycleRx) -> SubagentLifecycle {
        tokio::time::timeout(Duration::from_secs(60), life.recv())
            .await
            .expect("said")
            .expect("open")
    }

    fn ids(agents: &[zeron_proto::WaitingOn]) -> Vec<&str> {
        agents.iter().map(|a| a.id.as_str()).collect()
    }

    /// The runtime's background agents follow the tracker: a held wrapper,
    /// then its children's chips; a killed child stays listed until the
    /// session loop takes up its settle, a reopened one is listed at once,
    /// and teardown leaves none. Every settle and reopen is said once, with
    /// its owner.
    #[test]
    fn active_agents_follow_spawns_kills_reopens_and_teardown() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        assert!(t.active_agents().is_empty());
        let roles = [ROLES[0], ROLES[1]];
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, roles.iter().map(|r| spec(r, "inherit")).collect())]);
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        let held = t.active_agents();
        assert_eq!(ids(&held), [format!("{PARENT}:42").as_str()], "the held wrapper may still spawn");
        assert!(held.iter().all(|a| a.kind == zeron_proto::WaitingKind::Agent));

        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..2])]);
        assert_eq!(spawn_names(&t.map(&wrapper_done(PARENT, 42))).len(), 2);
        let chips = [spawn_tool_id(CHILDREN[0]), spawn_tool_id(CHILDREN[1])];
        let agents = t.active_agents();
        assert_eq!(ids(&agents), [chips[0].as_str(), chips[1].as_str()]);
        assert_eq!(agents[0].label, roles[0]);
        assert!(lifecycle(&mut life).is_empty(), "a spawn settles nothing");

        // Killed: said at once, still listed until the loop takes it up.
        t.map(&manage_call(70, "in_progress"));
        append(
            brain.path(),
            PARENT,
            TRANSCRIPT_FULL,
            &[killed(71, &[roles[0]]), manage(70, json!({"Action": "kill", "ConversationIds": [CHILDREN[0]]}))],
        );
        t.map(&json!({"sessionUpdate": "tool_call_update", "toolCallId": format!("{PARENT}:70"), "status": "completed"}));
        let said = lifecycle(&mut life);
        assert_eq!(
            said,
            [SubagentLifecycle::Settled {
                id: CHILDREN[0].into(),
                owner: PARENT.into(),
                label: roles[0].into(),
                status: DoneStatus::Interrupted,
            }]
        );
        assert_eq!(t.active_agents().len(), 2, "listed until the loop takes it up");
        t.acknowledge(&said[0]);
        assert_eq!(ids(&t.active_agents()), [chips[1].as_str()]);
        assert!(t.has_active());

        // It starts a new call: reopened, listed again at once.
        t.map(&child_call(CHILDREN[0], 9));
        let said = lifecycle(&mut life);
        assert_eq!(said, [SubagentLifecycle::Reopened { id: CHILDREN[0].into(), owner: PARENT.into() }]);
        assert_eq!(ids(&t.active_agents()), [chips[0].as_str(), chips[1].as_str()]);
        t.acknowledge(&said[0]);
        assert_eq!(t.active_agents().len(), 2);

        // Teardown settles both, each said; taken up, none is left.
        assert_eq!(dones(&t.finish_open(DoneStatus::Errored)).len(), 2);
        let said = lifecycle(&mut life);
        assert_eq!(said.len(), 2);
        assert!(said.iter().all(|n| matches!(n,
            SubagentLifecycle::Settled { owner, status: DoneStatus::Errored, .. } if owner == PARENT)));
        for notice in &said {
            t.acknowledge(notice);
        }
        assert!(t.active_agents().is_empty());
        assert!(!t.has_active());
    }

    /// A grandchild's settle names its own parent, the child, as its owner:
    /// it wakes that child, never the session's parent.
    #[test]
    fn a_grandchilds_settle_names_the_child_as_its_owner() {
        let (mut t, _rx, mut life) = tracker_with_lifecycle(None);
        t.map(&child_call(CHILDREN[0], 1));
        assert!(t.map(&wrapper_open(CHILDREN[0], 3)).is_empty());
        t.map(&child_call(CHILDREN[1], 1));
        assert_eq!(t.nodes[CHILDREN[1]].owner, CHILDREN[0]);
        assert_eq!(
            ids(&t.active_agents()),
            [spawn_tool_id(CHILDREN[0]).as_str(), spawn_tool_id(CHILDREN[1]).as_str()]
        );
        t.finish_open(DoneStatus::Interrupted);
        let said = lifecycle(&mut life);
        assert!(said.contains(&SubagentLifecycle::Settled {
            id: CHILDREN[1].into(),
            owner: CHILDREN[0].into(),
            label: FALLBACK_ROLE.into(),
            status: DoneStatus::Interrupted,
        }));
        assert!(said.contains(&SubagentLifecycle::Settled {
            id: CHILDREN[0].into(),
            owner: PARENT.into(),
            label: FALLBACK_ROLE.into(),
            status: DoneStatus::Interrupted,
        }));
    }

    /// A child's tail says its settle once its turn ends on a report, after
    /// its flag is set (so the loop reads it settled), and its parent's
    /// next message reopens it.
    #[tokio::test(start_paused = true)]
    async fn a_childs_tail_says_its_settle_and_its_reopen() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                system_message(0, PARENT, "Audit the harness"),
                json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
                    "tool_calls": [{"name": "send_message", "args": {"Message": "Report body", "Recipient": PARENT}}]}),
                json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Done auditing."}),
            ],
        );
        let notice = tokio::time::timeout(Duration::from_secs(60), life.recv())
            .await
            .expect("the tail says its settle")
            .expect("open");
        assert_eq!(
            notice,
            SubagentLifecycle::Settled {
                id: child.into(),
                owner: PARENT.into(),
                label: ROLES[0].into(),
                status: DoneStatus::Completed,
            }
        );
        assert!(t.nodes[child].settled.load(Ordering::SeqCst), "settled before it was said");
        assert_eq!(t.active_agents().len(), 1, "listed until taken up");
        t.acknowledge(&notice);
        assert!(t.active_agents().is_empty());
        while !matches!(unwrap_tags(&recv(&mut rx).await).1, AgentEvent::Done { .. }) {}

        // The parent messages it again: reopened.
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(3, PARENT, "One more thing")]);
        let notice = tokio::time::timeout(Duration::from_secs(60), life.recv())
            .await
            .expect("the tail says its reopen")
            .expect("open");
        assert_eq!(notice, SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() });
        assert_eq!(t.active_agents().len(), 1);
    }

    /// The runtime (`TurnControl`) across a child's whole life, as the
    /// session loop says it ([`super::super::sync_background`]): live work
    /// and model work, waited on, from its wrapper to its end; a direct
    /// child finishing with the parent parked holds the wake before it
    /// leaves the agents, so model work never dips; teardown clears it all.
    #[test]
    fn the_runtime_sees_its_subagents_and_a_wake_never_dips() {
        use super::super::{BackgroundOnExit, AntigravityBackgroundTasks, SubagentWakes, sync_background, waking_child};
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        let turn = crate::TurnControl::default();
        turn.set_wakes_on_background(true);
        let bg = AntigravityBackgroundTasks::new(true, Duration::from_secs(600), None, None);
        let mut wakes = SubagentWakes::default();
        let waiting = turn.watch_waiting();
        let sync = |t: &AntigravityTracker, wakes: &SubagentWakes| sync_background(&turn, &bg, t.active_agents(), wakes);

        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, vec![spec(ROLES[0], "inherit")])]);
        t.map(&wrapper_open(PARENT, 42));
        sync(&t, &wakes);
        assert!(turn.background_live() && turn.background_model_work());
        assert_eq!(waiting.borrow().len(), 1, "the held wrapper is waited on");
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
        t.map(&wrapper_done(PARENT, 42));
        sync(&t, &wakes);
        let chip = spawn_tool_id(CHILDREN[0]);
        assert_eq!(waiting.borrow().iter().map(|w| w.id.clone()).collect::<Vec<_>>(), [chip.as_str()]);
        assert!(turn.background_live() && turn.background_model_work());

        // It finishes with the parent parked: the hold, then the agent goes.
        let mut model = turn.subscribe_model_work();
        model.borrow_and_update();
        t.nodes[CHILDREN[0]].settled.store(true, Ordering::SeqCst);
        let notice = SubagentLifecycle::Settled {
            id: CHILDREN[0].into(),
            owner: PARENT.into(),
            label: ROLES[0].into(),
            status: DoneStatus::Completed,
        };
        sync(&t, &wakes);
        assert!(turn.background_model_work(), "settled, not yet taken up: still listed");
        let child = waking_child(&notice, PARENT).expect("a direct child that completed wakes");
        let now = tokio::time::Instant::now();
        wakes.child_finished(child, &turn, now, Duration::from_millis(250));
        t.acknowledge(&notice);
        sync(&t, &wakes);
        assert!(waiting.borrow().is_empty(), "no agent left to wait on");
        assert!(turn.background_live(), "the held wake still counts its child");
        assert!(turn.background_model_work(), "the hold keeps model work");
        let finished = wakes.fire(&turn);
        sync(&t, &wakes);
        assert_eq!(finished.len(), 1);
        assert!(!turn.background_live());
        assert!(turn.background_model_work(), "the noted wake keeps model work");
        assert!(!model.has_changed().unwrap(), "model work never dipped, not even for a moment");
        turn.clear_wake_pending();
        assert!(!turn.background_model_work());
        assert!(lifecycle(&mut life).is_empty());

        // Teardown clears everything the runtime held, however the session ends.
        turn.set_background_agents(waiting_agents(&chip));
        turn.set_background(1);
        turn.set_background_model_tasks(true);
        turn.set_wake_hold(true);
        turn.note_wake();
        drop(BackgroundOnExit(turn.clone()));
        assert!(!turn.background_live());
        assert!(!turn.background_model_work());
        assert!(waiting.borrow().is_empty());
    }

    fn waiting_agents(id: &str) -> Vec<zeron_proto::WaitingOn> {
        vec![zeron_proto::WaitingOn {
            id: id.into(),
            kind: zeron_proto::WaitingKind::Agent,
            label: "x".into(),
        }]
    }

    /// Only a child of the session's own that completed or failed wakes
    /// it: never a kill, the session's end, or a grandchild.
    #[test]
    fn only_a_direct_child_that_finished_wakes_the_parent() {
        use super::super::waking_child;
        let settled = |owner: &str, status| SubagentLifecycle::Settled {
            id: CHILDREN[0].into(),
            owner: owner.into(),
            label: "Worker".into(),
            status,
        };
        assert!(waking_child(&settled(PARENT, DoneStatus::Completed), PARENT).is_some());
        assert!(waking_child(&settled(PARENT, DoneStatus::Errored), PARENT).is_some());
        assert!(waking_child(&settled(PARENT, DoneStatus::Interrupted), PARENT).is_none());
        assert!(waking_child(&settled(CHILDREN[1], DoneStatus::Completed), PARENT).is_none());
        let reopened = SubagentLifecycle::Reopened { id: CHILDREN[0].into(), owner: PARENT.into() };
        assert!(waking_child(&reopened, PARENT).is_none());
    }

    /// P1-1: what only inference keeps at work is let go past its bound,
    /// so a lost signal never pins the runtime. An untailed child heard
    /// from on the wire keeps its place; silent past the bound it settles
    /// `Interrupted` (said, it wakes nothing) and the runtime's live and
    /// model work drop; its next call reopens it. A spawn wrapper never
    /// adopted is retired unseen (the loop prunes only while parked, where a
    /// rendered call would read as the parent's own output).
    #[tokio::test(start_paused = true)]
    async fn silent_children_and_unadopted_wrappers_are_let_go() {
        use super::super::{AntigravityBackgroundTasks, SubagentWakes, sync_background, waking_child};
        let silence = Duration::from_secs(60);
        let (t, _rx, mut life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(silence);
        let turn = crate::TurnControl::default();
        turn.set_wakes_on_background(true);
        let bg = AntigravityBackgroundTasks::new(true, Duration::from_secs(600), None, None);
        let wakes = SubagentWakes::default();
        let sync = |t: &AntigravityTracker| sync_background(&turn, &bg, t.active_agents(), &wakes);

        t.map(&child_call(CHILDREN[0], 1));
        assert!(!t.nodes[CHILDREN[0]].tail_live(), "untailed: no brain directory");
        sync(&t);
        assert!(turn.background_live() && turn.background_model_work());
        tokio::time::advance(Duration::from_secs(40)).await;
        t.map(&child_result(CHILDREN[0], 1));
        tokio::time::advance(Duration::from_secs(40)).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty(), "heard from 40 s ago");
        tokio::time::advance(Duration::from_secs(20)).await;
        let pruned = t.prune_stale(tokio::time::Instant::now());
        assert_eq!(dones(&pruned), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);
        let said = lifecycle(&mut life);
        assert_eq!(said.len(), 1);
        assert!(waking_child(&said[0], PARENT).is_none(), "letting go wakes nothing");
        t.acknowledge(&said[0]);
        sync(&t);
        assert!(!turn.background_live() && !turn.background_model_work());
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty(), "let go once");
        // Back on the wire: reopened, at work again.
        t.map(&child_call(CHILDREN[0], 2));
        assert!(matches!(lifecycle(&mut life).as_slice(), [SubagentLifecycle::Reopened { .. }]));
        assert_eq!(t.active_agents().len(), 1);

        // An untailed child is let go within UNTAILED_SILENCE even when the
        // bound is longer.
        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        t.map(&child_call(CHILDREN[1], 1));
        tokio::time::advance(UNTAILED_SILENCE).await;
        assert_eq!(
            dones(&t.prune_stale(tokio::time::Instant::now())),
            [(spawn_tool_id(CHILDREN[1]), DoneStatus::Interrupted)]
        );

        // A wrapper never adopted: listed, then let go past KILL_WATCH.
        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        assert_eq!(t.active_agents().len(), 1);
        tokio::time::advance(KILL_WATCH - Duration::from_secs(1)).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty(), "retired unseen");
        assert!(t.active_agents().is_empty());
        assert!(!t.has_active());
        assert!(t.map(&wrapper_done(PARENT, 9)).is_empty(), "its late end is kept for teardown, unsaid");
    }

    /// A child whose transcript never appears is let go by its tail as it
    /// gives up, `Interrupted`, never abandoned open.
    #[tokio::test(start_paused = true)]
    async fn a_child_whose_transcript_never_appears_is_settled_as_its_tail_gives_up() {
        let brain = tempfile::tempdir().unwrap();
        let (t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(120));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        assert!(t.nodes[child].tail_live());
        let notice = tokio::time::timeout(Duration::from_secs(600), life.recv())
            .await
            .expect("let go within the bound")
            .expect("open");
        assert_eq!(
            notice,
            SubagentLifecycle::Settled {
                id: child.into(),
                owner: PARENT.into(),
                label: ROLES[0].into(),
                status: DoneStatus::Interrupted,
            }
        );
        assert_eq!(unwrap_tags(&recv(&mut rx).await).1, &done(DoneStatus::Interrupted));
        assert!(!t.nodes[child].tail_live(), "its tail ended");
        t.acknowledge(&notice);
        assert!(t.active_agents().is_empty());
    }

    /// P1-R2: a tail reading a transcript never gives up on its unsettled
    /// child (a long silence is the session loop's to judge, parked). Let
    /// go by the loop for silence, the child's tail reads on: its late
    /// report reopens it and settles it `Completed`, which wakes the parent.
    #[tokio::test(start_paused = true)]
    async fn a_child_let_go_for_silence_reopens_and_completes_on_its_late_report() {
        let brain = tempfile::tempdir().unwrap();
        let (t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(120));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                system_message(0, PARENT, "Start the dev server"),
                json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Started it; waiting."}),
            ],
        );
        for _ in 0..2 {
            recv(&mut rx).await;
        }
        // Silent far past its tail's own idle bound: the tail reads on.
        tokio::time::sleep(TAIL_IDLE_STOP * 2).await;
        assert!(t.nodes[child].tail_live(), "an unsettled child's tail never gives up");
        assert!(lifecycle(&mut life).is_empty());
        let pruned = t.prune_stale(tokio::time::Instant::now());
        assert_eq!(dones(&pruned), [(spawn_tool_id(child), DoneStatus::Interrupted)]);
        let let_go = lifecycle(&mut life);
        t.acknowledge(&let_go[0]);
        assert!(t.active_agents().is_empty());
        tokio::time::sleep(TAIL_IDLE_STOP * 2).await;
        assert!(t.nodes[child].tail_live(), "let go by the loop, still read");

        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE",
                    "tool_calls": [{"name": "send_message", "args": {"Message": "Server is up.", "Recipient": PARENT}}]}),
                json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Reported."}),
            ],
        );
        assert_eq!(
            next_notice(&mut life).await,
            SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() }
        );
        let completed = next_notice(&mut life).await;
        assert_eq!(
            completed,
            SubagentLifecycle::Settled {
                id: child.into(),
                owner: PARENT.into(),
                label: ROLES[0].into(),
                status: DoneStatus::Completed,
            }
        );
        assert!(super::super::waking_child(&completed, PARENT).is_some(), "its report wakes the parent");
    }

    /// A report with no words of its own (`send_message` naming only the
    /// parent) and the turn end after it: a bare `Done`.
    fn bare_report(index: i64) -> [Value; 2] {
        [
            json!({"step_index": index, "type": "PLANNER_RESPONSE", "status": "DONE",
                "tool_calls": [{"name": "send_message", "args": {"Recipient": PARENT}}]}),
            json!({"step_index": index + 1, "type": "PLANNER_RESPONSE", "status": "DONE"}),
        ]
    }

    /// r1: a child its own tail settled, reopened on the wire by a new call
    /// whose steps say nothing (no text, no thought, so the tail sees no
    /// reopen), then let go for silence, is still read: its tail does not
    /// stop once idle, and its late bare report reopens it and settles it
    /// `Completed`, which wakes the parent.
    #[tokio::test(start_paused = true)]
    async fn a_child_reopened_on_the_wire_then_let_go_still_completes_on_a_bare_report() {
        let brain = tempfile::tempdir().unwrap();
        let (t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(120));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[
                system_message(0, PARENT, "Build it"),
                json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
                    "tool_calls": [{"name": "send_message", "args": {"Message": "Built.", "Recipient": PARENT}}]}),
                json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Reported."}),
            ],
        );
        let mut tail = Vec::new();
        for _ in 0..4 {
            tail.push(recv(&mut rx).await);
        }
        assert_eq!(dones(&tail), [(spawn_tool_id(child), DoneStatus::Completed)], "settled by its tail");
        let settled = next_notice(&mut life).await;
        t.acknowledge(&settled);

        // A new call on the wire reopens it, unseen by the tail: its steps
        // carry only calls.
        assert_eq!(unwrap_tags(&t.map(&child_call(child, 5))[0]).1, &reopen());
        let reopened = next_notice(&mut life).await;
        assert_eq!(reopened, SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() });
        t.acknowledge(&reopened);
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "DONE",
                "tool_calls": [{"name": "run_command", "args": {"CommandLine": "make"}}]})],
        );
        tokio::time::sleep(Duration::from_secs(200)).await;
        let pruned = t.prune_stale(tokio::time::Instant::now());
        assert_eq!(dones(&pruned), [(spawn_tool_id(child), DoneStatus::Interrupted)]);
        assert!(t.nodes[child].let_go.load(Ordering::SeqCst), "marked let go");
        let let_go = next_notice(&mut life).await;
        t.acknowledge(&let_go);
        tokio::time::sleep(TAIL_IDLE_STOP * 2).await;
        assert!(t.nodes[child].tail_live(), "let go by the loop: still read, however long idle");

        append(brain.path(), child, TRANSCRIPT_FULL, &bare_report(4));
        assert_eq!(
            next_notice(&mut life).await,
            SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() }
        );
        let completed = next_notice(&mut life).await;
        assert_eq!(
            completed,
            SubagentLifecycle::Settled {
                id: child.into(),
                owner: PARENT.into(),
                label: ROLES[0].into(),
                status: DoneStatus::Completed,
            }
        );
        assert!(super::super::waking_child(&completed, PARENT).is_some(), "its report wakes the parent");
        assert!(!t.nodes[child].let_go.load(Ordering::SeqCst), "a reopen clears the mark");
        assert_eq!(unwrap_tags(&recv(&mut rx).await).1, &reopen());
        assert_eq!(unwrap_tags(&recv(&mut rx).await).1, &done(DoneStatus::Completed));
    }

    /// r2: a child settled outside its tail by anything but a silence
    /// let-go (a kill, `Interrupted`) is done: a terminal step agy writes
    /// after the kill neither reopens it nor settles it again (no wake for
    /// a child the parent killed), and its tail stops once idle. (Its tail
    /// is left running here, as the kill's own stop is not what decides.)
    #[tokio::test(start_paused = true)]
    async fn a_killed_childs_late_end_wakes_nothing_and_its_tail_stops_when_idle() {
        let brain = tempfile::tempdir().unwrap();
        let (t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(120));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(0, PARENT, "Build it")]);
        assert!(matches!(unwrap_tags(&recv(&mut rx).await).1, AgentEvent::UserMessage { .. }));

        let killed = t.settle(vec![child.to_owned()], DoneStatus::Interrupted);
        assert_eq!(dones(&killed), [(spawn_tool_id(child), DoneStatus::Interrupted)]);
        assert!(!t.nodes[child].let_go.load(Ordering::SeqCst), "a kill is no let-go");
        let notice = next_notice(&mut life).await;
        assert!(super::super::waking_child(&notice, PARENT).is_none());
        t.acknowledge(&notice);

        append(brain.path(), child, TRANSCRIPT_FULL, &bare_report(1));
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[json!({"step_index": 3, "type": "PLANNER_RESPONSE", "status": "ERROR"})],
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(lifecycle(&mut life).is_empty(), "no reopen, no settle: nothing wakes");
        assert!(rx.try_recv().is_err(), "nothing said of it");
        assert!(t.active_agents().is_empty());
        tokio::time::sleep(Duration::from_secs(300)).await;
        assert!(!t.nodes[child].tail_live(), "done and idle: its tail stopped");
    }

    /// r3: a wrapper let go unadopted goes stale unseen: off the runtime's
    /// list, `has_active` and the corroboration of unknown prefixes, its
    /// late end kept silently. Teardown still gives the children its owner's
    /// transcript lists their chips, or renders it as the call it was: never
    /// swallowed.
    #[tokio::test(start_paused = true)]
    async fn a_stale_wrapper_is_off_the_list_but_teardown_still_renders_it() {
        // Its children on disk, their specs never landed: bare chips.
        let brain = tempfile::tempdir().unwrap();
        let (t, _rx, _life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty(), "held: no spec yet");
        assert!(t.has_active());
        tokio::time::advance(KILL_WATCH).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty(), "let go unseen");
        assert!(t.wrappers[&format!("{PARENT}:42")].stale, "kept, stale");
        assert!(!t.has_active() && t.active_agents().is_empty());
        let teardown = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(spawn_names(&teardown), ["Agent: Subagent"]);
        assert_eq!(dones(&teardown), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);

        // None on disk: rendered as the plain call, its late end included.
        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        tokio::time::advance(KILL_WATCH).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty());
        assert!(!t.has_active() && t.active_agents().is_empty());
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty(), "let go once");
        assert!(t.map(&wrapper_done(PARENT, 9)).is_empty(), "its late end is kept, unsaid");
        let teardown = t.finish_open(DoneStatus::Interrupted);
        let id = format!("{PARENT}:9");
        assert_eq!(top_level_calls(&teardown).len(), 1);
        assert_eq!(top_level_calls(&teardown)[0].0, id);
        assert!(
            teardown
                .iter()
                .any(|e| matches!(e, AgentEvent::ToolResult { id: r, is_error: false, .. } if *r == id)),
            "{teardown:?}"
        );
    }

    /// r3: a stale wrapper no longer corroborates an unknown prefix (only a
    /// wrapper still waiting for its children does).
    #[tokio::test(start_paused = true)]
    async fn a_stale_wrapper_corroborates_no_prefix() {
        let brain = tempfile::tempdir().unwrap();
        let (t, _rx, _life) = tracker_with_lifecycle(Some(brain.path()));
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        let stranger = "0123456789abcdef0123456789abcdef";
        tokio::time::advance(KILL_WATCH).await;
        t.prune_stale(tokio::time::Instant::now());
        assert_eq!(t.foreign_conversation(&format!("{stranger}:1")), None);
    }

    /// M2: a child's first frame is taken by the owner's wrapper still
    /// waiting, never by an older one let go (stale), which keeps its
    /// teardown render; the waiting one is off the runtime's list at once.
    #[tokio::test(start_paused = true)]
    async fn a_pending_wrapper_is_adopted_ahead_of_an_older_stale_one() {
        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        tokio::time::advance(KILL_WATCH).await;
        assert!(t.prune_stale(tokio::time::Instant::now()).is_empty());
        assert!(t.map(&wrapper_open(PARENT, 10)).is_empty());
        let chips = t.map(&child_call(CHILDREN[0], 1));
        assert_eq!(spawn_names(&chips), ["Agent: Subagent"]);
        let (stale, pending) = (format!("{PARENT}:9"), format!("{PARENT}:10"));
        assert!(t.wrappers[&pending].consumed, "the waiting wrapper took its child");
        assert!(!t.wrappers[&stale].consumed && t.wrappers[&stale].stale);
        assert_eq!(ids(&t.active_agents()), [spawn_tool_id(CHILDREN[0]).as_str()]);
        let teardown = t.finish_open(DoneStatus::Interrupted);
        let calls: Vec<&str> = top_level_calls(&teardown).into_iter().map(|(id, _)| id).collect();
        assert_eq!(calls, [stale.as_str()], "the stale one renders; the adopted one never does");
    }

    /// M5: a stale wrapper's late failure is kept unsaid and rendered failed
    /// at teardown; a stale wrapper adopted since is retired by its late end.
    #[tokio::test(start_paused = true)]
    async fn a_stale_wrappers_late_end_renders_failed_or_retires_it() {
        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        let id = format!("{PARENT}:9");
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        tokio::time::advance(KILL_WATCH).await;
        t.prune_stale(tokio::time::Instant::now());
        let failed = json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed"});
        assert!(t.map(&failed).is_empty(), "kept unsaid");
        let teardown = t.finish_open(DoneStatus::Interrupted);
        assert!(top_level_calls(&teardown).iter().any(|(call, _)| *call == id), "rendered");
        assert!(
            teardown
                .iter()
                .any(|e| matches!(e, AgentEvent::ToolResult { id: r, is_error: true, .. } if *r == id)),
            "rendered failed: {teardown:?}"
        );

        let (t, _rx, _life) = tracker_with_lifecycle(None);
        let mut t = t.with_silence(Duration::from_secs(3600));
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        tokio::time::advance(KILL_WATCH).await;
        t.prune_stale(tokio::time::Instant::now());
        let chips = t.map(&child_call(CHILDREN[0], 1));
        assert_eq!(spawn_names(&chips), ["Agent: Subagent"], "no waiting wrapper: the stale one is adopted");
        assert!(t.wrappers[&id].consumed);
        assert!(t.map(&wrapper_done(PARENT, 9)).is_empty());
        assert!(!t.wrappers.contains_key(&id) && t.retired.contains(&id), "retired by its late end");
        let teardown = t.finish_open(DoneStatus::Interrupted);
        assert!(top_level_calls(&teardown).iter().all(|(call, _)| *call != id), "never rendered");
    }

    // -----------------------------------------------------------------------
    // The parent's session/cancel (agy_acp_server 1.5.2 kills its subagents)
    // -----------------------------------------------------------------------

    /// A `session/cancel` settles every child still open `Interrupted`,
    /// deepest first, says nothing to the session loop (it wakes nobody) and
    /// leaves nothing at work at once. A child that settled of itself first
    /// stays listed until its own settle is taken up (its wake never dips the
    /// model work). It names each child it settled in creation order, with
    /// the transcript it left; a second cancel finds nothing.
    #[test]
    fn a_session_cancel_settles_every_open_child_deepest_first_and_quietly() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec(ROLES[0], "inherit"), spec(ROLES[1], "inherit"), spec(ROLES[2], "inherit")],
        );
        // The first child spawns a grandchild of its own.
        let grandchild = "0123456789abcdef0123456789abcdef";
        append(
            brain.path(),
            CHILDREN[0],
            TRANSCRIPT_FULL,
            &[system_message(0, PARENT, "Audit"), planner(3, vec![spec("Deep Diver", "inherit")])],
        );
        assert!(t.map(&wrapper_open(CHILDREN[0], 3)).is_empty());
        append(brain.path(), CHILDREN[0], TRANSCRIPT_FULL, &[invoke(4, &[grandchild])]);
        assert_eq!(spawn_names(&t.map(&wrapper_done(CHILDREN[0], 3))).len(), 0, "tagged under the child");
        // The second left only the truncated transcript; the third settled
        // of itself before the cancel, its settle not yet taken up.
        append(brain.path(), CHILDREN[1], TRANSCRIPT, &[system_message(0, PARENT, "Audit")]);
        t.nodes[CHILDREN[2]].settled.store(true, Ordering::SeqCst);
        assert_eq!(t.active_agents().len(), 4);
        assert!(lifecycle(&mut life).is_empty());

        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(
            dones(&events),
            [
                (spawn_tool_id(grandchild), DoneStatus::Interrupted),
                (spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted),
                (spawn_tool_id(CHILDREN[1]), DoneStatus::Interrupted),
            ],
            "deepest first, the settled one left alone"
        );
        assert_eq!(
            unwrap_tags(&events[0]).0,
            [spawn_tool_id(CHILDREN[0]), spawn_tool_id(grandchild)],
            "the grandchild's Done chained under its child"
        );
        let logs = |c: &str, f: &str| logs_dir(brain.path(), c).join(f);
        assert_eq!(
            cancelled,
            [
                CancelledSubagent {
                    id: CHILDREN[0].into(),
                    owner: PARENT.into(),
                    label: ROLES[0].into(),
                    transcript: Some(logs(CHILDREN[0], TRANSCRIPT_FULL)),
                },
                CancelledSubagent {
                    id: CHILDREN[1].into(),
                    owner: PARENT.into(),
                    label: ROLES[1].into(),
                    transcript: Some(logs(CHILDREN[1], TRANSCRIPT)),
                },
                CancelledSubagent {
                    id: grandchild.into(),
                    owner: CHILDREN[0].into(),
                    label: "Deep Diver".into(),
                    transcript: None,
                },
            ]
        );
        assert!(!t.has_active(), "nothing at work");
        assert_eq!(
            ids(&t.active_agents()),
            [spawn_tool_id(CHILDREN[2]).as_str()],
            "the cancelled ones drop at once; the one settled before stays until its settle is taken up"
        );
        assert!(lifecycle(&mut life).is_empty(), "nothing said: no wake");
        assert!(t.nodes.values().all(|n| !n.let_go.load(Ordering::SeqCst)));
        let own = SubagentLifecycle::Settled {
            id: CHILDREN[2].into(),
            owner: PARENT.into(),
            label: ROLES[2].into(),
            status: DoneStatus::Completed,
        };
        assert_eq!(t.acknowledge(&own), Acknowledged::Taken);
        assert!(t.active_agents().is_empty());

        let (again, none) = t.on_session_cancel();
        assert!(again.is_empty() && none.is_empty(), "a second cancel finds nothing");
    }

    /// A reopen said before the cancel and taken up after it is stale: it
    /// lists nothing at work again. A cancelled child back at work on the
    /// wire (an agy that keeps its subagents) reopens as any settled one.
    #[test]
    fn a_cancelled_child_ignores_a_stale_reopen_but_reopens_on_new_work() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        let chip = spawn_tool_id(child);
        let stale = SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() };

        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(dones(&events), [(chip.clone(), DoneStatus::Interrupted)]);
        assert_eq!(cancelled.len(), 1);
        assert_eq!(t.acknowledge(&stale), Acknowledged::Cancelled(None), "set aside as stale");
        assert!(t.active_agents().is_empty() && !t.has_active());

        let back = t.map(&child_call(child, 9));
        assert!(matches!(unwrap_tags(&back[0]), (chain, AgentEvent::Steered { .. }) if chain == [chip.as_str()]));
        let said = lifecycle(&mut life);
        assert_eq!(said.as_slice(), std::slice::from_ref(&stale));
        assert_eq!(t.acknowledge(&said[0]), Acknowledged::Taken, "a real reopen is taken up");
        assert_eq!(ids(&t.active_agents()), [chip.as_str()]);
        assert!(t.has_active());

        // A later cancel takes it again.
        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(dones(&events), [(chip, DoneStatus::Interrupted)]);
        assert_eq!(cancelled.len(), 1);
        assert!(!t.has_active());
    }

    /// P2-1: the child's tail racing the cancel (its reopen CAS after the
    /// cancel's settle, before it saw its stop) flips the child open and says
    /// `Reopened`. Taken up, that reopen is set aside: the child is settled
    /// again with a tagged `Interrupted` Done to send, and nothing is at work.
    #[test]
    fn a_tail_reopen_racing_the_cancel_is_set_aside_and_resettled() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, _life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        let chip = spawn_tool_id(child);
        let (_, cancelled) = t.on_session_cancel();
        assert_eq!(cancelled.len(), 1);

        // The tail's reopen, after the settle.
        t.nodes[child].settled.store(false, Ordering::SeqCst);
        assert!(t.has_active(), "the race reopened it");
        let raced = SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() };
        let Acknowledged::Cancelled(Some(resettle)) = t.acknowledge(&raced) else {
            panic!("set aside, with a settle to send");
        };
        assert_eq!(dones(std::slice::from_ref(&resettle)), [(chip, DoneStatus::Interrupted)]);
        assert!(t.nodes[child].settled.load(Ordering::SeqCst), "settled again");
        assert!(!t.has_active());
        assert!(t.active_agents().is_empty());
        // Said twice (the race's reopen and a stale one): settled once.
        assert_eq!(t.acknowledge(&raced), Acknowledged::Cancelled(None));
    }

    /// N7: a wrapper still in flight whose children got their chips (here
    /// from a cancel) failing late never renders a failed call beside them:
    /// it is retired.
    #[test]
    fn a_consumed_wrapper_failing_late_is_retired_unrendered() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, vec![spec(ROLES[0], "inherit")])]);
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
        let (events, _) = t.on_session_cancel();
        assert_eq!(spawn_names(&events).len(), 1);
        let id = format!("{PARENT}:42");
        assert!(t.wrappers[&id].consumed);
        let failed = json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed"});
        assert!(t.map(&failed).is_empty(), "no failed call after its children's chips");
        assert!(!t.wrappers.contains_key(&id) && t.retired.contains(&id));
        assert!(top_level_calls(&t.finish_open(DoneStatus::Interrupted)).iter().all(|(call, _)| *call != id));
    }

    /// A spawn wrapper still held as the cancel lands: its children already
    /// on disk get their chips, settled with the rest (its late end retired),
    /// and one with none is let go: off the list, still rendered at
    /// teardown.
    #[test]
    fn a_session_cancel_resolves_held_wrappers() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, vec![spec(ROLES[0], "inherit")])]);
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
        assert!(t.has_active(), "held");

        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(spawn_names(&events), [format!("Agent: {}", ROLES[0])]);
        assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].id, CHILDREN[0]);
        assert!(!t.has_active() && t.active_agents().is_empty());
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty(), "its late end is retired");
        assert!(t.retired.contains(&format!("{PARENT}:42")));

        // Nothing on disk to give chips to: let go, rendered at teardown.
        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 5)).is_empty());
        assert!(t.map(&wrapper_done(PARENT, 5)).is_empty());
        let (events, cancelled) = t.on_session_cancel();
        assert!(events.is_empty() && cancelled.is_empty());
        assert!(!t.has_active() && t.active_agents().is_empty());
        assert!(matches!(
            t.finish_open(DoneStatus::Interrupted).as_slice(),
            [AgentEvent::ToolCall { .. }, AgentEvent::ToolResult { is_error: false, .. }]
        ));
    }

    /// A cancelled child's tail stops: what its transcript gains after (the
    /// cancel's own trace) reopens nothing and says nothing.
    #[tokio::test(start_paused = true)]
    async fn a_cancelled_childs_tail_stops_and_its_late_steps_reopen_nothing() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(0, PARENT, "Build it")]);
        assert!(matches!(unwrap_tags(&recv(&mut rx).await).1, AgentEvent::UserMessage { .. }));
        assert!(t.nodes[child].tail_live());

        let (events, _) = t.on_session_cancel();
        assert_eq!(dones(&events), [(spawn_tool_id(child), DoneStatus::Interrupted)]);
        assert!(!t.nodes[child].tail_live(), "stopped with it");
        append(brain.path(), child, TRANSCRIPT_FULL, &bare_report(1));
        append(brain.path(), child, TRANSCRIPT_FULL, &[unreachable(3)]);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(lifecycle(&mut life).is_empty(), "no reopen, no settle");
        assert!(rx.try_recv().is_err(), "nothing said of it");
        assert!(!t.has_active() && t.active_agents().is_empty());
    }
    /// R4: the tails a cancel stops are live ones (a sync test spawns none):
    /// every child it settles, the grandchild included, has its tail
    /// stopped; the one that settled of itself first keeps its own (a
    /// later reopen of it is real news).
    #[tokio::test(start_paused = true)]
    async fn a_session_cancel_stops_the_live_tail_of_every_child_it_settles() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, _life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec(ROLES[0], "inherit"), spec(ROLES[1], "inherit"), spec(ROLES[2], "inherit")],
        );
        let grandchild = "0123456789abcdef0123456789abcdef";
        append(
            brain.path(),
            CHILDREN[0],
            TRANSCRIPT_FULL,
            &[system_message(0, PARENT, "Audit"), planner(3, vec![spec("Deep Diver", "inherit")])],
        );
        assert!(t.map(&wrapper_open(CHILDREN[0], 3)).is_empty());
        append(brain.path(), CHILDREN[0], TRANSCRIPT_FULL, &[invoke(4, &[grandchild])]);
        assert_eq!(spawn_names(&t.map(&wrapper_done(CHILDREN[0], 3))).len(), 0);
        assert!(t.nodes.contains_key(grandchild));
        t.nodes[CHILDREN[2]].settled.store(true, Ordering::SeqCst);
        assert!(t.nodes.values().all(Node::tail_live), "every child is tailed");

        let (_, cancelled) = t.on_session_cancel();
        assert_eq!(cancelled.len(), 3);
        for c in [CHILDREN[0], CHILDREN[1], grandchild] {
            assert!(!t.nodes[c].tail_live(), "{c}'s tail stopped");
        }
        assert!(t.nodes[CHILDREN[2]].tail_live(), "the one settled before keeps its tail");
    }

    /// R1: a tail says the tagged event of a reopen before its `Reopened`
    /// notice, so the session loop's answer to one racing a cancel (the
    /// re-settling Done, on the same feed) always lands after it. The feed
    /// is held full: the tail, blocked on the event, has said no notice.
    #[tokio::test(start_paused = true)]
    async fn a_tail_says_its_reopen_on_the_feed_before_its_reopened_notice() {
        let brain = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::channel(1);
        let (life_tx, mut life) = mpsc::unbounded_channel();
        let mut t = AntigravityTracker::new(PARENT.into(), tx.clone(), Some(brain.path().to_path_buf()), life_tx);
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        let chip = spawn_tool_id(child);
        let reopened = SubagentLifecycle::Reopened { id: child.into(), owner: PARENT.into() };
        let filler = || Ok(AgentEvent::TextDelta { text: "held".into() });

        // Its parent messages it once settled (a `Reopen` out).
        t.nodes[child].settled.store(true, Ordering::SeqCst);
        tx.send(filler()).await.unwrap();
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(0, PARENT, "One more thing")]);
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(!t.nodes[child].settled.load(Ordering::SeqCst), "reopened");
        assert!(lifecycle(&mut life).is_empty(), "no notice while its event waits");
        assert!(rx.recv().await.unwrap().is_ok());
        let said = recv(&mut rx).await;
        assert!(matches!(unwrap_tags(&said), (chain, AgentEvent::UserMessage { .. }) if chain == [chip.as_str()]));
        assert_eq!(next_notice(&mut life).await, reopened);

        // Its own prose once settled again (an `Event` out): the reopen
        // boundary, then the notice, then the prose.
        t.nodes[child].settled.store(true, Ordering::SeqCst);
        tx.send(filler()).await.unwrap();
        append(
            brain.path(),
            child,
            TRANSCRIPT_FULL,
            &[json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "On it."})],
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(lifecycle(&mut life).is_empty(), "no notice while its reopen waits");
        assert!(rx.recv().await.unwrap().is_ok());
        let boundary = recv(&mut rx).await;
        assert!(matches!(unwrap_tags(&boundary), (chain, AgentEvent::Steered { .. }) if chain == [chip.as_str()]));
        assert_eq!(next_notice(&mut life).await, reopened);
        assert!(matches!(unwrap_tags(&recv(&mut rx).await).1, AgentEvent::TextDelta { .. }));
    }

    /// R2: a wrapper its children's own traffic consumed (adopted) that
    /// fails late still renders failed (a failure is never swallowed); only
    /// one a cancel consumed is retired unsaid
    /// (`a_consumed_wrapper_failing_late_is_retired_unrendered`). Its plain
    /// completion is retired either way.
    #[test]
    fn an_adopted_wrappers_late_failure_still_renders() {
        let (mut t, _rx) = tracker(None);
        let id = format!("{PARENT}:9");
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        let chips = t.map(&child_call(CHILDREN[0], 1));
        assert_eq!(spawn_names(&chips), ["Agent: Subagent"]);
        assert!(t.wrappers[&id].consumed && !t.wrappers[&id].by_cancel);
        let failed = t.map(&json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed"}));
        assert!(matches!(&failed[0], AgentEvent::ToolCall { id: call, .. } if *call == id), "{failed:?}");
        assert!(
            failed
                .iter()
                .any(|e| matches!(e, AgentEvent::ToolResult { id: r, is_error: true, .. } if *r == id)),
            "{failed:?}"
        );
        assert!(!t.wrappers.contains_key(&id));

        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
        assert!(t.map(&wrapper_done(PARENT, 9)).is_empty(), "its plain end is no news");
        assert!(t.retired.contains(&id));
    }

    /// P2-1: a wrapper its children's own traffic adopted, then a cancel
    /// that settles those children: its late failure is the cancel's doing,
    /// retired unsaid (no failed call beside the `Interrupted` chips).
    #[test]
    fn an_adopted_wrappers_late_failure_after_a_cancel_is_retired_unsaid() {
        let (mut t, _rx) = tracker(None);
        let id = format!("{PARENT}:9");
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))), ["Agent: Subagent"]);
        assert!(t.wrappers[&id].consumed && !t.wrappers[&id].by_cancel);
        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);
        assert_eq!(cancelled.len(), 1);
        assert!(t.wrappers[&id].by_cancel, "the cancel settled its children");
        let failed = json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed"});
        assert!(t.map(&failed).is_empty(), "no failed call beside the Interrupted chip");
        assert!(!t.wrappers.contains_key(&id) && t.retired.contains(&id));
    }

    /// agy_acp_server 1.5.2's own order: our cancel goes out, the prompt's
    /// `finally` fails the wrapper it cut, and only then the prompt settles.
    /// A wrapper its children's traffic adopted: no failed call beside the
    /// `Interrupted` chip.
    #[test]
    fn an_adopted_wrapper_ended_between_the_cancel_and_the_settle_is_retired_unsaid() {
        for status in ["failed", "cancelled", "canceled"] {
            let (mut t, _rx) = tracker(None);
            let id = format!("{PARENT}:9");
            assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
            assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))), ["Agent: Subagent"]);
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&id, status)).is_empty(), "{status}: held");
            let (events, cancelled) = t.on_session_cancel();
            assert_eq!(
                dones(&events),
                [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)],
                "{status}"
            );
            assert_eq!(events.len(), 1, "{status}: the chip's end alone: {events:?}");
            assert_eq!(cancelled.len(), 1, "{status}");
            assert!(t.wrappers.is_empty() && t.retired.contains(&id), "{status}");
            assert!(t.map(&cancelled_update(&id, status)).is_empty(), "{status}: said again, dropped");
            assert!(t.finish_open(DoneStatus::Interrupted).is_empty(), "{status}");
        }
    }

    /// The same order for a wrapper still held: its children on disk, with
    /// no traffic yet, get their chips, settled `Interrupted` and told to
    /// the parent. With none on disk it is the failed call it reads.
    #[test]
    fn a_held_wrapper_ended_between_the_cancel_and_the_settle_gives_its_children_their_chips() {
        for status in ["failed", "cancelled", "canceled"] {
            let brain = tempfile::tempdir().unwrap();
            let (mut t, _rx) = tracker(Some(brain.path()));
            let id = format!("{PARENT}:42");
            append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, vec![spec(ROLES[0], "inherit")])]);
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&id, status)).is_empty(), "{status}: held");
            let (events, cancelled) = t.on_session_cancel();
            assert_eq!(spawn_names(&events), [format!("Agent: {}", ROLES[0])], "{status}");
            assert_eq!(
                dones(&events),
                [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)],
                "{status}"
            );
            assert!(top_level_calls(&events).iter().all(|(call, _)| *call != id), "{status}: {events:?}");
            assert_eq!(cancelled.len(), 1, "{status}: the parent is told");
            assert_eq!(cancelled[0].id, CHILDREN[0]);
            assert!(!t.has_active() && t.wrappers.is_empty() && t.retired.contains(&id), "{status}");

            let (mut t, _rx) = tracker(None);
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&id, status)).is_empty(), "{status}: held");
            let (events, cancelled) = t.on_session_cancel();
            assert!(
                matches!(
                    events.as_slice(),
                    [AgentEvent::ToolCall { .. }, AgentEvent::ToolResult { is_error: true, .. }]
                ),
                "{status}: {events:?}"
            );
            assert!(cancelled.is_empty() && !t.has_active(), "{status}");
            assert!(t.finish_open(DoneStatus::Interrupted).is_empty(), "{status}: said once");
        }
    }

    /// The top-level calls that read failed.
    fn failed_calls(events: &[AgentEvent]) -> Vec<&str> {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::ToolResult { id, is_error: true, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect()
    }

    /// One spawn call's steps: its `PLANNER_RESPONSE` at `index`, its
    /// `INVOKE_SUBAGENT` right after, for `CHILDREN[children]`.
    fn spawn_steps(index: i64, children: std::ops::Range<usize>) -> [Value; 2] {
        let specs = ROLES[children.clone()].iter().map(|role| spec(role, "inherit")).collect();
        [planner(index, specs), invoke(index + 1, &CHILDREN[children])]
    }

    /// Resolve what a cancel cut: as the prompt settles, or at a teardown
    /// before it did.
    fn resolve(t: &mut AntigravityTracker, teardown: bool) -> Vec<AgentEvent> {
        if teardown {
            t.finish_open(DoneStatus::Interrupted)
        } else {
            t.on_session_cancel().0
        }
    }

    /// Every wrapper still held is let go, the parent parked past
    /// [`KILL_WATCH`].
    fn let_go(t: &mut AntigravityTracker) {
        assert!(t.prune_stale(tokio::time::Instant::now() + KILL_WATCH).is_empty());
        assert!(t.wrappers.values().all(|w| w.stale));
    }

    /// Two spawn calls cut side by side, each with a child on disk not heard
    /// yet: each call takes its own, so neither renders failed beside its
    /// child's `Interrupted` chip. With one child on disk one call spawned
    /// nothing, and that one failure still shows.
    #[test]
    fn spawn_calls_cut_side_by_side_each_take_their_own_child() {
        for teardown in [false, true] {
            for spawned in [2, 1, 0] {
                let case = format!("teardown {teardown}, spawned {spawned}");
                let brain = tempfile::tempdir().unwrap();
                let (mut t, _rx) = tracker(Some(brain.path()));
                assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
                assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
                for call in 0..spawned {
                    append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58 + 2 * call as i64, call..call + 1));
                }
                t.on_cancel_sent();
                for n in [42, 43] {
                    assert!(t.map(&cancelled_update(&format!("{PARENT}:{n}"), "failed")).is_empty(), "{case}: held");
                }
                let events = resolve(&mut t, teardown);
                let roles: Vec<String> = ROLES[..spawned].iter().map(|role| format!("Agent: {role}")).collect();
                assert_eq!(spawn_names(&events), roles, "{case}");
                assert_eq!(dones(&events).len(), spawned, "{case}: {events:?}");
                assert_eq!(failed_calls(&events).len(), 2 - spawned, "{case}: {events:?}");
                assert!(t.wrappers.is_empty() && !t.has_active(), "{case}");
                assert!(t.finish_open(DoneStatus::Interrupted).is_empty(), "{case}: said once");
            }
        }
    }

    /// Of two calls with one child on disk, the one that completed spawned
    /// it, though the one the cancel cut opened first: the cut one's failure
    /// is never swallowed for it.
    #[test]
    fn a_completed_spawn_call_takes_the_child_ahead_of_an_older_cut_one() {
        for teardown in [false, true] {
            let brain = tempfile::tempdir().unwrap();
            let (mut t, _rx) = tracker(Some(brain.path()));
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
            assert!(t.map(&wrapper_done(PARENT, 43)).is_empty(), "not on disk yet: held");
            append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
            t.on_cancel_sent();
            let cut = format!("{PARENT}:42");
            assert!(t.map(&cancelled_update(&cut, "failed")).is_empty());
            let events = resolve(&mut t, teardown);
            assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)], "teardown {teardown}");
            assert_eq!(failed_calls(&events), [cut.as_str()], "teardown {teardown}: {events:?}");
        }
    }

    /// A spawn call completing beside one still open takes its own child
    /// alone, so the other, cut after, still finds its own. Two completing
    /// before either is on disk both give their chips once they are.
    #[test]
    fn a_spawn_call_completing_beside_an_open_one_leaves_it_its_child() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..2));
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(60, 2..3));
        let first = t.map(&wrapper_done(PARENT, 42));
        assert_eq!(spawn_names(&first), [format!("Agent: {}", ROLES[0]), format!("Agent: {}", ROLES[1])]);
        t.on_cancel_sent();
        assert!(t.map(&cancelled_update(&format!("{PARENT}:43"), "failed")).is_empty());
        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(spawn_names(&events), [format!("Agent: {}", ROLES[2])]);
        assert!(failed_calls(&events).is_empty(), "{events:?}");
        assert_eq!(cancelled.len(), 3);

        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
        assert!(t.map(&wrapper_done(PARENT, 42)).is_empty(), "not on disk yet: held");
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(60, 1..2));
        let both = t.map(&wrapper_done(PARENT, 43));
        assert_eq!(spawn_names(&both), [format!("Agent: {}", ROLES[0]), format!("Agent: {}", ROLES[1])]);
        assert!(t.wrappers.is_empty());
    }

    /// A call that spawned two children is adopted by the first to speak;
    /// the second, speaking or not, is no sign of another call's: that one,
    /// cut with nothing spawned, still shows its failure.
    #[test]
    fn a_sibling_of_an_adopted_child_never_hides_another_calls_failure() {
        for speaks in [false, true] {
            let brain = tempfile::tempdir().unwrap();
            let (mut t, _rx) = tracker(Some(brain.path()));
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
            append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..2));
            assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
            if speaks {
                assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[1], 1))).len(), 1);
            }
            let cut = format!("{PARENT}:43");
            assert!(t.wrappers[&cut].pending(), "speaks {speaks}: still held");
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&cut, "failed")).is_empty());
            let (events, cancelled) = t.on_session_cancel();
            assert_eq!(failed_calls(&events), [cut.as_str()], "speaks {speaks}: {events:?}");
            assert_eq!(cancelled.len(), 2, "speaks {speaks}: both children told of");
        }
    }

    /// A spawn call let go, then failing with no cancel of ours, spawned
    /// nothing: a child on disk, heard or not, is never taken for its own,
    /// so its failure shows at teardown. Beside another call, the one that
    /// did spawn has its chip, never a plain call.
    #[test]
    fn a_let_go_spawn_calls_own_failure_is_never_hidden_by_a_child_on_disk() {
        for beside in [false, true] {
            for speaks in [false, true] {
                let case = format!("beside {beside}, speaks {speaks}");
                let brain = tempfile::tempdir().unwrap();
                let (mut t, _rx) = tracker(Some(brain.path()));
                let failed = format!("{PARENT}:42");
                assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
                if beside {
                    assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
                }
                let_go(&mut t);
                assert!(t.map(&cancelled_update(&failed, "failed")).is_empty(), "{case}: kept unsaid");
                if beside {
                    assert!(t.map(&wrapper_done(PARENT, 43)).is_empty(), "{case}: kept unsaid");
                }
                append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
                let mut events = Vec::new();
                if speaks {
                    events.extend(t.map(&child_call(CHILDREN[0], 1)));
                }
                events.extend(t.finish_open(DoneStatus::Interrupted));
                assert_eq!(failed_calls(&events), [failed.as_str()], "{case}: {events:?}");
                let chips = usize::from(beside || speaks);
                assert_eq!(spawn_names(&events).len(), chips, "{case}: {events:?}");
                let plain = format!("{PARENT}:43");
                assert!(top_level_calls(&events).iter().all(|(id, _)| *id != plain), "{case}: {events:?}");
            }
        }
    }

    /// The same call failed by a cancel of ours is the cancel's doing, its
    /// child on disk its own, whether the prompt settled before the teardown
    /// or not. Where the cancel missed the turn the failure was its own. All
    /// of it waits for the teardown, as a let-go call's end does.
    #[test]
    fn a_let_go_spawn_call_a_cancel_failed_still_gives_its_child_a_chip() {
        for (ending, own) in [("torn down", false), ("settled", false), ("missed", true)] {
            let brain = tempfile::tempdir().unwrap();
            let (mut t, _rx) = tracker(Some(brain.path()));
            let id = format!("{PARENT}:42");
            assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
            let_go(&mut t);
            append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&id, "failed")).is_empty(), "{ending}: kept unsaid");
            match ending {
                "settled" => assert!(t.on_session_cancel().0.is_empty(), "{ending}: kept unsaid"),
                "missed" => assert!(t.on_cancel_missed().is_empty(), "{ending}: kept unsaid"),
                _ => {}
            }
            let events = t.finish_open(DoneStatus::Interrupted);
            assert_eq!(failed_calls(&events).len(), usize::from(own), "{ending}: {events:?}");
            assert_eq!(spawn_names(&events).len(), usize::from(!own), "{ending}: {events:?}");
        }
    }

    /// The cancel's failure can also come after the settle (a self-continued
    /// turn's cancel settles on a timer): still the cancel's doing, for a call
    /// let go before the cancel and for one the settle let go. Its child gets
    /// its chip, at teardown or as it speaks, and no failed call shows.
    #[test]
    fn a_cancels_failure_after_the_settle_still_gives_its_child_a_chip() {
        for parked in [true, false] {
            for speaks in [false, true] {
                let case = format!("parked {parked}, speaks {speaks}");
                let brain = tempfile::tempdir().unwrap();
                let (mut t, _rx) = tracker(Some(brain.path()));
                let steps = spawn_steps(58, 0..1);
                assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
                if parked {
                    append(brain.path(), PARENT, TRANSCRIPT_FULL, &steps);
                    let_go(&mut t);
                }
                t.on_cancel_sent();
                assert!(t.on_session_cancel().0.is_empty(), "{case}: kept unsaid");
                if !parked {
                    append(brain.path(), PARENT, TRANSCRIPT_FULL, &steps);
                }
                assert!(t.map(&cancelled_update(&format!("{PARENT}:42"), "failed")).is_empty(), "{case}: kept unsaid");
                let mut events = Vec::new();
                if speaks {
                    events.extend(t.map(&child_call(CHILDREN[0], 1)));
                }
                events.extend(t.finish_open(DoneStatus::Interrupted));
                assert!(failed_calls(&events).is_empty(), "{case}: {events:?}");
                assert_eq!(spawn_names(&events), [format!("Agent: {}", ROLES[0])], "{case}");
                assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)], "{case}");
            }
        }
    }

    /// A let-go call's failure is held under a cancel, a child speaks and
    /// takes the call, then the cancel turns out to have missed the turn: the
    /// failure was the call's own, so teardown shows it beside the chip.
    #[test]
    fn a_let_go_spawn_calls_own_failure_outlives_a_child_speaking_before_the_cancel_missed() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let id = format!("{PARENT}:42");
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        let_go(&mut t);
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
        t.on_cancel_sent();
        assert!(t.map(&cancelled_update(&id, "failed")).is_empty(), "kept unsaid");
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
        assert!(t.wrappers[&id].consumed, "the child took it");
        assert!(t.on_cancel_missed().is_empty(), "kept for teardown");
        let events = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(failed_calls(&events), [id.as_str()], "{events:?}");
        assert!(spawn_names(&events).is_empty(), "its chip was given already: {events:?}");
    }

    /// Of two calls cut side by side, the newer one's child speaks: that
    /// takes the newer call, by its step, and the older keeps its own silent
    /// child. So it is with the newer's step not on disk yet: the older's is.
    #[test]
    fn a_child_speaking_takes_its_own_spawn_call_not_an_older_one() {
        for teardown in [false, true] {
            for landed in [true, false] {
                let case = format!("teardown {teardown}, landed {landed}");
                let brain = tempfile::tempdir().unwrap();
                let (mut t, _rx) = tracker(Some(brain.path()));
                let (older, newer) = (format!("{PARENT}:42"), format!("{PARENT}:43"));
                assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
                append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(58, 0..1));
                assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
                t.on_cancel_sent();
                for id in [&older, &newer] {
                    assert!(t.map(&cancelled_update(id, "failed")).is_empty(), "{case}: held");
                }
                if landed {
                    append(brain.path(), PARENT, TRANSCRIPT_FULL, &spawn_steps(60, 1..2));
                }
                let mut events = t.map(&child_call(CHILDREN[1], 1));
                assert!(t.wrappers[&newer].consumed && !t.wrappers[&older].consumed, "{case}");
                events.extend(resolve(&mut t, teardown));
                assert_eq!(spawn_names(&events).len(), 2, "{case}: {events:?}");
                assert_eq!(dones(&events).len(), 2, "{case}: {events:?}");
                assert!(failed_calls(&events).is_empty(), "{case}: {events:?}");
                assert!(t.finish_open(DoneStatus::Interrupted).is_empty(), "{case}: said once");
            }
        }
    }

    /// With neither call's step on disk, a child speaking is the completed
    /// call's, though an older one is still open: cut after, that one
    /// spawned nothing and shows its failure.
    #[test]
    fn a_child_speaking_before_its_step_lands_takes_the_completed_spawn_call() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let (open, completed) = (format!("{PARENT}:42"), format!("{PARENT}:43"));
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        assert!(t.map(&wrapper_open(PARENT, 43)).is_empty());
        assert!(t.map(&wrapper_done(PARENT, 43)).is_empty(), "not on disk yet: held");
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
        assert!(t.retired.contains(&completed) && t.wrappers[&open].pending());
        t.on_cancel_sent();
        assert!(t.map(&cancelled_update(&open, "failed")).is_empty());
        let (events, cancelled) = t.on_session_cancel();
        assert_eq!(failed_calls(&events), [open.as_str()], "{events:?}");
        assert_eq!(cancelled.len(), 1);
    }

    /// The turn ended of itself before the cancel reached it: a wrapper's
    /// failed end held meanwhile was its own and still renders, adopted or
    /// not, and the next turn's failures render at once again.
    #[test]
    fn a_failure_held_under_a_cancel_that_missed_the_turn_still_renders() {
        for adopted in [false, true] {
            let (mut t, _rx) = tracker(None);
            let id = format!("{PARENT}:9");
            assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
            if adopted {
                assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
            }
            t.on_cancel_sent();
            assert!(t.map(&cancelled_update(&id, "failed")).is_empty(), "adopted {adopted}: held");
            let events = t.on_cancel_missed();
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, AgentEvent::ToolResult { id: call, is_error: true, .. } if *call == id)),
                "adopted {adopted}: {events:?}"
            );
            assert!(dones(&events).is_empty(), "adopted {adopted}: no child settled");
            assert!(t.wrappers.is_empty(), "adopted {adopted}");
            assert!(t.on_cancel_missed().is_empty(), "adopted {adopted}: said once");

            assert!(t.map(&wrapper_open(PARENT, 11)).is_empty());
            let next = t.map(&cancelled_update(&format!("{PARENT}:11"), "failed"));
            assert_eq!(next.len(), 2, "adopted {adopted}: {next:?}");
        }
    }

    /// A spawn call held back is listed by the id its failure renders under,
    /// adopted or not, until it does: nothing else says it is open
    /// (`StrayCancelWatch::prompt_sent`).
    #[test]
    fn a_held_spawn_call_is_listed_by_the_id_it_renders_under() {
        for adopted in [false, true] {
            let (mut t, _rx) = tracker(None);
            let id = format!("{PARENT}:9");
            assert!(t.held_spawns().is_empty());
            assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
            if adopted {
                assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
            }
            assert_eq!(t.held_spawns(), [id.as_str()], "adopted {adopted}");
            let events = t.map(&cancelled_update(&id, "failed"));
            assert!(
                matches!(
                    &events[..],
                    [AgentEvent::ToolCall { id: call, .. }, AgentEvent::ToolResult { id: result, .. }]
                        if *call == id && *result == id
                ),
                "adopted {adopted}: {events:?}"
            );
            assert!(t.held_spawns().is_empty(), "adopted {adopted}");
        }
    }

    /// The session torn down with the cancel out (an interrupt) before any
    /// settle: a held wrapper's children on disk still get their chips, not
    /// a failed call, and an adopted one's failed end stays unsaid.
    #[test]
    fn a_teardown_under_a_cancel_resolves_the_failed_ends_it_held() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx) = tracker(Some(brain.path()));
        let id = format!("{PARENT}:42");
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[planner(58, vec![spec(ROLES[0], "inherit")])]);
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        append(brain.path(), PARENT, TRANSCRIPT_FULL, &[invoke(59, &CHILDREN[..1])]);
        t.on_cancel_sent();
        assert!(t.map(&cancelled_update(&id, "failed")).is_empty());
        let events = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(spawn_names(&events), [format!("Agent: {}", ROLES[0])]);
        assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);
        assert!(top_level_calls(&events).iter().all(|(call, _)| *call != id), "{events:?}");

        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 42)).is_empty());
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
        t.on_cancel_sent();
        assert!(t.map(&cancelled_update(&id, "failed")).is_empty());
        let events = t.finish_open(DoneStatus::Interrupted);
        assert_eq!(dones(&events), [(spawn_tool_id(CHILDREN[0]), DoneStatus::Interrupted)]);
        assert_eq!(events.len(), 1, "{events:?}");
    }

    /// R3: a cancel of ours that reached the session idle (the turn's own
    /// end beat it) settles nothing at once; it notes the tailed children
    /// still open. Looked at again past a slowest tail poll, one that
    /// really finished meanwhile (read settled, its notice taken up) is
    /// left alone, as is one spawned since and one settled before; one
    /// still open was the cancel's: settled `Interrupted` with no notice,
    /// its tail stopped, and returned for its parent to be told.
    #[tokio::test(start_paused = true)]
    async fn a_stray_cancel_settles_only_the_children_still_open_at_its_recheck() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(
            &mut t,
            brain.path(),
            TRANSCRIPT_FULL,
            vec![spec(ROLES[0], "inherit"), spec(ROLES[1], "inherit"), spec(ROLES[2], "inherit")],
        );
        let (finished, halted, before) = (CHILDREN[0], CHILDREN[1], CHILDREN[2]);
        t.nodes[before].settled.store(true, Ordering::SeqCst);
        t.nodes.get_mut(before).unwrap().acked_settled = true;

        assert!(t.on_stray_cancel(), "two open children noted");
        assert!(lifecycle(&mut life).is_empty());
        assert!(t.has_active(), "nothing settled at once");

        // The one that really finished: its tail reads its end.
        append(brain.path(), finished, TRANSCRIPT_FULL, &bare_report(1));
        let notice = next_notice(&mut life).await;
        assert!(matches!(&notice, SubagentLifecycle::Settled { id, status: DoneStatus::Completed, .. } if id == finished));
        assert_eq!(t.acknowledge(&notice), Acknowledged::Taken);
        // A child spawned since.
        let late = CHILDREN[3];
        append(brain.path(), late, TRANSCRIPT_FULL, &[system_message(0, PARENT, "Next")]);
        assert_eq!(spawn_names(&t.map(&child_call(late, 1))).len(), 1);

        tokio::time::sleep(STRAY_CANCEL_RECHECK).await;
        let (events, cancelled) = t.settle_stray_cancelled();
        assert_eq!(dones(&events), [(spawn_tool_id(halted), DoneStatus::Interrupted)]);
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].id, halted);
        assert!(t.nodes[halted].cancelled && !t.nodes[halted].tail_live());
        assert!(lifecycle(&mut life).iter().all(|n| !matches!(n, SubagentLifecycle::Settled { id, .. } if id == halted)));
        assert!(!t.nodes[late].settled.load(Ordering::SeqCst), "spawned since: untouched");
        assert_eq!(ids(&t.active_agents()), [spawn_tool_id(late).as_str()]);

        let (again, none) = t.settle_stray_cancelled();
        assert!(again.is_empty() && none.is_empty(), "looked at once");
    }

    /// R3: a child noted at a stray cancel that settles and comes back to
    /// work before the recheck is alive: left alone. A real cancel in
    /// between supersedes the note. Nothing tailed, nothing noted.
    #[tokio::test(start_paused = true)]
    async fn a_stray_cancel_recheck_spares_a_child_back_at_work_and_yields_to_a_real_cancel() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, _rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        assert!(t.on_stray_cancel());
        append(brain.path(), child, TRANSCRIPT_FULL, &bare_report(1));
        let settled = next_notice(&mut life).await;
        assert_eq!(t.acknowledge(&settled), Acknowledged::Taken);
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(3, PARENT, "And this")]);
        let back = next_notice(&mut life).await;
        assert!(matches!(&back, SubagentLifecycle::Reopened { id, .. } if id == child));
        assert_eq!(t.acknowledge(&back), Acknowledged::Taken);
        tokio::time::sleep(STRAY_CANCEL_RECHECK).await;
        let (events, cancelled) = t.settle_stray_cancelled();
        assert!(events.is_empty() && cancelled.is_empty(), "back at work: spared");
        assert!(!t.nodes[child].settled.load(Ordering::SeqCst));

        assert!(t.on_stray_cancel());
        let (_, cancelled) = t.on_session_cancel();
        assert_eq!(cancelled.len(), 1);
        let (events, cancelled) = t.settle_stray_cancelled();
        assert!(events.is_empty() && cancelled.is_empty(), "the real cancel took it");

        let (mut t, _rx) = tracker(None);
        assert!(t.map(&wrapper_open(PARENT, 9)).is_empty());
        assert_eq!(spawn_names(&t.map(&child_call(CHILDREN[0], 1))).len(), 1);
        assert!(!t.on_stray_cancel(), "untailed: left to the silence bound");
    }

    /// R3 worst case: a child whose quiet tail has backed off to
    /// [`TAIL_POLL_MAX`] ends just after a poll, right as the stray cancel
    /// lands. Its tail reads that end only a slowest poll later; the recheck
    /// still comes after, so it is spared and stays `Completed`.
    #[tokio::test(start_paused = true)]
    async fn a_stray_cancel_recheck_outlasts_a_fully_backed_off_tail() {
        let brain = tempfile::tempdir().unwrap();
        let (mut t, mut rx, mut life) = tracker_with_lifecycle(Some(brain.path()));
        spawn_batch(&mut t, brain.path(), TRANSCRIPT_FULL, vec![spec(ROLES[0], "inherit")]);
        let child = CHILDREN[0];
        append(brain.path(), child, TRANSCRIPT_FULL, &[system_message(0, PARENT, "Work")]);
        // Read at a poll: the clock now stands on it, cadence back at
        // `TAIL_POLL`.
        assert!(matches!(unwrap_tags(&recv(&mut rx).await).1, AgentEvent::UserMessage { .. }));
        // Quiet polls at +0.25s, +0.75s, +1.75s, +3.75s, +5.75s (backed off
        // to `TAIL_POLL_MAX`), the next at +7.75s: land just past +5.75s.
        tokio::time::sleep(Duration::from_millis(5_800)).await;
        assert!(
            lifecycle(&mut life).iter().all(|n| !matches!(n, SubagentLifecycle::Settled { .. })),
            "still open"
        );

        assert!(t.on_stray_cancel(), "noted");
        append(brain.path(), child, TRANSCRIPT_FULL, &bare_report(1));
        tokio::time::sleep(STRAY_CANCEL_RECHECK).await;
        let notices = lifecycle(&mut life);
        let settled = notices
            .iter()
            .find(|n| matches!(n, SubagentLifecycle::Settled { id, status: DoneStatus::Completed, .. } if id == child))
            .unwrap_or_else(|| panic!("read finished before the recheck: {notices:?}"));
        assert_eq!(t.acknowledge(settled), Acknowledged::Taken);

        let (events, cancelled) = t.settle_stray_cancelled();
        assert!(events.is_empty() && cancelled.is_empty(), "finished: spared");
        assert!(t.nodes[child].settled.load(Ordering::SeqCst) && !t.nodes[child].cancelled);
    }
}
