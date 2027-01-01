//! CUA Slice 6A: a native `computer_use` ask part. An agent asks the member
//! to turn on computer use, or grant the OS permissions it needs, on a
//! machine; the ask goes to the member's Inbox (never Hive's, never taken
//! with "Take all"), keeps the machine it resolved, and is answered yes by
//! itself once that machine says it is ready (`hub.node_cua_reported`, or
//! the member's `node.cua_configure` turning it on), waking the asking
//! thread. Raising it never answers it. The member may still answer it
//! himself: a decline, or words.
//!
//! Run with `cargo test -p pill-record --test ask_flows cua_ask::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::cua::*;
use pill_proto::*;
use pill_record::{RecordStore as _, TOLD};

const CONTEXT: &str = "The supplier's order form only works in a browser, so the agent needs to use the desktop on the MacBook to fill it in.";
const READY_THROUGH: &str = "computer_use_ready";

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn configure(node: &NodeId, enabled: bool) -> Command {
    Command::NodeCuaConfigure(NodeCuaConfigure { node: node.clone(), enabled: Some(enabled), pip_enabled: None, pip_fps: None, cursor_highlight: None, auto_minimize_pip_on_idle: None, remote_enabled: None })
}

/// A report: the driver found, each permission as said (name, state,
/// required), checked at `at`.
fn report(items: &[(&str, CuaPermissionState, bool)], at: Millis) -> ComputerUseStatus {
    ComputerUseStatus {
        available: true,
        running: false,
        driver_version: Some("0.9.1".into()),
        generation: 1,
        permissions: CuaPermissions {
            items: items.iter().map(|(name, state, required)| CuaPermission { required: *required, ..CuaPermission::new(*name, *state) }).collect(),
            source: Some("native".into()),
            checked_at: Some(at),
            extra: serde_json::Value::Null,
        },
        ..Default::default()
    }
}

use CuaPermissionState::{Denied, Granted, RestartRequired};

/// macOS as it is before the member grants anything.
fn not_granted(at: Millis) -> ComputerUseStatus {
    report(&[("accessibility", Denied, true), ("screen_recording", Denied, true), ("automation", Denied, false)], at)
}

/// macOS with what computer use requires granted; Automation as given.
fn granted(automation: CuaPermissionState, at: Millis) -> ComputerUseStatus {
    report(&[("accessibility", Granted, true), ("screen_recording", Granted, true), ("automation", automation, false)], at)
}

fn said(w: &mut World, mac: &NodeId, status: ComputerUseStatus) -> Applied {
    w.hub(Command::HubNodeCuaReported(NodeCuaReported { node: mac.clone(), report: status })).unwrap()
}

/// A thread that runs on `mac` now (pinned to its place, a turn started
/// there).
fn thread_on(w: &mut World, mac: &NodeId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(mac)).expect("the machine's place").id;
    let thread = w.thread(project, title);
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place) }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().node.as_ref(), Some(mac));
    thread
}

fn cua_part(id: &str, node: Option<&NodeId>, permissions: &[&str]) -> NewPart {
    let mut part = serde_json::json!({ "id": id, "kind": "computer_use", "what": "Fill in the supplier's order form in Safari" });
    if let Some(node) = node {
        part["node"] = serde_json::json!(node);
    }
    if !permissions.is_empty() {
        part["permissions"] = serde_json::json!(permissions);
    }
    serde_json::from_value(part).expect("a computer_use part")
}

fn text_part(id: &str) -> NewPart {
    serde_json::from_value(serde_json::json!({ "id": id, "kind": "text", "question": "Which supplier account should the order go on?" })).unwrap()
}

fn raise(thread: &ThreadId, parts: Vec<NewPart>) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Turn on computer use on the MacBook".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief { context: CONTEXT.into(), ..Brief::default() },
        blocks: Vec::new(),
    }
}

fn raised(w: &mut World, thread: &ThreadId, parts: Vec<NewPart>) -> AskId {
    made(&w.ok(World::agent(thread), Command::AskRaise(raise(thread, parts))))
}

fn answer(ask: &AskId, part: &str, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value, through: "web".into(), note: String::new(), expect_rev: None })
}

/// What the asking thread was told last: steered into its running turn
/// (the hub's `ThreadSteered`), else queued for its next one.
fn told(w: &World, thread: &ThreadId) -> Option<String> {
    let steered = w
        .store
        .events_since(Revision::ZERO)
        .unwrap()
        .into_iter()
        .rev()
        .find(|e| e.kind == EventKind::ThreadSteered && e.row.id == thread.as_str())
        .and_then(|e| e.detail["text"].as_str().map(str::to_owned));
    steered.or_else(|| {
        w.store
            .find::<Thread>(thread.as_str())
            .unwrap()
            .unwrap()
            .queued
            .iter()
            .rev()
            .find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
            .map(|m| m.text.clone())
    })
}

fn the_spec(w: &World, ask: &AskId, part: &str) -> PartSpec {
    w.ask(ask).part(part).expect("the part").spec.clone()
}

