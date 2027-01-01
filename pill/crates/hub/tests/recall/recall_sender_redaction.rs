//! Memory never names, to a thread, another thread it may not see by what
//! that thread said (#8450, OOS-4).
//!
//! The owner's assistant writes to a project thread, on the wire; a
//! stand-in node runs it and writes what it was told into its
//! transcript, beside words from Maya's conversation, a sealed thread, a
//! removed helper of the owner's assistant, an open peer and the reader
//! itself, a thread id that names no thread, and a question, an answer, a
//! helper, a desktop queue and a desktop action naming threads held from
//! the reader. To an open worker, a Home thread and an open Hive:
//!
//! - `recall.search` still finds every word said, but says a held,
//!   sealed, removed held or missing sender only as `thread` (`who`:
//!   `Another thread`); an open peer and itself keep `thread:<id>`.
//! - `recall.read` (brief, full, `fields`, and by its own answer) still
//!   gives each piece, with each held thread's id left out: a message from
//!   one is from `{"kind": "thread"}`, a question or an answer names no
//!   peer nor its role, a helper no thread, a desktop queue no holder, a
//!   desktop action no thread. An open peer and itself are named still.
//!
//! No held thread's id is anywhere in what it is given. The member reads
//! every id whole; the owner's assistant reads its own.
//!
//! Run with `cargo test -p pill-hub --test recall recall_sender_redaction::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::command::*;
use pill_proto::transcript::{EntryBody, MessageFrom, PeerArrival, PeerAskState, PeerDirection, Progress};
use pill_proto::wire::{EntryFrame, HubFrame, NodeFrame, StartTurn, TurnOutcome};
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";
const KEY: &str = "the-key-this-node-was-given";
const WORDS: &str = "lantern";
/// A thread id no thread has ever had.
const GHOST: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line with the assistant on it, and Maya, a contact
/// who wrote on it: the owner's assistant thread and her conversation.
async fn assistant_threads(hub: &Hub, owner: &MemberId) -> (ThreadId, ThreadId) {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    apply(hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let me = Actor::Member { member: owner.clone() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    apply(hub, "line", me.clone(), Command::ChannelAdd(line)).await;
    let guests = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: "Guests".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    let guests: PlaceId = made(&apply(hub, "place", me.clone(), Command::PlaceAdd(guests)).await);
    apply(hub, "hi-maya", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", now_ms()))).await;
    let request = hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA_PHONE).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(guests)),
        name: Some("Maya".into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(hub, "approve-maya", me, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(|store| {
            let owners = store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread");
            let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id;
            let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).unwrap().id;
            Ok((owners, hers))
        })
        .await
        .unwrap()
}

/// The project's workhorse role.
fn workhorse_of(member: &mut Client, project: &str) -> RoleId {
    let roles = member.get("rows", json!({ "kind": "role" }));
    let id = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("the project's workhorse role: {roles}"));
    RoleId::parse(id).unwrap()
}

/// A workhorse thread its project's Hive starts.
async fn worker(hub: &Hub, hive: &ThreadId, project: &str, role: &RoleId, id: &str, title: &str) -> ThreadId {
    let create = ThreadCreate {
        id: None,
        project: Some(ProjectId::parse(project).unwrap()),
        title: title.into(),
        ask: None,
        role: Some(role.clone()),
        model: None,
        harness: None,
        place: None,
        origin: None,
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    };
    made(&apply(hub, id, Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(create)).await)
}

/// An answer Memory gave `by`, drawn from these pieces of `from`.
async fn recalled(hub: &Hub, id: &str, by: &ThreadId, from: &ThreadId, (from_seq, to_seq): (u64, u64)) -> String {
    let answer = Recalled {
        id: None,
        question: format!("What did {by} find?"),
        by: Actor::Thread { thread: by.clone() },
        answer: "A lantern.".into(),
        from: vec![RecalledFrom::Thread { thread: from.clone(), from_seq: Some(from_seq), to_seq: Some(to_seq) }],
    };
    match apply(hub, id, Actor::Hub, Command::HubRecalled(answer)).await.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    }
}

fn turn_for(frame: &HubFrame, thread: &ThreadId) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
        _ => None,
    }
}

