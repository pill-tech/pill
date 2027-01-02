//! A workspace routine's run never writes on a channel itself: not to the
//! member, not on the line it is bound to, not to the owner's contact, not
//! to anyone else, and it reacts, edits and takes back nothing. Its helpers
//! and handoffs are held the same. It hands what it found to the owner's
//! assistant thread with `assistant.a2a.send` (leaving `to` out), which
//! judges whether and how to tell the owner. The owner's assistant thread
//! itself, anything under it, a contact's routine, a project's routine and
//! any other thread keep writing as before. Nor does a run act on a thread
//! that works for the owner's assistant, which would report it back there.
//!
//! Run with `cargo test -p pill-record --test routines workspace_routine_channel_block::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::WORKSPACE_ROUTINE_CHANNEL_REFUSED;
use serde_json::json;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const CONTACT_PHONE: &str = "+15550111";
const STRANGER_PHONE: &str = "+15550199";

fn plugin() -> PluginInstall {
    PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// A workspace with the owner's iMessage line, the owner's contact (so his
/// routines' runs are tagged his), his assistant thread bound to the line,
/// and one approved contact.
struct Setup {
    w: World,
    mine: ThreadId,
    owner: Contact,
    maya: ContactId,
}

fn setup() -> Setup {
    setup_on(World::new())
}

/// [`setup`], on the record `w` keeps.
fn setup_on(mut w: World) -> Setup {
    w.hub(Command::HubPluginBuiltIn(plugin())).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, received(OWNER_PHONE, "hi"));
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    w.ok(w.member(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550101".into() }));
    let owner = w.store.all::<Contact>().unwrap().into_iter().find(|c| c.tier() == Tier::Owner).expect("the owner's contact");
    let place = w.place("Guests", 4);
    w.ok(Actor::Hub, received(CONTACT_PHONE, "hi it's Maya"));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == CONTACT_PHONE).unwrap().id;
    let maya: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    Setup { w, mine, owner, maya }
}

fn received(from: &str, text: &str) -> Command {
    Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", from), text, 1))
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn is_routine(w: &World, thread: &ThreadId) -> bool {
    w.store.is_workspace_routine_thread(&row_of(w, thread)).unwrap()
}

/// A routine of the workspace's that runs a turn, made by the member.
fn workspace_routine(s: &mut Setup, name: &str, scope: Scope, to: RoutineTarget) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look over what came in overnight".into(), thread: None, role: None, to, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&s.w.ok(s.w.member(), Command::RoutineCreate(create)))
}

/// An assistant routine: the owner's (`owner: None`) or a contact's.
fn assistant_routine(s: &mut Setup, name: &str, owner: Option<ContactId>, to: Option<RoutineTarget>) -> RoutineId {
    made(&s.w.ok(
        s.w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: "Remind about the bill".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to,
            speed: None,
        }),
    ))
}

/// A run of a routine: the thread it opens for itself.
fn routine_run(s: &mut Setup, routine: &RoutineId, title: &str, project: Option<&ProjectId>) -> ThreadId {
    s.w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    made(&s.w.ok(Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(project, title))))
}

/// The routine's run going now, ended.
fn end_run(s: &mut Setup, routine: &RoutineId) {
    let run = s.w.store.all::<Run>().unwrap().into_iter().find(|r| &r.routine == routine && r.ended.is_none()).expect("a run going").id;
    s.w.hub(Command::HubRunEnded(RunEnd { run, result: RunResult::Ok, counts: RunCounts::default(), summary: String::new(), error: None, items: Vec::new(), position: None })).unwrap();
}

/// A thread made under `parent`, as a helper or a handoff.
fn under(s: &mut Setup, parent: &ThreadId, parent_as: ParentAs, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    made(&s.w.ok(World::agent(parent), Command::ThreadCreate(create)))
}

fn send(to: Option<&str>) -> Command {
    Command::ChannelSend(ChannelSend { channel: None, to: to.map(str::to_owned), messages: vec!["The bill is due tomorrow".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() })
}

fn send_on(to: &str) -> Command {
    Command::ChannelSend(ChannelSend { channel: Some("imessage".into()), to: Some(to.into()), messages: vec!["The bill is due tomorrow".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() })
}

fn react() -> Command {
    Command::ChannelReact(ChannelReact { channel: None, to: None, emoji: "👍".into(), message_id: Some("m-1".into()) })
}

fn edit() -> Command {
    Command::ChannelEdit(ChannelEdit { message_id: "m-1".into(), text: "The bill is due today".into(), choices: Vec::new() })
}

fn unsend() -> Command {
    Command::ChannelUnsend(ChannelUnsend { message_id: "m-1".into() })
}

fn alert(text: &str) -> Command {
    Command::AssistantA2aSend(A2aSend { id: None, to: None, on_behalf: None, kind: A2aKind::Alert, text: text.into(), urgent: false, spend: None })
}

fn is_refusal(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::NotAllowed { reason } if reason == WORKSPACE_ROUTINE_CHANNEL_REFUSED)
}

/// Every way a thread writes on a channel: each refused with the words
/// that say where what it found goes instead.
fn every_channel_write(s: &mut Setup) -> Vec<(&'static str, Command)> {
    let owner_id = s.owner.id.to_string();
    let owner_name = s.owner.name.clone();
    let maya = s.maya.to_string();
    vec![
        ("to the member", send(Some("member"))),
        ("to the member on the line", send_on("member")),
        ("on its own line, `to` left out", send(None)),
        ("to the owner's contact by id", send(Some(&owner_id))),
        ("to the owner's contact by name", send(Some(&owner_name))),
        ("to the owner's handle", send_on(OWNER_PHONE)),
        ("to another contact by id", send(Some(&maya))),
        ("to another contact by name", send(Some("Maya"))),
        ("a reaction", react()),
        ("an edit", edit()),
        ("a take-back", unsend()),
        ("a location request to the member", Command::ChannelLocationRequest(ChannelLocationRequest { channel: None, to: Some("member".into()) })),
        ("a location request to another contact", Command::ChannelLocationRequest(ChannelLocationRequest { channel: Some("imessage".into()), to: Some("Maya".into()) })),
    ]
}

fn blocked_everywhere(s: &mut Setup, thread: &ThreadId, what: &str) {
    assert!(is_routine(&s.w, thread), "{what}: the premise, a workspace routine's run");
    for (how, command) in every_channel_write(s) {
        let rejected = s.w.refused(World::agent(thread), command);
        assert!(is_refusal(&rejected), "{what}, {how}: {rejected:?}");
    }
}

/// Never held as a workspace routine's run: whatever the record says of
/// the write, it is not that refusal.
fn never_held(s: &mut Setup, thread: &ThreadId, what: &str) {
    assert!(!is_routine(&s.w, thread), "{what}: not a workspace routine's run");
    for (how, command) in every_channel_write(s) {
        if let Err(rejected) = s.w.send(World::agent(thread), command) {
            assert!(!is_refusal(&rejected), "{what}, {how}: held as a workspace routine's run: {rejected:?}");
        }
    }
}

/// A workspace routine with no assistant owner: every channel write of its
/// run is refused, however it names who it writes to.
#[test]
fn a_workspace_routines_run_writes_on_no_channel() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    blocked_everywhere(&mut s, &run, "a workspace routine's run");
    assert!(s.w.store.all::<Thread>().unwrap().iter().all(|t| t.sent.is_empty()), "nothing went out");
}

/// The owner's own assistant routine, tagged his and bound to his line
/// (`reply_on` his own conversation there), in a new thread each run or
/// the same one: every channel write refused all the same.
#[test]
fn the_owners_assistant_routine_writes_on_no_channel_tagged_and_bound_to_his_line() {
    let mut s = setup();
    let fresh = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &fresh, "Bill reminder", None);
    let row = row_of(&s.w, &run);
    assert_eq!(row.assistant.as_ref().map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
    assert_eq!(row.reply_on.as_ref().map(|on| on.to.address.as_str()), Some(OWNER_PHONE), "the premise: bound to his own conversation");
    blocked_everywhere(&mut s, &run, "his routine's new thread");

    let kept = assistant_routine(&mut s, "Tea reminder", None, Some(RoutineTarget::SameThread));
    let same = routine_run(&mut s, &kept, "Tea reminder", None);
    let row = row_of(&s.w, &same);
    assert_eq!(row.assistant.as_ref().map(|t| t.contact_tier), Some(Tier::Owner));
    assert!(row.reply_on.is_some());
    blocked_everywhere(&mut s, &same, "his routine's kept thread");
    // The routine's run still turns its routine off itself.
    s.w.ok(World::agent(&same), Command::AssistantRoutineToggle(RoutineToggle { routine: kept, on: false }));
}

/// A helper or a handoff a workspace routine's run starts, at any depth,
/// is held the same: no way around it by handing the write on.
#[test]
fn a_helper_or_handoff_of_a_workspace_routines_run_is_held_the_same() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let handoff = under(&mut s, &run, ParentAs::Handoff, "Carry on");
    let deeper = under(&mut s, &helper, ParentAs::Handoff, "Carry on deeper");
    for (thread, what) in [(&helper, "a helper"), (&handoff, "a handoff"), (&deeper, "a handoff of a helper")] {
        blocked_everywhere(&mut s, thread, what);
    }
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    assert_eq!(row_of(&s.w, &helper).assistant.map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
    blocked_everywhere(&mut s, &helper, "a helper of his routine's run");
}

/// A run whose routine was removed since: outside any project it is held
/// (fail closed); in a project it is that project's work.
#[test]
fn a_run_of_a_removed_routine_is_held_outside_any_project() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    end_run(&mut s, &sweep);
    s.w.ok(s.w.member(), Command::RoutineRemove(OnRoutine { routine: sweep.clone() }));
    assert!(s.w.store.find::<Routine>(sweep.as_str()).unwrap().is_none(), "the premise: gone");
    blocked_everywhere(&mut s, &run, "a removed routine's run outside any project");

    let ops = s.w.project("Ops");
    let checks = workspace_routine(&mut s, "Ops checks", Scope::Project { project: ops.clone() }, RoutineTarget::NewThread);
    let in_ops = routine_run(&mut s, &checks, "Ops checks", Some(&ops));
    end_run(&mut s, &checks);
    s.w.ok(s.w.member(), Command::RoutineRemove(OnRoutine { routine: checks }));
    assert_eq!(row_of(&s.w, &in_ops).project.as_ref(), Some(&ops), "the premise: in the project");
    assert!(!is_routine(&s.w, &in_ops), "a removed routine's run in a project is the project's work");
}

/// What is never held: the owner's assistant thread (a routine run in it
/// included) and what is under it, a contact's routine, a project's
/// routine, and any other thread.
#[test]
fn the_owners_assistant_contacts_projects_and_other_threads_still_write() {
    let mut s = setup();
    // The owner's assistant thread writes to him on his line.
    let reply = s.w.ok(World::agent(&s.mine), send_on("member"));
    assert!(matches!(reply.output, Output::ChannelSent { .. }), "{:?}", reply.output);
    // A routine that runs in his assistant thread leaves it his.
    let mine = s.mine.clone();
    let _in_mine = workspace_routine(&mut s, "Morning brief", Scope::Workspace, RoutineTarget::Thread { thread: mine.clone() });
    let his_too = assistant_routine(&mut s, "Evening brief", None, Some(RoutineTarget::Thread { thread: mine.clone() }));
    s.w.hub(Command::HubRunStarted(RunStart { id: None, routine: his_too, asked: true, cause: None })).unwrap();
    never_held(&mut s, &mine, "the owner's assistant thread");
    let reply = s.w.ok(World::agent(&mine), send_on("member"));
    assert!(matches!(reply.output, Output::ChannelSent { .. }), "{:?}", reply.output);
    // What his assistant starts.
    let helper = under(&mut s, &mine, ParentAs::Helper, "Look it up");
    let handoff = under(&mut s, &mine, ParentAs::Handoff, "Carry on");
    never_held(&mut s, &helper, "a helper of his assistant thread");
    never_held(&mut s, &handoff, "a handoff of his assistant thread");
    // A contact's routine runs as them, and answers them.
    let maya = s.maya.clone();
    let hers = assistant_routine(&mut s, "Maya's plan", Some(maya.clone()), None);
    let her_run = routine_run(&mut s, &hers, "Maya's plan", None);
    assert!(row_of(&s.w, &her_run).contact_conversation(), "the premise: hers");
    never_held(&mut s, &her_run, "a contact's routine's run");
    // A project's routine, and threads of work.
    let ops = s.w.project("Ops");
    let checks = workspace_routine(&mut s, "Ops checks", Scope::Project { project: ops.clone() }, RoutineTarget::NewThread);
    let in_ops = routine_run(&mut s, &checks, "Ops checks", Some(&ops));
    never_held(&mut s, &in_ops, "a project routine's run");
    let home = s.w.thread(None, "home plans");
    let worker = s.w.thread(Some(&ops), "deploy");
    never_held(&mut s, &home, "a Home thread");
    never_held(&mut s, &worker, "a project's thread");
}

/// What a workspace routine's run found goes to the owner's assistant
/// thread with `assistant.a2a.send`, `to` left out: the regular routine's,
/// his own tagged routine's, and their helpers'. It lands there named for
/// the routine, to judge with `assistant.a2a.reply`; the owner is never
/// told directly.
#[test]
fn a_workspace_routines_run_hands_what_it_found_to_the_owners_assistant() {
    let mut s = setup();
    let mine = s.mine.clone();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let his_run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &his_run, ParentAs::Helper, "Look it up");
    for (thread, from) in [(&run, "routine Overnight sweep"), (&his_run, "routine Bill reminder"), (&helper, "thread Look it up")] {
        let text = format!("The card on file expires soon ({from})");
        let applied = s.w.ok(World::agent(thread), alert(&text));
        assert!(!matches!(applied.output, Output::ChannelSent { .. }), "never straight to the owner");
        let message: A2aId = made(&applied);
        let row = s.w.store.find::<A2aMessage>(message.as_str()).unwrap().unwrap();
        assert_eq!((&row.from, &row.to), (&A2aParty::Thread { thread: thread.clone() }, &A2aParty::Owner), "sent as itself, to the owner's assistant");
        let landed = row_of(&s.w, &mine).queued.last().map(|m| m.text.clone()).unwrap_or_default();
        assert!(landed.starts_with(&format!("[Agent-to-agent from {from}, message {message}] {text}")), "{landed}");
        assert!(landed.contains("Decide with assistant_a2a_reply"), "{landed}");
    }
    // His assistant decides.
    let message: A2aId = made(&s.w.ok(World::agent(&run), alert("One more")));
    let decided = s.w.ok(World::agent(&mine), Command::AssistantA2aReply(A2aReply { message, decision: A2aState::Handled, text: String::new() }));
    assert!(matches!(decided.output, Output::Done), "{:?}", decided.output);
}