/// Scenario 1: A `computer_use` part reads flat from a tool, with its machine and
/// permissions optional, and is written back as it read.
#[test]
fn a_computer_use_part_reads_and_round_trips() {
    let part: NewPart = serde_json::from_value(PartKind::ComputerUse.example()).unwrap();
    assert_eq!(part.spec.kind(), PartKind::ComputerUse);
    assert_eq!(PartKind::ComputerUse.as_str(), "computer_use");
    assert!(PartKind::ALL.contains(&PartKind::ComputerUse));
    assert!(check_parts(std::slice::from_ref(&part)).is_empty(), "the example passes its own check");
    let PartSpec::ComputerUse { node, what, permissions } = &part.spec else { unreachable!() };
    assert_eq!((node, what.is_empty(), permissions.as_slice()), (&None, false, &["automation".to_owned()][..]));

    let mac: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
    let spec = PartSpec::ComputerUse { node: Some(mac.clone()), what: "Use Safari".into(), permissions: Vec::new() };
    let json = serde_json::to_value(&spec).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "computer_use", "node": mac, "what": "Use Safari" }), "no permissions are left out");
    assert_eq!(serde_json::from_value::<PartSpec>(json).unwrap(), spec);
    // Nested under `spec`, the same part.
    let nested: NewPart = serde_json::from_value(serde_json::json!({ "id": "cu", "spec": { "kind": "computer_use", "what": "Use Safari", "node": mac } })).unwrap();
    assert_eq!(nested.spec, spec);
    // Yes, no and words answer it; nothing else does.
    for value in [AnswerValue::Yes, AnswerValue::No, AnswerValue::Text { text: "Not today.".into() }] {
        assert!(spec.takes(&value).is_ok(), "{value:?}");
    }
    let why = spec.takes(&AnswerValue::Chosen { options: vec!["yes".into()] }).unwrap_err();
    assert!(why.starts_with("a `computer_use` part takes"), "{why}");
}

/// Scenario 2: Left out, the machine is the one the asking thread runs on, kept on
/// the part; a thread that runs nowhere names one, a machine not there or
/// revoked is refused, and the member may name any.
#[test]
fn the_machine_is_the_asking_threads_unless_named_and_must_be_one_it_reaches() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    assert!(matches!(the_spec(&w, &ask, "cu"), PartSpec::ComputerUse { node: Some(n), .. } if n == mac), "the thread's own machine is kept");

    // Named, it is kept as named.
    let mine = raised(&mut w, &t, vec![cua_part("cu", Some(&mac), &[])]);
    assert!(matches!(the_spec(&w, &mine, "cu"), PartSpec::ComputerUse { node: Some(n), .. } if n == mac));

    // A thread that runs nowhere, naming none: refused.
    let idle = w.thread(None, "Not started");
    let refused = w.refused(World::agent(&idle), Command::AskRaise(raise(&idle, vec![cua_part("cu", None, &[])])));
    assert!(refused.to_string().contains("name the machine in `node`"), "{refused}");
    // A machine not there: refused, as one not reached would be.
    let nowhere: NodeId = "nod_01JD00000000000000000000ZZ".parse().unwrap();
    let refused = w.refused(World::agent(&t), Command::AskRaise(raise(&t, vec![cua_part("cu", Some(&nowhere), &[])])));
    assert!(refused.to_string().contains("no machine"), "{refused}");
    // The member names any machine.
    let by_member = w.ok(w.member(), Command::AskRaise(raise(&idle, vec![cua_part("cu", Some(&studio), &[])])));
    let by_member: AskId = made(&by_member);
    assert!(matches!(the_spec(&w, &by_member, "cu"), PartSpec::ComputerUse { node: Some(n), .. } if n == studio));
    // Revoked: refused.
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: studio.clone() }));
    let refused = w.refused(w.member(), Command::AskRaise(raise(&idle, vec![cua_part("cu", Some(&studio), &[])])));
    assert!(refused.to_string().contains("revoked"), "{refused}");
}

/// Scenario 3: What it says is checked: `what` in words, at most 240 characters; at
/// most 8 permissions, each one computer use knows, kept trimmed and once.
#[test]
fn a_computer_use_part_says_what_for_and_only_known_permissions() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let refused = |w: &mut World, part: serde_json::Value| -> String {
        let part: NewPart = serde_json::from_value(part).unwrap();
        format!("{:?}", w.refused(World::agent(&t), Command::AskRaise(raise(&t, vec![part]))))
    };
    let base = serde_json::json!({ "kind": "computer_use", "what": "Use Safari" });
    for (field, bad, says) in [
        ("what", serde_json::json!("  "), "`what` the agent means to do"),
        ("what", serde_json::json!("x".repeat(ask::CUA_WHAT_MOST + 1)), "a `what` of at most 240"),
        ("permissions", serde_json::json!(["camera"]), "each of `permissions` one computer use knows"),
        ("permissions", serde_json::json!(vec!["accessibility"; 9]), "at most 8 `permissions`"),
    ] {
        let mut part = base.clone();
        part[field] = bad.clone();
        let said = refused(&mut w, part);
        assert!(said.contains(says), "{field}={bad}: {said}");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was raised");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[" automation", "automation ", "full_disk_access"])]);
    let PartSpec::ComputerUse { permissions, what, .. } = the_spec(&w, &ask, "cu") else { unreachable!() };
    assert_eq!(permissions, vec!["automation".to_owned(), "full_disk_access".to_owned()], "trimmed, each once, in order");
    assert_eq!(what, "Fill in the supplier's order form in Safari");
}

