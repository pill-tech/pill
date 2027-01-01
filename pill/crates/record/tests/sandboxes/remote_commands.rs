//! RC-1: remote commands on reachable machines. A thread at one place (a
//! cloud sandbox, another machine) runs a command on a machine of the
//! workspace unless the member turned remote commands off for it (they are
//! on by default); each such command is asked of the member unless his direct word or a
//! standing approval for that machine (scoped per project, or Home) covers
//! it; and every wall (Isolated VM, contact, read-only, reach, opt-in)
//! fails closed.
//!
//! Run with `cargo test -p pill-record --test sandboxes remote_commands::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::JobPull;
use pill_proto::*;
use pill_record::{RecordStore as _, SqliteStore};

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn configure(node: &NodeId, enabled: bool) -> Command {
    Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: node.clone(), enabled })
}

/// Remote commands on for `node`, said by the member (skipped when they
/// are already).
fn on(w: &mut World, node: &NodeId) {
    w.ok(w.member(), configure(node, true));
}

fn remote(thread: &ThreadId, node: &NodeId, command: &str) -> JobStart {
    JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: command.into(), place: None, sandbox: None, notify_on_end: None, node: Some(node.clone()), folder: None, if_allowed: false }
}

fn start(job: JobStart) -> Command {
    Command::JobStart(job)
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn always() -> AnswerValue {
    AnswerValue::Always { limits: Limits::default() }
}

fn kept_job(w: &World, ask: &AskId) -> JobStart {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// The hub's start of a yes: the job sent again as the member.
fn hub_starts(w: &mut World, ask: &Ask) -> Applied {
    let job = kept_job(w, &ask.id);
    let part = &ask.parts[0].id;
    let envelope = Envelope::new(format!("setting-approved:{}:{part}", ask.id), w.member(), Command::JobStart(job));
    w.store.apply(&envelope, w.now).expect("the hub starts the job on the yes")
}

fn jobs(w: &World) -> Vec<Job> {
    w.store.all::<Job>().unwrap()
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

fn remote_rules(w: &World) -> Vec<Rule> {
    w.store.all::<Rule>().unwrap().into_iter().filter(|r| r.state == RuleState::Active && r.standing().is_some_and(|s| s.gate.starts_with("job.remote:"))).collect()
}

fn not_allowed(rejected: Rejected) -> String {
    match rejected {
        Rejected::NotAllowed { reason } => reason,
        other => panic!("not refused as not allowed: {other:?}"),
    }
}

fn not_found(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::NotFound { .. })
}

/// What the asker was told, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The `Where` and `Folder` rows an ask's first part draws for its job.
fn where_and_folder(ask: &Ask) -> (Option<String>, Option<String>) {
    let row = |label: &str| {
        ask.parts[0].blocks.iter().find_map(|block| match block {
            ReviewBlock::Meta(meta) => meta.items.iter().find(|i| i.label == label).map(|i| i.value.clone()),
            _ => None,
        })
    };
    (row("Where"), row("Folder"))
}

fn standing_rule(scope: Scope, gate: String, limits: Limits) -> Command {
    Command::RuleAdd(RuleAdd {
        id: None,
        scope,
        role: None,
        text: "Commands on the Mac".into(),
        origin: None,
        kind: RuleKind::Standing { standing: Standing { gate, limits, per_thing: false, never: Vec::new(), notice_after_use: false } },
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    })
}

fn rule_edit(rule: &RuleId, gate: String, limits: Limits) -> Command {
    Command::RuleEdit(RuleEdit { rule: rule.clone(), text: None, origin: None, standing: Some(Standing { gate, limits, per_thing: false, never: Vec::new(), notice_after_use: false }), private: None })
}

/// The member's iMessage line, his assistant's, and the place contacts'
/// conversations run at.
pub(crate) fn imessage(w: &mut World) -> PlaceId {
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
    w.place("Guests", 4)
}

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The member writes on his line: his live assistant thread.
pub(crate) fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A trusted contact's conversation, at `place`.
pub(crate) fn contacts_conversation(w: &mut World, place: &PlaceId) -> ThreadId {
    let phone = "+15550177";
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", phone), "hi it's Maya", 1))).unwrap();
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone).expect("her request").id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place.clone())),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("her conversation").id
}

/// The next turn of `thread`, taking what waits for it.
fn next_turn(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    if let Some(head) = row.queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// The member's own message, taken by a turn of `thread`: its turn carries
/// his direct word.
fn his_turn(w: &mut World, thread: &ThreadId, text: &str) {
    let member = w.member();
    w.ok(member, send(thread, text));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ThreadState::Running, "the turn runs");
    if let Some(head) = row.queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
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
    thread
}

/// A thread pinned to `machine`'s place: wherever its turns run, that
/// machine is its own, so any other is remote to it.
fn pinned(w: &mut World, machine: &NodeId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(machine)).expect("the machine's place").id;
    let thread = w.thread(project, title);
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place) }));
    thread
}

/// Remote commands are on for a machine once it is paired. Turned off by
/// the member, a remote `job_start` is refused (never asked, never made)
/// with what would let it, on an agent's turn and on the member's own word
/// alike.
#[test]
fn remote_commands_are_on_by_default_and_off_refused_with_the_way_to_ask() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    assert!(node(&w, &mac).remote_commands, "on by default");
    w.ok(w.member(), configure(&mac, false));
    let cloud = pinned(&mut w, &studio, None, "On the studio");
    let before = asks(&w);
    let why = not_allowed(w.refused(World::agent(&cloud), start(remote(&cloud, &mac, "ls"))));
    assert!(why.contains("Remote commands are off on MacBook Pro"), "{why}");
    assert!(why.contains(&format!("node_remote_commands_configure(node: \"{mac}\", enabled: true)")), "{why}");
    assert!(why.contains("Places \u{2192} MacBook Pro"), "{why}");
    // On his own word too: the toggle is the member's, never a turn's.
    his_turn(&mut w, &cloud, "List my home folder on the Mac");
    let why = not_allowed(w.refused(World::agent(&cloud), start(remote(&cloud, &mac, "ls"))));
    assert!(why.contains("Remote commands are off"), "{why}");
    assert_eq!(asks(&w), before, "nothing was asked");
    assert!(jobs(&w).is_empty(), "nothing was made");
    // The member's own start is refused the same way.
    let why = not_allowed(w.refused(w.member(), start(remote(&cloud, &mac, "ls"))));
    assert!(why.contains("Remote commands are off"), "{why}");
}

/// `node_remote_commands_configure` from a thread is always asked of the
/// member, even on his own word (`hard_floor_always_asked`), in plain words
/// with no raw id; his yes turns them on. The member's own call applies at
/// once; set that way already, it is skipped.
#[test]
fn turning_remote_commands_on_is_always_asked_and_a_yes_turns_them_on() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), configure(&mac, false));
    let cloud = w.thread(None, "In the cloud");
    his_turn(&mut w, &cloud, "Turn on remote commands on my Mac");
    let ask = raised(&w.ok(World::agent(&cloud), configure(&mac, true)));
    assert!(!node(&w, &mac).remote_commands, "never applied on his word");
    assert_eq!(ask.title, "Allow remote commands and threads on MacBook Pro");
    assert!(ask.for_hive.is_none(), "the member's alone");
    let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!("{:?}", ask.parts[0].spec) };
    assert_eq!((before.as_str(), after.as_str()), ("Off", "On"));
    for words in [&ask.title, before, after] {
        assert!(!words.contains("nod_") && !words.contains("thr_"), "a raw id in the member's words: {words}");
    }
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(node(&w, &mac).remote_commands, "his yes turns them on");
    // The member's own: at once, and skipped when already so.
    assert!(matches!(w.ok(w.member(), configure(&mac, true)).output, Output::Skipped { .. }));
    let off = w.ok(w.member(), configure(&mac, false));
    assert!(matches!(off.output, Output::Done), "{:?}", off.output);
    assert!(off.events.iter().any(|e| e.kind == EventKind::NodeRemoteCommandsSet && e.detail["enabled"] == false));
    assert!(!node(&w, &mac).remote_commands);
    // Turning them off is asked of him too.
    on(&mut w, &mac);
    let ask = raised(&w.ok(World::agent(&cloud), configure(&mac, false)));
    assert_eq!(ask.title, "Turn off remote commands and threads on MacBook Pro");
}

/// A machine the thread does not reach (behind a sealed wall), one revoked,
/// and one not there are all refused as not there, for a job and for the
/// toggle alike: nothing tells one from another.
#[test]
fn a_machine_out_of_reach_revoked_or_missing_reads_as_not_there() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    // A sealed project's thread: the machine's place reaches only open work.
    let vault: CompartmentId = made(&w.ok(w.member(), serde_json::from_value(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).unwrap()));
    let client = w.project("Client A");
    w.ok(w.member(), Command::ProjectSetCompartment(serde_json::from_value(serde_json::json!({ "project": client, "compartment": vault })).unwrap()));
    let sealed = w.thread(Some(&client), "Behind the wall");
    let before = asks(&w);
    assert!(not_found(&w.refused(World::agent(&sealed), start(remote(&sealed, &mac, "ls")))));
    assert!(not_found(&w.refused(World::agent(&sealed), configure(&mac, false))));
    // Not there at all.
    let ghost = NodeId::parse("nod_01JD0000000000000000000099").unwrap();
    let cloud = w.thread(None, "In the cloud");
    assert!(not_found(&w.refused(World::agent(&cloud), start(remote(&cloud, &ghost, "ls")))));
    assert!(not_found(&w.refused(World::agent(&cloud), configure(&ghost, true))));
    // Revoked.
    let old = pair(&mut w, "Old laptop", 2);
    on(&mut w, &old);
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: old.clone() }));
    assert!(not_found(&w.refused(World::agent(&cloud), start(remote(&cloud, &old, "ls")))));
    assert_eq!(asks(&w), before, "nothing was asked");
    assert!(jobs(&w).is_empty());
}

/// A thread that runs in an Isolated VM runs nothing on a machine, its own
/// or another, and asks for no remote commands.
#[test]
fn a_thread_in_an_isolated_vm_is_hard_blocked() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &studio);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let boxed = w.thread(None, "Sandboxed");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: boxed.clone(), target: Some(format!("vm:{mac}").parse().unwrap()), continue_with: None }));
    let before = asks(&w);
    let why = not_allowed(w.refused(World::agent(&boxed), start(remote(&boxed, &studio, "ls"))));
    assert_eq!(why, "Commands for this thread run only in its Isolated VM");
    let why = not_allowed(w.refused(w.member(), start(remote(&boxed, &studio, "ls"))));
    assert_eq!(why, "Commands for this thread run only in its Isolated VM");
    assert!(not_allowed(w.refused(World::agent(&boxed), configure(&studio, false))).contains("Isolated VM"));
    assert_eq!(asks(&w), before);
    assert!(jobs(&w).is_empty());
}

/// A thread whose role only reads runs no command on another machine.
#[test]
fn a_thread_that_only_reads_runs_no_remote_command() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let web = w.project("Web");
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.reads_only = true;
    });
    let thread = w.thread_in(&web, &reader, "Reads");
    let why = not_allowed(w.refused(World::agent(&thread), start(remote(&thread, &mac, "ls"))));
    assert!(why.contains("only reads"), "{why}");
    assert!(jobs(&w).is_empty());
}

/// With remote commands on, a remote command is asked of the member
/// alone (never Hive), naming the machine, the thread and the folder in
/// plain words, under the machine's key so `always` may answer it. His yes
/// starts it on that machine, in that folder.
#[test]
fn a_remote_command_is_asked_of_the_member_and_a_yes_starts_it_there() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Deploy check");
    let mut job = remote(&worker, &mac, "git status");
    job.folder = Some("~/code/web".into());
    let ask = raised(&w.ok(World::agent(&worker), start(job)));
    assert!(ask.for_hive.is_none(), "Hive never approves a command on a machine");
    assert_eq!(ask.title, "Run a command on MacBook Pro for Deploy check");
    assert_eq!(ask.gate.as_deref(), Some(format!("job.remote:{mac}:{web}").as_str()));
    assert_eq!(ask.always_scope, Some(AlwaysScope::Project { project: web.clone() }));
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!() };
    assert!(after.contains("git status") && after.contains("In ~/code/web"), "{after}");
    assert!(!after.contains("nod_") && !ask.title.contains("nod_"));
    // What the card draws: the machine by its name, and the folder.
    assert_eq!(where_and_folder(&ask), (Some("MacBook Pro".to_owned()), Some("~/code/web".to_owned())));
    assert_eq!(kept_job(&w, &ask.id).node.as_ref(), Some(&mac));
    assert!(jobs(&w).is_empty(), "nothing runs before his yes");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_starts(&mut w, &ask);
    let made = jobs(&w);
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].node.as_ref(), made[0].folder.as_deref()), (Some(&mac), Some("~/code/web")));
    assert!(remote_rules(&w).is_empty(), "a yes makes no standing approval");
    // Another of the same is asked again.
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "git status"))).output, Output::Raised { .. }));
}