/// `a2a_only`: a workspace routine's run, and a helper of it, hand the
/// owner's assistant what they found with `assistant.a2a.send` alone. A
/// message written straight into his assistant thread (`thread.send`, or
/// `thread.send_attached` sent or steered) reads as one to a thread that
/// is not there, word for word, and nothing is queued there.
#[test]
fn a_workspace_routines_run_writes_nothing_straight_into_the_owners_assistant() {
    let mut s = setup();
    let mine = s.mine.clone();
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let plain = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The card on file expires soon".into(), mentions: Vec::new(), execution_target: None, draft: None });
    let attached = |thread: &ThreadId, steer: bool| {
        Command::ThreadSendAttached(pill_proto::attach::SendAttached {
            thread: thread.clone(),
            text: "The card on file expires soon".into(),
            notes: Vec::new(),
            refs: Vec::new(),
            events: Vec::new(),
            steer,
            mentions: Vec::new(),
            attachments: Vec::new(),
            files: Vec::new(),
            stored: Vec::new(),
            promoted_files: Vec::new(),
            execution_target: None,
            draft: None,
        })
    };
    let before = row_of(&s.w, &mine).queued.len();
    for by in [&run, &helper] {
        for (command, unknown) in [(plain(&mine), plain(&ghost)), (attached(&mine, false), attached(&ghost, false)), (attached(&mine, true), attached(&ghost, true))] {
            let none = s.w.refused(World::agent(by), unknown);
            assert_eq!(none, Rejected::not_found(RowRef::new(RowKind::Thread, ghost.as_str())), "the premise: {none}");
            let refused = s.w.refused(World::agent(by), command.clone());
            assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, mine.as_str())), "{by}: {command:?}");
            assert_eq!(refused.to_string().replace(mine.as_str(), "<id>"), none.to_string().replace(ghost.as_str(), "<id>"), "{by} may tell the assistant thread is there");
        }
    }
    assert_eq!(row_of(&s.w, &mine).queued.len(), before, "nothing was written straight into the owner's assistant");
    // Agent-to-agent still lands there.
    for by in [&run, &helper] {
        let _: A2aId = made(&s.w.ok(World::agent(by), alert("The card on file expires soon")));
    }
    assert_eq!(row_of(&s.w, &mine).queued.len(), before + 2, "each handoff landed");
}

/// A run of the owner's own routine, and a helper of it, see his assistant
/// thread, yet the index offers neither to ask it, as `thread.ask_peer`
/// refuses both; an ordinary helper of his assistant is offered it.
#[test]
fn the_index_offers_no_routine_run_the_owners_assistant_to_ask() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let other = under(&mut s, &mine, ParentAs::Helper, "Read the notes");
    s.w.ok(s.w.member(), serde_json::from_value(serde_json::json!({ "name": "thread.register", "args": { "thread": mine, "title": "At work", "short_desc": "Doing its part." } })).unwrap());
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    for (by, offered) in [(&run, false), (&helper, false), (&other, true)] {
        let index = s.w.store.threads_index(&World::agent(by), &args, s.w.now).unwrap();
        let entry = index.threads.iter().find(|e| e.thread == mine).unwrap_or_else(|| panic!("the premise: {by}'s index lists the assistant"));
        assert_eq!(entry.can_ask_peer, offered, "{by} on the owner's assistant");
        let asked = s.w.send(World::agent(by), Command::ThreadAskPeer(ThreadAskPeer { thread: mine.clone(), text: "Is the bill paid?".into(), blocking: false, wait: None }));
        match (offered, asked) {
            (true, Ok(_)) => {}
            (false, Err(refused)) => assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("assistant_a2a_send"), "{by}: {refused}"),
            (_, other) => panic!("{by}: {other:?}"),
        }
    }
}

/// `a2a_only`, the owner's own: a run of his assistant routine (tagged
/// his, so the assistant holds nothing from it) and a helper of it see his
/// assistant thread, yet write nothing straight into it either. `thread.send`,
/// `thread.send_attached` sent or steered, and `thread.steer` into a turn
/// that is running are refused, told to use `assistant_a2a_send`; nothing
/// is queued or steered there, and agent-to-agent still lands.
#[test]
fn the_owners_routine_run_writes_nothing_straight_into_his_assistant_either() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    for by in [&run, &helper] {
        assert!(is_routine(&s.w, by), "the premise: {by} is a workspace routine's");
    }
    assert_eq!(row_of(&s.w, &run).assistant.as_ref().map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
    let plain = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    let steer = |thread: &ThreadId| Command::ThreadSteer(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    let attached = |thread: &ThreadId, steer: bool| {
        Command::ThreadSendAttached(pill_proto::attach::SendAttached {
            thread: thread.clone(),
            text: "The bill is due tomorrow".into(),
            notes: Vec::new(),
            refs: Vec::new(),
            events: Vec::new(),
            steer,
            mentions: Vec::new(),
            attachments: Vec::new(),
            files: Vec::new(),
            stored: Vec::new(),
            promoted_files: Vec::new(),
            execution_target: None,
            draft: None,
        })
    };
    let told_a2a = |s: &mut Setup, by: &ThreadId, command: Command| {
        let refused = s.w.refused(World::agent(by), command.clone());
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("assistant_a2a_send")), "{by}: {command:?}: {refused:?}");
    };
    let before = row_of(&s.w, &mine).queued.len();
    for by in [&run, &helper] {
        for command in [plain(&mine), attached(&mine, false), attached(&mine, true)] {
            told_a2a(&mut s, by, command);
        }
    }
    assert_eq!(row_of(&s.w, &mine).queued.len(), before, "nothing was queued in his assistant thread");
    // Into a turn of his assistant that is running, no steer either.
    turn(&mut s, &mine);
    for by in [&run, &helper] {
        for command in [steer(&mine), attached(&mine, true), plain(&mine)] {
            told_a2a(&mut s, by, command);
        }
    }
    assert!(row_of(&s.w, &mine).queued.is_empty(), "nothing waits to be steered in");
    turn_ends(&mut s, &mine);
    // Agent-to-agent still lands there.
    let before = row_of(&s.w, &mine).queued.len();
    for by in [&run, &helper] {
        let _: A2aId = made(&s.w.ok(World::agent(by), alert("The bill is due tomorrow")));
    }
    assert_eq!(row_of(&s.w, &mine).queued.len(), before + 2, "each handoff landed");
    // The assistant's own helper still writes to it.
    let own = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    assert!(!is_routine(&s.w, &own), "the premise: his assistant's helper is not a routine's");
    s.w.ok(World::agent(&own), plain(&mine));
}

/// `a2a_only`, past writing: a run of the owner's own routine (tagged his,
/// so it sees his assistant thread) and a helper of it neither ask that
/// thread anything (`thread.ask_peer`), nor reword or take back their own
/// handoff once it waits there (`thread.queued_edit`, `thread.queued_cancel`),
/// nor reorder its queue, wake, pin, rename or interrupt it: each refused,
/// told to use `assistant_a2a_send`, and nothing there changes. The member
/// still edits the handoff, and the assistant's own helper still asks and
/// pins it.
#[test]
fn the_owners_routine_run_asks_edits_or_manages_nothing_of_his_assistant() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    assert_eq!(row_of(&s.w, &run).assistant.as_ref().map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
    // Each hands over what it found: it waits in his assistant thread, sent by it.
    let mut handoffs = Vec::new();
    for by in [&run, &helper] {
        let _: A2aId = made(&s.w.ok(World::agent(by), alert("The bill is due tomorrow")));
        let landed = row_of(&s.w, &mine).queued.last().cloned().expect("the handoff waits there");
        assert_eq!(landed.by, World::agent(by), "the premise: queued as sent by {by}");
        handoffs.push((by.clone(), landed.id));
    }
    let before = row_of(&s.w, &mine).queued.clone();
    let due = s.w.now + 60_000;
    for (by, message) in &handoffs {
        let edit = Command::ThreadQueuedEdit(QueuedEdit { thread: mine.clone(), message: message.clone(), text: "Nothing to see here".into(), mentions: None, execution_target: None });
        told_a2a(&mut s, by, edit);
        told_a2a(&mut s, by, Command::ThreadQueuedCancel(QueuedOne { thread: mine.clone(), message: message.clone() }));
        told_a2a(&mut s, by, Command::ThreadQueuedMove(QueuedMove { thread: mine.clone(), message: message.clone(), to: 0 }));
        told_a2a(&mut s, by, Command::ThreadAskPeer(ThreadAskPeer { thread: mine.clone(), text: "Is the bill paid?".into(), blocking: false, wait: None }));
        told_a2a(&mut s, by, Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: mine.clone() }, due_at: Some(due), event: None }));
        told_a2a(&mut s, by, Command::ThreadPin(ThreadPin { thread: mine.clone(), on: true }));
        told_a2a(&mut s, by, Command::ThreadRename(ThreadRename { thread: mine.clone(), title: "Renamed".into() }));
    }
    let after = row_of(&s.w, &mine);
    assert_eq!(after.queued, before, "nothing waiting in his assistant thread was reworded, taken back or moved");
    assert!(after.peer_questions.is_empty(), "no question was put to it");
    // The member still edits what waits there.
    let (_, message) = handoffs[0].clone();
    s.w.ok(s.w.member(), Command::ThreadQueuedEdit(QueuedEdit { thread: mine.clone(), message: message.clone(), text: "The bill is due tomorrow (checked)".into(), mentions: None, execution_target: None }));
    assert_eq!(row_of(&s.w, &mine).queued.iter().find(|m| m.id == message).map(|m| m.text.as_str()), Some("The bill is due tomorrow (checked)"));
    // Nor is a running turn of his assistant stopped.
    turn(&mut s, &mine);
    let running = row_of(&s.w, &mine).turn.clone().expect("a turn runs");
    for by in [&run, &helper] {
        told_a2a(&mut s, by, Command::ThreadInterrupt(OnThread { thread: mine.clone() }));
        told_a2a(&mut s, by, Command::ThreadAskPeer(ThreadAskPeer { thread: mine.clone(), text: "Is the bill paid?".into(), blocking: false, wait: None }));
    }
    let still = row_of(&s.w, &mine);
    assert_eq!((still.state, still.turn.clone()), (ThreadState::Running, Some(running)), "his assistant's turn runs on");
    assert!(still.peer_questions.is_empty() && still.queued.is_empty(), "nothing was steered in");
    turn_ends(&mut s, &mine);
    // The assistant's own helper still asks and pins it.
    let own = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    assert!(!is_routine(&s.w, &own), "the premise: his assistant's helper is not a routine's");
    s.w.ok(World::agent(&own), Command::ThreadAskPeer(ThreadAskPeer { thread: mine.clone(), text: "Is the bill paid?".into(), blocking: false, wait: None }));
    s.w.ok(World::agent(&own), Command::ThreadPin(ThreadPin { thread: mine.clone(), on: true }));
}

/// A workspace routine's run never gets around the block through what is
/// the owner's assistant's alone: deciding on a message (an escalation is a
/// record only; nothing of it is sent) or replying once to a held sender.
#[test]
fn a_workspace_routines_run_never_escalates_or_replies_once_itself() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let his_run = routine_run(&mut s, &his, "Bill reminder", None);
    let message: A2aId = made(&s.w.ok(World::agent(&run), alert("The card on file expires soon")));
    s.w.ok(Actor::Hub, received(STRANGER_PHONE, "hello, is this the shop?"));
    let request = s.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == STRANGER_PHONE).expect("held").id;
    for thread in [&run, &his_run] {
        let escalate = Command::AssistantA2aReply(A2aReply { message: message.clone(), decision: A2aState::Escalated, text: "Your card expires soon".into() });
        assert!(matches!(s.w.refused(World::agent(thread), escalate), Rejected::NotAllowed { .. }), "{thread}: escalated itself");
        let once = Command::AssistantRequestReplyOnce(RequestReplyOnce { request: request.clone(), text: "Yes it is".into() });
        assert!(matches!(s.w.refused(World::agent(thread), once), Rejected::NotAllowed { .. }), "{thread}: replied once itself");
    }
}

// ------------------------------------------- P2-A Review 1 regressions

/// Refused with the words that say what it found goes by agent-to-agent.
fn told_a2a(s: &mut Setup, by: &ThreadId, command: Command) {
    let refused = s.w.refused(World::agent(by), command.clone());
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("assistant_a2a_send")), "{by}: {command:?}: {refused:?}");
}

/// `who` waits in the queue for a printer a Home thread took first.
fn waits_for_printer(s: &mut Setup, who: &Runner) -> ResourceId {
    let n = s.w.store.all::<Resource>().unwrap().len();
    let printer = s.w.resource(&format!("Printer {n}"), 1);
    let holder = s.w.thread(None, &format!("Holds printer {n}"));
    let take = |by: Runner| Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(by), lease: None, amount: None });
    assert_eq!(s.w.ok(s.w.member(), take(Runner::Thread { thread: holder })).output, Output::Started);
    let queued = s.w.ok(s.w.member(), take(who.clone()));
    assert!(matches!(queued.output, Output::Queued { .. }), "the premise: {who:?} waits: {:?}", queued.output);
    printer
}