/// Scenario 4: It is the member's: a project worker's ask goes to the member, not
/// to its Hive; "Take all" leaves it; and an update never adds or rewrites
/// one.
#[test]
fn a_computer_use_ask_is_the_members_alone() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let project = w.project("Supplies");
    let hive = w.hive(&project);
    let t = thread_on(&mut w, &mac, Some(&project), "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let row = w.ask(&ask);
    assert_eq!(row.for_hive, None, "never Hive's to answer");
    assert!(row.outside_or_deleting(), "never taken with Take all");
    // Hive answering it is refused.
    let by_hive = w.refused(World::agent(&hive), answer(&ask, "cu", AnswerValue::Yes));
    assert!(by_hive.to_string().contains("for the member (in Inbox), not Hive"), "{by_hive}");
    // A member-only ask for no member in particular (`to: None`): terminal.
    assert!(by_hive.to_string().contains("member-only ask") && by_hive.to_string().contains("do not retry `ask_answer`"), "{by_hive}");
    // "Take all" leaves it for the member to answer.
    let many = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "cu".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }], through: "web".into(), kept_files: Vec::new() }),
    );
    assert!(matches!(&many.output, Output::Batch { answered: 0, left: 1, .. }), "{:?}", many.output);
    assert_eq!(w.ask(&ask).state, AskState::Open);

    // An update never adds one, nor rewrites the one it has.
    let plain = raised(&mut w, &t, vec![text_part("which")]);
    let update = |ask: &AskId, add: Vec<NewPart>, replace: Vec<NewPart>| {
        Command::AskUpdate(AskUpdate { retention_sources: Default::default(), kept_media: Vec::new(), ask: ask.clone(), reason: "The machine changed.".into(), title: None, brief: None, blocks: None, add_parts: add, replace_parts: replace, remove_parts: Vec::new() })
    };
    let added = w.refused(World::agent(&t), update(&plain, vec![cua_part("cu", None, &[])], Vec::new()));
    assert!(added.to_string().contains("computer use to set up is raised in an ask of its own"), "{added}");
    let replaced = w.refused(World::agent(&t), update(&ask, Vec::new(), vec![text_part("cu")]));
    assert!(replaced.to_string().contains("stays as it was raised"), "{replaced}");
}

/// Scenario 5: Raising it never answers it, even on a machine ready already: only a
/// report, or the member, does. The member's refresh then answers it on
/// what the record holds (the node sends nothing when its fresh look finds
/// nothing new); so does the node saying its status again as it was (as it
/// does when it connects again).
#[test]
fn raising_never_answers_it_and_a_fresh_look_does() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, granted(Granted, 1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let applied = w.ok(World::agent(&t), Command::AskRaise(raise(&t, vec![cua_part("cu", None, &[])])));
    assert!(events_of(&applied.events, EventKind::AskPartAnswered).is_empty());
    assert!(events_of(&applied.events, EventKind::AskAnswered).is_empty());
    let ask: AskId = made(&applied);
    assert_eq!(w.ask(&ask).state, AskState::Open, "open until the machine says it is ready");
    // The member's refresh: asked of the node, and answered at once.
    let refreshed = w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert!(matches!(refreshed.output, Output::CuaAsked { .. }), "{:?}", refreshed.output);
    assert_eq!(events_of(&refreshed.events, EventKind::NodeCuaAsked).len(), 1);
    assert_eq!(events_of(&refreshed.events, EventKind::AskAnswered).len(), 1);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    // A refresh with nothing to answer only asks the node.
    let quiet = w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert!(events_of(&quiet.events, EventKind::AskPartAnswered).is_empty());

    // The node says its status again as it was, checked later (it
    // connected again): an ask raised since is answered.
    let later = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let again = said(&mut w, &mac, granted(Granted, 2));
    assert_eq!(again.output, Output::Done);
    assert_eq!(events_of(&again.events, EventKind::AskAnswered).len(), 1);
    assert_eq!(w.ask(&later).state, AskState::Answered);
    // Nothing left to answer: skipped, nothing written.
    let same = said(&mut w, &mac, granted(Granted, 3));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
}

/// Scenario 6: The machine's report that it is ready answers the ask by itself, and
/// wakes the thread that asked.
#[test]
fn the_machines_report_answers_it_and_wakes_the_asker() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    // Still not granted: open.
    let partly = report(&[("accessibility", Granted, true), ("screen_recording", Denied, true)], 2);
    let applied = said(&mut w, &mac, partly);
    assert!(events_of(&applied.events, EventKind::AskPartAnswered).is_empty());
    assert_eq!(w.ask(&ask).state, AskState::Open);
    // Granted: answered, by the report, and the asker told.
    let applied = said(&mut w, &mac, granted(Denied, 3));
    let parts = events_of(&applied.events, EventKind::AskPartAnswered);
    assert_eq!(parts.len(), 1);
    assert_eq!((parts[0].row.id.as_str(), parts[0].detail["part"].as_str(), parts[0].detail["through"].as_str()), (ask.as_str(), Some("cu"), Some(READY_THROUGH)));
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    let given = row.part("cu").unwrap().answer.clone().expect("answered");
    assert_eq!((given.value, given.through.as_str(), given.by, given.hive), (AnswerValue::Yes, READY_THROUGH, None, None));
    let message = told(&w, &t).expect("the asker is told");
    assert!(message.contains("The machine answered your ask \u{201c}Turn on computer use on the MacBook\u{201d}"), "never the member's: {message}");
    assert!(message.contains("Computer use: Fill in the supplier's order form in Safari: ready: computer use is on"), "{message}");
    // Said again, nothing more.
    let again = said(&mut w, &mac, granted(Granted, 4));
    assert!(events_of(&again.events, EventKind::AskAnswered).is_empty());
    // Another machine's report answers nothing of it.
    let studio = pair(&mut w, "Studio", 2);
    let other = thread_on(&mut w, &studio, None, "Elsewhere");
    let theirs = raised(&mut w, &other, vec![cua_part("cu", None, &[])]);
    said(&mut w, &mac, granted(Denied, 5));
    assert_eq!(w.ask(&theirs).state, AskState::Open);
}