fn piece(thread: &ThreadId, seq: u64, entry: EntryBody) -> EntryFrame {
    EntryFrame { thread: thread.clone(), seq, at: now_ms(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false }
}

fn message(from: MessageFrom, text: &str) -> EntryBody {
    EntryBody::Message { from, text: text.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }
}

fn from(thread: &ThreadId) -> MessageFrom {
    MessageFrom::Thread { thread: thread.clone() }
}

fn incoming(ask_id: &str, peer: &ThreadId, label: &str, role: Option<&str>, question: &str) -> EntryBody {
    EntryBody::PeerAsk {
        ask_id: ask_id.into(),
        direction: PeerDirection::Incoming,
        peer_thread: peer.clone(),
        peer_label: label.into(),
        peer_role: role.map(str::to_owned),
        question: question.into(),
        blocking: false,
        asked_at: Some(now_ms()),
        wait_ms: None,
        woke: true,
        state: PeerAskState::Answered,
        answer: Some("Noted.".into()),
        answered_at: Some(now_ms()),
    }
}

/// A desktop action of `thread`'s.
fn cua_action(thread: &ThreadId) -> CuaActionEvent {
    CuaActionEvent {
        action_id: "act_1".into(),
        thread_id: thread.clone(),
        tool: "click".into(),
        kind: CuaActionKind::Click,
        summary: "Clicked \"Book\" in Safari".into(),
        app_name: None,
        status: CuaActionStatus::Completed,
        started_at: now_ms(),
        duration_ms: None,
        coords: None,
        thumbnail_ref: None,
        error: None,
        error_kind: None,
        node: None,
        machine: None,
    }
}

/// Words each sender said in the project thread, one marker each.
struct Said {
    owners: &'static str,
    maya: &'static str,
    sealed: &'static str,
    removed: &'static str,
    peer: &'static str,
    own: &'static str,
    asked_by_owners: &'static str,
    answered_by_maya: &'static str,
    asked_by_peer: &'static str,
    ghost: &'static str,
}

const SAID: Said = Said {
    owners: "Shortlist three lantern venues for the launch (from the owner's assistant).",
    maya: "Maya likes the lantern garden (from her conversation).",
    sealed: "The sealed audit counted lantern invoices.",
    removed: "The owner's errand booked lantern hire.",
    peer: "Receipts filed the lantern deposit.",
    own: "Ledger posted the lantern deposit.",
    asked_by_owners: "Which lantern supplier did you pick? (asked by the owner's assistant)",
    answered_by_maya: "Maya answered: the lantern garden on Friday.",
    asked_by_peer: "Is the lantern deposit posted? (asked by receipts)",
    ghost: "A thread no one knows spoke of lantern oil.",
};

/// The transcript of `thread` read through `recall.read` with `args`.
fn read(client: &mut Client, args: Value) -> Value {
    let mut args = args;
    args["limit"] = json!(100);
    client.get("read", json!({ "name": "recall.read", "args": args }))
}

fn pieces<'a>(read: &'a Value, thread: &ThreadId, what: &str) -> &'a Vec<Value> {
    let threads = read["threads"].as_array().unwrap_or_else(|| panic!("{what}: threads: {read}"));
    let of = threads.iter().find(|t| t["thread"] == thread.as_str() || threads.len() == 1).unwrap_or_else(|| panic!("{what}: {thread} read: {read}"));
    let transcript = of["transcript"].as_array().unwrap_or_else(|| panic!("{what}: a transcript: {read}"));
    assert!(!transcript.is_empty(), "{what}: the transcript is read: {read}");
    transcript
}

/// The windows of seqs the transcript is read in: each under a thread's
/// read cap ([`pill_hub::projection::AGENT_READ_BYTE_CAP`]), so no piece
/// is left off a page.
const WINDOWS: [(u64, u64); 4] = [(1, 5), (6, 10), (11, 15), (16, 17)];