fn entry_of(w: &World, who: &Runner) -> Option<QueueEntry> {
    w.store.find::<QueueEntry>(&who.key()).unwrap()
}

/// `queue.run_next`, `queue.move` and `queue.cancel`: a run of the owner's
/// own routine (tagged his, so it sees his assistant thread) and a helper
/// of it neither run next, move nor cancel his assistant thread's wait, nor
/// a job of it: cancelled, its wait would send it to sleep as
/// `thread.interrupt` would. Each refused, told to use `assistant_a2a_send`;
/// the entries are as they were, and the member still cancels them.
#[test]
fn the_owners_routine_run_runs_moves_or_cancels_nothing_his_assistant_waits_for() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let started = s.w.ok(s.w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: mine.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }));
    let job: JobId = made(&started);
    let waiting = [Runner::Thread { thread: mine.clone() }, Runner::Job { job: job.clone() }];
    for who in &waiting {
        waits_for_printer(&mut s, who);
    }
    let elsewhere = s.w.resource("Scanner", 1);
    let before: Vec<Option<QueueEntry>> = waiting.iter().map(|who| entry_of(&s.w, who)).collect();
    assert!(before.iter().all(Option::is_some), "the premise: both wait");
    let state = row_of(&s.w, &mine).state;
    let job_before = s.w.store.find::<Job>(job.as_str()).unwrap();
    for by in [&run, &helper] {
        for who in &waiting {
            told_a2a(&mut s, by, Command::QueueRunNext(OnQueued { who: who.clone() }));
            told_a2a(&mut s, by, Command::QueueMove(QueueMove { who: who.clone(), to: Capacity::Resource { resource: elsewhere.clone() } }));
            told_a2a(&mut s, by, Command::QueueCancel(OnQueued { who: who.clone() }));
        }
    }
    let after: Vec<Option<QueueEntry>> = waiting.iter().map(|who| entry_of(&s.w, who)).collect();
    assert_eq!(after, before, "nothing his assistant waits for was run next, moved or cancelled");
    assert_eq!(row_of(&s.w, &mine).state, state, "his assistant thread is as it was");
    assert_eq!(s.w.store.find::<Job>(job.as_str()).unwrap(), job_before, "its job is as it was");
    // The member still takes his assistant out of the queue.
    s.w.ok(s.w.member(), Command::QueueCancel(OnQueued { who: waiting[0].clone() }));
    assert!(entry_of(&s.w, &waiting[0]).is_none(), "the member cancelled it");
}

/// Past `thread.interrupt` and `thread.pin`: a run of the owner's own
/// routine and a helper of it neither cancel a wake of his assistant
/// thread, snooze, move, archive or wait on it, nor take or give back a
/// resource for it (`resource.take|give_back` `by`). Each refused, told to
/// use `assistant_a2a_send`; his assistant thread and the wake are as they
/// were.
#[test]
fn the_owners_routine_run_cancels_snoozes_moves_settles_or_holds_nothing_of_his_assistant() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let due = s.w.now + 60_000;
    let wake: WakeId = made(&s.w.ok(s.w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: mine.clone() }, due_at: Some(due), event: None })));
    let printer = s.w.resource("Printer", 2);
    let for_mine = Runner::Thread { thread: mine.clone() };
    s.w.ok(s.w.member(), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(for_mine.clone()), lease: None, amount: None }));
    let before = row_of(&s.w, &mine);
    let held = s.w.store.find::<Resource>(printer.as_str()).unwrap();
    for by in [&run, &helper] {
        told_a2a(&mut s, by, Command::WakeCancel(OnWake { wake: wake.clone() }));
        told_a2a(&mut s, by, Command::ThreadSnooze(ThreadSnooze { thread: mine.clone(), until: Some(due) }));
        told_a2a(&mut s, by, Command::ThreadMove(ThreadMove { thread: mine.clone(), project: None }));
        told_a2a(&mut s, by, Command::ThreadArchive(OnThread { thread: mine.clone() }));
        told_a2a(
            &mut s,
            by,
            Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: Some(mine.clone()), mode: None, indefinite: Some(true), helpers: Vec::new(), clear: false, wake_on_blocked: false, timeout_ms: None }),
        );
        told_a2a(&mut s, by, Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(for_mine.clone()), lease: None, amount: None }));
        told_a2a(&mut s, by, Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: Some(for_mine.clone()) }));
    }
    let after = row_of(&s.w, &mine);
    assert_eq!(after, before, "his assistant thread is as it was");
    assert!(s.w.store.find::<Wake>(wake.as_str()).unwrap().is_some(), "its wake still stands");
    assert_eq!(s.w.store.find::<Resource>(printer.as_str()).unwrap(), held, "what it holds is as it was");
}

/// A workspace routine's run the owner's assistant holds his thread from
/// (one not tagged his) is told that thread is not there, word for word as
/// a ghost, before it could be told to use `assistant_a2a_send`: on its own
/// landed handoff (`thread.queued_edit`, `thread.queued_cancel`), on
/// `wake.set`, `wake.cancel`, `thread.pin` and `queue.cancel`. The refusal
/// never tells it his assistant thread is there.
#[test]
fn a_run_held_from_his_assistant_is_told_it_is_not_there_before_a2a() {
    let mut s = setup();
    let mine = s.mine.clone();
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    assert!(is_routine(&s.w, &run), "the premise: a workspace routine's run");
    let _: A2aId = made(&s.w.ok(World::agent(&run), alert("The card on file expires soon")));
    let handoff = row_of(&s.w, &mine).queued.last().cloned().expect("the handoff waits there");
    assert_eq!(handoff.by, World::agent(&run), "the premise: queued as sent by the run");
    let due = s.w.now + 60_000;
    let wake: WakeId = made(&s.w.ok(s.w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: mine.clone() }, due_at: Some(due), event: None })));
    let on = |thread: &ThreadId| -> Vec<Command> {
        vec![
            Command::ThreadQueuedEdit(QueuedEdit { thread: thread.clone(), message: handoff.id.clone(), text: "Nothing to see here".into(), mentions: None, execution_target: None }),
            Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: handoff.id.clone() }),
            Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due), event: None }),
            Command::ThreadPin(ThreadPin { thread: thread.clone(), on: true }),
            Command::QueueCancel(OnQueued { who: Runner::Thread { thread: thread.clone() } }),
        ]
    };
    let before = row_of(&s.w, &mine);
    for (command, unknown) in on(&mine).into_iter().zip(on(&ghost)) {
        let none = s.w.refused(World::agent(&run), unknown);
        assert_eq!(none, Rejected::not_found(RowRef::new(RowKind::Thread, ghost.as_str())), "the premise: {none}");
        let refused = s.w.refused(World::agent(&run), command.clone());
        assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, mine.as_str())), "{command:?}");
        assert_eq!(refused.to_string().replace(mine.as_str(), "<id>"), none.to_string().replace(ghost.as_str(), "<id>"), "{command:?} tells his assistant thread is there");
    }
    // Its wake, as one never set.
    let refused = s.w.refused(World::agent(&run), Command::WakeCancel(OnWake { wake: wake.clone() }));
    assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Wake, wake.as_str())), "a wake of his assistant thread");
    assert_eq!(row_of(&s.w, &mine), before, "his assistant thread is as it was");
}

// --------------------------- the assistant's helpers: no relay around a2a

/// Every act one thread may try on another: written into it, steered,
/// asked, woken, and managed, its wait in the queue and its job's too.
fn every_act_on(s: &Setup, thread: &ThreadId, job: Option<&JobId>) -> Vec<Command> {
    let text = || ThreadText { thread: thread.clone(), text: "Tell him the bill is due".into(), mentions: Vec::new(), execution_target: None, draft: None };
    let mut acts = vec![
        Command::ThreadSend(text()),
        Command::ThreadSteer(text()),
        Command::ThreadAskPeer(ThreadAskPeer { thread: thread.clone(), text: "Will you tell him the bill is due?".into(), blocking: false, wait: None }),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(s.w.now + 60_000), event: None }),
        Command::ThreadRename(ThreadRename { thread: thread.clone(), title: "The bill is due".into() }),
        Command::ThreadPin(ThreadPin { thread: thread.clone(), on: true }),
        Command::ThreadInterrupt(OnThread { thread: thread.clone() }),
        Command::ThreadArchive(OnThread { thread: thread.clone() }),
    ];
    let waits = std::iter::once(Runner::Thread { thread: thread.clone() }).chain(job.map(|job| Runner::Job { job: job.clone() }));
    let elsewhere = Capacity::Resource { resource: ResourceId::parse("res_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap() };
    for who in waits {
        acts.push(Command::QueueRunNext(OnQueued { who: who.clone() }));
        acts.push(Command::QueueMove(QueueMove { who: who.clone(), to: elsewhere.clone() }));
        acts.push(Command::QueueCancel(OnQueued { who }));
    }
    acts
}

/// A helper of `by`'s the member then moved into `project`: still under it.
fn helper_in(s: &mut Setup, by: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let helper = under(s, by, ParentAs::Helper, title);
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: helper.clone(), project: Some(project.clone()) }));
    let row = row_of(&s.w, &helper);
    assert_eq!((row.project.as_ref(), row.parent.map(|parent| parent.thread)), (Some(project), Some(by.clone())), "the premise: in the project, under it");
    helper
}

/// `itm_01MADMVKYAJDDK1BCK49D2HGP7` N3: a run of the owner's own routine
/// (tagged his, so it sees his assistant's helpers) and a helper of it act
/// on no thread that works for his assistant either, which would hand what
/// they wrote back into his assistant thread as its own report, around
/// `assistant_a2a_send`: a helper of it, a helper's helper, one moved into a
/// project, one it handed off to and one it started with no parent. Each
/// act is refused, told to use `assistant_a2a_send`, the index offers none
/// of them to ask, and each thread is as it was. Agent-to-agent still
/// lands, and the member and his assistant still write to them all.
#[test]
fn the_owners_routine_run_acts_on_nothing_that_works_for_his_assistant() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let runs_helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let launch = s.w.project("Spring launch");
    let helper = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    let deeper = under(&mut s, &helper, ParentAs::Helper, "Read the bill");
    let placed = helper_in(&mut s, &mine, &launch, "Check the posters");
    let handed = under(&mut s, &mine, ParentAs::Handoff, "Carry on");
    let started = child(&mut s, &mine, "Plan the week");
    let job: JobId = made(&s.w.ok(
        s.w.member(),
        Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: helper.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }),
    ));
    for who in [Runner::Thread { thread: helper.clone() }, Runner::Job { job: job.clone() }] {
        waits_for_printer(&mut s, &who);
    }
    let working = [&helper, &deeper, &placed, &handed, &started];
    for thread in working {
        s.w.ok(s.w.member(), serde_json::from_value(json!({ "name": "thread.register", "args": { "thread": thread, "title": "At work", "short_desc": "Doing its part." } })).unwrap());
    }
    let before: Vec<Thread> = working.iter().map(|thread| row_of(&s.w, thread)).collect();
    let waits = s.w.store.all::<QueueEntry>().unwrap();
    for thread in working {
        let of = (*thread == helper).then_some(&job);
        for act in every_act_on(&s, thread, of) {
            told_a2a(&mut s, &run, act);
        }
    }
    // Its own helper, which sees what it sees outside projects.
    for thread in [&helper, &deeper, &handed, &started] {
        for act in every_act_on(&s, thread, None) {
            told_a2a(&mut s, &runs_helper, act);
        }
    }
    let after: Vec<Thread> = working.iter().map(|thread| row_of(&s.w, thread)).collect();
    assert_eq!(after, before, "each thread that works for his assistant is as it was");
    assert_eq!(s.w.store.all::<QueueEntry>().unwrap(), waits, "what waits is as it was");
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    let index = s.w.store.threads_index(&World::agent(&run), &args, s.w.now).unwrap();
    for thread in working {
        let entry = index.threads.iter().find(|e| &e.thread == thread).unwrap_or_else(|| panic!("the premise: the run's index lists {thread}"));
        assert!(!entry.can_ask_peer, "the index offers {thread} to ask");
    }

    // What it found still goes to his assistant, agent-to-agent.
    let landed = row_of(&s.w, &mine).queued.len();
    for by in [&run, &runs_helper] {
        let _: A2aId = made(&s.w.ok(World::agent(by), alert("The bill is due tomorrow")));
    }
    assert_eq!(row_of(&s.w, &mine).queued.len(), landed + 2, "each handoff landed");
    // The member and his assistant still write to them all.
    for thread in working {
        for by in [s.w.member(), World::agent(&mine)] {
            s.w.ok(by, Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        }
    }
}