/// Scenario 7: The member turning computer use on, where its permissions were
/// granted already, answers it by itself.
#[test]
fn the_member_turning_it_on_answers_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), configure(&mac, false));
    said(&mut w, &mac, granted(Granted, 1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    assert_eq!(w.ask(&ask).state, AskState::Open, "off: not ready");
    // A refresh while it is off answers nothing.
    said(&mut w, &mac, granted(Granted, 2));
    assert_eq!(w.ask(&ask).state, AskState::Open);
    let on = w.ok(w.member(), configure(&mac, true));
    assert!(node(&w, &mac).cua.enabled);
    assert_eq!(events_of(&on.events, EventKind::NodeCuaSet).len(), 1);
    assert_eq!(events_of(&on.events, EventKind::AskAnswered).len(), 1);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    assert!(told(&w, &t).is_some_and(|message| message.contains("ready")));
}

/// Scenario 8: Not ready, it stays open: a permission waiting for the driver to
/// start again, an extra permission asked for and not granted, computer
/// use off, the driver missing or failing.
#[test]
fn it_stays_open_until_everything_it_needs_is_ready() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let plain = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let automation = raised(&mut w, &t, vec![cua_part("cu", None, &["automation"])]);
    // Screen Recording granted but the driver must start again.
    said(&mut w, &mac, report(&[("accessibility", Granted, true), ("screen_recording", RestartRequired, true), ("automation", Denied, false)], 2));
    assert_eq!((w.ask(&plain).state, w.ask(&automation).state), (AskState::Open, AskState::Open));
    // The driver failed.
    said(&mut w, &mac, ComputerUseStatus { last_error: Some("the computer-use driver did not start".into()), ..granted(Denied, 3) });
    assert_eq!(w.ask(&plain).state, AskState::Open);
    // No driver beside the node.
    said(&mut w, &mac, ComputerUseStatus { available: false, ..granted(Denied, 4) });
    assert_eq!(w.ask(&plain).state, AskState::Open);
    // Off.
    w.ok(w.member(), configure(&mac, false));
    said(&mut w, &mac, granted(Denied, 5));
    assert_eq!(w.ask(&plain).state, AskState::Open);
    // On: the plain ask is ready; Automation is not granted yet.
    w.ok(w.member(), configure(&mac, true));
    assert_eq!((w.ask(&plain).state, w.ask(&automation).state), (AskState::Answered, AskState::Open));
    // Automation granted: that one too.
    said(&mut w, &mac, granted(Granted, 6));
    assert_eq!(w.ask(&automation).state, AskState::Answered);
    // A permission this machine's system does not have counts as granted.
    let linux = pair(&mut w, "Workstation", 3);
    said(&mut w, &linux, report(&[("desktop_session", Denied, true)], 1));
    let lt = thread_on(&mut w, &linux, None, "On Linux");
    let wayland = raised(&mut w, &lt, vec![cua_part("cu", None, &["screen_and_input"])]);
    said(&mut w, &linux, report(&[("desktop_session", Granted, true)], 2));
    assert_eq!(w.ask(&wayland).state, AskState::Answered, "X11 has no screen-and-input grant to wait for");
}

/// Scenario 9: The member declines it, or answers in words: the asker is told, and
/// a later report changes nothing.
#[test]
fn the_member_declines_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let applied = w.ok(w.member(), answer(&ask, "cu", AnswerValue::No));
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1);
    let message = told(&w, &t).expect("told");
    assert!(message.contains("no, computer use stays as it is"), "{message}");
    let later = said(&mut w, &mac, granted(Granted, 2));
    assert!(events_of(&later.events, EventKind::AskPartAnswered).is_empty());
    assert_eq!(w.ask(&ask).part("cu").unwrap().answer.as_ref().unwrap().value, AnswerValue::No);

    let words = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    w.ok(w.member(), answer(&words, "cu", AnswerValue::Text { text: "Use the supplier's email instead.".into() }));
    assert_eq!(w.ask(&words).state, AskState::Answered);
    // The member may say it is set up himself, too.
    w.ok(w.member(), configure(&mac, false));
    let by_hand = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    w.ok(w.member(), answer(&by_hand, "cu", AnswerValue::Yes));
    let given = w.ask(&by_hand).part("cu").unwrap().answer.clone().unwrap();
    assert_eq!((given.value, given.through.as_str()), (AnswerValue::Yes, "web"));
}