/// `always` on a remote command starts it and makes a standing approval
/// for that machine in the asking thread's project: the same project's
/// next command runs unasked (its use logged); another project's, and a
/// Home thread's, are still asked. Removing the rule, or turning remote
/// commands off, blocks again.
#[test]
fn always_makes_a_standing_approval_for_that_machine_and_project_alone() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let web = w.project("Web");
    let ops = w.project("Ops");
    let worker = w.thread(Some(&web), "Deploy check");
    let ask = raised(&w.ok(World::agent(&worker), start(remote(&worker, &mac, "uptime"))));
    w.ok(w.member(), answer(&ask, always()));
    let rules = remote_rules(&w);
    assert_eq!(rules.len(), 1, "one standing approval");
    let rule = &rules[0];
    assert_eq!(rule.scope, Scope::Project { project: web.clone() });
    assert_eq!(rule.standing().unwrap().gate, format!("job.remote:{mac}:{web}"));
    assert_eq!(w.ask(&ask.id).parts[0].answer.as_ref().map(|a| a.value.clone()), Some(always()), "kept as given: `always`");
    let told = told(&w, &worker);
    assert!(told.contains("yes, and from now on without asking, so the job starts as"), "{told}");
    hub_starts(&mut w, &ask);
    assert_eq!(jobs(&w).len(), 1);

    // The same project's next command runs at once, on that machine.
    let again = w.ok(World::agent(&worker), start(remote(&worker, &mac, "df -h")));
    assert!(matches!(again.output, Output::Created { .. }), "{:?}", again.output);
    assert!(again.events.iter().any(|e| e.kind == EventKind::RuleUsed));
    assert_eq!(jobs(&w).iter().filter(|j| j.node.as_ref() == Some(&mac)).count(), 2);
    let sibling = w.thread(Some(&web), "Another of Web's");
    assert!(matches!(w.ok(World::agent(&sibling), start(remote(&sibling, &mac, "ls"))).output, Output::Created { .. }));

    // Another project's, and a Home thread's, are asked.
    let other = w.thread(Some(&ops), "Ops check");
    assert!(matches!(w.ok(World::agent(&other), start(remote(&other, &mac, "ls"))).output, Output::Raised { .. }));
    let home = w.thread(None, "At home");
    assert!(matches!(w.ok(World::agent(&home), start(remote(&home, &mac, "ls"))).output, Output::Raised { .. }));

    // Removed, it asks again.
    w.ok(w.member(), Command::RuleRemove(OnRule { rule: rule.id.clone() }));
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "ls"))).output, Output::Raised { .. }));
}

/// A Home thread's `always` holds for Home threads alone (`-`), never a
/// project's; turned off, the machine refuses even what a rule covers.
#[test]
fn a_home_standing_approval_never_bleeds_into_projects_and_off_still_refuses() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    let ask = raised(&w.ok(World::agent(&home), start(remote(&home, &mac, "ls"))));
    assert_eq!(ask.gate.as_deref(), Some(format!("job.remote:{mac}:-").as_str()));
    assert_eq!(ask.always_scope, Some(AlwaysScope::Workspace));
    w.ok(w.member(), answer(&ask, always()));
    let rule = remote_rules(&w).pop().expect("the standing approval");
    assert_eq!(rule.scope, Scope::Workspace);
    assert!(matches!(w.ok(World::agent(&home), start(remote(&home, &mac, "ls"))).output, Output::Created { .. }));
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Web's");
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "ls"))).output, Output::Raised { .. }), "a Home rule never covers a project");
    // Off: refused, rule or not.
    w.ok(w.member(), configure(&mac, false));
    assert!(not_allowed(w.refused(World::agent(&home), start(remote(&home, &mac, "ls")))).contains("Remote commands are off"));
}

/// A command given secrets is asked every time, under no key (so `always`
/// is not offered), even where a standing approval covers the machine.
#[test]
fn a_command_given_secrets_is_always_asked() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    let ask = raised(&w.ok(World::agent(&home), start(remote(&home, &mac, "ls"))));
    w.ok(w.member(), answer(&ask, always()));
    let mut job = remote(&home, &mac, "gh pr list");
    job.secrets.insert("GH_TOKEN".into(), "github-token".into());
    let ask = raised(&w.ok(World::agent(&home), start(job)));
    assert_eq!(ask.gate, None, "no key: `always` is never offered for it");
    assert_eq!(ask.always_scope, None);
    let refused = w.refused(w.member(), answer(&ask, always()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

/// An `always` answer taken back before its command started takes the
/// standing approval with it.
#[test]
fn an_always_taken_back_takes_its_standing_approval_back() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    let ask = raised(&w.ok(World::agent(&home), start(remote(&home, &mac, "ls"))));
    w.ok(w.member(), answer(&ask, always()));
    assert_eq!(remote_rules(&w).len(), 1);
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.id.clone(), part: ask.parts[0].id.clone() }));
    assert!(remote_rules(&w).is_empty(), "taken back with the answer");
}

/// On the member's direct word, a remote command runs at once as him,
/// once remote commands are on: never asked.
#[test]
fn the_members_direct_word_runs_a_remote_command_at_once() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &mac);
    let cloud = pinned(&mut w, &studio, None, "On the studio");
    his_turn(&mut w, &cloud, "Check the disk on my Mac");
    let before = asks(&w);
    let applied = w.ok(World::agent(&cloud), start(remote(&cloud, &mac, "df -h")));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
    assert_eq!(asks(&w), before);
    let job = jobs(&w).pop().unwrap();
    assert_eq!(job.node.as_ref(), Some(&mac));
    assert!(job.directed_by.is_some());
}

/// A standing approval for remote commands is the member's own: a thread
/// never adds one itself, not on his word either; the member adds one from
/// Places or Rules with `rule.add`, held to the scope its key names, and a
/// new rule answers the open ask under its key in plain words.
#[test]
fn a_remote_standing_approval_is_added_by_the_member_in_its_own_scope() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let web = w.project("Web");
    let ops = w.project("Ops");
    let worker = w.thread(Some(&web), "Deploy check");
    let open = raised(&w.ok(World::agent(&worker), start(remote(&worker, &mac, "uptime"))));
    let rule_add = |scope: Scope, gate: String| {
        Command::RuleAdd(RuleAdd {
            id: None,
            scope,
            role: None,
            text: "Commands on the Mac".into(),
            origin: None,
            kind: RuleKind::Standing { standing: Standing { gate, limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        })
    };
    // Its key names Web: refused in Ops, and in the workspace.
    for scope in [Scope::Project { project: ops.clone() }, Scope::Workspace] {
        let refused = w.refused(w.member(), rule_add(scope, format!("job.remote:{mac}:{web}")));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
    // A thread never adds one.
    let refused = w.refused(World::agent(&worker), rule_add(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}")));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    assert!(remote_rules(&w).is_empty());
    // The member's own, in Web: the open ask is answered by it, in words.
    let added = w.ok(w.member(), rule_add(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}")));
    assert!(matches!(added.output, Output::Created { .. }));
    assert_eq!(w.ask(&open.id).state, AskState::Withdrawn);
    let row = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
    let told = row.queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(told.contains("running commands on MacBook Pro") && told.contains("call `job_start` again"), "{told}");
    assert!(!told.contains("job.remote") && !told.contains("nod_"), "no raw key in its words: {told}");
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "uptime"))).output, Output::Created { .. }));
    // A key for a machine not there is refused.
    let refused = w.refused(w.member(), rule_add(Scope::Workspace, "job.remote:nod_01JD0000000000000000000099:-".into()));
    assert!(not_found(&refused), "{refused:?}");
    // Not on his own word either.
    let studio = pair(&mut w, "Studio", 2);
    let talk = pinned(&mut w, &studio, Some(&web), "Talk");
    his_turn(&mut w, &talk, "Let yourself run commands on my Mac");
    let refused = w.refused(World::agent(&talk), rule_add(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}")));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
}

/// A thread that asks for an ask under a remote command's key itself is
/// refused: only the record raises one.
#[test]
fn a_thread_names_no_remote_key_as_its_own_asks_gate() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let home = w.thread(None, "At home");
    let raise: AskRaise = serde_json::from_value(serde_json::json!({
        "title": "Run things?",
        "gate": format!("job.remote:{mac}:-"),
        "parts": [{ "id": "p1", "kind": "approve", "action": "run", "does": "run things" }],
    }))
    .unwrap();
    let refused = w.refused(World::agent(&home), Command::AskRaise(raise));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

/// A job on its thread's own machine is no remote command: it needs no
/// opt-in and is asked as before. `node` and `folder` are refused with
/// `sandbox`, a relative folder is refused, and `place` naming another
/// machine than `node` is refused.
#[test]
fn a_job_on_its_own_machine_is_as_before_and_odd_fields_are_refused() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let local = thread_on(&mut w, &mac, None, "On the Mac");
    let ask = raised(&w.ok(World::agent(&local), start(remote(&local, &mac, "ls"))));
    assert_eq!(ask.gate, None, "a local job is asked as before");
    assert_eq!(ask.title, "Run a command for On the Mac");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_starts(&mut w, &ask);
    assert_eq!(jobs(&w).pop().unwrap().node, None, "it runs where its thread runs");
    // `node` and `folder` with a sandbox.
    let mut boxed = remote(&local, &studio, "ls");
    boxed.sandbox = Some(JobSandbox::default());
    assert!(matches!(w.refused(w.member(), start(boxed)), Rejected::Invalid { .. }));
    // A relative folder.
    let mut odd = remote(&local, &mac, "ls");
    odd.folder = Some("code/web".into());
    assert!(matches!(w.refused(World::agent(&local), start(odd)), Rejected::Invalid { .. }));
    // `place` on another machine than `node`.
    on(&mut w, &studio);
    let mac_place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).unwrap().id;
    let cloud = w.thread(None, "In the cloud");
    let mut both = remote(&cloud, &studio, "ls");
    both.place = Some(mac_place);
    assert!(matches!(w.refused(World::agent(&cloud), start(both)), Rejected::Invalid { .. }));
    // `place` alone never makes a remote command (#38916): only `node`
    // does. A thread that has run nowhere yet naming another machine's
    // place, one that takes remote commands even, is asked as a job of its
    // own (the hub checks again where it runs), no remote command.
    let studio_place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
    let mut by_place = remote(&cloud, &studio, "ls");
    by_place.node = None;
    by_place.place = Some(studio_place.clone());
    let ask = raised(&w.ok(World::agent(&cloud), start(by_place)));
    assert_eq!(ask.gate, None, "asked as its own job, no remote command");
    assert_eq!(kept_job(&w, &ask.id).node, None, "no machine named");
    // A thread on a machine naming another's place is refused up front,
    // with nobody asked and no job made.
    let mut elsewhere = remote(&local, &studio, "ls");
    elsewhere.node = None;
    elsewhere.place = Some(studio_place);
    let before = (asks(&w), jobs(&w).len());
    match w.refused(World::agent(&local), start(elsewhere)) {
        Rejected::Conflict { reason } => assert!(reason.starts_with("A non-sandbox job runs only on its thread's own machine"), "{reason}"),
        other => panic!("refused as #38916's conflict: {other:?}"),
    }
    assert_eq!((asks(&w), jobs(&w).len()), before, "nobody asked, no job made");
}

/// The places' targets say which machines take remote commands.
#[test]
fn a_machine_says_whether_it_takes_remote_commands() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let wire = serde_json::to_value(node(&w, &mac)).unwrap();
    assert_eq!(wire["remote_commands"], true);
    w.ok(w.member(), configure(&mac, false));
    let off = serde_json::to_value(node(&w, &mac)).unwrap();
    assert_eq!(off["remote_commands"], false, "an off is always written");
    assert!(!serde_json::from_value::<Node>(off).unwrap().remote_commands);
    // An older row, which says nothing, reads as on.
    let mut old = wire.clone();
    old.as_object_mut().unwrap().remove("remote_commands");
    assert!(serde_json::from_value::<Node>(old).unwrap().remote_commands);
}