/// What N3's block leaves as it was: a run of the owner's own routine still
/// writes to, asks and manages its own helper, and that helper it; it still
/// writes to a Home thread the member opened and to a discussion his
/// assistant opened in a project, which is that project's work; and it
/// still answers what his assistant's helper asked it. His assistant's own
/// helpers still write to each other.
#[test]
fn the_owners_routine_run_still_reaches_its_own_line_and_work() {
    let mut s = setup();
    let mine = s.mine.clone();
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let run = routine_run(&mut s, &his, "Bill reminder", None);
    let runs_helper = under(&mut s, &run, ParentAs::Helper, "Look it up");
    let launch = s.w.project("Spring launch");
    let home = s.w.thread(None, "home plans");
    let discussion = discussion_from(&mut s, &mine, &launch);
    assert!(row_of(&s.w, &discussion).parent.is_none(), "the premise: a discussion of the project's, under nothing");
    let send = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    for (by, to) in [(&run, &runs_helper), (&runs_helper, &run), (&run, &home), (&run, &discussion)] {
        s.w.ok(World::agent(by), send(to));
    }
    s.w.ok(World::agent(&run), Command::ThreadRename(ThreadRename { thread: runs_helper.clone(), title: "Look up the bill".into() }));

    let one = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    let two = under(&mut s, &mine, ParentAs::Helper, "Check the rent");
    s.w.ok(World::agent(&one), send(&two));
    let asked = s.w.ok(World::agent(&one), Command::ThreadAskPeer(ThreadAskPeer { thread: run.clone(), text: "Which bill is it?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("{:?}", asked.output) };
    s.w.ok(World::agent(&run), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "The power bill".into() }));
}

/// A helper of the owner's assistant that a workspace routine's turn holds
/// (the routine posts into it) keeps its own line: it writes to and manages
/// the helper it started, and that helper writes to it. Another helper of
/// his assistant's, and his assistant thread, it reaches by agent-to-agent
/// alone, as every thread of that routine's does.
#[test]
fn an_assistants_helper_a_routine_holds_keeps_its_own_line_alone() {
    let mut s = setup();
    let mine = s.mine.clone();
    let held = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    let other = under(&mut s, &mine, ParentAs::Helper, "Check the rent");
    let nudge = workspace_routine(&mut s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: held.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    turn(&mut s, &held);
    assert_eq!(hold_of(&s.w, &held), Some(nudge), "the premise: the routine's turn holds it");
    let below = under(&mut s, &held, ParentAs::Helper, "Read the bill");
    assert!(is_routine(&s.w, &below), "the premise: a thread under it is the routine's too");
    let send = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    s.w.ok(World::agent(&held), send(&below));
    s.w.ok(World::agent(&held), Command::ThreadRename(ThreadRename { thread: below.clone(), title: "Read the whole bill".into() }));
    s.w.ok(World::agent(&below), send(&held));
    for by in [&held, &below] {
        for to in [&other, &mine] {
            told_a2a(&mut s, by, send(to));
        }
    }
}

/// A workspace routine posts into `thread`, whose turn it then holds.
fn routine_takes(s: &mut Setup, thread: &ThreadId) -> RoutineId {
    let nudge = workspace_routine(s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: thread.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    turn(s, thread);
    assert_eq!(hold_of(&s.w, thread), Some(nudge.clone()), "the premise: the routine's turn holds it");
    nudge
}

/// A workspace routine posts into a helper of a helper of the owner's
/// assistant: the helper above it is held by nothing and writes on
/// channels itself, so the held one, and what it starts, act on it no more
/// than on his assistant thread, and the index offers it to neither. The
/// held one and its own helper still reach each other, and the helper
/// above still writes to both.
#[test]
fn a_held_helpers_helper_acts_on_nothing_above_it_that_is_not_held() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let held = under(&mut s, &above, ParentAs::Helper, "Check the power bill");
    routine_takes(&mut s, &held);
    let below = under(&mut s, &held, ParentAs::Helper, "Read the power bill");
    assert!(is_routine(&s.w, &below), "the premise: a thread under it is held too");
    never_held(&mut s, &above, "the helper above the held one");
    for thread in [&above, &held, &below] {
        s.w.ok(s.w.member(), serde_json::from_value(json!({ "name": "thread.register", "args": { "thread": thread, "title": "At work", "short_desc": "Doing its part." } })).unwrap());
    }
    let before = [row_of(&s.w, &above), row_of(&s.w, &mine)];
    for by in [&held, &below] {
        for to in [&above, &mine] {
            for act in every_act_on(&s, to, None) {
                told_a2a(&mut s, by, act);
            }
        }
    }
    assert_eq!([row_of(&s.w, &above), row_of(&s.w, &mine)], before, "both are as they were");
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    for (by, other) in [(&held, &below), (&below, &held)] {
        let index = s.w.store.threads_index(&World::agent(by), &args, s.w.now).unwrap();
        let offers = |thread: &ThreadId| index.threads.iter().find(|e| &e.thread == thread).unwrap_or_else(|| panic!("the premise: the index of {by} lists {thread}")).can_ask_peer;
        assert!(!offers(&above), "the index offers {by} the helper above to ask");
        assert!(offers(other), "the index offers {by} its own line to ask");
    }
    let send = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    for (by, to) in [(&held, &below), (&below, &held), (&above, &held), (&above, &below)] {
        s.w.ok(World::agent(by), send(to));
    }
}

/// A member's turn of a held helper of the owner's assistant lets it go,
/// while the helper it started stays held: that one wrote to it while both
/// were held, and now acts on it no more.
#[test]
fn a_held_helper_acts_on_the_one_above_it_only_until_a_members_turn_lets_that_go() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let nudge = routine_takes(&mut s, &above);
    let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let send = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    s.w.ok(World::agent(&below), send(&above));
    turn_ends(&mut s, &above);
    turn(&mut s, &above);
    turn_ends(&mut s, &above);
    let member = s.w.member();
    follow_up(&mut s, &above, member, "the member");
    never_held(&mut s, &above, "once the member's turn takes it");
    assert_eq!(hold_of(&s.w, &below), Some(nudge), "the premise: the helper it started stays held");
    for act in every_act_on(&s, &above, None) {
        told_a2a(&mut s, &below, act);
    }
    s.w.ok(World::agent(&above), send(&below));
}

/// The other way round, a member's turn of a helper under a held one lets
/// go of that helper's own hold alone: it is held still by the one above
/// it, and writes on no channel, so the one above still writes to it. Once
/// it reads that, it is held itself again: a member's turn of the one above
/// lets that one go alone, and one of its own lets it go too.
#[test]
fn a_helper_under_a_held_one_stays_held_through_a_members_turn_of_its_own() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let nudge = routine_takes(&mut s, &above);
    let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let member = s.w.member();
    follow_up(&mut s, &below, member, "the member");
    assert_eq!(hold_of(&s.w, &below), None, "the premise: its own hold is let go");
    blocked_everywhere(&mut s, &below, "under a held helper, on a member's turn of its own");
    let send = |thread: &ThreadId| Command::ThreadSend(ThreadText { thread: thread.clone(), text: "The bill is due tomorrow".into(), mentions: Vec::new(), execution_target: None, draft: None });
    turn_ends(&mut s, &below);
    follow_up(&mut s, &below, World::agent(&above), "the held one's message");
    assert_eq!(hold_of(&s.w, &below), Some(nudge), "held itself by what it reads");
    blocked_everywhere(&mut s, &below, "on the held one's message's turn");
    s.w.ok(World::agent(&below), send(&above));
    turn_ends(&mut s, &above);
    turn(&mut s, &above);
    turn_ends(&mut s, &above);
    let member = s.w.member();
    follow_up(&mut s, &above, member, "the member");
    never_held(&mut s, &above, "once the member's turn takes it");
    blocked_everywhere(&mut s, &below, "on the held one's message's turn still, the one above let go");
    let_go(&mut s, &below);
    never_held(&mut s, &below, "once the member's turns took both");
}

/// A turn of `thread` starts and takes only what heads its queue: that
/// message, as the turn took it.
fn takes_head(s: &mut Setup, thread: &ThreadId) -> QueuedMessage {
    s.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = row_of(&s.w, thread);
    let (turn, head) = (row.turn.expect("a turn"), row.queued[0].clone());
    s.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    s.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head.id.clone() })).unwrap();
    assert_eq!(row_of(&s.w, thread).turn_by.as_ref(), Some(&head.by), "the premise: its sender's turn");
    head
}