/// Scenario 10: An ask with more to answer: the report answers its computer-use
/// part alone and the ask stays open, telling nobody yet; the member's
/// answer to the rest answers it.
#[test]
fn a_report_answers_its_part_of_a_bigger_ask() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![text_part("which"), cua_part("cu", None, &[])]);
    let applied = said(&mut w, &mac, granted(Denied, 2));
    assert_eq!(events_of(&applied.events, EventKind::AskPartAnswered).len(), 1);
    assert!(events_of(&applied.events, EventKind::AskAnswered).is_empty());
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open);
    assert!(row.part("cu").unwrap().answer.is_some() && row.part("which").unwrap().answer.is_none());
    assert!(told(&w, &t).is_none(), "nobody is told of half an ask");
    w.ok(w.member(), answer(&ask, "which", AnswerValue::Text { text: "The Dubai account.".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let message = told(&w, &t).expect("told");
    assert!(message.contains("The Dubai account.") && message.contains("ready: computer use is on"), "{message}");

    // An optional computer-use part on an answered ask: told alone, late.
    w.ok(w.member(), configure(&mac, false));
    let mut optional = cua_part("cu", None, &[]);
    optional.required = false;
    let late = raised(&mut w, &t, vec![text_part("which"), optional]);
    w.ok(w.member(), answer(&late, "which", AnswerValue::Text { text: "The Abu Dhabi account.".into() }));
    assert_eq!(w.ask(&late).state, AskState::Answered);
    w.ok(w.member(), configure(&mac, true));
    assert!(w.ask(&late).part("cu").unwrap().answer.is_some());
    assert!(told(&w, &t).is_some_and(|message| message.contains("more of your ask")));
}

// ------------------------------------------------- Step 4 fix round

fn part_of(json: serde_json::Value) -> NewPart {
    serde_json::from_value(json).expect("a part")
}

fn node_os(w: &mut World, node: &NodeId, os: &str) {
    w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: os.into(), sandbox: None, capacity: None, threads_dir: None, home: None })).unwrap();
}

/// P2-2: an ask the machine's yes cannot be given to (the branch it closes
/// holds an answer already used) is left for the member: the node's report
/// and the member's switch never fail for it, and the row is kept.
#[test]
fn an_ask_the_yes_cannot_take_never_fails_the_report_or_the_switch() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let api = part_of(serde_json::json!({
        "id": "api", "kind": "approve", "required": false,
        "action": "Order through the supplier's API", "does": "Places the order without the desktop.", "where": "The supplier's API", "undo": "Cancel the order by email.",
        "when": { "not": { "answered": { "part": "cu" } } }
    }));
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[]), api]);
    w.ok(w.member(), answer(&ask, "api", AnswerValue::Yes));
    w.hub(Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: "api".into(), draft: None, spend: None, last_message: None, unapplied: None })).unwrap();
    assert!(w.ask(&ask).part("api").unwrap().answer.as_ref().unwrap().used.is_some(), "the approval was acted on");
    // Ready: the report is kept, and the ask is left as it was.
    let applied = said(&mut w, &mac, granted(Denied, 2));
    assert_eq!(applied.output, Output::Done);
    assert_eq!(events_of(&applied.events, EventKind::NodeCuaReported).len(), 1);
    assert!(events_of(&applied.events, EventKind::AskPartAnswered).is_empty());
    assert!(node(&w, &mac).computer_use.unwrap().permissions.all_required_granted(), "the row is updated");
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open);
    assert!(row.part("cu").unwrap().answer.is_none() && row.part("api").unwrap().answer.is_some());
    // The member's switch and refresh go through too.
    w.ok(w.member(), configure(&mac, false));
    w.ok(w.member(), configure(&mac, true));
    w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

/// P2-1: the machine's yes on an answered ask opens a required follow-up as
/// a member's would: the ask is open again and the asker told so.
#[test]
fn a_late_machine_yes_that_opens_a_follow_up_opens_the_ask_again() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let mut cu = cua_part("cu", None, &[]);
    cu.required = false;
    let login = part_of(serde_json::json!({ "id": "login", "kind": "text", "question": "Which login should it use?", "when": { "answered": { "part": "cu" } } }));
    let ask = raised(&mut w, &t, vec![text_part("which"), cu, login]);
    w.ok(w.member(), answer(&ask, "which", AnswerValue::Text { text: "The Dubai account.".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let applied = said(&mut w, &mac, granted(Denied, 2));
    assert_eq!(events_of(&applied.events, EventKind::AskPartAnswered).len(), 1);
    assert!(events_of(&applied.events, EventKind::AskAnswered).is_empty());
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open, "the follow-up is asked");
    assert!(row.part("cu").unwrap().answer.is_some() && row.part_is_active("login"));
    // Open again: new to the member from the machine's yes on
    // (`answered_by_machine` → `mark_surfaced`).
    assert_eq!(row.surfaced_rev, Some(applied.revision), "in the Inbox again from the yes");
    assert!(row.surfaced_rev > Some(row.created_rev));
    assert_eq!(row.surfaced_at, Some(w.now));
    let message = told(&w, &t).expect("told");
    assert!(message.contains("open again until part `login` is answered"), "{message}");
    // Answered `together`: the yes is left for the member instead.
    let mut cu = cua_part("cu", None, &[]);
    cu.required = false;
    let login = part_of(serde_json::json!({ "id": "login", "kind": "text", "question": "Which login should it use?", "when": { "answered": { "part": "cu" } } }));
    let mut together = raise(&t, vec![text_part("which"), cu, login]);
    together.together = true;
    let together: AskId = made(&w.ok(World::agent(&t), Command::AskRaise(together)));
    w.ok(w.member(), answer(&together, "which", AnswerValue::Text { text: "The Dubai account.".into() }));
    w.ok(w.member(), configure(&mac, false));
    w.ok(w.member(), configure(&mac, true));
    let row = w.ask(&together);
    assert_eq!(row.state, AskState::Answered);
    assert!(row.part("cu").unwrap().answer.is_none(), "never split from what was answered together");
}

/// P2-1: the machine's yes on an answered ask that closes a branch takes
/// its answers back, and the asker is told they no longer hold.
#[test]
fn a_late_machine_yes_that_closes_a_branch_tells_what_no_longer_holds() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let mut cu = cua_part("cu", None, &[]);
    cu.required = false;
    let alt = part_of(serde_json::json!({ "id": "alt", "kind": "text", "required": false, "question": "Without the desktop, how should it order?", "when": { "not": { "answered": { "part": "cu" } } } }));
    let ask = raised(&mut w, &t, vec![text_part("which"), cu, alt]);
    w.ok(w.member(), answer(&ask, "which", AnswerValue::Text { text: "The Dubai account.".into() }));
    w.ok(w.member(), answer(&ask, "alt", AnswerValue::Text { text: "Email the order.".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let applied = said(&mut w, &mac, granted(Denied, 2));
    let parts = events_of(&applied.events, EventKind::AskPartAnswered);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].detail["cleared"], serde_json::json!(["alt"]));
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    assert!(row.part("alt").unwrap().answer.is_none());
    let message = told(&w, &t).expect("told");
    assert!(message.contains("no longer hold") && message.contains("Email the order."), "{message}");
    assert!(message.contains("more of your ask"), "{message}");
}

/// Minor 6: one machine yes that stops asking a second part about the same
/// machine never answers that one too.
#[test]
fn a_part_its_own_yes_stops_asking_is_not_answered() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let second = part_of(serde_json::json!({ "id": "again", "kind": "computer_use", "required": false, "what": "Use Safari", "when": { "not": { "answered": { "part": "cu" } } } }));
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[]), second]);
    let applied = said(&mut w, &mac, granted(Denied, 2));
    let parts = events_of(&applied.events, EventKind::AskPartAnswered);
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].detail["part"], "cu");
    assert!(w.ask(&ask).part("again").unwrap().answer.is_none());
}