/// A record kept in a file of its own, opened as each build would.
struct OnDisk {
    dir: std::path::PathBuf,
}

impl OnDisk {
    fn new(name: &str) -> OnDisk {
        let dir = std::env::temp_dir().join(format!("pill-record-resend-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        OnDisk { dir }
    }

    fn path(&self) -> std::path::PathBuf {
        self.dir.join("record.db")
    }

    fn open(&self) -> SqliteStore {
        SqliteStore::open(self.path()).unwrap()
    }

    fn raw(&self, sql: &str) {
        rusqlite::Connection::open(self.path()).unwrap().execute(sql, []).unwrap();
    }

    /// The rows as a build from before an off was always written left them:
    /// an off said nothing, and nor did a machine never turned either way.
    fn before_said(&self) {
        self.raw("UPDATE r_node SET body = json_remove(body, '$.remote_commands', '$.remote_commands_sent')");
    }

    /// The rows as the build that turned the default on left them once it had
    /// opened such a record: the off written, at the revision the row had.
    fn opened_with_the_new_default(&self, off: &NodeId) {
        self.before_said();
        self.raw(&format!("UPDATE r_node SET body = json_set(body, '$.remote_commands', json('false')) WHERE id = '{off}'"));
    }

    /// Two machines, one never turned either way and one the member turned
    /// off, and the revision a device caught up to.
    fn machines(&self) -> (NodeId, NodeId, Revision) {
        let mut w = World::with(self.open());
        let (never, off) = (pair(&mut w, "Studio", 1), pair(&mut w, "MacBook Pro", 2));
        w.ok(w.member(), configure(&off, false));
        w.store.tick(w.now).unwrap();
        (never, off, w.store.revision())
    }
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a device that caught up to `since` is sent of the machines, as it
/// goes over the wire.
fn caught_up(store: &SqliteStore, since: Revision) -> std::collections::BTreeMap<String, serde_json::Value> {
    let collection = SyncCollection::ALL.iter().copied().find(|c| c.kinds().contains(&RowKind::Node)).expect("machines are synced");
    let changes = store.changes_since(collection, since).unwrap();
    changes
        .into_iter()
        .filter_map(|change| match change {
            Change::Put { row: AnyRow::Node(node) } => Some((node.id.to_string(), serde_json::to_value(&node).unwrap()["remote_commands"].clone())),
            _ => None,
        })
        .collect()
}

fn resent(events: &[Event]) -> Vec<(String, bool)> {
    let mut of: Vec<_> = events.iter().filter(|e| e.kind == EventKind::NodeRemoteCommandsResent).map(|e| (e.row.id.clone(), e.detail["enabled"].as_bool().unwrap())).collect();
    of.sort();
    of
}

/// Opens the record as this build, twice: the first sends both machines
/// again, each saying its setting; the second sends nothing.
fn sent_again_once(disk: &OnDisk, never: &NodeId, off: &NodeId, since: Revision) {
    let said = std::collections::BTreeMap::from([(never.to_string(), serde_json::json!(true)), (off.to_string(), serde_json::json!(false))]);
    let mut store = disk.open();
    assert_eq!(caught_up(&store, since), Default::default(), "the premise: opening alone tells a device nothing");
    let events = store.tick(START + MINUTE).unwrap();
    let mut both = vec![(never.to_string(), true), (off.to_string(), false)];
    both.sort();
    assert_eq!(resent(&events), both);
    assert_eq!(caught_up(&store, since), said, "a device catching up is told both, in words");
    let at = store.revision();
    assert!(at > since);
    for id in [never, off] {
        assert_eq!(store.find::<Node>(id.as_str()).unwrap().unwrap().rev, at, "the row's revision is the record's, never ahead of it");
    }
    assert!(resent(&store.tick(START + 2 * MINUTE).unwrap()).is_empty(), "once while it is open");
    drop(store);
    for again in 0..2 {
        let mut store = disk.open();
        assert!(store.revision() >= at, "the revision outlives a restart");
        assert!(resent(&store.tick(START + HOUR).unwrap()).is_empty(), "restart {again}");
        assert_eq!(caught_up(&store, at), Default::default(), "restart {again}: no revision moved");
    }
}

/// A hub upgraded from before an off was always written: a device's copy of
/// each machine leaves the setting out, and reads as off, until it is sent
/// again.
#[test]
fn an_upgraded_record_sends_its_machines_again_once_saying_their_setting() {
    let disk = OnDisk::new("upgraded");
    let (never, off, since) = disk.machines();
    disk.before_said();
    sent_again_once(&disk, &never, &off, since);
}

/// So does one that opened already on the build that turned the default on,
/// which wrote the offs and moved no revision.
#[test]
fn a_record_opened_already_with_the_new_default_still_sends_its_machines_again_once() {
    let disk = OnDisk::new("opened-already");
    let (never, off, since) = disk.machines();
    disk.opened_with_the_new_default(&off);
    sent_again_once(&disk, &never, &off, since);
}

/// A machine paired since says its setting from its first revision, so it
/// is never sent again; one revoked or a provider's sandbox is no machine,
/// and is left alone. A row an older build wrote again after (a rollback)
/// leaves the setting out once more, and is sent again.
#[test]
fn only_a_machine_whose_row_may_leave_its_setting_out_is_sent_again() {
    let disk = OnDisk::new("which");
    let (never, off, since) = disk.machines();
    let mut store = disk.open();
    assert!(resent(&store.tick(START + MINUTE).unwrap()).is_empty(), "paired since");
    assert_eq!(caught_up(&store, since), Default::default());
    drop(store);

    disk.before_said();
    disk.raw(&format!("UPDATE r_node SET body = json_set(body, '$.revoked', json('true')) WHERE id = '{off}'"));
    let mut store = disk.open();
    assert_eq!(resent(&store.tick(START + MINUTE).unwrap()), [(never.to_string(), true)], "a revoked one is left alone");
    drop(store);
    disk.raw(&format!("UPDATE r_node SET body = json_set(body, '$.sandbox', 'sbx_01M97EWDP5QCEZDEZM20FGYDE0') WHERE id = '{never}'"));
    disk.before_said();
    assert!(resent(&disk.open().tick(START + MINUTE).unwrap()).is_empty(), "a sandbox is left alone");

    let disk = OnDisk::new("rolled-back");
    let (never, off, since) = disk.machines();
    disk.before_said();
    sent_again_once(&disk, &never, &off, since);
    let since = disk.open().revision();
    disk.before_said();
    sent_again_once(&disk, &never, &off, since);
}


// ------------------------------------------------ Step 4: Review 1 fixes

/// P1-1: a thread on the member's word never turns another standing
/// approval into one for remote commands, nor loosens one (`rule.edit`):
/// only the member does.
#[test]
fn a_thread_on_his_word_never_turns_or_loosens_a_rule_into_a_remote_approval() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &mac);
    let web = w.project("Web");
    let in_web = Scope::Project { project: web.clone() };
    let deploys: RuleId = made(&w.ok(w.member(), standing_rule(in_web.clone(), "deploys".into(), Limits::default())));
    let talk = pinned(&mut w, &studio, Some(&web), "Talk");
    let sibling = w.thread(Some(&web), "Another of Web's");
    his_turn(&mut w, &talk, "Let yourself run commands on my Mac");
    // Turned into one: refused.
    let refused = w.refused(World::agent(&talk), rule_edit(&deploys, format!("job.remote:{mac}:{web}"), Limits::default()));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    assert!(remote_rules(&w).is_empty());
    assert!(matches!(w.ok(World::agent(&sibling), start(remote(&sibling, &mac, "ls"))).output, Output::Raised { .. }), "still asked");
    // Loosened: refused, its limits kept.
    let gap = Limits { min_gap: Some(3_600_000), ..Limits::default() };
    let theirs: RuleId = made(&w.ok(w.member(), standing_rule(in_web.clone(), format!("job.remote:{mac}:{web}"), gap.clone())));
    let refused = w.refused(World::agent(&talk), rule_edit(&theirs, format!("job.remote:{mac}:{web}"), Limits::default()));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    // Nor pointed elsewhere, nor turned back into another gate.
    let refused = w.refused(World::agent(&talk), rule_edit(&theirs, "deploys".into(), Limits::default()));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    let kept = w.store.find::<Rule>(theirs.as_str()).unwrap().unwrap();
    assert_eq!(kept.standing().map(|s| (s.gate.clone(), s.limits.clone())), Some((format!("job.remote:{mac}:{web}"), gap)));
    // The member's own edit stands.
    w.ok(w.member(), rule_edit(&theirs, format!("job.remote:{mac}:{web}"), Limits::default()));
    // Another standing approval he told it to change is asked of him, never
    // changed on his word.
    raised(&w.ok(World::agent(&talk), rule_edit(&deploys, "deploys".into(), Limits { min_gap: Some(60_000), ..Limits::default() })));
    let kept = w.store.find::<Rule>(deploys.as_str()).unwrap().unwrap();
    assert_eq!(kept.standing().map(|s| s.limits.min_gap), Some(None), "unchanged until his yes");
}

/// P1-2: a caller in an Isolated VM starts no remote command for a thread
/// outside it it answers for (its Hive's worker), on an agent's turn and on
/// the member's word alike.
#[test]
fn a_caller_in_an_isolated_vm_starts_no_remote_command_for_another_thread() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &studio);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Deploy check");
    let hive = w.hive(&web);
    // Outside the VM, the Hive's call for its worker is asked as any.
    assert!(matches!(w.ok(World::agent(&hive), start(remote(&worker, &studio, "ls"))).output, Output::Raised { .. }));
    let before = asks(&w);
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: hive.clone(), target: Some(format!("vm:{mac}").parse().unwrap()), continue_with: None }));
    let why = not_allowed(w.refused(World::agent(&hive), start(remote(&worker, &studio, "ls"))));
    assert_eq!(why, "Commands for this thread run only in its Isolated VM");
    // On the member's own word too.
    w.ok(w.member(), send(&hive, "Check the studio"));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let why = not_allowed(w.refused(World::agent(&hive), start(remote(&worker, &studio, "ls"))));
    assert_eq!(why, "Commands for this thread run only in its Isolated VM");
    // And with a standing approval for the project.
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{studio}:{web}"), Limits::default()));
    let why = not_allowed(w.refused(World::agent(&hive), start(remote(&worker, &studio, "ls"))));
    assert_eq!(why, "Commands for this thread run only in its Isolated VM");
    assert_eq!(asks(&w), before, "nothing was asked");
    assert!(jobs(&w).is_empty(), "nothing ran");
}

/// A thread in a cloud sandbox (its target a provider's sandbox, not an
/// Isolated VM) is what remote commands are for: it asks for them to be
/// turned on, and runs one once they are.
#[test]
fn a_cloud_sandbox_thread_asks_for_remote_commands_and_runs_one() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-cloud".into(),
            name: Some("Cloud".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let cloud = w.thread(None, "In the cloud");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: cloud.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    w.ok(w.member(), configure(&mac, false));
    let ask = raised(&w.ok(World::agent(&cloud), configure(&mac, true)));
    assert_eq!(ask.title, "Allow remote commands and threads on MacBook Pro");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let ask = raised(&w.ok(World::agent(&cloud), start(remote(&cloud, &mac, "uptime"))));
    assert_eq!(ask.title, "Run a command on MacBook Pro for In the cloud");
    assert_eq!(where_and_folder(&ask), (Some("MacBook Pro".to_owned()), Some("Home folder".to_owned())));
}

/// P2-5: a remote command keeps its machine on the ask, so `always` on it
/// is taken: the job starts there, the standing approval is made, and the
/// next one runs unasked. Named by `node`: a `place` never moves a job
/// (#38916), and `job_start` takes a place's id as its `node`
/// (`hub::tools::job_node_named`).
#[test]
fn a_remote_command_named_by_node_takes_always() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    let ask = raised(&w.ok(World::agent(&home), start(remote(&home, &mac, "uptime"))));
    assert_eq!(ask.gate.as_deref(), Some(format!("job.remote:{mac}:-").as_str()));
    assert_eq!(kept_job(&w, &ask.id).node.as_ref(), Some(&mac), "its machine kept by id");
    assert_eq!(where_and_folder(&ask).0.as_deref(), Some("MacBook Pro"));
    w.ok(w.member(), answer(&ask, always()));
    assert_eq!(remote_rules(&w).len(), 1, "the standing approval is made");
    hub_starts(&mut w, &ask);
    assert_eq!(jobs(&w).pop().unwrap().node.as_ref(), Some(&mac));
    // The next one on that machine runs unasked.
    assert!(matches!(w.ok(World::agent(&home), start(remote(&home, &mac, "df -h"))).output, Output::Created { .. }));
}

