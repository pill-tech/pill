//! TEAR-W10: what a thread owes across a handoff of its harness session,
//! against the real record (wiki `engineering/tear-testing`).
//!
//! - `session-rotation` ([`rotation`]): a thread's session rotated in place
//!   (`thread.rotate`, `hub.session_rotation`) while messages, a handoff
//!   note and its harness's open requests are in flight, frames from the
//!   old session arrive late or twice, and the node crashes between making
//!   the fresh session and closing the old one.
//! - `pending-replies` ([`replies`]): a harness's own requests (approvals
//!   and elicitations, `ask.raise` by the hub) answered from two devices at
//!   once, bound to the turn they were asked in, across turn ends, cuts,
//!   rotations and hub restarts.
//!
//! Out of W10's scope, each tracked elsewhere: MCP elicitation through
//! `pill-hub`'s `mcp_proxy` (`ask-withdrawn:{ask}:mcp-elicit`,
//! `answer-used:…`) and an answer the record keeps after its harness
//! stopped waiting (`answered-as-closed`, counted in `pending-replies`) are
//! a follow-up item's; leases, watches, waits and in-flight tool calls are
//! TEAR-W11's (`item-lease` holds lease fencing). Here a request is the
//! runner's own harness ask (an approval or words), and handoff is
//! `thread.handoff` to another harness and a rotation's handoff note.
//!
//! Both drive `pill-record`'s reducers (`reduce/rotation.rs`, `reduce/run.rs`,
//! `reduce/ask.rs`) through [`Rec`]; the hub and the node are the thinnest
//! stand-ins that say to the record what `pill-hub`'s runner says, under the
//! ids it says them with. What a thread owes is kept in the kit's
//! [`ObligationLedger`](crate::sim::ObligationLedger), what may act in the
//! kit's [`EpochFence`](crate::sim::EpochFence).

pub mod replies;
pub mod rotation;

use pill_proto::command::*;
use pill_proto::*;
use serde::Serialize;
use serde_json::{json, Value};

use crate::world::{made, Rec};

/// The thread's handle in snapshots and fences.
const THREAD: &str = "t1";

/// One thread in a project, run by a node paired with the hub at a place of
/// one turn at once, as `turn-fencing` sets it up.
pub(crate) struct Scene {
    pub rec: Rec,
    pub thread: ThreadId,
}

pub(crate) fn scene() -> Result<Scene, String> {
    let mut rec = Rec::new()?;
    let (_, place) = rec.local_node("The office machine", 1)?;
    rec.model("quick")?;
    let quick = rec.role("quick work", Some("quick"))?;
    let project = rec.project("Spring launch")?;
    rec.only_place(&project, &place)?;
    let hive = rec.hive(&project)?;
    let thread = rec.thread_in(&project, &hive, &quick, "The release notes")?;
    Ok(Scene { rec, thread })
}

/// An answer's or a refusal's kind, as it is said on the wire.
pub(crate) fn kind_of<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| match v {
            Value::String(s) => Some(s),
            Value::Object(o) => o.get("kind").or_else(|| o.get("why")).and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .unwrap_or_else(|| "?".to_owned())
}

/// Whether the record answered that it changed nothing.
pub(crate) fn skipped(applied: &Applied) -> bool {
    matches!(applied.output, Output::Skipped { .. })
}

/// The hub raising what the thread's harness asked, as `pill-hub`'s runner
/// does (`Actor::Hub`, naming the thread): to the member, who answers it on
/// any device. `approve`: an approval of a command; else an elicitation, a
/// question the harness wants words for.
pub(crate) fn harness_ask(rec: &mut Rec, thread: &ThreadId, title: &str, approve: bool) -> Result<AskId, String> {
    let part = if approve {
        json!({ "id": "p1", "kind": "approve", "action": "Run the migration", "does": "It changes the staging database.", "where": "The staging database", "undo": "Restore last night's backup." })
    } else {
        json!({ "id": "p1", "kind": "text", "question": "Which branch should it build?" })
    };
    let raise = json!({
        "thread": thread,
        "to": rec.owner,
        "title": title,
        "parts": [part],
        "context": "The thread's harness asks before it goes on: a test fixture.",
    });
    let raise: AskRaise = serde_json::from_value(raise).map_err(|e| format!("a harness's ask: {e}"))?;
    // Never the refusal's or the answer's words: they carry the record's
    // random ids, and a reply must replay byte for byte.
    let applied = rec.hub(Command::AskRaise(raise)).map_err(|r| format!("`ask.raise` was refused: {}", kind_of(&r)))?;
    if let Output::Raised { ask } = &applied.output {
        return Ok(ask.id.clone());
    }
    made(&applied).map_err(|_| format!("`ask.raise` answered {}", kind_of(&applied.output)))
}

/// The member answers part `p1` of `ask` through one device.
pub(crate) fn answer(rec: &mut Rec, ask: &AskId, value: Value, through: &str) -> Result<Applied, Rejected> {
    let answer = json!({ "ask": ask, "part": "p1", "value": value, "through": through });
    let answer: pill_proto::command::AskAnswer = serde_json::from_value(answer).map_err(|e| Rejected::Invalid { reason: format!("an answer: {e}") })?;
    let actor = rec.member();
    rec.send(actor, Command::AskAnswer(answer))
}

/// The hub withdraws a request its harness no longer waits on, as the
/// runner does (`ask-withdrawn:{ask}:{why}`: `closed` when the harness said
/// so, `turn-ended` when its turn ended or a restarted hub finds it over):
/// one already answered or withdrawn is left as it is.
pub(crate) fn withdraw(rec: &mut Rec, ask: &AskId, why: &str) -> Result<Applied, Rejected> {
    let note = match why {
        "closed" => "its harness stopped waiting for an answer",
        _ => "its turn ended before it was answered",
    };
    rec.hub_as(format!("ask-withdrawn:{ask}:{why}"), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), note: note.into(), retention_sources: Vec::new() }))
}

/// A second harness on the scene's model, for `thread.handoff` to move the
/// thread to and back.
pub(crate) fn second_harness(rec: &mut Rec) -> Result<(), String> {
    let actor = rec.member();
    let add = HarnessAdd { name: OTHER_HARNESS.into(), icon: None, version: "1".into(), from: String::new(), settings: Default::default(), available: false };
    rec.ok(actor.clone(), Command::HarnessAdd(add))?;
    rec.ok(actor, Command::HarnessSetAuth(HarnessSetAuth { harness: OTHER_HARNESS.into(), mode: AuthMode::Api, provider: Some("the main account".into()) }))?;
    Ok(())
}

pub(crate) const OTHER_HARNESS: &str = "another harness";

pub(crate) fn ask_row(rec: &Rec, ask: &AskId) -> Option<Ask> {
    rec.store.find::<Ask>(ask.as_str()).ok().flatten()
}

pub(crate) fn failure(name: &str, message: impl Into<String>) -> tear_host::Failure {
    tear_host::Failure::assert(name, message.into())
}