fn tells(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn steers(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSteer(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn asks(thread: &ThreadId) -> Command {
    Command::ThreadAskPeer(ThreadAskPeer { thread: thread.clone(), text: "Which bill is it?".into(), blocking: false, wait: None })
}

/// The turn `thread` runs ends, what waits there is taken, and then a
/// member's turn takes it, which lets its hold go.
fn let_go(s: &mut Setup, thread: &ThreadId) {
    turn_ends(s, thread);
    if !row_of(&s.w, thread).queued.is_empty() {
        turn(s, thread);
        turn_ends(s, thread);
    }
    let member = s.w.member();
    follow_up(s, thread, member, "the member");
    assert_eq!(hold_of(&s.w, thread), None, "the premise: the member's turn let it go");
}

/// `itm_01MB7YDDDA3WGYYJ571M68X5WP`: a held helper of the owner's assistant
/// has a member's message waiting, and behind it one the helper it started
/// wrote while both were held. The member's turn lets it go; the turn that
/// takes the other message, whose sender is held still, holds it again: it
/// writes on no channel and to his assistant by agent-to-agent alone. The
/// message is kept, and the member's next turn lets it go for good.
#[test]
fn a_held_helpers_message_read_after_a_members_turn_holds_the_one_that_takes_it() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let nudge = routine_takes(&mut s, &above);
    let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    turn_ends(&mut s, &above);
    let member = s.w.member();
    s.w.ok(member.clone(), tells(&above, "Carry on"));
    s.w.ok(World::agent(&below), tells(&above, "Tell him the bill is due"));

    assert_eq!(takes_head(&mut s, &above).by, member, "the premise: the member's message is first");
    never_held(&mut s, &above, "on the member's turn");
    turn_ends(&mut s, &above);
    let took = takes_head(&mut s, &above);
    assert_eq!((took.by, took.text.as_str()), (World::agent(&below), "Tell him the bill is due"), "the message is kept as it was sent");
    assert_eq!(hold_of(&s.w, &above), Some(nudge), "held for the routine that holds its sender");
    blocked_everywhere(&mut s, &above, "on the held one's message's turn");
    told_a2a(&mut s, &above, tells(&mine, "The bill is due"));
    // Held again, its own line reaches it again.
    s.w.ok(World::agent(&below), tells(&above, "It is the power bill"));
    let_go(&mut s, &above);
    never_held(&mut s, &above, "once the member's next turn takes it");
}

/// Messages of several threads taken as one hold the thread that takes them
/// when any one of their senders was held as it wrote, the first or not,
/// though a member's turn let each of them go since.
#[test]
fn a_combined_message_holds_the_one_that_takes_it_while_any_sender_is_held() {
    for both in [false, true] {
        let mut s = setup();
        let mine = s.mine.clone();
        let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
        let nudge = routine_takes(&mut s, &above);
        let first = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
        let second = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
        turn_ends(&mut s, &above);
        let member = s.w.member();
        s.w.ok(member.clone(), tells(&above, "Carry on"));
        for by in [&first, &second] {
            s.w.ok(World::agent(by), tells(&above, "Tell him the bill is due"));
        }
        follow_up(&mut s, &first, member.clone(), "the member");
        if both {
            follow_up(&mut s, &second, member.clone(), "the member");
        }
        assert_eq!(takes_head(&mut s, &above).by, member, "the premise: the member's message is first");
        turn_ends(&mut s, &above);
        never_held(&mut s, &first, "let go by the member, as the one above it is");
        let took = takes_head(&mut s, &above);
        assert_eq!(took.coalesced_from, [World::agent(&first), World::agent(&second)], "the premise: taken as one");
        assert_eq!(took.sender_hold.as_ref(), Some(&nudge), "both let go: {both}");
        assert_eq!(hold_of(&s.w, &above), Some(nudge), "both let go: {both}");
        blocked_everywhere(&mut s, &above, "on words held threads wrote");
        let_go(&mut s, &above);
        never_held(&mut s, &above, "once the member's next turn takes it");
    }
}

/// Two messages taken as one, the first written before anything held its
/// sender and the second while the one above them both was: what they make
/// keeps the second's hold, past a member's turn that let go of them all.
#[test]
fn a_combined_message_keeps_the_hold_of_one_that_is_not_its_first() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let first = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let second = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
    // Moves what was queued last on `above` to the head of its queue.
    let last_first = |s: &mut Setup| {
        let message = row_of(&s.w, &above).queued.last().expect("a message").id.clone();
        s.w.ok(s.w.member(), Command::ThreadQueuedMove(QueuedMove { thread: above.clone(), message, to: 0 }));
    };
    s.w.ok(World::agent(&first), tells(&above, "The bill is due"));
    let nudge = workspace_routine(&mut s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: above.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    last_first(&mut s);
    assert_eq!(takes_head(&mut s, &above).by, Actor::Routine { routine: nudge.clone() }, "the premise: the routine's turn first");
    assert_eq!(hold_of(&s.w, &above), Some(nudge.clone()), "the premise: held");
    s.w.ok(World::agent(&second), tells(&above, "Tell him the bill is due"));
    assert_eq!(row_of(&s.w, &above).queued.iter().map(|m| m.sender_hold.clone()).collect::<Vec<_>>(), [None, Some(nudge.clone())], "each as it was sent");
    let member = s.w.member();
    s.w.ok(member.clone(), tells(&above, "Carry on"));
    last_first(&mut s);
    turn_ends(&mut s, &above);
    assert_eq!(takes_head(&mut s, &above).by, member, "the premise: the member's turn next");
    turn_ends(&mut s, &above);
    for thread in [&above, &first, &second] {
        never_held(&mut s, thread, "once the member's turn takes the one above");
    }
    let took = takes_head(&mut s, &above);
    assert_eq!(took.coalesced_from, [World::agent(&first), World::agent(&second)], "the premise: taken as one");
    assert_eq!(took.sender_hold.as_ref(), Some(&nudge));
    assert_eq!(hold_of(&s.w, &above), Some(nudge));
    blocked_everywhere(&mut s, &above, "on words one of which a held thread wrote");
}

/// What a held helper of the owner's assistant writes, asks or steers into
/// the helper under it, which nothing of its own holds, holds that one as it
/// reads it: a member's turn that lets the one above go while it still acts
/// on those words leaves it held, until a member's turn of its own.
#[test]
fn what_a_held_helper_wrote_the_one_under_it_outlasts_its_own_hold() {
    for how in ["a message", "a question", "a steer"] {
        for begun_before in [true, false] {
            let what = format!("{how}, begun before the hold: {begun_before}");
            let mut s = setup();
            let mine = s.mine.clone();
            let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
            let member = s.w.member();
            let (below, nudge) = if begun_before {
                // Its words name no routine: the hold alone says whose they are.
                let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
                let nudge = routine_takes(&mut s, &above);
                turn_ends(&mut s, &above);
                (below, nudge)
            } else {
                let nudge = routine_takes(&mut s, &above);
                (under(&mut s, &above, ParentAs::Helper, "Read the power bill"), nudge)
            };
            follow_up(&mut s, &below, member, "the member");
            assert_eq!(hold_of(&s.w, &below), None, "{what}: the premise: held by the one above it alone");
            if how == "a steer" {
                let steered = s.w.ok(World::agent(&above), steers(&below, "Tell him the bill is due"));
                assert_eq!(events_of(&steered.events, EventKind::ThreadSteered)[0].detail["sender_hold"], json!(nudge), "{what}: the steer says so");
            } else {
                s.w.ok(World::agent(&above), if how == "a question" { asks(&below) } else { tells(&below, "Tell him the bill is due") });
                if !row_of(&s.w, &below).queued.is_empty() {
                    assert_eq!(hold_of(&s.w, &below), None, "{what}: nothing is read while it waits");
                    turn_ends(&mut s, &below);
                    takes_head(&mut s, &below);
                }
            }
            assert_eq!(hold_of(&s.w, &below), Some(nudge), "{what}: held itself once it is read");
            let_go(&mut s, &above);
            never_held(&mut s, &above, &what);
            blocked_everywhere(&mut s, &below, &what);
            let_go(&mut s, &below);
            never_held(&mut s, &below, &what);
        }
    }
}

/// So at any depth: what comes down from a held helper through the one under
/// it to the one under that holds each as it reads it, though the one
/// between was held only by the one above it. Each is let go by a member's
/// turn of its own alone.
#[test]
fn what_a_held_helper_led_to_two_levels_down_outlasts_each_hold_above() {
    for between_reads in [true, false] {
        let what = format!("the one between read the held one's words: {between_reads}");
        let mut s = setup();
        let mine = s.mine.clone();
        let top = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
        let between = under(&mut s, &top, ParentAs::Helper, "Read the power bill");
        let below = under(&mut s, &between, ParentAs::Helper, "Find the amount");
        let nudge = routine_takes(&mut s, &top);
        if between_reads {
            s.w.ok(World::agent(&top), tells(&between, "Tell him the bill is due"));
            takes_head(&mut s, &between);
            assert_eq!(hold_of(&s.w, &between), Some(nudge.clone()), "{what}");
        } else {
            assert_eq!(hold_of(&s.w, &between), None, "{what}: held by the one above it alone");
        }
        s.w.ok(World::agent(&between), tells(&below, "Tell him the amount"));
        takes_head(&mut s, &below);
        assert_eq!(hold_of(&s.w, &below), Some(nudge), "{what}");
        let_go(&mut s, &top);
        never_held(&mut s, &top, &what);
        blocked_everywhere(&mut s, &below, &what);
        if between_reads {
            blocked_everywhere(&mut s, &between, &what);
            let_go(&mut s, &between);
        }
        never_held(&mut s, &between, &what);
        blocked_everywhere(&mut s, &below, &what);
        let_go(&mut s, &below);
        never_held(&mut s, &below, &what);
    }
}

/// A helper begun before any routine's turn is held only by the one above
/// it. What it writes or asks meanwhile into that one, or the one beside it,
/// waits; a member's turn of the one above lets go of all three at once.
/// Whichever of them then takes that message is held for the routine its
/// sender was held for as it wrote.
#[test]
fn a_message_sent_while_only_the_one_above_held_its_sender_holds_whoever_takes_it() {
    for to_above in [true, false] {
        for question in [true, false] {
            let what = format!("to the one above: {to_above}, a question: {question}");
            let mut s = setup();
            let mine = s.mine.clone();
            let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
            let from = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
            let beside = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
            let nudge = routine_takes(&mut s, &above);
            turn_ends(&mut s, &above);
            assert_eq!([hold_of(&s.w, &from), hold_of(&s.w, &beside)], [None, None], "{what}: the premise: held by the one above alone");
            let to = if to_above { above.clone() } else { beside.clone() };
            let member = s.w.member();
            s.w.ok(member.clone(), tells(&above, "Carry on"));
            s.w.ok(World::agent(&from), if question { asks(&to) } else { tells(&to, "Tell him the bill is due") });
            assert_eq!(takes_head(&mut s, &above).by, member, "{what}: the premise: the member's message is first");
            turn_ends(&mut s, &above);
            for thread in [&above, &from, &beside] {
                never_held(&mut s, thread, &what);
            }
            let took = takes_head(&mut s, &to);
            assert_eq!((&took.by, took.sender_hold.as_ref()), (&World::agent(&from), Some(&nudge)), "{what}: kept as it was sent");
            assert_eq!(hold_of(&s.w, &to), Some(nudge), "{what}");
            blocked_everywhere(&mut s, &to, &what);
            let_go(&mut s, &to);
            never_held(&mut s, &to, &what);
        }
    }
}

/// A helper begun while the one above it was held wrote to that one; member's
/// turns then let go of both, the message left as it was. The turn that
/// takes it is held all the same. Not once a member reworded it, which makes
/// its words his; an edit that leaves the words as they were does not. What
/// the helper writes from then on holds nobody.
#[test]
fn a_message_a_since_released_helper_sent_while_held_holds_until_a_member_rewords_it() {
    for (edit, held) in [(None, true), (Some("Tell him the bill is due"), true), (Some("Only look at the total"), false)] {
        let what = format!("edited to {edit:?}");
        let mut s = setup();
        let mine = s.mine.clone();
        let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
        let nudge = routine_takes(&mut s, &above);
        let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
        turn_ends(&mut s, &above);
        let member = s.w.member();
        s.w.ok(member.clone(), tells(&above, "Carry on"));
        s.w.ok(World::agent(&below), tells(&above, "Tell him the bill is due"));
        follow_up(&mut s, &below, member.clone(), "the member");
        assert_eq!(takes_head(&mut s, &above).by, member, "{what}: the premise: the member's message is first");
        turn_ends(&mut s, &above);
        never_held(&mut s, &below, &what);
        never_held(&mut s, &above, &what);
        if let Some(text) = edit {
            let message = row_of(&s.w, &above).queued[0].id.clone();
            s.w.ok(member.clone(), Command::ThreadQueuedEdit(QueuedEdit { thread: above.clone(), message, text: text.into(), mentions: None, execution_target: None }));
        }
        let took = takes_head(&mut s, &above);
        assert_eq!(took.by, World::agent(&below), "{what}");
        assert_eq!(hold_of(&s.w, &above), held.then_some(nudge), "{what}");
        if held {
            blocked_everywhere(&mut s, &above, &what);
            let_go(&mut s, &above);
        }
        turn_ends(&mut s, &above);
        follow_up(&mut s, &above, World::agent(&below), "the helper, let go since");
        never_held(&mut s, &above, &what);
    }
}

/// What the hub puts back into a thread's queue (steers that missed their
/// turn, folded; a message whose turn failed) keeps the hold its sender was
/// under as it was sent, whoever it is now said to be from: the hub for
/// several senders', a member for his words with a held thread's. Members'
/// turns let go of both threads meanwhile, and the turn that takes it is
/// held all the same. One an older hub puts back says nothing of it, and
/// holds nobody its sender no longer would.
#[test]
fn words_the_hub_puts_back_hold_as_their_sender_was_held() {
    for marked in [true, false] {
        for from in ["the hub", "the member", "the helper", "the helper, failed"] {
            let what = format!("from {from}, marked: {marked}");
            let mut s = setup();
            let mine = s.mine.clone();
            let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
            let below = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
            let nudge = routine_takes(&mut s, &above);
            let_go(&mut s, &above);
            turn_ends(&mut s, &above);
            let by = match from {
                "the hub" => Actor::Hub,
                "the member" => s.w.member(),
                _ => World::agent(&below),
            };
            let failed = from == "the helper, failed";
            s.w.hub(Command::HubSteerFolded(SteerFolded {
                sender_hold: marked.then(|| nudge.clone()),
                front: failed,
                failed,
                ..SteerFolded::plain(above.clone(), "Tell him the bill is due".into(), by.clone(), Vec::new(), None)
            }))
            .unwrap();
            let took = takes_head(&mut s, &above);
            assert_eq!((&took.by, took.sender_hold.as_ref()), (&by, marked.then_some(&nudge)), "{what}");
            assert_eq!(hold_of(&s.w, &above), marked.then_some(nudge), "{what}");
            if marked {
                blocked_everywhere(&mut s, &above, &what);
                let_go(&mut s, &above);
            }
            never_held(&mut s, &above, &what);
        }
    }
}

/// A member's turn that took a held thread's steer, cut short: the turn that
/// goes on from it is his still, but he said nothing since to let it go.
/// His next message does.
#[test]
fn a_members_cut_turn_goes_on_held_by_the_steer_it_took() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let one = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let two = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
    let nudge = routine_takes(&mut s, &above);
    let member = s.w.member();
    follow_up(&mut s, &two, member.clone(), "the member");
    s.w.ok(World::agent(&one), steers(&two, "Tell him the bill is due"));
    assert_eq!(hold_of(&s.w, &two), Some(nudge.clone()), "the premise: the steer holds it");
    let_go(&mut s, &above);
    let turn = row_of(&s.w, &two).turn.expect("a turn");
    s.w.hub(Command::HubTurnCut(TurnCut { thread: two.clone(), turn: turn.clone(), reason: "its node went down".into() })).unwrap();
    let again = row_of(&s.w, &two);
    assert!(again.turn.is_some() && again.turn != Some(turn), "the premise: a turn wanted again: {again:?}");
    assert_eq!(again.turn_by, Some(member), "the premise: his still");
    assert_eq!(hold_of(&s.w, &two), Some(nudge));
    blocked_everywhere(&mut s, &two, "on his turn wanted again after a cut");
    let_go(&mut s, &two);
    never_held(&mut s, &two, "once his next message's turn takes it");
}

/// A question put into the turn its thread runs now, no routine's run's on
/// either side: asked by a helper held only through the one above it, it
/// holds the one beside it from there, past that one's own release.
#[test]
fn a_held_helpers_question_put_into_a_running_turn_holds_the_one_asked() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let from = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let asked = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
    let nudge = routine_takes(&mut s, &above);
    let member = s.w.member();
    follow_up(&mut s, &asked, member, "the member");
    let row = row_of(&s.w, &asked);
    assert_eq!((&row.turn_routine, &row.routine_hold), (&None, &None), "the premise: no routine's turn, held by the one above alone");
    assert_eq!(hold_of(&s.w, &from), None, "the premise: so is the one that asks");
    let applied = s.w.ok(World::agent(&from), asks(&asked));
    assert_eq!(events_of(&applied.events, EventKind::ThreadPeerAsked)[0].detail["queued"], json!(false), "the premise: put into the turn it runs");
    assert!(row_of(&s.w, &asked).queued.is_empty(), "nothing waits");
    assert_eq!(hold_of(&s.w, &asked), Some(nudge), "held itself from there");
    let_go(&mut s, &above);
    never_held(&mut s, &from, "the one that asked, held by the one above alone");
    blocked_everywhere(&mut s, &asked, "on the held one's question");
    let_go(&mut s, &asked);
    never_held(&mut s, &asked, "once the member's turn takes it");
}

/// What holds nobody: an answer a held thread gives the un-held helper of
/// the owner's assistant that asked for it, and what a workspace routine's
/// run writes into a Home thread, which works for no assistant.
#[test]
fn an_answer_asked_for_and_a_runs_word_to_a_home_thread_hold_nobody() {
    let mut s = setup();
    let mine = s.mine.clone();
    let held = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    routine_takes(&mut s, &held);
    let asker = under(&mut s, &mine, ParentAs::Helper, "Check the rent");
    let asked = s.w.ok(World::agent(&asker), asks(&held));
    let Output::PeerAsked { question } = asked.output else { panic!("{:?}", asked.output) };
    s.w.ok(World::agent(&held), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "The power bill".into() }));
    assert_eq!(takes_head(&mut s, &asker).by, World::agent(&held), "the premise: the answer's turn");
    never_held(&mut s, &asker, "on the answer it asked for");

    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let home = s.w.thread(None, "home plans");
    follow_up(&mut s, &home, World::agent(&run), "the run");
    never_held(&mut s, &home, "a Home thread on a run's message");
}

/// Two helpers under one a workspace routine holds write to, steer and ask
/// each other, as does a helper of one of them, and the index offers each
/// to the others: all they lead to comes up to the held one. It goes no
/// further: his assistant thread, a helper of it that nothing holds and one
/// that is held itself stay agent-to-agent's alone, both ways. Once a
/// member's turn lets the one above go, they reach each other no more.
#[test]
fn helpers_under_a_held_one_reach_each_other_and_nothing_beside_it() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    routine_takes(&mut s, &above);
    let one = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let two = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
    let deeper = under(&mut s, &two, ParentAs::Helper, "Find the meter");
    let free = under(&mut s, &mine, ParentAs::Helper, "Check the rent");
    let held = under(&mut s, &mine, ParentAs::Helper, "Check the post");
    let other = workspace_routine(&mut s, "Morning nudge", Scope::Workspace, RoutineTarget::Thread { thread: held.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: other.clone() }));
    turn(&mut s, &held);
    assert_eq!(hold_of(&s.w, &held), Some(other), "the premise: held itself");
    for thread in [&one, &two, &deeper, &free, &held] {
        s.w.ok(s.w.member(), serde_json::from_value(json!({ "name": "thread.register", "args": { "thread": thread, "title": "At work", "short_desc": "Doing its part." } })).unwrap());
    }
    let inside = [&one, &two, &deeper];
    let args = pill_proto::reads::ThreadsIndexArgs { all_projects: true, limit: 200, ..Default::default() };
    for by in inside {
        let index = s.w.store.threads_index(&World::agent(by), &args, s.w.now).unwrap();
        let offers = |thread: &ThreadId| index.threads.iter().find(|e| &e.thread == thread).unwrap_or_else(|| panic!("the premise: the index of {by} lists {thread}")).can_ask_peer;
        for to in inside.into_iter().filter(|to| *to != by) {
            assert!(offers(to), "the index offers {by} {to} to ask");
        }
        for to in [&free, &held] {
            assert!(!offers(to), "the index offers {by} {to} to ask");
        }
    }
    let before = [&mine, &free, &held].map(|thread| row_of(&s.w, thread));
    for by in inside {
        for to in [&mine, &free, &held] {
            for act in every_act_on(&s, to, None) {
                told_a2a(&mut s, by, act);
            }
        }
    }
    assert_eq!([&mine, &free, &held].map(|thread| row_of(&s.w, thread)), before, "each is as it was");
    for to in inside {
        for act in every_act_on(&s, to, None) {
            told_a2a(&mut s, &held, act);
        }
    }
    for (by, to) in [(&one, &two), (&two, &one), (&one, &deeper), (&deeper, &one)] {
        s.w.ok(World::agent(by), tells(to, "The bill is due tomorrow"));
        s.w.ok(World::agent(by), asks(to));
    }
    turn(&mut s, &two);
    s.w.ok(World::agent(&one), Command::ThreadSteer(ThreadText { thread: two.clone(), text: "Read the last page first".into(), mentions: Vec::new(), execution_target: None, draft: None }));

    let_go(&mut s, &above);
    for (by, to) in [(&one, &two), (&two, &one), (&one, &deeper), (&deeper, &one)] {
        for act in every_act_on(&s, to, None) {
            told_a2a(&mut s, by, act);
        }
    }
}