/// P2-2: no project gate, and no ask a thread raises, names a remote
/// command's key (nor a send's): `always` on it could make that standing
/// approval.
#[test]
fn a_remote_key_is_no_projects_gate_nor_any_asks_but_the_records() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let web = w.project("Web");
    let mut gates = default_gates();
    gates.push(Gate { name: format!("job.remote:{mac}:{web}"), decides: Decides::Ask { member: None } });
    let refused = w.refused(w.member(), Command::ProjectSetGates(ProjectSetGates { project: web.clone(), gates }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let mut gates = default_gates();
    gates.push(Gate { name: "channel.send:imessage:x:-".into(), decides: Decides::Ask { member: None } });
    assert!(matches!(w.refused(w.member(), Command::ProjectSetGates(ProjectSetGates { project: web.clone(), gates })), Rejected::Invalid { .. }));
    // An item's ask under the key is refused too.
    let outcome = w.outcome(&web, "Ship");
    let worker = w.thread(Some(&web), "Worker");
    let (item, _) = w.file(World::agent(&worker), item_under(&outcome, "Deploy"));
    let raise: AskRaise = serde_json::from_value(serde_json::json!({
        "item": item,
        "title": "Run things?",
        "gate": format!("job.remote:{mac}:{web}"),
        "parts": [{ "id": "p1", "kind": "approve", "action": "run", "does": "run things" }],
    }))
    .unwrap();
    assert!(matches!(w.refused(World::agent(&worker), Command::AskRaise(raise)), Rejected::Invalid { .. }));
    assert!(remote_rules(&w).is_empty());
}

/// N2: the owner's assistant thread never says yes to turning a machine's
/// remote commands on: the member's own.
#[test]
fn the_owners_assistant_never_turns_remote_commands_on() {
    let mut w = World::new();
    imessage(&mut w);
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), configure(&mac, false));
    let home = w.thread(None, "At home");
    let assistant = owners_assistant(&mut w);
    let ask = raised(&w.ok(World::agent(&home), configure(&mac, true)));
    let refused = w.refused(World::agent(&assistant), answer(&ask, AnswerValue::Yes));
    assert!(matches!(&refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(!node(&w, &mac).remote_commands);
    assert!(pill_proto::member_answers_alone(&configure(&mac, true)));
}

/// N3: a one-time yes to a remote command runs that one: the asker's next
/// turn carries no word of the member's on from it, so its next remote
/// command is asked again.
#[test]
fn a_yes_to_one_remote_command_carries_no_word_to_the_next() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &mac);
    let cloud = pinned(&mut w, &studio, None, "On the studio");
    let ask = raised(&w.ok(World::agent(&cloud), start(remote(&cloud, &mac, "uptime"))));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_starts(&mut w, &ask);
    let started = jobs(&w).pop().unwrap();
    assert!(started.directed_by.is_none(), "{:?}", started.directed_by);
    next_turn(&mut w, &cloud);
    let row = w.store.find::<Thread>(cloud.as_str()).unwrap().unwrap();
    assert!(row.directed_by.is_none(), "{:?}", row.directed_by);
    assert!(matches!(w.ok(World::agent(&cloud), start(remote(&cloud, &mac, "df -h"))).output, Output::Raised { .. }), "asked again");
}

/// P2-6: a contact's conversation runs no command on another machine: not
/// for itself, and the member's own start for it is refused too.
#[test]
fn a_contacts_conversation_runs_no_remote_command() {
    let mut w = World::new();
    let place = imessage(&mut w);
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let maya = contacts_conversation(&mut w, &place);
    let before = asks(&w);
    assert!(!matches!(w.send(World::agent(&maya), start(remote(&maya, &mac, "ls"))).map(|a| a.output), Ok(Output::Raised { .. } | Output::Created { .. })), "refused");
    let why = not_allowed(w.refused(w.member(), start(remote(&maya, &mac, "ls"))));
    assert!(why.contains("contact's conversation"), "{why}");
    // Nor asks for them.
    assert!(w.send(World::agent(&maya), configure(&mac, false)).is_err());
    assert_eq!(asks(&w), before);
    assert!(jobs(&w).is_empty());
}

/// P2-6: a routine's run is never covered by a standing approval, and its
/// ask names no key (so `always` is never offered for it).
#[test]
fn a_routines_run_is_asked_every_time() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let web = w.project("Web");
    // A worker started before any routine runs (never on a routine's turn).
    let worker = w.thread(Some(&web), "Worker");
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}"), Limits::default()));
    let (_, run) = nightly_run(&mut w, &web);
    let ask = raised(&w.ok(World::agent(&run), start(remote(&run, &mac, "uptime"))));
    assert_eq!(ask.gate, None, "no key: `always` is never offered");
    assert_eq!(ask.always_scope, None);
    assert!(matches!(w.refused(w.member(), answer(&ask, always())), Rejected::Invalid { .. }));
    // A worker of the same project runs unasked under the approval.
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "uptime"))).output, Output::Created { .. }));
}

/// A routine of `project` run once, with the thread its run opened.
fn nightly_run(w: &mut World, project: &ProjectId) -> (RoutineId, ThreadId) {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: project.clone() },
        name: "Nightly".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Check the Mac.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let nightly: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: nightly.clone() }));
    let run = w.store.all::<Thread>().unwrap().into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == &nightly)).expect("its thread").id;
    (nightly, run)
}

/// Why a job was asked first: as the record keeps it for the thread that
/// asked (`setting.asked`'s `why`), and the same in the ask's `Why` row, as
/// a sentence, beside the command word for word.
fn why_asked(applied: &Applied) -> String {
    let ask = raised(applied);
    let said = events_of(&applied.events, EventKind::SettingAsked);
    assert_eq!(said.len(), 1, "{:?}", applied.events);
    let why = said[0].detail["why"].as_str().unwrap_or_else(|| panic!("no reason kept: {}", said[0].detail)).to_owned();
    let blocks = &ask.parts[0].blocks;
    let shown = blocks.iter().find_map(|block| match block {
        ReviewBlock::Meta(meta) => meta.items.iter().find(|i| i.label == "Why").map(|i| i.value.clone()),
        _ => None,
    });
    let sentence = format!("{}{}", why[..1].to_uppercase(), &why[1..]);
    assert_eq!(shown, Some(sentence), "{blocks:?}");
    assert!(matches!(&blocks[0], ReviewBlock::Code(code) if code.title == "The command" && code.path == "command.sh"), "{blocks:?}");
    why
}

/// The report this fixes: a worker on a turn of its own runs commands on
/// the Mac under the project's standing approval; a routine's thread then
/// asks it a question, waiting for the answer or not. Its turn goes on as
/// it was, unasked. The turn that takes the question is the run's: asked
/// each time, saying so and naming no routine.
#[test]
fn a_routines_question_never_takes_a_running_turns_standing_approval() {
    for blocking in [false, true] {
        let mut w = World::new();
        let mac = pair(&mut w, "MacBook Pro", 1);
        let studio = pair(&mut w, "Studio", 2);
        let web = w.project("Web");
        let worker = pinned(&mut w, &studio, Some(&web), "Worker");
        w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}"), Limits::default()));
        let (nightly, run) = nightly_run(&mut w, &web);
        next_turn(&mut w, &run);
        next_turn(&mut w, &worker);
        let row = |w: &World| w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
        assert!(row(&w).state == ThreadState::Running && row(&w).directed_by.is_none(), "the premise: a turn on no word of the member's");
        let runs = |w: &mut World, command: &str| {
            let ran = w.ok(World::agent(&worker), start(remote(&worker, &mac, command)));
            assert!(matches!(ran.output, Output::Created { .. }), "blocking {blocking}, `{command}`: {:?}", ran.output);
        };
        runs(&mut w, "uptime");

        w.ok(World::agent(&run), Command::ThreadAskPeer(ThreadAskPeer { thread: worker.clone(), text: "Is the Mac up?".into(), blocking, wait: None }));
        assert_eq!(row(&w).turn_routine, None);
        assert_eq!(row(&w).queued.iter().map(|m| m.from_routine.as_ref()).collect::<Vec<_>>(), [Some(&nightly)]);
        runs(&mut w, "ps");
        assert_eq!(asks(&w), 0, "nothing was asked");

        w.hub(Command::HubTurnEnded(OnThread { thread: worker.clone() })).unwrap();
        next_turn(&mut w, &worker);
        assert_eq!(row(&w).turn_routine.as_ref(), Some(&nightly), "the turn that takes the question is the run's");
        let sent = w.ok(World::agent(&worker), start(remote(&worker, &mac, "ps")));
        assert_eq!(why_asked(&sent), "this turn is running on behalf of a routine, so standing approvals for remote commands do not apply");
        let ask = raised(&sent);
        assert_eq!((&ask.gate, w.ask(&ask.id).from_routine.as_ref()), (&None, Some(&nightly)));
    }
}

/// Every reason a command on another machine is asked for is said, to the
/// thread and on the ask, in words that name nothing.
#[test]
fn a_remote_command_asked_says_why() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    let mut said = Vec::new();
    let mut why = |w: &mut World, by: &ThreadId, job: JobStart| {
        let why = why_asked(&w.ok(World::agent(by), start(job)));
        said.push(why.clone());
        why
    };
    const NONE: &str = "no active standing approval covers remote commands on this machine for this scope (the member answering Always allows future commands)";
    const LIMITS: &str = "the standing approval for remote commands on this machine is currently within its rate limit or outside its allowed window";
    assert_eq!(why(&mut w, &worker, remote(&worker, &mac, "ls")), NONE);

    // Too soon after the last, and used as often as it allows.
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}"), Limits { min_gap: Some(60_000), ..Limits::default() }));
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{studio}:{web}"), Limits { at_most: Some(AtMost { count: 1, period: 3_600_000 }), ..Limits::default() }));
    for machine in [&mac, &studio] {
        assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, machine, "ls"))).output, Output::Created { .. }));
        assert_eq!(why(&mut w, &worker, remote(&worker, machine, "ls -a")), LIMITS);
    }
    w.pass(60_001);
    assert!(matches!(w.ok(World::agent(&worker), start(remote(&worker, &mac, "ls -l"))).output, Output::Created { .. }), "the gap is over");

    // Given secrets, whatever covers it.
    w.pass(60_001);
    let mut keyed = remote(&worker, &mac, "gh pr list");
    keyed.secrets.insert("GH_TOKEN".into(), "github-token".into());
    assert_eq!(why(&mut w, &worker, keyed), "this command is given secrets, so each run requires approval");

    // Approvals that ask everything first.
    let wary = w.role("Wary", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.asks_first = Some(AsksFirst::Everything);
    });
    let careful = w.thread_in(&web, &wary, "Careful");
    assert_eq!(why(&mut w, &careful, remote(&careful, &mac, "ls")), "approvals for this thread ask before every command on a machine");

    let (nightly, run) = nightly_run(&mut w, &web);
    assert_eq!(why(&mut w, &run, remote(&run, &mac, "ls")), "this turn is running on behalf of a routine, so standing approvals for remote commands do not apply");

    for why in &said {
        for named in [nightly.as_str(), "Nightly", web.as_str(), "Web", mac.as_str(), "MacBook", studio.as_str(), "Studio", "github-token"] {
            assert!(!why.contains(named), "`{why}` names {named}");
        }
    }
}