/// Every piece of `thread` read window by window, `args` asked for each:
/// none cut short, and no held thread named in any answer.
fn read_whole(client: &mut Client, thread: &ThreadId, held: &[(&str, &ThreadId)], what: &str, mut args: impl FnMut(u64, u64) -> Value) -> Vec<Value> {
    let mut all = Vec::new();
    for (from, to) in WINDOWS {
        let what = format!("{what} [{from}..={to}]");
        let answer = read(client, args(from, to));
        assert!(!answer.to_string().contains("\"truncated\":true"), "{what}: the window is read whole: {answer}");
        names_none(&answer, held, &what);
        let got = pieces(&answer, thread, &what);
        assert_eq!(got.len() as u64, to - from + 1, "{what}: every piece of the window: {answer}");
        all.extend(got.iter().cloned());
    }
    all
}

/// The piece whose entry says `words`, in its text, question or answer.
fn said<'a>(pieces: &'a [Value], words: &str, what: &str) -> &'a Value {
    pieces
        .iter()
        .find(|p| ["text", "question", "answer"].iter().any(|key| p["entry"][key].as_str().is_some_and(|t| t.contains(words))))
        .unwrap_or_else(|| panic!("{what}: a piece saying {words:?}: {pieces:?}"))
}

fn search(client: &mut Client) -> Value {
    client.get("read", json!({ "name": "recall.search", "args": { "query": WORDS, "project": "all", "limit": 100 } }))
}

/// The transcript hit of `thread` that says `words`.
fn hit<'a>(found: &'a Value, thread: &ThreadId, words: &str, what: &str) -> &'a Value {
    found["transcripts"]
        .as_array()
        .unwrap_or_else(|| panic!("{what}: transcripts: {found}"))
        .iter()
        .find(|h| h["thread"] == thread.as_str() && h["text"].as_str().is_some_and(|t| t.contains(words)))
        .unwrap_or_else(|| panic!("{what}: a transcript hit saying {words:?}: {found}"))
}