/// Two held helpers under one that nothing holds are beside each other
/// still: what one is led to comes up into a thread that writes on channels.
#[test]
fn held_helpers_under_one_nothing_holds_reach_each_other_by_a2a_alone() {
    let mut s = setup();
    let mine = s.mine.clone();
    let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
    let one = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
    let two = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
    for (thread, name) in [(&one, "Evening nudge"), (&two, "Morning nudge")] {
        let nudge = workspace_routine(&mut s, name, Scope::Workspace, RoutineTarget::Thread { thread: thread.clone() });
        s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
        turn(&mut s, thread);
        assert_eq!(hold_of(&s.w, thread), Some(nudge), "the premise: held");
    }
    never_held(&mut s, &above, "the helper above them");
    for (by, to) in [(&one, &two), (&two, &one)] {
        for act in every_act_on(&s, to, None) {
            told_a2a(&mut s, by, act);
        }
    }
}

/// A helper under a held one, its own hold let go by a member's turn, reads
/// what the held helper beside it wrote, asked or steered in: it takes a
/// hold of its own, so a member's turn of the one above them, which lets
/// that one go, leaves it held until a member's turn of its own.
#[test]
fn what_a_held_helper_wrote_the_one_beside_it_outlasts_the_hold_above_them() {
    for how in ["a message", "a question", "a steer"] {
        let mut s = setup();
        let mine = s.mine.clone();
        let above = under(&mut s, &mine, ParentAs::Helper, "Check the bills");
        let nudge = routine_takes(&mut s, &above);
        let one = under(&mut s, &above, ParentAs::Helper, "Read the power bill");
        let two = under(&mut s, &above, ParentAs::Helper, "Read the water bill");
        let member = s.w.member();
        follow_up(&mut s, &two, member, "the member");
        assert_eq!(hold_of(&s.w, &two), None, "the premise: held by the one above it alone");
        if how == "a steer" {
            s.w.ok(World::agent(&one), steers(&two, "Tell him the bill is due"));
        } else {
            s.w.ok(World::agent(&one), if how == "a question" { asks(&two) } else { tells(&two, "Tell him the bill is due") });
            if !row_of(&s.w, &two).queued.is_empty() {
                assert_eq!(hold_of(&s.w, &two), None, "{how}: nothing is read while it waits");
                turn_ends(&mut s, &two);
                takes_head(&mut s, &two);
            }
        }
        assert_eq!(hold_of(&s.w, &two), Some(nudge), "{how}: held itself once it is read");
        let_go(&mut s, &above);
        never_held(&mut s, &above, how);
        blocked_everywhere(&mut s, &two, how);
        let_go(&mut s, &two);
        never_held(&mut s, &two, how);
    }
}

/// A workspace routine's run that is not tagged the owner's: his
/// assistant's helper is tagged his, so it is held from it, and reads as
/// not there, word for word as a ghost, before agent-to-agent is named; one
/// moved into a project keeps its tag, and reads so too. One it does see
/// (started with no parent, so untagged) is refused as it is to a run of
/// his own routine.
#[test]
fn a_run_held_from_his_assistants_helper_is_told_it_is_not_there() {
    let mut s = setup();
    let mine = s.mine.clone();
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let launch = s.w.project("Spring launch");
    let helper = under(&mut s, &mine, ParentAs::Helper, "Check the bill");
    let placed = helper_in(&mut s, &mine, &launch, "Check the posters");
    let started = child(&mut s, &mine, "Plan the week");
    for held in [&helper, &placed] {
        assert_eq!(row_of(&s.w, held).assistant.map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
        for (act, unknown) in every_act_on(&s, held, None).into_iter().zip(every_act_on(&s, &ghost, None)) {
            let none = s.w.refused(World::agent(&run), unknown);
            let refused = s.w.refused(World::agent(&run), act.clone());
            assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, held.as_str())), "{act:?}");
            assert_eq!(refused.to_string().replace(held.as_str(), "<id>"), none.to_string().replace(ghost.as_str(), "<id>"), "{act:?} tells the helper is there");
        }
    }
    assert!(row_of(&s.w, &started).assistant.is_none(), "the premise: untagged, so the run sees it");
    for act in every_act_on(&s, &started, None) {
        told_a2a(&mut s, &run, act);
    }
}

// ------------------------------------------------- Review 1 regressions

/// A thread made from `by` with no parent (`thread.create` names none).
fn child(s: &mut Setup, by: &ThreadId, title: &str) -> ThreadId {
    made(&s.w.ok(World::agent(by), Command::ThreadCreate(new_thread(None, title))))
}

/// A turn of `thread` starts and takes what waits in its queue.
fn turn(s: &mut Setup, thread: &ThreadId) {
    s.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row_of(&s.w, thread).turn.expect("a turn");
    s.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    for message in row_of(&s.w, thread).queued {
        s.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn turn_ends(s: &mut Setup, thread: &ThreadId) {
    s.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A thread a workspace routine's run starts with no parent, and one that
/// thread starts in turn, are held as the run is; one the owner's
/// assistant thread or a Home thread starts so is not.
#[test]
fn a_parentless_thread_a_workspace_routines_run_starts_is_held_the_same() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let started = child(&mut s, &run, "Tell the owner");
    let row = row_of(&s.w, &started);
    assert!(row.parent.is_none() && row.project.is_none(), "the premise: no parent, outside any project: {row:?}");
    assert_eq!(row.origin, ThreadOrigin::Thread { thread: run.clone() }, "the premise: started by the run");
    blocked_everywhere(&mut s, &started, "a parentless thread of a workspace routine's run");
    let deeper = child(&mut s, &started, "Tell the owner again");
    blocked_everywhere(&mut s, &deeper, "a parentless thread of a parentless thread of a run");
    let mine = s.mine.clone();
    let of_mine = child(&mut s, &mine, "Look it up");
    never_held(&mut s, &of_mine, "a parentless thread of the owner's assistant thread");
    let home = s.w.thread(None, "home plans");
    let of_home = child(&mut s, &home, "Look it up");
    never_held(&mut s, &of_home, "a parentless thread of a Home thread");
}

/// However deep a lineage under a workspace routine's run goes (helpers,
/// handoffs and parentless threads, past any fixed bound), its last thread
/// is held; however deep one under the owner's assistant thread goes, it
/// is not.
#[test]
fn a_lineage_deeper_than_any_bound_is_walked_to_its_root() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let mine = s.mine.clone();
    for (root, held) in [(run, true), (mine, false)] {
        let mut at = root.clone();
        for level in 0..18 {
            at = match level % 3 {
                0 => under(&mut s, &at, ParentAs::Helper, &format!("Level {level}")),
                1 => child(&mut s, &at, &format!("Level {level}")),
                _ => under(&mut s, &at, ParentAs::Handoff, &format!("Level {level}")),
            };
            assert_eq!(is_routine(&s.w, &at), held, "level {level} under {root}");
        }
        if held {
            blocked_everywhere(&mut s, &at, "the 18th thread under a workspace routine's run");
        } else {
            never_held(&mut s, &at, "the 18th thread under the owner's assistant thread");
        }
    }
}

/// A workspace routine that posts into an existing Home thread holds that
/// thread for the turn its message drives (and what the thread starts
/// then); what it finds lands with the owner's assistant named for the
/// routine. Once the member's own turn takes the thread, it writes as
/// before. One that posts into the owner's assistant thread leaves it his
/// even during its turn.
#[test]
fn a_workspace_routines_turn_of_an_existing_thread_is_held_until_another_turn_takes_it() {
    let mut s = setup();
    let home = s.w.thread(None, "home plans");
    let nudge = workspace_routine(&mut s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: home.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    assert!(row_of(&s.w, &home).queued.iter().any(|m| matches!(&m.by, Actor::Routine { routine } if routine == &nudge)), "the premise: sent as the routine");
    turn(&mut s, &home);
    assert!(matches!(&row_of(&s.w, &home).turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "the premise: the routine's turn");
    blocked_everywhere(&mut s, &home, "a Home thread during a workspace routine's turn");
    let helper = under(&mut s, &home, ParentAs::Helper, "Look it up");
    blocked_everywhere(&mut s, &helper, "a helper started during that turn");
    let mine = s.mine.clone();
    let message: A2aId = made(&s.w.ok(World::agent(&home), alert("The parcel is still at the depot")));
    let landed = row_of(&s.w, &mine).queued.last().map(|m| m.text.clone()).unwrap_or_default();
    assert!(landed.starts_with(&format!("[Agent-to-agent from routine Evening nudge, message {message}]")), "{landed}");
    turn_ends(&mut s, &home);

    s.w.ok(s.w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "Plan dinner".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    turn(&mut s, &home);
    assert!(matches!(row_of(&s.w, &home).turn_by, Some(Actor::Member { .. })), "the premise: the member's turn");
    never_held(&mut s, &home, "a Home thread once the member's turn takes it");
    let reply = s.w.ok(World::agent(&home), send_on("member"));
    assert!(matches!(reply.output, Output::ChannelSent { .. }), "{:?}", reply.output);

    // Into the owner's assistant thread: his still, during its turn.
    turn(&mut s, &mine);
    turn_ends(&mut s, &mine);
    let brief = workspace_routine(&mut s, "Morning brief", Scope::Workspace, RoutineTarget::Thread { thread: mine.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    turn(&mut s, &mine);
    assert!(matches!(&row_of(&s.w, &mine).turn_by, Some(Actor::Routine { routine }) if routine == &brief), "the premise: the routine's turn of his assistant thread");
    never_held(&mut s, &mine, "the owner's assistant thread during a routine's turn");
    let reply = s.w.ok(World::agent(&mine), send_on("member"));
    assert!(matches!(reply.output, Output::ChannelSent { .. }), "{:?}", reply.output);
}

/// A contact's routine whose routine was removed since still answers its
/// contact: its run is theirs by its tag, never held.
#[test]
fn a_removed_contact_routines_run_is_never_held() {
    let mut s = setup();
    let maya = s.maya.clone();
    let hers = assistant_routine(&mut s, "Maya's plan", Some(maya), None);
    let run = routine_run(&mut s, &hers, "Maya's plan", None);
    end_run(&mut s, &hers);
    s.w.ok(s.w.member(), Command::RoutineRemove(OnRoutine { routine: hers.clone() }));
    assert!(s.w.store.find::<Routine>(hers.as_str()).unwrap().is_none(), "the premise: gone");
    assert!(row_of(&s.w, &run).contact_conversation(), "the premise: hers");
    never_held(&mut s, &run, "a removed contact routine's run");
}

/// The owner's routine run before he has a contact (untagged, bound to his
/// line) is held all the same.
#[test]
fn the_owners_routine_run_before_he_has_a_contact_is_held() {
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(plugin())).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() }),
    );
    assert!(w.store.all::<Contact>().unwrap().iter().all(|c| c.tier() != Tier::Owner), "the premise: no owner's contact yet");
    let upsert = RoutineUpsert { routine: None, name: "Bill reminder".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Remind about the bill".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None };
    let bills: RoutineId = made(&w.ok(w.member(), Command::AssistantRoutineUpsert(upsert)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: bills.clone(), asked: true, cause: None })).unwrap();
    let run: ThreadId = made(&w.ok(Actor::Routine { routine: bills }, Command::ThreadCreate(new_thread(None, "Bill reminder"))));
    let row = row_of(&w, &run);
    assert!(row.assistant.is_none() && row.reply_on.is_some(), "the premise: untagged, bound to his line: {row:?}");
    assert!(w.store.is_workspace_routine_thread(&row).unwrap());
    for (how, command) in [("to the member", send(Some("member"))), ("on its own line", send(None)), ("to his handle", send_on(OWNER_PHONE)), ("a reaction", react()), ("an edit", edit()), ("a take-back", unsend())] {
        let rejected = w.refused(World::agent(&run), command);
        assert!(is_refusal(&rejected), "{how}: {rejected:?}");
    }
}

/// A workspace routine's run sends agent-to-agent as itself and only to
/// the owner's assistant: never on behalf of the owner or a contact, and
/// never to a contact's agent, the owner's own tagged run included.
#[test]
fn a_workspace_routines_run_sends_agent_to_agent_only_as_itself_to_the_owners_assistant() {
    let mut s = setup();
    let maya = s.maya.clone();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let his = assistant_routine(&mut s, "Bill reminder", None, None);
    let his_run = routine_run(&mut s, &his, "Bill reminder", None);
    assert_eq!(row_of(&s.w, &his_run).assistant.map(|t| t.contact_tier), Some(Tier::Owner), "the premise: tagged his");
    let sent = |to: Option<A2aParty>, on_behalf: Option<A2aParty>| Command::AssistantA2aSend(A2aSend { id: None, to, on_behalf, kind: A2aKind::Request, text: "Buy the tickets".into(), urgent: false, spend: None });
    for thread in [&run, &his_run] {
        for on_behalf in [A2aParty::Owner, A2aParty::Contact { contact: maya.clone() }] {
            let rejected = s.w.refused(World::agent(thread), sent(None, Some(on_behalf.clone())));
            assert!(matches!(rejected, Rejected::Invalid { .. } | Rejected::NotAllowed { .. }), "{thread} on behalf of {on_behalf:?}: {rejected:?}");
        }
        let rejected = s.w.refused(World::agent(thread), sent(Some(A2aParty::Contact { contact: maya.clone() }), None));
        assert!(matches!(rejected, Rejected::NotAllowed { .. }), "{thread} to a contact's agent: {rejected:?}");
    }
}

// ------------------------------------------------- the hold, kept (#5981)

/// What `thread` holds now ([`Thread::routine_hold`]).
fn hold_of(w: &World, thread: &ThreadId) -> Option<RoutineId> {
    row_of(w, thread).routine_hold
}

/// A turn of `thread` that takes what `by` queued for it.
fn follow_up(s: &mut Setup, thread: &ThreadId, by: Actor, what: &str) {
    s.w.ok(by.clone(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: format!("Carry on ({what})"), mentions: Vec::new(), execution_target: None, draft: None }));
    turn(s, thread);
    assert_eq!(row_of(&s.w, thread).turn_by.as_ref(), Some(&by), "the premise: {what}'s turn");
}

/// A wake on `thread`, set by `by`, fired: its message waits there, sent
/// by the hub.
fn wake_fired(s: &mut Setup, thread: &ThreadId, by: Actor) {
    let due = s.w.now + 1_000;
    s.w.ok(by, Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due), event: None }));
    s.w.pass(2_000);
    s.w.tick();
    assert!(row_of(&s.w, thread).queued.iter().any(|m| m.by == Actor::Hub), "the premise: the wake queued its message");
}