/// So is every reason a command on the thread's own machine is asked for.
#[test]
fn a_local_command_asked_says_why() {
    let mut w = World::new();
    let web = w.project("Web");
    let role = |w: &mut World, name: &str, asks: AsksFirst| {
        w.role(name, |r| {
            r.scope = Scope::Project { project: web.clone() };
            r.asks_first = Some(asks);
        })
    };
    let why = |w: &mut World, by: &ThreadId| why_asked(&w.ok(World::agent(by), start(local(by, "ls"))));
    let worker = w.thread(Some(&web), "Worker");
    assert_eq!(why(&mut w, &worker), "this turn is not acting on a direct instruction from the member");
    for (name, asks, said) in [
        ("Careful", AsksFirst::Commands, "approvals for this thread ask before running commands"),
        ("Wary", AsksFirst::Everything, "approvals for this thread ask before every command on a machine"),
    ] {
        let role = role(&mut w, name, asks);
        let thread = w.thread_in(&web, &role, name);
        his_turn(&mut w, &thread, "Look around");
        assert_eq!(why(&mut w, &thread), said);
    }
    let (nightly, run) = nightly_run(&mut w, &web);
    let said = why(&mut w, &run);
    assert_eq!(said, "this turn is running on behalf of a routine, so commands on a machine require approval");
    assert!(!said.contains(nightly.as_str()) && !said.contains("Nightly"));
}

/// M2 and M4: a folder holding a control, bidi or invisible character is
/// refused (RC-1 Minor 2: a zero-width space or joiner, a word joiner, an
/// invisible operator, a byte order mark, a soft hyphen, an Arabic letter
/// mark),
/// and a machine paused or off takes no remote command.
#[test]
fn an_odd_folder_and_a_paused_machine_are_refused() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    for odd in ["/srv\nrm -rf ~", "/srv/\u{202E}gpj.exe", "/srv/\u{1b}[2J", "/srv/a\u{061C}b", "/srv/a\u{200B}b", "/srv/a\u{200D}b", "/srv/a\u{2060}b", "/srv/a\u{2061}b", "/srv/a\u{FEFF}b", "/srv/a\u{00AD}b", "/srv/a\u{2028}b", "/srv/a\u{2029}b", "/srv/a\u{E0041}b"] {
        let mut job = remote(&home, &mac, "ls");
        job.folder = Some(odd.into());
        assert!(matches!(w.refused(World::agent(&home), start(job)), Rejected::Invalid { .. }), "{odd:?}");
    }
    w.ok(w.member(), Command::NodePause(OnNode { node: mac.clone() }));
    let why = not_allowed(w.refused(World::agent(&home), start(remote(&home, &mac, "ls"))));
    assert!(why.contains("MacBook Pro is paused or off"), "{why}");
    assert!(jobs(&w).is_empty());
}


// ------------------------------------- Harden VM local jobs & Approve actions

const ISOLATED: &str = "Commands for this thread run only in its Isolated VM";

/// A job on its thread's own machine: no `node`, no `place`.
fn local(thread: &ThreadId, command: &str) -> JobStart {
    JobStart { secret_ask: None, node: None, ..remote(thread, &NodeId::parse("nod_01JD0000000000000000000099").unwrap(), command) }
}

/// The place the hub made for a machine.
fn place_of(w: &World, machine: &NodeId) -> Place {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(machine)).expect("the machine's place")
}

/// `machine` reports it can run Isolated VMs.
fn vm_on(w: &mut World, machine: &NodeId) {
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: machine.clone(), report })).unwrap();
}

/// The member moves `thread` into `machine`'s Isolated VM.
fn into_vm(w: &mut World, thread: &ThreadId, machine: &NodeId) {
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(format!("vm:{machine}").parse().unwrap()), continue_with: None }));
}

/// The workspace sends heavy jobs to a cloud sandbox provider.
fn heavy_jobs_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
}

fn json_command(value: serde_json::Value) -> Command {
    serde_json::from_value(value).unwrap()
}

fn refused_isolated(w: &mut World, by: &ThreadId, job: JobStart, what: &str) {
    match w.refused(World::agent(by), start(job)) {
        Rejected::NotAllowed { reason } => assert_eq!(reason, ISOLATED, "{what}"),
        other => panic!("{what}: not refused as the Isolated VM's: {other:?}"),
    }
}

/// Every job that touches a machine, for `worker`, which runs on
/// `machine` at `place`: a local one, one naming its own machine, one
/// naming its own place, and sandbox jobs that send a folder from it or
/// bring files back to it.
fn touching(worker: &ThreadId, machine: &NodeId, place: &PlaceId) -> Vec<(&'static str, JobStart)> {
    let plain = local(worker, "ls");
    let mut own_node = plain.clone();
    own_node.node = Some(machine.clone());
    let mut own_place = plain.clone();
    own_place.place = Some(place.clone());
    let mut uploads = plain.clone();
    uploads.sandbox = Some(JobSandbox { upload: true, ..JobSandbox::default() });
    let mut pulls = plain.clone();
    pulls.sandbox = Some(JobSandbox { upload: false, pull: Some(pill_proto::sandbox_jobs::JobPull { paths: vec!["dist".into()], to: None }), ..JobSandbox::default() });
    vec![("local", plain), ("own node", own_node), ("own place", own_place), ("sandbox sending a folder", uploads), ("sandbox bringing files back", pulls)]
}

/// O1: a caller in an Isolated VM starts nothing that touches a machine
/// for a thread outside it that it answers for (its Hive's worker): a
/// local job, one naming the worker's own machine or place, a sandbox job
/// sending a folder or bringing files back; on an agent's turn and on the
/// member's own word alike, never asked, never made. A cloud sandbox job
/// touching no machine is still its to start.
#[test]
fn a_caller_in_an_isolated_vm_starts_nothing_on_a_machine_for_another_thread() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &studio);
    vm_on(&mut w, &mac);
    heavy_jobs_provider(&mut w);
    let web = w.project("Web");
    let worker = thread_on(&mut w, &studio, Some(&web), "Worker");
    let studio_place = place_of(&w, &studio).id;
    let hive = w.hive(&web);
    // Outside the VM, the Hive's local job for its worker goes on as any.
    let baseline = w.send(World::agent(&hive), start(local(&worker, "ls")));
    assert!(matches!(baseline.as_ref().map(|a| &a.output), Ok(Output::Raised { .. } | Output::Created { .. })), "{baseline:?}");
    into_vm(&mut w, &hive, &mac);
    let before = (asks(&w), jobs(&w).len());
    // An agent's turn.
    for (what, job) in touching(&worker, &studio, &studio_place) {
        refused_isolated(&mut w, &hive, job, what);
    }
    assert_eq!((asks(&w), jobs(&w).len()), before, "nothing was asked, nothing made");
    // The member's own word, outside the VM first (the positive control):
    // his turn runs, is his, and carries his direct word; the Hive's local
    // job for its worker runs at once on it.
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: hive.clone(), target: None, continue_with: None }));
    his_turn(&mut w, &hive, "Check the worker's machine");
    let on_his_word = |w: &World| {
        let row = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap();
        assert_eq!(row.state, ThreadState::Running, "his turn runs");
        assert!(matches!(&row.turn_by, Some(Actor::Member { .. })), "his turn: {:?}", row.turn_by);
        assert!(row.directed_by.is_some(), "carrying his direct word");
    };
    on_his_word(&w);
    let control = w.ok(World::agent(&hive), start(local(&worker, "ls")));
    assert!(matches!(control.output, Output::Created { .. }), "outside the VM it runs on his word: {:?}", control.output);
    // Moved into the VM with his turn still running on his word: the same
    // jobs are refused as the thread's, before his word is weighed.
    into_vm(&mut w, &hive, &mac);
    on_his_word(&w);
    let before = (asks(&w), jobs(&w).len());
    for (what, job) in touching(&worker, &studio, &studio_place) {
        refused_isolated(&mut w, &hive, job, what);
    }
    assert_eq!((asks(&w), jobs(&w).len()), before, "nothing was asked, nothing made");
    // A cloud sandbox job that sends nothing and brings nothing back
    // touches no machine: still the Hive's to start for its worker.
    let mut cloud = local(&worker, "cargo test");
    cloud.sandbox = Some(JobSandbox { upload: false, ..JobSandbox::default() });
    let out = w.send(World::agent(&hive), start(cloud));
    assert!(matches!(out.as_ref().map(|a| &a.output), Ok(Output::Raised { .. } | Output::Created { .. })), "{out:?}");
}

/// O1, the thread's own: a thread in an Isolated VM starts nothing on its
/// own machine either, by `place` alone too; the member's own start of a
/// local job for a thread outside a VM is untouched by a VM elsewhere.
#[test]
fn a_thread_in_an_isolated_vm_runs_no_local_job_and_the_members_own_start_is_untouched() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    vm_on(&mut w, &mac);
    let boxed = thread_on(&mut w, &studio, None, "Boxed");
    let studio_place = place_of(&w, &studio).id;
    into_vm(&mut w, &boxed, &mac);
    for (what, job) in touching(&boxed, &studio, &studio_place) {
        refused_isolated(&mut w, &boxed, job, what);
    }
    let free = thread_on(&mut w, &studio, None, "Free");
    assert!(matches!(w.ok(w.member(), start(local(&free, "ls"))).output, Output::Created { .. }));
}