fn names_none(answer: &Value, held: &[(&str, &ThreadId)], what: &str) {
    let text = answer.to_string();
    for (whose, id) in held {
        assert!(!text.contains(id.as_str()), "{what} names {whose} ({id}): {answer}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_names_no_held_thread_by_what_it_said_to_a_thread() {
    let scratch = Scratch::new("recall-sender-redaction");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(SystemClock);
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.harness = Some("a-harness".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = IdGen::new().id::<NodeId>(1).to_string();
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));

    let (owners, maya) = assistant_threads(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let compartment = member.created("compartment.create", json!({ "name": "Client A's", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": compartment }));
    let hive = thread_id(&member.created("thread.create", json!({ "title": "Hive", "project": launch })));
    let audit = thread_id(&member.created("thread.create", json!({ "title": "Audit", "project": client_a })));
    let home = thread_id(&member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" })));
    let workhorse = workhorse_of(&mut member, &launch);
    let ledger = worker(&hub, &hive, &launch, &workhorse, "ledger", "Ledger").await;
    let receipts = worker(&hub, &hive, &launch, &workhorse, "receipts", "Receipts").await;
    // A helper of the owner's assistant outside any project, held from work
    // as the assistant is, then removed: held still.
    let origin = json!({ "kind": "thread", "thread": owners });
    let errand = thread_id(&member.created("thread.create", json!({ "title": "Owner's errand", "harness": "a-harness", "parent": { "thread": owners, "as": "helper" }, "origin": origin })));
    let held = {
        let (ledger, errand) = (ledger.clone(), errand.clone());
        hub.record.read(move |store| Ok(store.assistant_held_from(&ledger)?.contains(&errand))).await.unwrap()
    };
    assert!(held, "the premise: the errand is the owner's, held from work");
    member.done("thread.remove", json!({ "thread": errand }));

    // Project work the Hive starts, and the owner's assistant writes to it
    // on the wire, as it does. (A thread starts threads only in its own
    // project or outside any, so the assistant, in none, starts none here.)
    let task = worker(&hub, &hive, &launch, &workhorse, "task", "Venue shortlist").await;
    let mut assistant = connect_thread(&hub, &owners, now_ms());
    let refused = assistant.cmd("thread.create", json!({ "title": "Venue shortlist", "project": launch, "harness": "a-harness" }));
    let refused = refused.expect_err("the premise: the assistant starts no project thread");
    assert!(refused.to_string().contains("a thread starts threads in its own project"), "the premise: why: {refused}");
    assistant.done("thread.send", json!({ "thread": task, "text": SAID.owners }));

    // The node runs it: what it was told goes into its transcript as told,
    // and then the rest.
    let mut node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), &node_id, KEY, None, false, &["durable_steer"]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let turn = node.until("the project thread's turn", |frame| turn_for(frame, &task)).await;
    assert_eq!(turn.message.from, from(&owners), "the premise: the message is from the owner's assistant");
    assert!(turn.message.text.contains(SAID.owners), "{}", turn.message.text);
    node.applied(&turn.id).await;
    let ghost = ThreadId::parse(GHOST).unwrap();
    let lease = |state| EntryBody::CuaLease { lease: CuaLeaseEvent { thread_id: task.clone(), state, at: now_ms(), node: None, machine: None } };
    let written = vec![
        EntryFrame { block: 0, entry: None, turn: Some(started()), ..piece(&task, 1, message(from(&task), "")) },
        piece(&task, 2, message(turn.message.from.clone(), &turn.message.text)),
        piece(&task, 3, message(from(&maya), SAID.maya)),
        piece(&task, 4, message(from(&audit), SAID.sealed)),
        piece(&task, 5, message(from(&errand), SAID.removed)),
        piece(&task, 6, message(from(&receipts), SAID.peer)),
        piece(&task, 7, message(from(&ledger), SAID.own)),
        piece(&task, 8, incoming("pa_owners", &owners, owners.as_str(), Some("Workhorse"), SAID.asked_by_owners)),
        piece(&task, 9, EntryBody::PeerAnswer { ask_id: "pa_maya".into(), peer_thread: maya.clone(), peer_label: "Maya".into(), arrival: PeerArrival::Late, answer: SAID.answered_by_maya.into() }),
        piece(&task, 10, EntryBody::Helper { thread: errand.clone(), state: Progress::Done }),
        piece(&task, 11, lease(CuaLeaseState::Queued { position: 1, holder_thread_id: owners.clone() })),
        piece(&task, 12, incoming("pa_receipts", &receipts, "Receipts", Some("Workhorse"), SAID.asked_by_peer)),
        piece(&task, 13, EntryBody::Helper { thread: receipts.clone(), state: Progress::Running }),
        piece(&task, 14, lease(CuaLeaseState::Queued { position: 2, holder_thread_id: ledger.clone() })),
        piece(&task, 15, message(from(&ghost), SAID.ghost)),
        piece(&task, 16, EntryBody::CuaAction { action: cua_action(&owners) }),
        EntryFrame { block: 0, entry: None, turn: Some(ended(TurnOutcome::Completed)), ..piece(&task, 17, message(from(&task), "")) },
    ];
    let last = written.len() as u64;
    for frame in written {
        node.send(&NodeFrame::Entry(frame)).await;
    }
    tokio::time::timeout(Duration::from_secs(30), node.until("the transcript, acknowledged", |frame| acked(frame, &task, last))).await.expect("acknowledged in time");
    hub.transcripts.flush().await;

    let held: [(&str, &ThreadId); 5] =
        [("the owner's assistant thread", &owners), ("Maya's conversation", &maya), ("a sealed thread", &audit), ("a removed held helper", &errand), ("a thread that never was", &ghost)];
    let hidden_senders = [SAID.owners, SAID.maya, SAID.sealed, SAID.removed, SAID.asked_by_owners, SAID.answered_by_maya, SAID.ghost];

    // ------------------------------------------------- open threads' reads
    for (who, by) in [("an open worker", &ledger), ("a Home thread", &home), ("an open Hive", &hive)] {
        let mut client = connect_thread(&hub, by, now_ms());

        // Memory's search: every word found, held senders said as `thread`.
        let found = search(&mut client);
        for words in hidden_senders {
            let hit = hit(&found, &task, words, who);
            assert_eq!(hit["speaker"], "thread", "{who}: a held sender is unnamed: {hit}");
            assert_eq!(hit["who"], "Another thread", "{who}: {hit}");
        }
        for (words, sender) in [(SAID.peer, &receipts), (SAID.own, &ledger), (SAID.asked_by_peer, &receipts)] {
            let hit = hit(&found, &task, words, who);
            assert_eq!(hit["speaker"], format!("thread:{sender}"), "{who}: an open sender is named: {hit}");
            assert_eq!(hit["who"], "Another thread", "{who}: {hit}");
        }
        names_none(&found, &held, &format!("{who}: Memory's search"));

        // Memory's read, every way it is asked for.
        let mut own_answers = std::collections::HashMap::new();
        for window in WINDOWS {
            own_answers.insert(window.0, recalled(&hub, &format!("recalled-{by}-{}", window.0), by, &task, window).await);
        }
        let reads: [(&str, Value); 5] = [
            ("brief (default)", json!({})),
            ("brief", json!({ "view": "brief" })),
            ("full", json!({ "view": "full" })),
            ("fields", json!({ "fields": ["seq", "entry"] })),
            ("its own answer", Value::Null),
        ];
        for (how, asked) in reads {
            let what = format!("{who}: recall.read {how}");
            let pieces = read_whole(&mut client, &task, &held, &what, |from, to| match &asked {
                Value::Null => json!({ "recall": own_answers[&from] }),
                _ => {
                    let mut args = asked.clone();
                    args["thread"] = json!(task);
                    args["from_seq"] = json!(from);
                    args["to_seq"] = json!(to);
                    args
                }
            });
            let pieces = &pieces;
            for words in [SAID.owners, SAID.maya, SAID.sealed, SAID.removed, SAID.ghost] {
                let piece = said(pieces, words, &what);
                assert_eq!(piece["entry"]["from"], json!({ "kind": "thread" }), "{what}: a message from a held thread is from no thread named: {piece}");
            }
            for (words, sender) in [(SAID.peer, &receipts), (SAID.own, &ledger)] {
                let piece = said(pieces, words, &what);
                assert_eq!(piece["entry"]["from"], json!({ "kind": "thread", "thread": sender }), "{what}: an open sender is named: {piece}");
            }
            let asked = said(pieces, SAID.asked_by_owners, &what);
            assert!(asked["entry"].get("peer_thread").is_none(), "{what}: {asked}");
            assert_eq!(asked["entry"]["peer_label"], "Another thread", "{what}: {asked}");
            assert!(asked["entry"].get("peer_role").is_none(), "{what}: a held peer's role is not told: {asked}");
            let answered = said(pieces, SAID.answered_by_maya, &what);
            assert!(answered["entry"].get("peer_thread").is_none(), "{what}: {answered}");
            assert_eq!(answered["entry"]["peer_label"], "Another thread", "{what}: {answered}");
            let open_ask = said(pieces, SAID.asked_by_peer, &what);
            assert_eq!(open_ask["entry"]["peer_thread"], receipts.as_str(), "{what}: {open_ask}");
            assert_eq!(open_ask["entry"]["peer_label"], "Receipts", "{what}: {open_ask}");
            assert_eq!(open_ask["entry"]["peer_role"], "Workhorse", "{what}: {open_ask}");
            let action = pieces.iter().find(|p| p["entry"]["kind"] == "cua_action").unwrap_or_else(|| panic!("{what}: a desktop action: {pieces:?}"));
            assert!(action["entry"]["action"].get("thread_id").is_none() && action["entry"]["action"]["summary"].is_string(), "{what}: a held thread's desktop action is unnamed: {action}");
            let helpers: Vec<&Value> = pieces.iter().filter(|p| p["entry"]["kind"] == "helper").collect();
            assert_eq!(helpers.len(), 2, "{what}: {pieces:?}");
            assert!(helpers.iter().any(|p| p["entry"].get("thread").is_none() && p["entry"]["state"] == "done"), "{what}: the removed helper is unnamed: {helpers:?}");
            assert!(helpers.iter().any(|p| p["entry"]["thread"] == receipts.as_str()), "{what}: an open helper is named: {helpers:?}");
            let leases: Vec<&Value> = pieces.iter().filter(|p| p["entry"]["kind"] == "cua_lease").collect();
            assert_eq!(leases.len(), 2, "{what}: {pieces:?}");
            assert!(leases.iter().any(|p| p["entry"]["lease"]["position"] == 1 && p["entry"]["lease"].get("holder_thread_id").is_none()), "{what}: {leases:?}");
            assert!(leases.iter().any(|p| p["entry"]["lease"]["holder_thread_id"] == ledger.as_str()), "{what}: {leases:?}");
            assert!(leases.iter().all(|p| p["entry"]["lease"]["thread_id"] == task.as_str()), "{what}: its own thread is named: {leases:?}");
        }
    }

    // --------------------------------------------------- the member: whole
    let found = search(&mut member);
    for (words, sender) in [
        (SAID.owners, &owners),
        (SAID.maya, &maya),
        (SAID.sealed, &audit),
        (SAID.removed, &errand),
        (SAID.peer, &receipts),
        (SAID.own, &ledger),
        (SAID.asked_by_owners, &owners),
        (SAID.answered_by_maya, &maya),
        (SAID.ghost, &ghost),
    ] {
        let hit = hit(&found, &task, words, "the member");
        assert_eq!(hit["speaker"], format!("thread:{sender}"), "the member: {hit}");
    }
    for view in ["brief", "full"] {
        let what = format!("the member: recall.read {view}");
        let pieces = read_whole(&mut member, &task, &[], &what, |from, to| json!({ "thread": task, "view": view, "from_seq": from, "to_seq": to }));
        let pieces = &pieces;
        for (words, sender) in [(SAID.owners, &owners), (SAID.maya, &maya), (SAID.sealed, &audit), (SAID.removed, &errand), (SAID.ghost, &ghost)] {
            assert_eq!(said(pieces, words, &what)["entry"]["from"]["thread"], sender.as_str(), "{what}");
        }
        assert_eq!(said(pieces, SAID.asked_by_owners, &what)["entry"]["peer_role"], "Workhorse", "{what}");
        assert!(pieces.iter().any(|p| p["entry"]["kind"] == "cua_action" && p["entry"]["action"]["thread_id"] == owners.as_str()), "{what}");
        assert_eq!(said(pieces, SAID.asked_by_owners, &what)["entry"]["peer_thread"], owners.as_str(), "{what}");
        assert_eq!(said(pieces, SAID.asked_by_owners, &what)["entry"]["peer_label"], owners.as_str(), "{what}");
        assert_eq!(said(pieces, SAID.answered_by_maya, &what)["entry"]["peer_thread"], maya.as_str(), "{what}");
        assert_eq!(said(pieces, SAID.answered_by_maya, &what)["entry"]["peer_label"], "Maya", "{what}");
        assert!(pieces.iter().any(|p| p["entry"]["kind"] == "helper" && p["entry"]["thread"] == errand.as_str()), "{what}");
        assert!(pieces.iter().any(|p| p["entry"]["kind"] == "cua_lease" && p["entry"]["lease"]["holder_thread_id"] == owners.as_str()), "{what}");
    }

    // ---------------------------------- the owner's assistant: its own id
    // Whether it sees Maya's conversation, by the rule Memory reads by
    // (`Viewer::sees_id`): a thread it may not see is refused as none.
    let sees_maya = {
        let (owners, maya) = (owners.clone(), maya.clone());
        hub.record.read(move |store| Ok(store.work_history(&Actor::Thread { thread: owners }, &maya).is_ok())).await.unwrap()
    };
    assert!(sees_maya, "the owner's assistant sees Maya's conversation (`Viewer::sees_id`)");
    let what = "the owner's assistant: recall.read";
    let pieces = read_whole(&mut assistant, &task, &[], what, |from, to| json!({ "thread": task, "view": "full", "from_seq": from, "to_seq": to }));
    let pieces = &pieces;
    assert_eq!(said(pieces, SAID.owners, what)["entry"]["from"]["thread"], owners.as_str(), "{what}: its own id: {pieces:?}");
    let hers = &said(pieces, SAID.maya, what)["entry"]["from"];
    assert_eq!(hers["thread"], maya.as_str(), "{what}: a conversation it sees is named: {hers}");
    assert_eq!(said(pieces, SAID.sealed, what)["entry"]["from"], json!({ "kind": "thread" }), "{what}: a sealed thread is never named to it");
    let found = search(&mut assistant);
    assert_eq!(hit(&found, &task, SAID.owners, what)["speaker"], format!("thread:{owners}"), "the owner's assistant: Memory's search: its own id");
    assert_eq!(hit(&found, &task, SAID.sealed, what)["speaker"], "thread", "the owner's assistant: Memory's search: a sealed thread");
    hub.stop().await;
}