/// P2-3: a thread names only a machine its work may run on: one whose
/// place is another project's alone, or (from a sealed project) one
/// outside it, reads as no machine, as one not there does.
#[test]
fn a_thread_names_only_a_machine_its_work_may_run_on() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let supplies = w.project("Supplies");
    w.hive(&supplies);
    let other = w.project("Accounts");
    w.hive(&other);
    let t = thread_on(&mut w, &mac, Some(&supplies), "Orders the parts");
    let nowhere: NodeId = "nod_01JD00000000000000000000ZZ".parse().unwrap();
    let missing = w.refused(World::agent(&t), Command::AskRaise(raise(&t, vec![cua_part("cu", Some(&nowhere), &[])]))).to_string();
    // Open to every project: named.
    raised(&mut w, &t, vec![cua_part("cu", Some(&studio), &[])]);
    // The other project's alone: no machine to this thread.
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("the studio's place").id;
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place }, reach: Some(Reach { projects: ProjectReach::Only { projects: vec![other.clone()] }, ..Reach::nowhere() }), force: true }),
    );
    let walled = w.refused(World::agent(&t), Command::AskRaise(raise(&t, vec![cua_part("cu", Some(&studio), &[])]))).to_string();
    assert_eq!(walled.replace(studio.as_str(), "?"), missing.replace(nowhere.as_str(), "?"), "the same words");

    // A sealed project's thread naming a machine outside it.
    let vault = w.project("Vault");
    let compartment = made::<CompartmentId>(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    w.hive(&vault);
    let sealed = w.thread(Some(&vault), "Keeps the books");
    let outside = w.refused(World::agent(&sealed), Command::AskRaise(raise(&sealed, vec![cua_part("cu", Some(&mac), &[])]))).to_string();
    let missing = w.refused(World::agent(&sealed), Command::AskRaise(raise(&sealed, vec![cua_part("cu", Some(&nowhere), &[])]))).to_string();
    assert_eq!(outside.replace(mac.as_str(), "?"), missing.replace(nowhere.as_str(), "?"), "the same words");
    assert!(outside.contains("no machine"), "{outside}");
}

/// A machine at no place is everyone's outside a sealed wall, as the hub
/// drives it (`targets::node_reach`): a thread names it, as the hub's
/// refusals tell it to; a sealed project's thread does not.
#[test]
fn a_machine_at_no_place_is_named_as_the_hub_reaches_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let supplies = w.project("Supplies");
    w.hive(&supplies);
    let t = thread_on(&mut w, &mac, Some(&supplies), "Orders the parts");
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("the studio's place").id;
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place }));
    assert!(!w.store.all::<Place>().unwrap().iter().any(|p| p.node.as_ref() == Some(&studio)), "the studio is at no place");
    let ask = raised(&mut w, &t, vec![cua_part("cu", Some(&studio), &[])]);
    assert!(matches!(the_spec(&w, &ask, "cu"), PartSpec::ComputerUse { node: Some(n), .. } if n == studio));

    let vault = w.project("Vault");
    let compartment = made::<CompartmentId>(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    w.hive(&vault);
    let sealed = w.thread(Some(&vault), "Keeps the books");
    let refused = w.refused(World::agent(&sealed), Command::AskRaise(raise(&sealed, vec![cua_part("cu", Some(&studio), &[])]))).to_string();
    assert!(refused.contains("no machine"), "{refused}");
}