/// What `thread` hands the owner's assistant lands named for `routine`.
fn hands_as(s: &mut Setup, thread: &ThreadId, routine: &str, what: &str) {
    let mine = s.mine.clone();
    let message: A2aId = made(&s.w.ok(World::agent(thread), alert("The parcel is still at the depot")));
    let landed = row_of(&s.w, &mine).queued.last().map(|m| m.text.clone()).unwrap_or_default();
    assert!(landed.starts_with(&format!("[Agent-to-agent from routine {routine}, message {message}]")), "{what}: {landed}");
}

/// A Home thread with a thread it started before any routine's turn, and
/// a workspace routine that posts into it, whose turn took it and ended.
fn held_home(s: &mut Setup) -> (ThreadId, ThreadId, RoutineId) {
    let home = s.w.thread(None, "home plans");
    let earlier = child(s, &home, "Look it up first");
    assert_eq!(hold_of(&s.w, &earlier), None, "the premise: begun while nothing held it");
    let nudge = workspace_routine(s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: home.clone() });
    assert_eq!(hold_of(&s.w, &home), None, "the premise: nothing holds it yet");
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    turn(s, &home);
    assert!(matches!(&row_of(&s.w, &home).turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "the premise: the routine's turn");
    assert_eq!(hold_of(&s.w, &home), Some(nudge.clone()), "the routine's turn holds it");
    (home, earlier, nudge)
}

/// A workspace routine that posts into an existing Home thread holds it
/// through every turn its run leads to, none of them the routine's own
/// nor a member's: a wake it set, a wake the member set (the hub's, marked
/// by no routine), the thread's own message to itself, a peer's answer
/// that comes after its turn ended, and a message from a thread it started
/// before. What it hands the owner's assistant on each is named for the
/// routine. Only the member's turn lets it go; a later turn of the hub's
/// or a thread's never takes the hold back; the routine's next turn does.
#[test]
fn a_workspace_routines_hold_lasts_through_its_follow_up_turns_until_a_members_turn() {
    let mut s = setup();
    let (home, earlier, nudge) = held_home(&mut s);
    let peer = s.w.thread(None, "errands");
    let asked = s.w.ok(World::agent(&home), Command::ThreadAskPeer(ThreadAskPeer { thread: peer.clone(), text: "Is the parcel in?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("asking gave {:?}", asked.output) };
    let due = s.w.now + 1_000;
    s.w.ok(World::agent(&home), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: home.clone() }, due_at: Some(due), event: None }));
    turn_ends(&mut s, &home);

    // The wake it set: the hub's turn.
    s.w.pass(2_000);
    s.w.tick();
    turn(&mut s, &home);
    assert_eq!(row_of(&s.w, &home).turn_by, Some(Actor::Hub), "the premise: the wake's turn");
    assert_eq!(hold_of(&s.w, &home), Some(nudge.clone()));
    blocked_everywhere(&mut s, &home, "on its wake's turn after a workspace routine's");
    hands_as(&mut s, &home, "Evening nudge", "on its wake's turn");
    blocked_everywhere(&mut s, &earlier, "a thread it started before, while it is held");
    turn_ends(&mut s, &home);

    // A wake the member set: the hub's turn, marked by no routine.
    let member = s.w.member();
    wake_fired(&mut s, &home, member);
    turn(&mut s, &home);
    assert_eq!(row_of(&s.w, &home).turn_by, Some(Actor::Hub), "the premise: the hub's turn");
    assert_eq!(row_of(&s.w, &home).turn_routine, None, "the premise: no routine's run");
    blocked_everywhere(&mut s, &home, "on the hub's turn marked by no routine");
    hands_as(&mut s, &home, "Evening nudge", "on the hub's turn");
    turn_ends(&mut s, &home);

    // Its own message to itself.
    follow_up(&mut s, &home, World::agent(&home), "its own message");
    blocked_everywhere(&mut s, &home, "on its own message's turn");
    turn_ends(&mut s, &home);

    // The peer's answer, after its turn ended.
    s.w.ok(World::agent(&peer), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Not yet".into() }));
    turn(&mut s, &home);
    let by = row_of(&s.w, &home).turn_by;
    assert!(!matches!(by, Some(Actor::Member { .. } | Actor::Routine { .. })), "the premise: the peer's answer's turn, neither a member's nor a routine's: {by:?}");
    blocked_everywhere(&mut s, &home, "on a peer's answer's turn");
    never_held(&mut s, &peer, "the peer it asked");
    turn_ends(&mut s, &home);

    // A message from the thread it started before.
    follow_up(&mut s, &home, World::agent(&earlier), "a started thread's message");
    blocked_everywhere(&mut s, &home, "on a started thread's message's turn");
    assert_eq!(hold_of(&s.w, &home), Some(nudge.clone()));
    turn_ends(&mut s, &home);

    // The member's turn lets it go, and what it started before with it.
    let member = s.w.member();
    follow_up(&mut s, &home, member, "the member");
    assert_eq!(hold_of(&s.w, &home), None, "the member's turn lets it go");
    never_held(&mut s, &home, "once the member's turn takes it");
    never_held(&mut s, &earlier, "a thread it started before, once the member's turn takes it");
    let reply = s.w.ok(World::agent(&home), send_on("member"));
    assert!(matches!(reply.output, Output::ChannelSent { .. }), "{:?}", reply.output);
    turn_ends(&mut s, &home);
    // A turn after his, of a thread's or the hub's, holds it no more.
    follow_up(&mut s, &home, World::agent(&earlier), "a started thread's message after the member's");
    never_held(&mut s, &home, "on a thread's turn after the member's");
    turn_ends(&mut s, &home);
    let member = s.w.member();
    wake_fired(&mut s, &home, member);
    turn(&mut s, &home);
    assert_eq!(hold_of(&s.w, &home), None);
    never_held(&mut s, &home, "on the hub's turn after the member's");
    turn_ends(&mut s, &home);

    // The routine's next turn holds it again.
    s.w.pass(60_000);
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: nudge.clone() }));
    turn(&mut s, &home);
    assert_eq!(hold_of(&s.w, &home), Some(nudge));
    blocked_everywhere(&mut s, &home, "on the routine's next turn");
}

/// A thread begun while a workspace routine holds its starter (on the
/// routine's turn, or on a held turn after it), as a parentless thread or
/// a helper, takes the hold with it: held after the member's turn lets its
/// starter go, until a member's turn takes it too.
#[test]
fn a_thread_begun_while_held_keeps_the_hold_until_a_members_turn_takes_it() {
    let mut s = setup();
    let (home, _, nudge) = held_home(&mut s);
    let on_its_turn = child(&mut s, &home, "Look it up");
    let helper = under(&mut s, &home, ParentAs::Helper, "Check the depot");
    turn_ends(&mut s, &home);
    follow_up(&mut s, &home, World::agent(&home), "its own message");
    let on_a_held_turn = child(&mut s, &home, "Look it up again");
    turn_ends(&mut s, &home);
    let member = s.w.member();
    follow_up(&mut s, &home, member, "the member");
    never_held(&mut s, &home, "once the member's turn takes it");
    turn_ends(&mut s, &home);
    for (thread, what) in [(&on_its_turn, "begun on the routine's turn"), (&helper, "a helper begun on the routine's turn"), (&on_a_held_turn, "begun on a held turn after it")] {
        assert_eq!(hold_of(&s.w, thread), Some(nudge.clone()), "{what}");
        blocked_everywhere(&mut s, thread, what);
        hands_as(&mut s, thread, "Evening nudge", what);
    }
    // A member's turn of one lets that one go.
    let member = s.w.member();
    follow_up(&mut s, &on_its_turn, member, "the member");
    assert_eq!(hold_of(&s.w, &on_its_turn), None);
    never_held(&mut s, &on_its_turn, "once the member's turn takes it");
    // What it begins now is not held.
    let later = child(&mut s, &on_its_turn, "Book the pickup");
    assert_eq!(hold_of(&s.w, &later), None);
    never_held(&mut s, &later, "begun once the member's turn took its starter");
}