fn approve_part(id: &str, action: &str) -> NewPart {
    NewPart {
        id: Some(id.into()),
        spec: PartSpec::Approve { action: action.into(), does: "Runs it on the machine".into(), place: "The MacBook Pro".into(), undo: "Nothing to undo".into() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn approve_raise(gate: Option<&str>, action: &str) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        id: None,
        project: None,
        item: None,
        thread: None,
        to: None,
        title: "Go ahead?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: gate.map(str::to_owned),
        gates: Vec::new(),
        parts: vec![approve_part("p1", action)],
        together: false,
        brief: Brief { context: "The thread runs it once it is approved: a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn invalid(rejected: Rejected) -> String {
    match rejected {
        Rejected::Invalid { reason } => reason,
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// Standing approvals under a key Pill keeps for its own asks.
fn reserved_rules(w: &World) -> usize {
    w.store.all::<Rule>().unwrap().into_iter().filter(|r| r.standing().is_some_and(|s| s.gate.starts_with("job.remote:") || s.gate.starts_with("channel.send:"))).count()
}

/// O2: no thread's own ask names a key Pill keeps for its own asks (a
/// remote command's, a send's) as an approval's action, padded or not:
/// raised with a gate or none, or written in by `ask.update` (added or
/// rewritten). Any other action is as before.
#[test]
fn a_threads_own_ask_names_no_reserved_key_as_an_approvals_action() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let home = w.thread(None, "At home");
    let reserved = [format!("job.remote:{mac}:-"), format!("  job.remote:{mac}:-  "), "channel.send:imessage:con_01ARZ3NDEKTSV4RRFFQ69G5FAV:-".to_owned(), " channel.send:imessage:con_01ARZ3NDEKTSV4RRFFQ69G5FAV:- ".to_owned()];
    for action in &reserved {
        for gate in [Some("outside"), None] {
            let why = invalid(w.refused(World::agent(&home), approve_raise(gate, action)));
            assert!(why.contains("Pill keeps for its own asks"), "{action:?} {gate:?}: {why}");
        }
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing was raised");
    // The same ask with a plain action is raised.
    let ask: AskId = made(&w.ok(World::agent(&home), approve_raise(None, "Run the backup")));
    // Nor written in by an update: added, or rewriting a part.
    for action in &reserved {
        let added = json_command(serde_json::json!({ "name": "ask.update", "args": { "ask": ask, "reason": "One more step", "add_parts": [serde_json::to_value(approve_part("p2", action)).unwrap()] } }));
        assert!(invalid(w.refused(World::agent(&home), added)).contains("Pill keeps for its own asks"), "{action:?}");
        let replaced = json_command(serde_json::json!({ "name": "ask.update", "args": { "ask": ask, "reason": "Said better", "replace_parts": [serde_json::to_value(approve_part("p1", action)).unwrap()] } }));
        assert!(invalid(w.refused(World::agent(&home), replaced)).contains("Pill keeps for its own asks"), "{action:?}");
    }
    let kept = w.ask(&ask);
    assert_eq!(kept.parts.len(), 1);
    assert!(matches!(&kept.parts[0].spec, PartSpec::Approve { action, .. } if action == "Run the backup"));
    // A plain action is still written in.
    let fine = json_command(serde_json::json!({ "name": "ask.update", "args": { "ask": ask, "reason": "One more step", "add_parts": [serde_json::to_value(approve_part("p2", "Run the restore check")).unwrap()] } }));
    w.ok(World::agent(&home), fine);
    assert_eq!(reserved_rules(&w), 0);
}

/// O2, defence in depth: an ask no thread may raise now (one an older
/// record kept, or written around `ask.raise`) carrying a reserved key as
/// an approval's action makes no standing approval under it on `always`:
/// refused, the ask left open. A send the record raised still makes its
/// one recipient's standing approval on `always` (`channels.rs`,
/// `always` on a record-raised send).
#[test]
fn always_on_a_crafted_ask_naming_a_reserved_action_makes_no_standing_approval() {
    let dir = std::env::temp_dir().join(format!("pill-remote-commands-crafted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac = pair(&mut w, "MacBook Pro", 1);
    on(&mut w, &mac);
    let home = w.thread(None, "At home");
    for action in [format!("job.remote:{mac}:-"), "channel.send:imessage:con_01ARZ3NDEKTSV4RRFFQ69G5FAV:-".to_owned(), format!(" job.remote:{mac}:- ")] {
        let ask: AskId = made(&w.ok(World::agent(&home), approve_raise(Some("outside"), "Run the backup")));
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.action', ?1) WHERE id = ?2", rusqlite::params![action, ask.as_str()])
            .unwrap();
        let crafted = w.ask(&ask);
        assert!(!crafted.record_raised && matches!(&crafted.parts[0].spec, PartSpec::Approve { action: on, .. } if *on == action), "the premise");
        let refused = w.refused(w.member(), answer(&crafted, always()));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{action:?}: {refused:?}");
        assert_eq!(reserved_rules(&w), 0, "{action:?}: no standing approval under a reserved key");
        assert_eq!(w.ask(&ask).state, AskState::Open, "{action:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Clone, Copy, Debug)]
enum Moved {
    IntoVm,
    Reader,
    Sealed,
    Off,
    Paused,
    Revoked,
}

/// RC-1 Minor 1: a remote command asked before its walls moved (its thread
/// moved into an Isolated VM, made a reader, sealed off from the machine;
/// the machine turned off, paused or revoked): the member's `yes` or
/// `always` lapses the ask, starts nothing, and `always` makes no standing
/// approval. The thread is told the job did not start, never by the name
/// of a machine it no longer reaches.
#[test]
fn a_yes_or_always_after_the_walls_moved_lapses_and_makes_no_standing_approval() {
    for moved in [Moved::IntoVm, Moved::Reader, Moved::Sealed, Moved::Off, Moved::Paused, Moved::Revoked] {
        for value in [AnswerValue::Yes, always()] {
            let what = format!("{moved:?} / {value:?}");
            let mut w = World::new();
            let mac = pair(&mut w, "MacBook Pro", 1);
            let studio = pair(&mut w, "Studio", 2);
            on(&mut w, &mac);
            vm_on(&mut w, &studio);
            let web = w.project("Web");
            let writer = w.role("Writer", |r| r.scope = Scope::Project { project: web.clone() });
            let thread = w.thread_in(&web, &writer, "Deploy check");
            let ask = raised(&w.ok(World::agent(&thread), start(remote(&thread, &mac, "uptime"))));
            assert_eq!(ask.gate.as_deref(), Some(format!("job.remote:{mac}:{web}").as_str()), "{what}");
            match moved {
                Moved::IntoVm => into_vm(&mut w, &thread, &studio),
                Moved::Reader => {
                    w.ok(w.member(), json_command(serde_json::json!({ "name": "role.update", "args": { "role": writer, "reads_only": true } })));
                }
                Moved::Sealed => {
                    let vault: CompartmentId = made(&w.ok(w.member(), json_command(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } }))));
                    w.ok(w.member(), json_command(serde_json::json!({ "name": "project.set_compartment", "args": { "project": web, "compartment": vault } })));
                }
                Moved::Off => {
                    w.ok(w.member(), configure(&mac, false));
                }
                Moved::Paused => {
                    w.ok(w.member(), Command::NodePause(OnNode { node: mac.clone() }));
                }
                Moved::Revoked => {
                    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
                }
            }
            assert_eq!(w.ask(&ask.id).state, AskState::Open, "{what}: still open when answered");
            w.ok(w.member(), answer(&ask, value.clone()));
            let after = w.ask(&ask.id);
            assert_eq!(after.state, AskState::Withdrawn, "{what}: lapsed");
            assert!(after.parts[0].answer.as_ref().is_some_and(|a| a.used.is_some()), "{what}: the answer is spent");
            assert!(remote_rules(&w).is_empty(), "{what}: no standing approval");
            assert_eq!(reserved_rules(&w), 0, "{what}: none, active or not");
            assert!(jobs(&w).is_empty(), "{what}: nothing started");
            let told = told(&w, &thread);
            assert!(told.contains("did not start"), "{what}: {told}");
            if matches!(moved, Moved::Sealed | Moved::Revoked) {
                assert!(!told.contains("MacBook Pro"), "{what}: names no machine out of reach: {told}");
            }
        }
    }
}

/// RC-1 Minor 1, a job on a machine its Hive asked for a worker: the Hive
/// moved into an Isolated VM before the member's yes, the yes lapses the
/// ask and nothing starts.
#[test]
fn a_cross_thread_local_job_lapses_when_its_asker_moved_into_an_isolated_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    vm_on(&mut w, &mac);
    let web = w.project("Web");
    let worker = thread_on(&mut w, &studio, Some(&web), "Worker");
    let hive = w.hive(&web);
    let ask = raised(&w.ok(World::agent(&hive), start(local(&worker, "ls"))));
    assert_eq!(ask.gate, None, "a local job is asked under no key");
    into_vm(&mut w, &hive, &mac);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    assert!(jobs(&w).is_empty());
    assert!(told(&w, &hive).contains("did not start"), "{}", told(&w, &hive));
}

/// RC-2 #5 and #6: `always` on a remote command makes a standing approval
/// that reads in plain words (which machine, from where), never its key;
/// and revoking a machine removes every standing approval for it, its
/// project's and Home's, while another machine's stay.
#[test]
fn a_remote_standing_approval_reads_in_words_and_goes_with_its_revoked_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &mac);
    on(&mut w, &studio);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Deploy check");
    let home = w.thread(None, "At home");
    for (thread, machine) in [(&worker, &mac), (&home, &mac), (&home, &studio)] {
        let ask = raised(&w.ok(World::agent(thread), start(remote(thread, machine, "uptime"))));
        w.ok(w.member(), answer(&ask, always()));
    }
    let rules = remote_rules(&w);
    assert_eq!(rules.len(), 3);
    let by_gate = |gate: String| rules.iter().find(|r| r.standing().is_some_and(|s| s.gate == gate)).cloned().expect("the standing approval");
    let web_rule = by_gate(format!("job.remote:{mac}:{web}"));
    let home_rule = by_gate(format!("job.remote:{mac}:-"));
    let studio_rule = by_gate(format!("job.remote:{studio}:-"));
    assert_eq!(web_rule.text, "Allow running commands on MacBook Pro from threads in the project \u{201c}Web\u{201d}");
    assert_eq!(home_rule.text, "Allow running commands on MacBook Pro from threads outside a project");
    assert_eq!(studio_rule.text, "Allow running commands on Studio from threads outside a project");
    for rule in [&web_rule, &home_rule, &studio_rule] {
        assert_eq!(rule.origin.words, rule.text);
        for words in [&rule.text, &rule.origin.words] {
            assert!(!words.contains("job.remote:") && !words.contains("nod_") && !words.contains("prj_"), "a raw key in its words: {words}");
        }
    }
    // Revoked: both of the Mac's go, the studio's stays.
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    let removed: Vec<&str> = revoked.events.iter().filter(|e| e.kind == EventKind::RuleRemoved).map(|e| e.row.id.as_str()).collect();
    assert_eq!(removed.len(), 2, "{removed:?}");
    for rule in [&web_rule, &home_rule] {
        assert!(removed.contains(&rule.id.as_str()));
        assert_eq!(w.store.find::<Rule>(rule.id.as_str()).unwrap().unwrap().state, RuleState::Removed);
    }
    assert_eq!(w.store.find::<Rule>(studio_rule.id.as_str()).unwrap().unwrap().state, RuleState::Active);
    assert_eq!(remote_rules(&w).iter().map(|r| r.id.clone()).collect::<Vec<_>>(), vec![studio_rule.id.clone()]);
}

/// RC-1 Review 2 gaps: a job on its thread's own machine in a folder shows
/// the folder (and the place, when one is named), never a machine; a
/// `place` alone never makes a remote command (#38916), so its yes starts
/// it with no machine named, while `node` with its own machine's place is
/// one, started on that machine.
#[test]
fn a_local_job_shows_its_folder_and_a_place_alone_is_no_remote_command() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    on(&mut w, &mac);
    on(&mut w, &studio);
    let on_mac = thread_on(&mut w, &mac, None, "On the Mac");
    let mac_place = place_of(&w, &mac);
    let mut job = local(&on_mac, "git status");
    job.folder = Some("~/code/web".into());
    let ask = raised(&w.ok(World::agent(&on_mac), start(job.clone())));
    assert_eq!(ask.gate, None);
    // Where its thread runs, never a machine by name: it is no remote
    // command.
    assert_eq!(where_and_folder(&ask), (Some("Where this thread runs".to_owned()), Some("~/code/web".to_owned())));
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("{:?}", ask.parts[0].spec) };
    assert!(after.contains("git status") && after.contains("In ~/code/web"), "{after}");
    // Its own place named: the place by its name.
    job.place = Some(mac_place.id.clone());
    let ask = raised(&w.ok(World::agent(&on_mac), start(job)));
    assert_eq!(where_and_folder(&ask), (Some(mac_place.name.clone()), Some("~/code/web".to_owned())));

    // `place` alone, from a thread that has run nowhere: its own job.
    let cloud = w.thread(None, "In the cloud");
    let studio_place = place_of(&w, &studio).id;
    let mut by_place = local(&cloud, "ls");
    by_place.place = Some(studio_place);
    let ask = raised(&w.ok(World::agent(&cloud), start(by_place)));
    assert_eq!(ask.gate, None, "no remote command");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_starts(&mut w, &ask);
    let started = jobs(&w).pop().unwrap();
    assert_eq!(started.node, None, "no machine named");
    // `node` with that machine's own place: a remote command, there.
    let mut both = remote(&cloud, &mac, "ls");
    both.place = Some(mac_place.id.clone());
    let ask = raised(&w.ok(World::agent(&cloud), start(both)));
    assert_eq!(ask.gate.as_deref(), Some(format!("job.remote:{mac}:-").as_str()));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_starts(&mut w, &ask);
    let started = jobs(&w).into_iter().find(|j| j.node.is_some()).expect("the remote command");
    assert_eq!(started.node.as_ref(), Some(&mac));
}


/// The hub's start of Hive's yes: the job sent again as the hub's own,
/// under the id made from the ask.
fn hub_starts_hives(w: &mut World, ask: &Ask) -> Result<Applied, Rejected> {
    let job = kept_job(w, &ask.id);
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(job));
    w.store.apply(&envelope, w.now)
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    start(JobStart { sandbox: Some(sandbox), ..local(thread, "cargo test --locked") })
}

/// A project whose Hive role runs in the Mac's Isolated VM, or not, and a
/// careful worker whose own approvals ask before commands: its sandbox
/// jobs are asked, of Hive while Hive may decide them.
fn careful_project(w: &mut World, hive_in_vm: bool) -> (NodeId, ProjectId, ThreadId, ThreadId) {
    let mac = pair(w, "MacBook Pro", 1);
    vm_on(w, &mac);
    heavy_jobs_provider(w);
    let web = w.project("Web");
    let hive = w.hive(&web);
    // Started before the Hive role moves (a thread a Hive in a VM starts
    // is held to its VM too).
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let careful = w.thread_in(&web, &careful, "Careful");
    if hive_in_vm {
        let role = w.project_role(&web, ProjectRole::Hive);
        w.ok(w.member(), json_command(serde_json::json!({ "name": "role.update", "args": { "role": role, "target": format!("vm:{mac}") } })));
    }
    (mac, web, hive, careful)
}

/// Step 4 P2-1: a Hive whose role runs in an Isolated VM is never asked a
/// sandbox job that touches a machine (sends a folder or brings files
/// back): its yes could not start it, so it is the member's and no Hive is
/// told. A cloud sandbox job touching no machine is still the VM Hive's,
/// and its yes starts it.
#[test]
fn a_vm_hive_is_never_asked_a_sandbox_job_that_touches_a_machine() {
    let mut w = World::new();
    let (_, _, hive, careful) = careful_project(&mut w, true);
    for (what, sandbox) in [
        ("sending a folder", JobSandbox { upload: true, ..JobSandbox::default() }),
        ("bringing files back", JobSandbox { upload: false, pull: Some(pill_proto::sandbox_jobs::JobPull { paths: vec!["dist".into()], to: None }), ..JobSandbox::default() }),
    ] {
        let applied = w.ok(World::agent(&careful), in_sandbox(&careful, sandbox));
        let ask = raised(&applied);
        assert_eq!(ask.for_hive, None, "{what}: the member's");
        assert!(!applied.events.iter().any(|e| e.kind == EventKind::HiveTold), "{what}: no Hive told");
    }
    // A cloud sandbox job touching no machine: still the VM Hive's.
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox { upload: false, ..JobSandbox::default() })));
    let decides = ask.for_hive.clone().expect("asked of Hive");
    assert_eq!(w.store.find::<Thread>(decides.as_str()).unwrap().unwrap().role, w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().role, "its project's Hive");
    w.ok(World::agent(&decides), answer(&ask, AnswerValue::Yes));
    let made = hub_starts_hives(&mut w, &ask).expect("Hive's yes starts it");
    assert!(matches!(made.output, Output::Created { .. }), "{:?}", made.output);
    assert_eq!(jobs(&w).len(), 1);
}