/// An Agent-Managed server and a provider's sandbox are at no place too, and
/// the hub drives neither: a thread that names one, its own project's server
/// included, reads what one not there reads, so nothing tells it which
/// servers another project has, nor which sandboxes there are.
#[test]
fn a_server_at_no_place_is_no_machine_to_name() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let supplies = w.project("Supplies");
    w.hive(&supplies);
    let t = thread_on(&mut w, &mac, Some(&supplies), "Orders the parts");
    let shop = w.project("Shop");
    w.hive(&shop);
    let ops = w.thread(Some(&shop), "Ops");

    let cmd = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap() };
    let digest = |n: u8| format!("sha256:{}", format!("{n:02x}").repeat(32));
    w.ok(w.member(), cmd("integration.connect", serde_json::json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })));
    w.ok(w.member(), cmd("integration.profile_add", serde_json::json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })));
    let attach = serde_json::json!({
        "integration_id": "hetzner-cloud", "profile": "work", "label": "Staging web", "purpose": "Serve the staging site", "transport": "outbound_join",
        "thread": ops, "integration_name": "Hetzner Cloud", "digest": digest(9),
    });
    w.ok(w.member(), cmd("agent_node.attach", attach));
    let server: NodeId = made(&w.hub(Command::HubNodeJoined(NodeJoined { digest: digest(9), id: None, name: "ubuntu-1".into(), os: "Ubuntu 24.04".into(), public_key: digest(10) })).unwrap());
    assert!(node(&w, &server).agent_managed.is_some(), "the premise: the Shop's server");

    w.ok(w.member(), cmd("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })));
    let boat = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let boxed = pair(&mut w, "bt-9a9a", 3);
    w.hub(Command::HubNodeReported(NodeReported { node: boxed.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(boat.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    let row = node(&w, &boxed);
    assert!(row.sandbox == Some(boat) && row.agent_managed.is_none() && !row.revoked, "the premise: a provider's sandbox, and no server");
    for at_none in [&server, &boxed] {
        assert!(!w.store.all::<Place>().unwrap().iter().any(|p| p.node.as_ref() == Some(at_none)), "the premise: at no place");
    }

    let nowhere: NodeId = "nod_01JD00000000000000000000ZZ".parse().unwrap();
    for thread in [&t, &ops] {
        let missing = w.refused(World::agent(thread), Command::AskRaise(raise(thread, vec![cua_part("cu", Some(&nowhere), &[])]))).to_string();
        for (what, at_none) in [("a server", &server), ("a sandbox", &boxed)] {
            let named = w.refused(World::agent(thread), Command::AskRaise(raise(thread, vec![cua_part("cu", Some(at_none), &[])]))).to_string();
            assert_eq!(named.replace(at_none.as_str(), "?"), missing.replace(nowhere.as_str(), "?"), "{what}: the same words");
        }
    }
}

/// P2-5: the owner's assistant thread answers for him: a no or words, never
/// the yes only the machine or the member gives.
#[test]
fn the_owners_assistant_may_decline_it_never_say_yes() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    const OWNER_PHONE: &str = "+1 555 0100";
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");

    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let yes = w.refused(World::agent(&assistant), answer(&ask, "cu", AnswerValue::Yes));
    assert!(yes.to_string().contains("answered by itself once the machine says it is ready"), "{yes}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    w.ok(World::agent(&assistant), answer(&ask, "cu", AnswerValue::No));
    assert_eq!(w.ask(&ask).part("cu").unwrap().answer.as_ref().unwrap().value, AnswerValue::No);
    let words = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    w.ok(World::agent(&assistant), answer(&words, "cu", AnswerValue::Text { text: "He will set it up tonight.".into() }));
    assert_eq!(w.ask(&words).state, AskState::Answered);
}

/// P2-5: what a machine's system has is read from its `os` and its report:
/// on macOS a permission it has not reported yet is not known yet; on a
/// Linux (named by its distribution) without Wayland's grant, there is none
/// to wait for.
#[test]
fn a_permission_is_waited_for_only_where_the_system_has_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    node_os(&mut w, &mac, "macOS 26");
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let disk = raised(&mut w, &t, vec![cua_part("cu", None, &["full_disk_access"])]);
    said(&mut w, &mac, granted(Granted, 2));
    assert_eq!(w.ask(&disk).state, AskState::Open, "Full Disk Access is not known yet");
    said(&mut w, &mac, report(&[("accessibility", Granted, true), ("screen_recording", Granted, true), ("automation", Granted, false), ("full_disk_access", Granted, false)], 3));
    assert_eq!(w.ask(&disk).state, AskState::Answered);

    let linux = pair(&mut w, "Workstation", 2);
    node_os(&mut w, &linux, "Ubuntu 24.04");
    said(&mut w, &linux, report(&[("desktop_session", Denied, true)], 1));
    let lt = thread_on(&mut w, &linux, None, "On Linux");
    let x11 = raised(&mut w, &lt, vec![cua_part("cu", None, &["screen_and_input"])]);
    let session = raised(&mut w, &lt, vec![cua_part("cu", None, &["desktop_session"])]);
    said(&mut w, &linux, report(&[("desktop_session", Granted, true)], 2));
    assert_eq!(w.ask(&x11).state, AskState::Answered, "X11 has no screen-and-input grant to wait for");
    assert_eq!(w.ask(&session).state, AskState::Answered);
}

/// P2-5: an asker with no turn running is told in a queued message, and
/// takes a turn on it.
#[test]
fn an_idle_asker_is_told_in_a_queued_message() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = w.thread(None, "Orders the parts later");
    let ask = raised(&mut w, &t, vec![cua_part("cu", Some(&mac), &[])]);
    let applied = said(&mut w, &mac, granted(Denied, 2));
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1);
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty(), "no turn to steer");
    let row = w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    let queued = row.queued.iter().find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).expect("queued for its next turn");
    assert!(queued.text.contains("The machine answered your ask") && queued.text.contains("ready"), "{}", queued.text);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
}