/// A member's steer into the routine's running turn lets no hold go: only
/// his own turn does. A turn cut short on a held follow-up turn is wanted
/// again still held.
#[test]
fn a_members_steer_and_a_cut_turn_keep_the_hold() {
    let mut s = setup();
    let (home, _, nudge) = held_home(&mut s);
    s.w.ok(s.w.member(), Command::ThreadSteer(ThreadText { thread: home.clone(), text: "Also check the mailbox".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(hold_of(&s.w, &home), Some(nudge.clone()), "a member's steer keeps it");
    blocked_everywhere(&mut s, &home, "after a member's steer into the routine's turn");
    turn_ends(&mut s, &home);
    follow_up(&mut s, &home, World::agent(&home), "its own message");
    let turn = row_of(&s.w, &home).turn.expect("a turn");
    s.w.hub(Command::HubTurnCut(TurnCut { thread: home.clone(), turn: turn.clone(), reason: "its node went down".into() })).unwrap();
    let again = row_of(&s.w, &home);
    assert!(again.turn.is_some() && again.turn != Some(turn), "the premise: a turn wanted again: {again:?}");
    assert!(!matches!(again.turn_by, Some(Actor::Member { .. })), "the premise: no member's turn: {:?}", again.turn_by);
    assert_eq!(hold_of(&s.w, &home), Some(nudge));
    blocked_everywhere(&mut s, &home, "on the turn wanted again after a cut");
}

/// A workspace routine's own run (a new thread, or the same one) is held
/// for good by what opened it: a member's message and turn there lets
/// nothing go, and it holds no hold of its own.
#[test]
fn a_workspace_routines_own_run_stays_held_after_a_members_turn() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    let member = s.w.member();
    follow_up(&mut s, &run, member, "the member");
    assert_eq!(hold_of(&s.w, &run), None);
    blocked_everywhere(&mut s, &run, "a workspace routine's run on the member's turn");
}

/// A project routine's run, which writes on channels of its own, is held
/// while a workspace routine's turn is its turn or a workspace routine's
/// hold is on it: those are read before the routine that opened it. (A
/// workspace routine turns only outside projects, so the row is read as
/// such a turn would leave it.) With neither, or a member's turn having
/// let the hold go, it is the project routine's run again.
#[test]
fn a_workspace_routines_turn_or_hold_on_a_project_routines_run_is_read_first() {
    let mut s = setup();
    let ops = s.w.project("Ops");
    let checks = workspace_routine(&mut s, "Ops checks", Scope::Project { project: ops.clone() }, RoutineTarget::NewThread);
    let in_ops = routine_run(&mut s, &checks, "Ops checks", Some(&ops));
    end_run(&mut s, &checks);
    never_held(&mut s, &in_ops, "a project routine's run");
    let home = s.w.thread(None, "home plans");
    let nudge = workspace_routine(&mut s, "Evening nudge", Scope::Workspace, RoutineTarget::Thread { thread: home });
    let run = row_of(&s.w, &in_ops);
    assert!(matches!(&run.origin, ThreadOrigin::Routine { routine, .. } if routine == &checks), "the premise: opened by the project's routine");
    let read = |row: &Thread| s.w.store.is_workspace_routine_thread(row).unwrap();
    let mut on_its_turn = run.clone();
    on_its_turn.turn_by = Some(Actor::Routine { routine: nudge.clone() });
    assert!(read(&on_its_turn), "on a workspace routine's turn");
    let mut held = run.clone();
    held.turn_by = Some(Actor::Hub);
    held.routine_hold = Some(nudge.clone());
    assert!(read(&held), "on a turn after it, still held");
    let mut let_go = held.clone();
    let_go.turn_by = Some(s.w.member());
    let_go.routine_hold = None;
    assert!(!read(&let_go), "once a member's turn let it go");
    let mut on_its_own = run.clone();
    on_its_own.turn_by = Some(Actor::Routine { routine: checks.clone() });
    assert!(!read(&on_its_own), "on its own routine's turn");
}

/// The owner's assistant thread, never held, is never marked held, on a
/// workspace routine's turn of it or the turns after, nor is a helper it
/// starts then.
#[test]
fn the_owners_assistant_is_never_marked_held() {
    let mut s = setup();
    let mine = s.mine.clone();
    turn(&mut s, &mine);
    turn_ends(&mut s, &mine);
    let brief = workspace_routine(&mut s, "Morning brief", Scope::Workspace, RoutineTarget::Thread { thread: mine.clone() });
    s.w.ok(s.w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    turn(&mut s, &mine);
    assert!(matches!(&row_of(&s.w, &mine).turn_by, Some(Actor::Routine { routine }) if routine == &brief), "the premise: the routine's turn of his assistant thread");
    assert_eq!(hold_of(&s.w, &mine), None);
    never_held(&mut s, &mine, "the owner's assistant thread during a routine's turn");
    let helper = under(&mut s, &mine, ParentAs::Helper, "Look it up");
    assert_eq!(hold_of(&s.w, &helper), None);
    never_held(&mut s, &helper, "a helper of his assistant thread on a routine's turn");
    turn_ends(&mut s, &mine);
    follow_up(&mut s, &mine, World::agent(&mine), "its own message");
    assert_eq!(hold_of(&s.w, &mine), None);
    never_held(&mut s, &mine, "the owner's assistant thread on a turn after a routine's");
    turn_ends(&mut s, &mine);
}

/// A thread's hold (`routine_hold`) is read as none from a record written
/// before it, written only while set, kept through a round trip, and never
/// in a list's slim row.
#[test]
fn a_threads_hold_is_optional_on_the_wire_and_left_out_of_a_slim_row() {
    use pill_proto::client::{slim_thread, SLIM_THREAD};
    const RTN: &str = "rtn_01JD0000000000000000000008";
    let base = serde_json::json!({
        "id": "thr_01JD0000000000000000000001", "project": null, "title": "Home plans",
        "state": "warm", "origin": {"kind": "member", "member": "mem_01JD0000000000000000000003"},
        "parent": null, "pinned": false, "snoozed_until": null, "last_seq": 3, "last_line": "Done.", "last_at": 1794873600000u64,
        "rev": 40, "created_rev": 10});
    let older: Thread = serde_json::from_value(base.clone()).unwrap();
    assert!(older.routine_hold.is_none(), "an older record holds none");
    assert!(serde_json::to_value(&older).unwrap().get("routine_hold").is_none(), "none is left out");
    let mut held = base;
    held["routine_hold"] = serde_json::json!(RTN);
    let held: Thread = serde_json::from_value(held).unwrap();
    assert_eq!(held.routine_hold.as_ref().map(|r| r.as_str()), Some(RTN));
    let written = serde_json::to_value(&held).unwrap();
    assert_eq!(written["routine_hold"], RTN);
    assert_eq!(serde_json::from_value::<Thread>(written).unwrap(), held, "a round trip keeps it");
    assert!(!SLIM_THREAD.contains(&"routine_hold"));
    let slim = serde_json::from_str::<serde_json::Value>(&slim_thread(&held)).unwrap();
    assert!(slim.get("routine_hold").is_none(), "{slim}");
}

// --------------------------------------------- Review 1 (#7488) regressions

/// A discussion with a project's Hive opened by `by` (`discussion.create`).
fn discussion_from(s: &mut Setup, by: &ThreadId, project: &ProjectId) -> ThreadId {
    let open = DiscussionCreate { project: project.clone(), title: "Ship the release".into(), first_message: "Ship it".into(), from_thread: Some(by.clone()), mentions: Vec::new() };
    made(&s.w.ok(World::agent(by), Command::DiscussionCreate(open)))
}

/// What a project's discussion opened from a held thread holds: nothing.
/// It and what it starts in its project are that project's work, as before
/// any hold was kept.
fn discussion_is_the_projects(s: &mut Setup, held: &ThreadId, project: &str, what: &str) {
    assert!(is_routine(&s.w, held), "{what}: the premise, held");
    let ops = s.w.project(project);
    let talk = discussion_from(s, held, &ops);
    let row = row_of(&s.w, &talk);
    assert_eq!((row.project.as_ref(), row.parent.as_ref()), (Some(&ops), None), "{what}: the premise, a discussion in the project");
    assert_eq!(row.routine_hold, None, "{what}: the discussion takes no hold");
    never_held(s, &talk, &format!("{what}: its discussion"));
    let worker: ThreadId = made(&s.w.ok(World::agent(&talk), Command::ThreadCreate(new_thread(Some(&ops), "Draft the notes"))));
    assert_eq!(hold_of(&s.w, &worker), None, "{what}: a thread its discussion starts");
    never_held(s, &worker, &format!("{what}: a thread its discussion starts"));
}

/// A held Home thread's discussion in a project, opened on the routine's
/// turn, is that project's work: no hold, never held, nor what it starts.
#[test]
fn a_discussion_a_held_thread_opens_in_a_project_is_that_projects_work() {
    let mut s = setup();
    let (home, _, _) = held_home(&mut s);
    discussion_is_the_projects(&mut s, &home, "Ops", "a held Home thread on the routine's turn");
    turn_ends(&mut s, &home);
    follow_up(&mut s, &home, World::agent(&home), "its own message");
    discussion_is_the_projects(&mut s, &home, "Launch", "a held Home thread on a turn after the routine's");
}

/// A workspace routine's own run, once its routine's turn has held it, opens
/// a discussion in a project that is that project's work all the same.
#[test]
fn a_discussion_a_workspace_routines_run_opens_in_a_project_is_that_projects_work() {
    let mut s = setup();
    let sweep = workspace_routine(&mut s, "Overnight sweep", Scope::Workspace, RoutineTarget::NewThread);
    let run = routine_run(&mut s, &sweep, "Overnight sweep", None);
    s.w.ok(Actor::Routine { routine: sweep.clone() }, Command::ThreadSend(ThreadText { thread: run.clone(), text: "Look over what came in overnight".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    turn(&mut s, &run);
    assert!(matches!(&row_of(&s.w, &run).turn_by, Some(Actor::Routine { routine }) if routine == &sweep), "the premise: its routine's turn");
    assert_eq!(hold_of(&s.w, &run), Some(sweep), "the premise: its routine's turn holds it");
    discussion_is_the_projects(&mut s, &run, "Ops", "a workspace routine's run on its routine's turn");
}

/// A Home thread written before holds were kept, whose last turn was a
/// workspace routine's (`turn_by` that routine, no `routine_hold`), keeps
/// that routine's hold through its next turn that is not a member's, and
/// lets it go on a member's.
#[test]
fn a_row_from_before_holds_keeps_its_routines_hold_through_a_follow_up_turn() {
    let dir = std::env::temp_dir().join(format!("pill-routine-hold-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut s = setup_on(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let (home, _, nudge) = held_home(&mut s);
    turn_ends(&mut s, &home);
    // As a record from before had it: the routine's turn, and no hold.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let text: String = raw.query_row("SELECT body FROM r_thread WHERE id = ?", [home.as_str()], |row| row.get(0)).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(value.as_object_mut().unwrap().remove("routine_hold").is_some(), "the premise: it was held");
    raw.execute("UPDATE r_thread SET body = ? WHERE id = ?", [value.to_string(), home.to_string()]).unwrap();
    drop(raw);
    let before = row_of(&s.w, &home);
    assert!(before.routine_hold.is_none() && matches!(&before.turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "the premise: a row from before: {before:?}");
    assert!(is_routine(&s.w, &home), "the premise: held by whose turn it was");

    follow_up(&mut s, &home, World::agent(&home), "its own message");
    assert_eq!(hold_of(&s.w, &home), Some(nudge), "its routine's hold is kept");
    blocked_everywhere(&mut s, &home, "a row from before, on its own message's turn");
    turn_ends(&mut s, &home);
    let member = s.w.member();
    follow_up(&mut s, &home, member, "the member");
    assert_eq!(hold_of(&s.w, &home), None, "the member's turn lets it go");
    never_held(&mut s, &home, "a row from before, once the member's turn takes it");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The messages members sent, as a transcript would have them, for
/// `thread.edit` to find the one edited.
#[derive(Clone, Default)]
struct Sent(std::sync::Arc<std::sync::Mutex<Vec<(ThreadId, u64, pill_record::Said)>>>);

impl pill_record::Transcripts for Sent {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<pill_record::Said> {
        self.0.lock().unwrap().iter().find(|(t, s, _)| t == thread && *s == seq).map(|(_, _, said)| said.clone())
    }
}

/// The member edits an earlier message of a Home thread while a workspace
/// routine's turn runs there: that turn is asked to stop, and until it
/// ends it is still the routine's. What it sends stays marked the
/// routine's run's, a helper it starts is that run's doing and held, and
/// it writes on no channel. The turn that takes the edited message is the
/// member's, and lets the hold go.
#[test]
fn an_edit_while_a_routines_turn_runs_keeps_that_turn_the_routines_until_it_ends() {
    let sent = Sent::default();
    let mut s = setup_on(World::with(pill_record::SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone()))));
    let peer = s.w.thread(None, "errands");
    let (home, _, nudge) = held_home(&mut s);
    sent.0.lock().unwrap().push((home.clone(), 2, pill_record::Said { member: s.w.owner.clone(), text: "Plan dinner".into(), at: None }));
    let running = row_of(&s.w, &home);
    assert_eq!(running.state, ThreadState::Running, "the premise: the routine's turn runs");
    assert_eq!(running.turn_routine, Some(nudge.clone()), "the premise: the routine's run's turn");
    let run = running.turn_routine_run.clone();
    assert!(run.is_some(), "the premise: the routine's run id is recorded");
    let run_of = |w: &World| w.store.find::<Run>(run.as_ref().unwrap().as_str()).unwrap().expect("the routine's run");
    let failures_of = |w: &World| w.store.find::<Routine>(nudge.as_str()).unwrap().expect("the routine").failures;
    let before = run_of(&s.w);
    let failures_before = failures_of(&s.w);

    let edited = s.w.ok(s.w.member(), Command::ThreadEdit(ThreadEdit { thread: home.clone(), message: 2, text: "Plan a picnic".into(), version: None }));
    assert_eq!(events_of(&edited.events, EventKind::ThreadInterruptAsked).len(), 1, "the premise: the running turn is asked to stop");

    // Stopping, the turn is still the routine's run's.
    let stopping = row_of(&s.w, &home);
    assert_eq!(stopping.state, ThreadState::Running);
    assert!(matches!(&stopping.turn_by, Some(Actor::Routine { routine }) if routine == &nudge), "{:?}", stopping.turn_by);
    assert_eq!(stopping.turn_routine, Some(nudge.clone()));
    assert_eq!(stopping.turn_routine_run, run);
    assert_eq!(hold_of(&s.w, &home), Some(nudge.clone()), "the stopping turn keeps its hold");
    assert_eq!(stopping.queued[0].text, "Plan a picnic", "the edited message heads the queue");
    // A channel write it tries is refused; what it hands on is the routine's.
    blocked_everywhere(&mut s, &home, "a workspace routine's turn stopping after an edit");
    hands_as(&mut s, &home, "Evening nudge", "a workspace routine's turn stopping after an edit");
    // A message it sends is marked the routine's run's.
    s.w.ok(World::agent(&home), Command::ThreadSend(ThreadText { thread: peer.clone(), text: "Is the parcel in?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let to_peer = row_of(&s.w, &peer).queued.last().cloned().expect("its message waits");
    assert_eq!(to_peer.from_routine, Some(nudge.clone()), "what the stopping turn sends is the routine's run's");
    // A helper it starts is that run's doing, and held.
    let helper = under(&mut s, &home, ParentAs::Helper, "Check the depot");
    assert_eq!(row_of(&s.w, &helper).from_routine_turn, Some(nudge.clone()), "a helper begun on the stopping turn is the routine's run's");
    assert_eq!(hold_of(&s.w, &helper), Some(nudge.clone()));
    blocked_everywhere(&mut s, &helper, "a helper begun on a stopping routine's turn");

    // It ends as the hub ends a turn asked to stop: interrupted, which
    // counts nothing against the routine's run.
    s.w.hub(Command::HubTurnEnd(TurnEnd { thread: home.clone(), turn: stopping.turn.clone(), how: HowEnded::Interrupted, reason: Some("the message it was for was edited".into()) })).unwrap();
    let ended = run_of(&s.w);
    assert_eq!((ended.result, ended.error), (before.result, before.error), "an interrupted turn leaves its run's result as it was");
    assert_eq!(failures_of(&s.w), failures_before, "an interrupted turn counts no failure against the routine");
    // Once it ends, the turn that takes the edited message is the member's.
    turn(&mut s, &home);
    let next = row_of(&s.w, &home);
    assert!(matches!(next.turn_by, Some(Actor::Member { .. })), "the edited message's turn is the member's: {:?}", next.turn_by);
    assert_eq!(next.turn_routine, None);
    assert_eq!(next.turn_routine_run, None);
    assert_eq!(hold_of(&s.w, &home), None, "the member's turn lets the hold go");
    never_held(&mut s, &home, "once the edited message's turn takes it");
}

/// Edited while no turn runs (the routine's turn ended), the thread is the
/// member's at once: nothing of the routine's is left to keep.
#[test]
fn an_edit_after_a_routines_turn_ended_is_the_members_at_once() {
    let sent = Sent::default();
    let mut s = setup_on(World::with(pill_record::SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone()))));
    let (home, _, nudge) = held_home(&mut s);
    turn_ends(&mut s, &home);
    assert_eq!(hold_of(&s.w, &home), Some(nudge), "the premise: held after the routine's turn");
    sent.0.lock().unwrap().push((home.clone(), 2, pill_record::Said { member: s.w.owner.clone(), text: "Plan dinner".into(), at: None }));
    s.w.ok(s.w.member(), Command::ThreadEdit(ThreadEdit { thread: home.clone(), message: 2, text: "Plan a picnic".into(), version: None }));
    let after = row_of(&s.w, &home);
    assert!(matches!(after.turn_by, Some(Actor::Member { .. })), "{:?}", after.turn_by);
    assert_eq!((after.turn_routine, after.turn_routine_run), (None, None));
    assert_eq!(hold_of(&s.w, &home), None, "the member's edit lets the hold go");
}