/// Step 4 P2-1: a Hive asked a sandbox job that sends a folder, then moved
/// into an Isolated VM before it answers, may no longer decide it: its yes
/// is refused up front, and nothing starts.
#[test]
fn a_hive_moved_into_an_isolated_vm_may_no_longer_say_yes_to_a_job_on_a_machine() {
    let mut w = World::new();
    let (mac, web, _, careful) = careful_project(&mut w, false);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox { upload: true, ..JobSandbox::default() })));
    let decides = ask.for_hive.clone().expect("asked of Hive");
    // Its Hive role moved into the Mac's Isolated VM.
    let role = w.project_role(&web, ProjectRole::Hive);
    w.ok(w.member(), json_command(serde_json::json!({ "name": "role.update", "args": { "role": role, "target": format!("vm:{mac}") } })));
    let why = not_allowed(w.refused(World::agent(&decides), answer(&ask, AnswerValue::Yes)));
    assert!(why.contains("you can no longer decide this job"), "{why}");
    assert!(w.ask(&ask.id).parts[0].answer.is_none(), "no yes kept");
    assert!(jobs(&w).is_empty());
}

// ------------------------------------------------------------- `if_allowed`

/// `job`, sent to run only if it is allowed already.
fn only_if_allowed(job: &JobStart) -> Command {
    start(JobStart { if_allowed: true, ..job.clone() })
}

/// `by` sends `job` only if it is allowed already, and it is refused: the
/// record stands as it did (no ask of the member's or of Hive's, no job, no
/// `setting.asked`, no use of a standing approval: no event at all). What
/// holds it, as said.
fn skipped(w: &mut World, by: &ThreadId, job: &JobStart) -> String {
    let stands = |w: &World| (w.store.revision(), asks(w), jobs(w).len());
    let before = stands(w);
    let why = not_allowed(w.refused(World::agent(by), only_if_allowed(job)));
    assert_eq!(stands(w), before, "`{}`: {why}", job.command);
    assert!(w.store.events_since(before.0).unwrap().is_empty(), "`{}` left an event", job.command);
    why.strip_prefix("approval required (skipped because `if_allowed: true`; no ask was raised): ").unwrap_or_else(|| panic!("{why}")).to_owned()
}

/// `by` sends `job` only if it is allowed already, and it runs, unasked.
fn runs(w: &mut World, by: &ThreadId, job: &JobStart) -> Applied {
    let before = (asks(w), jobs(w).len());
    let applied = w.ok(World::agent(by), only_if_allowed(job));
    assert!(matches!(applied.output, Output::Created { .. }), "`{}`: {:?}", job.command, applied.output);
    assert_eq!((asks(w), jobs(w).len()), (before.0, before.1 + 1), "`{}`", job.command);
    applied
}

/// A command on another machine sent only if allowed is refused with the
/// very reason it would be asked for, nobody asked: with no standing
/// approval, past one's limits, given secrets, under approvals that ask
/// everything (his direct word or not), and on a routine's turn.
#[test]
fn a_remote_command_only_if_allowed_is_refused_where_it_would_be_asked() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    // The reason skipped for is the one asked for, and an ask that waits
    // already for the same command changes nothing.
    let same = |w: &mut World, by: &ThreadId, job: &JobStart| {
        let why = skipped(w, by, job);
        assert_eq!(why, why_asked(&w.ok(World::agent(by), start(job.clone()))), "`{}`", job.command);
        assert_eq!(skipped(w, by, job), why, "`{}`, asked already", job.command);
        why
    };
    let none = same(&mut w, &worker, &remote(&worker, &mac, "ls"));
    assert!(none.starts_with("no active standing approval covers remote commands on this machine"), "{none}");

    // Its limits: too soon after the last use, or used as often as it may be.
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}"), Limits { min_gap: Some(60_000), ..Limits::default() }));
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{studio}:{web}"), Limits { at_most: Some(AtMost { count: 1, period: 3_600_000 }), ..Limits::default() }));
    for machine in [&mac, &studio] {
        runs(&mut w, &worker, &remote(&worker, machine, "uptime"));
        let limits = same(&mut w, &worker, &remote(&worker, machine, "ls -a"));
        assert!(limits.contains("within its rate limit or outside its allowed window"), "{limits}");
    }
    // None of those refused counted as a use: past the gap it runs.
    w.pass(60_001);
    runs(&mut w, &worker, &remote(&worker, &mac, "ls -l"));

    // Given secrets, though a standing approval covers the machine.
    w.pass(60_001);
    let mut keyed = remote(&worker, &mac, "gh pr list");
    keyed.secrets.insert("GH_TOKEN".into(), "github-token".into());
    let secrets = same(&mut w, &worker, &keyed);
    assert_eq!(secrets, "this command is given secrets, so each run requires approval");

    // Approvals that ask everything first, on his own word too.
    let wary = w.role("Wary", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.asks_first = Some(AsksFirst::Everything);
    });
    let careful = w.thread_in(&web, &wary, "Careful");
    his_turn(&mut w, &careful, "Look around on the Mac");
    let each = same(&mut w, &careful, &remote(&careful, &mac, "ls"));
    assert_eq!(each, "approvals for this thread ask before every command on a machine");

    // A routine's turn, which no standing approval carries.
    let (nightly, run) = nightly_run(&mut w, &web);
    let routine = same(&mut w, &run, &remote(&run, &mac, "ls"));
    assert_eq!(routine, "this turn is running on behalf of a routine, so standing approvals for remote commands do not apply");

    for why in [none, secrets, each, routine] {
        for named in [nightly.as_str(), "Nightly", web.as_str(), "Web", mac.as_str(), "MacBook", "github-token"] {
            assert!(!why.contains(named), "`{why}` names {named}");
        }
    }
}

/// What may run unasked runs with `if_allowed` as without: a command on
/// another machine under a standing approval (its use logged), and one on
/// the member's direct word, there or on the thread's own machine.
#[test]
fn a_command_only_if_allowed_runs_where_it_is_allowed() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    w.ok(w.member(), standing_rule(Scope::Project { project: web.clone() }, format!("job.remote:{mac}:{web}"), Limits::default()));
    let applied = runs(&mut w, &worker, &remote(&worker, &mac, "uptime"));
    assert_eq!(events_of(&applied.events, EventKind::RuleUsed).len(), 1, "its use is logged");
    assert_eq!(jobs(&w).pop().unwrap().node.as_ref(), Some(&mac));

    // His direct word, on the other machine and on its own.
    let cloud = pinned(&mut w, &studio, None, "On the studio");
    his_turn(&mut w, &cloud, "Check the disk on my Mac, then here");
    for job in [remote(&cloud, &mac, "df -h"), local(&cloud, "df -h")] {
        let made = runs(&mut w, &cloud, &job);
        let job: JobId = match made.output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        assert!(w.store.find::<Job>(job.as_str()).unwrap().unwrap().directed_by.is_some(), "on his word");
    }

    // The member's own start is his: `if_allowed` changes nothing of it.
    let member = w.member();
    let made = w.ok(member, only_if_allowed(&remote(&worker, &mac, "ls")));
    assert!(matches!(made.output, Output::Created { .. }), "{:?}", made.output);
}

/// A command on the thread's own machine, sent only if allowed, is refused
/// where it would be asked: on no word of the member's, on a routine's turn,
/// and under approvals that ask first even on his word.
#[test]
fn a_local_command_only_if_allowed_is_refused_where_it_would_be_asked() {
    let mut w = World::new();
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    assert_eq!(skipped(&mut w, &worker, &local(&worker, "ls")), "this turn is not acting on a direct instruction from the member");
    for (name, first, said) in [
        ("Careful", AsksFirst::Commands, "approvals for this thread ask before running commands"),
        ("Wary", AsksFirst::Everything, "approvals for this thread ask before every command on a machine"),
    ] {
        let role = w.role(name, |r| {
            r.scope = Scope::Project { project: web.clone() };
            r.asks_first = Some(first);
        });
        let thread = w.thread_in(&web, &role, name);
        his_turn(&mut w, &thread, "Look around");
        assert_eq!(skipped(&mut w, &thread, &local(&thread, "ls")), said);
    }
    let (_, run) = nightly_run(&mut w, &web);
    assert_eq!(skipped(&mut w, &run, &local(&run, "ls")), "this turn is running on behalf of a routine, so commands on a machine require approval");
}

/// A sandbox job sent only if allowed runs where it runs unasked, and is
/// refused where it would be asked, whether of the member (a sandbox kept, or
/// files a thread that only reads would pull back) or of the project's Hive:
/// neither is asked, and no Hive is told.
#[test]
fn a_sandbox_job_only_if_allowed_asks_neither_the_member_nor_hive() {
    let mut w = World::new();
    let (_, web, _, careful) = careful_project(&mut w, false);
    let worker = w.thread(Some(&web), "Worker");
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.reads_only = true;
    });
    let reads = w.thread_in(&web, &reader, "Reads");
    let plain = JobSandbox { upload: false, ..JobSandbox::default() };
    let job = |thread: &ThreadId, sandbox: &JobSandbox| JobStart { sandbox: Some(sandbox.clone()), ..local(thread, "cargo test --locked") };

    runs(&mut w, &worker, &job(&worker, &plain));
    runs(&mut w, &reads, &job(&reads, &plain));

    let kept = JobSandbox { keep: true, ..plain.clone() };
    let pulls = JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: None }), ..plain.clone() };
    for (by, sandbox, hives) in [(&careful, &plain, true), (&worker, &kept, false), (&reads, &pulls, false)] {
        let job = job(by, sandbox);
        let why = skipped(&mut w, by, &job);
        // The premise: left out, it is asked, of whom and for what is said.
        let asked = w.ok(World::agent(by), start(job));
        assert_eq!(raised(&asked).for_hive.is_some(), hives, "{why}");
        let said = events_of(&asked.events, EventKind::SettingAsked)[0].detail["why"].as_str().unwrap().trim_end_matches('.').to_owned();
        assert_eq!(why, said);
    }
}