// ------------------------------------------------- Extra round 1

/// B28: a machine yes that closes a branch holding a kept secret says so on
/// its `AskPartAnswered`, as a member's answer does, so the secrets
/// routines reach are read again.
#[test]
fn a_machine_yes_that_takes_back_a_kept_secret_says_so() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let token = part_of(serde_json::json!({
        "id": "token", "kind": "secret", "required": false,
        "name": "SUPPLIER_TOKEN", "what": "The supplier's API token, to order without the desktop",
        "when": { "not": { "answered": { "part": "cu" } } }
    }));
    let ask = raised(&mut w, &t, vec![cua_part("cu", None, &[]), token]);
    w.ok(w.member(), answer(&ask, "token", AnswerValue::kept_new("SUPPLIER_TOKEN")));
    assert!(w.ask(&ask).part("token").unwrap().answer.is_some());
    let applied = said(&mut w, &mac, granted(Denied, 2));
    let parts = events_of(&applied.events, EventKind::AskPartAnswered);
    assert_eq!(parts.len(), 1, "{parts:?}");
    assert_eq!(parts[0].detail["part"], "cu");
    assert_eq!(parts[0].detail["cleared"], serde_json::json!(["token"]));
    assert_eq!(parts[0].detail["secret"], serde_json::json!(true), "{}", parts[0].detail);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    assert!(row.part("token").unwrap().answer.is_none(), "the branch's secret answer is taken back");
    // A machine yes that takes back no secret says nothing of one.
    let plain = raised(&mut w, &t, vec![cua_part("cu", None, &[])]);
    let refreshed = w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    let parts = events_of(&refreshed.events, EventKind::AskPartAnswered);
    assert_eq!(parts.len(), 1);
    assert!(parts[0].detail.get("secret").is_none(), "{}", parts[0].detail);
    assert_eq!(w.ask(&plain).state, AskState::Answered);
}

/// #15970 Note 1: the system is pinned by `os` as well as by the report.
/// A Linux (by its distribution) that has not reported its desktop session
/// yet is still waited for; a machine that says no `os` but reports
/// macOS's own permissions is macOS, so Full Disk Access not reported yet
/// is waited for.
#[test]
fn the_system_is_read_from_its_os_and_its_report() {
    let mut w = World::new();
    let linux = pair(&mut w, "Workstation", 1);
    node_os(&mut w, &linux, "Ubuntu 24.04");
    // Nothing required is reported, so every required permission is usable.
    said(&mut w, &linux, report(&[], 1));
    let lt = thread_on(&mut w, &linux, None, "On Linux");
    let session = raised(&mut w, &lt, vec![cua_part("cu", None, &["desktop_session"])]);
    w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: linux.clone() }));
    assert_eq!(w.ask(&session).state, AskState::Open, "a Linux's desktop session is not known yet");
    said(&mut w, &linux, report(&[("desktop_session", Granted, true)], 2));
    assert_eq!(w.ask(&session).state, AskState::Answered);

    let mac = pair(&mut w, "MacBook Pro", 2);
    assert!(node(&w, &mac).os.is_empty(), "it says no os");
    said(&mut w, &mac, granted(Granted, 1));
    let t = thread_on(&mut w, &mac, None, "Orders the parts");
    let disk = raised(&mut w, &t, vec![cua_part("cu", None, &["full_disk_access"])]);
    w.ok(w.member(), Command::NodeCuaRefresh(OnNode { node: mac.clone() }));
    assert_eq!(w.ask(&disk).state, AskState::Open, "macOS by its report: Full Disk Access is not known yet");
}

/// A machine that says it lacks an OS permission is asked about by the
/// hub on no thread (`hub::os_permission_asks`): refused without the
/// machine named, kept with the one named, the member's alone, and
/// answered by that machine's own report once it is ready.
#[test]
fn the_hub_asks_about_a_named_machine_on_no_thread() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    said(&mut w, &mac, not_granted(1));
    let ask_of = |node: Option<&NodeId>| AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: "Pill Node on MacBook Pro needs Accessibility again".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![cua_part("cu", node, &["accessibility"])],
        together: false,
        brief: Brief { context: CONTEXT.into(), ..Brief::default() },
        blocks: Vec::new(),
    };
    let refused = w.hub(Command::AskRaise(ask_of(None))).unwrap_err();
    assert!(refused.to_string().contains("name the machine in `node`"), "{refused}");
    let ask: AskId = made(&w.hub(Command::AskRaise(ask_of(Some(&mac)))).unwrap());
    let row = w.ask(&ask);
    assert_eq!((row.state, row.thread.as_ref(), row.for_hive.as_ref()), (AskState::Open, None, None));
    assert!(matches!(the_spec(&w, &ask, "cu"), PartSpec::ComputerUse { node: Some(n), .. } if n == mac));
    said(&mut w, &mac, granted(Denied, 2));
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Answered);
    assert_eq!(row.part("cu").unwrap().answer.as_ref().map(|given| given.through.as_str()), Some(READY_THROUGH));
}