/// `if_allowed` is weighed last: a machine or a thread that is not there, or
/// behind a sealed wall, still reads as not there, and every hard wall (an
/// Isolated VM, a contact's conversation, remote commands off, a role that
/// only reads) still says what it said, word for word.
#[test]
fn a_command_only_if_allowed_is_refused_at_every_wall_as_it_was() {
    let mut w = World::new();
    let guests = imessage(&mut w);
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let shut = pair(&mut w, "Old laptop", 3);
    w.ok(w.member(), configure(&shut, false));
    vm_on(&mut w, &mac);
    let home = w.thread(None, "At home");
    let web = w.project("Web");
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.reads_only = true;
    });
    let reads = w.thread_in(&web, &reader, "Reads");
    let boxed = w.thread(None, "Sandboxed");
    into_vm(&mut w, &boxed, &mac);
    let maya = contacts_conversation(&mut w, &guests);
    let vault: CompartmentId = made(&w.ok(w.member(), json_command(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } }))));
    let client = w.project("Client A");
    w.ok(w.member(), json_command(serde_json::json!({ "name": "project.set_compartment", "args": { "project": client, "compartment": vault } })));
    let sealed = w.thread(Some(&client), "Behind the wall");
    let ghost = NodeId::parse("nod_01JD0000000000000000000099").unwrap();
    let nobody = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();

    let refused = |w: &mut World, what: &str, by: &ThreadId, job: &JobStart| {
        let before = (w.store.revision(), asks(w), jobs(w).len());
        let only = w.refused(World::agent(by), only_if_allowed(job));
        assert_eq!((w.store.revision(), asks(w), jobs(w).len()), before, "{what}");
        let plain = w.refused(World::agent(by), start(job.clone()));
        assert_eq!(format!("{only:?}"), format!("{plain:?}"), "{what}: as without it");
        only
    };
    for (what, by, job) in [
        ("a machine not there", &home, remote(&home, &ghost, "ls")),
        ("a machine across a wall", &sealed, remote(&sealed, &mac, "ls")),
        ("a thread not there", &home, remote(&nobody, &mac, "ls")),
        ("a thread not there, on its own machine", &home, local(&nobody, "ls")),
        ("a thread across a wall", &home, local(&sealed, "ls")),
    ] {
        let why = refused(&mut w, what, by, &job);
        assert!(not_found(&why), "{what}: {why:?}");
    }
    for (what, by, job, said) in [
        ("an Isolated VM, elsewhere", &boxed, remote(&boxed, &studio, "ls"), ISOLATED),
        ("an Isolated VM, there", &boxed, local(&boxed, "ls"), ISOLATED),
        ("remote commands off", &home, remote(&home, &shut, "ls"), "Remote commands are off on Old laptop"),
        ("a role that only reads", &reads, remote(&reads, &mac, "ls"), "only reads"),
    ] {
        let why = not_allowed(refused(&mut w, what, by, &job));
        assert!(why.contains(said) && !why.contains("if_allowed"), "{what}: {why}");
    }
    let why = format!("{:?}", refused(&mut w, "a contact's conversation", &maya, &remote(&maya, &mac, "ls")));
    assert!(!why.contains("if_allowed"), "{why}");
}

/// A command a thread may not send unasked for what it names or where it is
/// kept is refused with `if_allowed` for that very reason: at a place kept
/// for another project's work, on a machine closed to the cloud sandbox its
/// Hive runs in, and from sealed work, which his direct word does not carry
/// to a machine.
#[test]
fn a_local_command_only_if_allowed_is_refused_beyond_its_reach_its_containment_or_his_word() {
    let same = |w: &mut World, by: &ThreadId, job: &JobStart| {
        let why = skipped(w, by, job);
        assert_eq!(why, why_asked(&w.ok(World::agent(by), start(job.clone()))), "`{}`", job.command);
        why
    };

    // Out of its reach.
    let mut w = World::new();
    let web = w.project("Web");
    let ops = w.project("Ops");
    let quiet = w.place("Quiet room", 2);
    let reach = Reach { projects: ProjectReach::Only { projects: vec![ops] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: quiet.clone() }, reach: Some(reach), force: true, inherit: false }));
    let worker = w.thread(Some(&web), "Worker");
    let there = JobStart { place: Some(quiet), ..local(&worker, "ls") };
    assert_eq!(same(&mut w, &worker, &there), "a named target, place, or machine is outside what this thread reaches unasked");

    // Kept in a cloud sandbox: its worker's machine takes no commands from
    // there.
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let web = w.project("Web");
    let hive = w.hive(&web);
    let on_mac = thread_on(&mut w, &mac, Some(&web), "On the Mac");
    heavy_jobs_provider(&mut w);
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: hive.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    w.ok(w.member(), configure(&mac, false));
    assert_eq!(same(&mut w, &hive, &local(&on_mac, "ls")), "this thread's containment requires approval before running commands on a machine");

    // On his word, which carries no sealed work's command to a machine.
    let mut w = World::new();
    let vault: CompartmentId = made(&w.ok(w.member(), json_command(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } }))));
    let client = w.project("Client A");
    w.ok(w.member(), json_command(serde_json::json!({ "name": "project.set_compartment", "args": { "project": client, "compartment": vault } })));
    // A place kept for the sealed work, or its turn would wait for one.
    let room = w.place("Clients' room", 1);
    let reach = Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: room }, reach: Some(reach), force: true, inherit: false }));
    let sealed = w.thread(Some(&client), "Behind the wall");
    his_turn(&mut w, &sealed, "Look around");
    assert!(w.store.find::<Thread>(sealed.as_str()).unwrap().unwrap().directed_by.is_some(), "the premise: on his direct word");
    assert_eq!(same(&mut w, &sealed, &local(&sealed, "ls")), "the member's direct instruction does not reach commands from this thread's scope");
}

/// A refusal with `if_allowed` keeps nothing under its command's id (an
/// idempotency key's, `idem:…`): once the member allows the command, the very
/// same envelope starts it, and sent again is given back that job.
#[test]
fn a_command_only_if_allowed_refused_leaves_its_idempotency_key_free() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    let envelope = Envelope::new(format!("idem:{worker}:job.start:uptime-1"), World::agent(&worker), only_if_allowed(&remote(&worker, &mac, "uptime")));
    let why = not_allowed(w.store.apply(&envelope, w.now).unwrap_err());
    assert!(why.contains("no active standing approval covers remote commands"), "{why}");
    assert_eq!((asks(&w), jobs(&w).len()), (0, 0));

    allow(&mut w, &mac, &web, Limits::default());
    let ran = w.store.apply(&envelope, w.now).unwrap();
    assert!(matches!(ran.output, Output::Created { .. }) && !ran.replayed, "{ran:?}");
    let again = w.store.apply(&envelope, w.now).unwrap();
    assert!(again.output == ran.output && again.replayed, "{again:?}");
    assert_eq!((asks(&w), jobs(&w).len(), uses(&w)), (0, 1, 1));
}

// ------------------------------------ a blind retry under a standing approval

/// The member's standing approval for `project`'s commands on `machine`.
fn allow(w: &mut World, machine: &NodeId, project: &ProjectId, limits: Limits) {
    w.ok(w.member(), standing_rule(Scope::Project { project: project.clone() }, format!("job.remote:{machine}:{project}"), limits));
}

/// How often the one standing approval for remote commands was used.
fn uses(w: &World) -> u32 {
    let rules = remote_rules(w);
    assert_eq!(rules.len(), 1, "one standing approval");
    rules[0].uses
}

const LIMITS: &str = "the standing approval for remote commands on this machine is currently within its rate limit or outside its allowed window";

/// Once in an hour.
fn once() -> Limits {
    Limits { at_most: Some(AtMost { count: 1, period: 3_600_000 }), ..Limits::default() }
}

/// Moves a job on, as its node says.
fn job_is(w: &mut World, job: &JobId, state: JobState) {
    let exit_code = state.ended().then_some(0);
    w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
}

/// A worker's `uptime` on a machine, started under a standing approval of
/// `limits`, which it used once.
fn started_under(limits: Limits) -> (World, NodeId, ThreadId, JobStart, JobId) {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let web = w.project("Web");
    let worker = w.thread(Some(&web), "Worker");
    allow(&mut w, &mac, &web, limits);
    let job = remote(&worker, &mac, "uptime");
    let first: JobId = made(&w.ok(World::agent(&worker), start(job.clone())));
    assert_eq!(uses(&w), 1);
    (w, mac, worker, job, first)
}

/// A thread whose `job_start` timed out sends it again under a new call,
/// the first still queued or running: it is given that job back, though the
/// first used up what the standing approval allows, with `if_allowed` or
/// not. Nobody is asked, no job is made, no use is counted, nothing is
/// written.
#[test]
fn a_blind_retry_under_a_used_up_standing_approval_is_given_its_job_back() {
    let gap = Limits { min_gap: Some(60_000), ..Limits::default() };
    let twice = Limits { at_most: Some(AtMost { count: 2, period: 3_600_000 }), ..Limits::default() };
    for limits in [once(), gap, twice.clone()] {
        let (mut w, mac, worker, job, first) = started_under(limits.clone());
        for state in [JobState::Queued, JobState::Running] {
            if state == JobState::Running {
                job_is(&mut w, &first, state);
            }
            let stands = (w.store.revision(), asks(&w), jobs(&w).len());
            for again in [only_if_allowed(&job), start(job.clone())] {
                let applied = w.ok(World::agent(&worker), again);
                assert_eq!(made::<JobId>(&applied), first, "{state:?}, {limits:?}");
                assert!(applied.events.is_empty() && !applied.replayed, "{state:?}, {limits:?}: {applied:?}");
                assert_eq!((w.store.revision(), asks(&w), jobs(&w).len()), stands, "{state:?}, {limits:?}");
                assert_eq!(uses(&w), 1, "{state:?}, {limits:?}: used once");
            }
        }
        // Where the approval allows one more, the retries took none of it.
        if limits == twice {
            runs(&mut w, &worker, &remote(&worker, &mac, "df -h"));
            assert_eq!(uses(&w), 2);
            assert_eq!(skipped(&mut w, &worker, &remote(&worker, &mac, "ls")), LIMITS);
        }
    }
}

/// Only its own live job is given back: one that ended, that the thread
/// stopped itself, or started too long ago to be a retry's, and a start that
/// differs in anything or is another thread's, is weighed as any other: past
/// the approval's limits it is refused with `if_allowed`, else asked.
#[test]
fn only_a_live_job_of_its_own_is_given_back_past_a_standing_approvals_limits() {
    // Ended, whichever way.
    for state in [JobState::Done, JobState::Failed, JobState::Stopped] {
        let (mut w, _, worker, job, first) = started_under(once());
        job_is(&mut w, &first, JobState::Running);
        job_is(&mut w, &first, state);
        assert_eq!(skipped(&mut w, &worker, &job), LIMITS, "{state:?}");
        assert_eq!(why_asked(&w.ok(World::agent(&worker), start(job))), LIMITS, "{state:?}: left out, it is asked");
    }
    // Stopped by the thread itself, still ending.
    let (mut w, _, worker, job, first) = started_under(once());
    job_is(&mut w, &first, JobState::Running);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: first.clone() }));
    let row = w.store.find::<Job>(first.as_str()).unwrap().unwrap();
    assert!(row.state == JobState::Running && row.self_stopped, "the premise: {row:?}");
    assert_eq!(skipped(&mut w, &worker, &job), LIMITS);

    // Longer after than a retry comes.
    let (mut w, _, worker, job, _) = started_under(once());
    w.pass(60_001);
    assert_eq!(skipped(&mut w, &worker, &job), LIMITS);

    // Another command, folder, wake or thread's.
    let (mut w, _, worker, job, _) = started_under(once());
    for other in [
        JobStart { command: "uptime -p".into(), ..job.clone() },
        JobStart { folder: Some("/srv".into()), ..job.clone() },
        JobStart { notify_on_end: Some(false), ..job.clone() },
    ] {
        assert_eq!(skipped(&mut w, &worker, &other), LIMITS, "{other:?}");
    }
    let web = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().project.unwrap();
    let sibling = w.thread(Some(&web), "Sibling");
    assert_eq!(skipped(&mut w, &sibling, &JobStart { thread: sibling.clone(), ..job.clone() }), LIMITS);
    // Its Hive answers for the worker, but the job is not the Hive's own.
    let hive = w.hive(&web);
    assert_eq!(skipped(&mut w, &hive, &job), LIMITS);
    // Given secrets, it is never the job that was given none.
    let mut keyed = job;
    keyed.secrets.insert("GH_TOKEN".into(), "github-token".into());
    assert_eq!(skipped(&mut w, &worker, &keyed), "this command is given secrets, so each run requires approval");
}

/// A retry is given its job back only after every wall: with approvals that
/// ask everything since, or remote commands turned off, it is held as any
/// command is, its job still live.
#[test]
fn a_blind_retry_is_weighed_at_every_wall_before_its_job_is_given_back() {
    let (mut w, mac, worker, job, first) = started_under(Limits::default());
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
    assert_eq!(skipped(&mut w, &worker, &job), "approvals for this thread ask before every command on a machine");
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Nothing }));
    assert_eq!(made::<JobId>(&w.ok(World::agent(&worker), only_if_allowed(&job))), first);
    w.ok(w.member(), configure(&mac, false));
    let why = not_allowed(w.refused(World::agent(&worker), only_if_allowed(&job)));
    assert!(why.contains("Remote commands are off"), "{why}");
    assert_eq!((jobs(&w).len(), uses(&w)), (1, 1));
}
