//! Invariant 9 across what an answer does at once: an ask raised on a
//! routine's run's doing, or answered on one, makes nothing that sets a
//! routine off, whoever answers it and whenever.
//!
//! An answer applies some asks in the very step it is given
//! (`ask::answer_part`): an `always` adds its standing approval
//! (`rule::always`), a proposed outcome or routine is made or declined
//! (`project::proposal_answered`, `routine::proposal_answered`), a held
//! routine is turned off (`wait::held_answered`), an item past its limit
//! is given one more run and its Hive told (`item::limit_answered`), a
//! project's memory is switched (`memory::answered`), and a thread's
//! integration of a kind is chosen (`scope::choice_answered`). Each of
//! those is the run's doing when the ask was raised on it
//! (`Ask::from_routine`, or its history for an ask an older hub kept), or
//! the answer was given on it (the owner's assistant thread answering for
//! the member on a routine's turn): every event it writes says the
//! routine, and what it queues is the run's. Several answers in one step
//! each keep their own: a routine's never spills onto the next.
//!
//! A person's asks, answered by a person, still set routines off.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_answer_part_cause::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

// ------------------------------------------------------------- the world

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Ops {
    /// Kept for as long as the test runs: the record lives in it.
    _dir: TempDir,
    path: std::path::PathBuf,
    ops: ProjectId,
}

/// A project with its Hive and room for every thread's turn, kept on disk
/// so the test can write the record as an older hub left it.
fn world(name: &str) -> (World, Ops) {
    let dir = std::env::temp_dir().join(format!(
        "pill-inv9-answer-part-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let ops = w.project("Ops");
    w.hive(&ops);
    let office = w.place("The office machine", 16);
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: ops.clone(), threads: Some(vec![PlaceSwitch { place: office, on: true }]), jobs: None, job_box: None }),
    );
    (w, Ops { _dir: TempDir(dir), path, ops })
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A routine of the project that posts into `shared`, a discussion people
/// work in.
fn poster_into(w: &mut World, project: &ProjectId, shared: &ThreadId) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: format!("Morning post {n}"),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: shared.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

fn wants(thread: &ThreadId, person_waiting: bool) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false })
}

/// A thread on a turn that took the member's own message.
fn on_his_turn(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Keep going".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(w.hub(wants(thread, true)).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
    assert!(row.turn_routine.is_none(), "his turn: {row:?}");
}

/// Ends the turn a thread runs, its message taken.
fn turn_over(w: &mut World, thread: &ThreadId) {
    if let Some(took) = thread_row(w, thread).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A person's whole turn on `thread`, after whatever ran before it.
fn his_turn_runs(w: &mut World, thread: &ThreadId) {
    on_his_turn(w, thread);
    turn_over(w, thread);
}

/// `shared` on the turn `poster`'s run started.
fn on_the_posters_turn(w: &mut World, poster: &RoutineId, shared: &ThreadId) {
    // A routine runs at most once a minute.
    w.pass(61_000);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(w.hub(wants(shared, false)).unwrap().output, Output::Started, "{shared} starts at once");
    assert_eq!(thread_row(w, shared).turn_routine.as_ref(), Some(poster), "the routine's turn");
}

/// A discussion of the project (one with its Hive), on the turn a
/// routine's run started there: the discussion and the routine.
fn on_a_routines_turn(w: &mut World, project: &ProjectId) -> (ThreadId, RoutineId) {
    let n = w.store.all::<Thread>().unwrap().len();
    let shared = w.discussion(project, &format!("Shared {n}"));
    let poster = poster_into(w, project, &shared);
    on_the_posters_turn(w, &poster, &shared);
    (shared, poster)
}

/// A routine's turn ends, and a person's turn runs after it.
fn its_turn_ends(w: &mut World, thread: &ThreadId) {
    turn_over(w, thread);
    his_turn_runs(w, thread);
}

/// A discussion of the project (one with its Hive) whose last turn was a
/// person's, on no turn now.
fn a_persons_discussion(w: &mut World, project: &ProjectId, title: &str) -> ThreadId {
    let thread = w.discussion(project, title);
    his_turn_runs(w, &thread);
    thread
}

// ------------------------------- the owner's assistant thread, for him

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

/// The member's iMessage line, his assistant's.
pub(crate) fn imessage(w: &mut World) {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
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
            member_address: Some(at),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
}

/// The member writes on his line: to his assistant thread, opened for it
/// when he has none.
pub(crate) fn he_writes(w: &mut World, text: &str) -> ThreadId {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, text, 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A turn of `thread` that takes everything waiting for it.
pub(crate) fn takes_all(w: &mut World, thread: &ThreadId) -> Thread {
    w.hub(wants(thread, false)).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "{thread} runs: {row:?}");
    for message in &row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() })).unwrap();
    }
    row
}

fn ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// His assistant thread, after a first turn of his own.
fn his_assistant(w: &mut World) -> ThreadId {
    imessage(w);
    let mine = he_writes(w, "hi");
    takes_all(w, &mine);
    ends(w, &mine);
    mine
}

/// A routine of the workspace that turns in the owner's assistant thread.
pub(crate) fn brief_into(w: &mut World, assistant: &ThreadId) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: format!("Morning brief {n}"),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look over what came in overnight".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: assistant.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// The owner's assistant thread, on a turn the brief's run started.
pub(crate) fn on_the_briefs_turn(w: &mut World, brief: &RoutineId, assistant: &ThreadId) {
    // A routine runs at most once a minute.
    w.pass(61_000);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    assert_eq!(takes_all(w, assistant).turn_routine.as_ref(), Some(brief), "the routine's turn of his assistant thread");
}

/// The brief's turn ends, and his own turn runs after it.
fn the_briefs_turn_ends(w: &mut World, assistant: &ThreadId) {
    ends(w, assistant);
    he_writes(w, "thanks");
    assert!(takes_all(w, assistant).turn_routine.is_none(), "his own turn");
    ends(w, assistant);
}

/// His assistant thread, on a turn of his own.
fn on_his_own_assistant_turn(w: &mut World, assistant: &ThreadId) {
    he_writes(w, "go ahead");
    assert!(takes_all(w, assistant).turn_routine.is_none(), "his own turn");
}

/// His assistant answers `value` on the brief's turn, which then ends.
fn assistant_answers_on_the_briefs_turn(w: &mut World, mine: &ThreadId, brief: &RoutineId, answer: Command) -> Applied {
    on_the_briefs_turn(w, brief, mine);
    let applied = w.ok(World::agent(mine), answer);
    the_briefs_turn_ends(w, mine);
    applied
}

// --------------------------------------------------------------- the asks

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

/// What `thread` asks of the member, as an agent.
fn asks(w: &mut World, thread: &ThreadId, command: Command) -> Ask {
    let applied = w.ok(World::agent(thread), command);
    w.ask(&raised(&applied).id)
}

fn answer_at(ask: &Ask, at: usize, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[at].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn say(ask: &Ask, value: AnswerValue) -> Command {
    answer_at(ask, 0, value)
}

/// A gated approval `thread` asks for: `always` takes it.
fn gated(thread: &ThreadId) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Post the roster to the notice board?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: Some("outside".into()),
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Approve.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// `always`, at most once a day.
fn always() -> AnswerValue {
    AnswerValue::Always { limits: Limits { at_most: Some(AtMost { count: 1, period: DAY }), ..Limits::default() } }
}

fn an_outcome(title: &str) -> Command {
    Command::OutcomePropose(OutcomePropose { id: None, title: title.into(), statement: "Proposed in a test.".into() })
}

fn a_routine(project: &ProjectId, name: &str) -> Command {
    Command::RoutinePropose(RoutineCreate {
        id: None,
        scope: in_project(project),
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::turn("Tidy the board."),
        settings: RoutineSettings::default(),
        gate: None,
    })
}

fn memory(project: &ProjectId, on: bool) -> Command {
    Command::ProjectSetMemory(ProjectSetMemory { project: project.clone(), on, from_start: false })
}

/// An inbox the member adds, for `project`'s work only.
fn inbox(w: &mut World, project: &ProjectId, name: &str) -> ConnectionId {
    let connection: ConnectionId = made(&w.ok(
        w.member(),
        Command::ConnectionMake(ConnectionMake {
            id: None,
            name: name.into(),
            reader: "blob:reader-1".into(),
            runs_on: RunsOn::Kind { kind: "any".into() },
            declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
            credential: Some(format!("mail/{name}")),
            kind: None,
            backend: ConnectionBackend::Reader,
            summary: None,
            use_when: None,
            reach: None,
            reader_text: None,
        }),
    ));
    let reach = Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::from(&Integration::Connection { connection: connection.clone() }), reach: Some(reach), force: false }));
    connection
}

/// The hub asks the member which of two inboxes `thread` uses.
fn which_inbox(w: &mut World, thread: &ThreadId, among: [&ConnectionId; 2]) -> Ask {
    let asked = w
        .hub(Command::HubIntegrationAsk(IntegrationAsk {
            thread: thread.clone(),
            kind: "email".into(),
            among: among.iter().map(|c| Integration::Connection { connection: (*c).clone() }).collect(),
        }))
        .unwrap();
    let raised = events_of(&asked.events, EventKind::AskRaised);
    assert_eq!(raised.len(), 1, "one ask: {:?}", asked.events);
    let id: AskId = raised[0].row.id.parse().unwrap();
    w.ask(&id)
}

fn picks(connection: &ConnectionId) -> AnswerValue {
    AnswerValue::Chosen { options: vec![connection.to_string()] }
}

/// A routine of the project held on a place that is down, past the
/// project's silence: the ask the hub raised of the member about it.
fn a_held_routine(w: &mut World, project: &ProjectId) -> (RoutineId, Ask) {
    w.ok(w.member(), Command::ProjectSetStuckIfSilent(ProjectSetStuckIfSilent { project: project.clone(), minutes: Some(30) }));
    let studio = w.place("The studio machine", 1);
    let n = w.store.all::<Routine>().unwrap().len();
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: in_project(project),
            name: format!("Studio sweep {n}"),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Every { interval: 60 * MINUTE },
            does: RoutineDoes::turn("Sweep the studio."),
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    let of = Needs::Place { place: studio };
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Routine { routine: routine.clone() }, on: WaitOn::Needs { of: of.clone() }, why: "it runs there".into(), stuck_after: None }));
    w.hub(Command::HubHealthChecked(HealthChecked { tier: None, error_kind: None, of, state: HealthState::Down, reason: "found down".into(), next_check_at: None })).unwrap();
    w.hub(Command::HubRunHeld(RunHeldBack { routine: routine.clone() })).unwrap();
    w.pass(31 * MINUTE);
    w.hub(Command::HubRunHeld(RunHeldBack { routine: routine.clone() })).unwrap();
    let row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    let ask = row.held.and_then(|held| held.ask).expect("the hub asks about a routine held too long");
    let ask = w.ask(&ask);
    assert_eq!((ask.thread.as_ref(), ask.from_routine.as_ref()), (None, None), "the hub's own ask: {ask:?}");
    (routine, ask)
}

fn off() -> AnswerValue {
    AnswerValue::Chosen { options: vec!["off".into()] }
}

/// An item of the project's playbook that runs once, closed and sent back:
/// the ask the member is asked for one more run.
fn an_item_past_its_limit(w: &mut World, project: &ProjectId) -> (ItemId, Ask) {
    let n = w.store.all::<Outcome>().unwrap().len();
    let outcome = w.outcome(project, &format!("The release {n}"));
    let step = PlaybookStep { title: "The escape audit".into(), role: None, closes_on: ClosesOn::Manual, gate: Vec::new(), loops: false, waits_on: Some(Vec::new()), max_runs: Some(1), side_by_side: Vec::new(), auto_dispatch: true, wait_rules: Vec::new() };
    let playbook: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: in_project(project), name: format!("A release {n}"), guidance: "One audit.".into(), steps: vec![step] }),
    ));
    w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook, outcome: outcome.clone(), title: format!("4.{n}"), repeat: false }));
    let audit = w.store.all::<Item>().unwrap().into_iter().find(|i| i.outcome.as_ref() == Some(&outcome)).expect("the audit").id;
    w.close(&audit, "No escapes found");
    let asked = w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: audit.clone(), note: "Hive wants another pass".into() }));
    let ask = w.ask(&raised(&asked).id);
    assert_eq!((ask.item.as_ref(), ask.thread.as_ref()), (Some(&audit), None), "asked of the member about the item: {ask:?}");
    (audit, ask)
}

/// The message its Hive was told that the item was sent back.
fn sent_back(w: &World, item: &ItemId) -> QueuedMessage {
    let title = w.item(item).title;
    let told: Vec<QueuedMessage> = w.store.all::<Thread>().unwrap().into_iter().flat_map(|t| t.queued).filter(|m| m.text.contains(&format!("Sent back: {title}"))).collect();
    assert_eq!(told.len(), 1, "Hive told once that {title} was sent back: {told:?}");
    told.into_iter().next().unwrap()
}

/// The ask as an older hub kept it: no routine on the row.
fn as_an_older_hub_kept(o: &Ops, ask: &AskId) {
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let changed = raw.execute("UPDATE r_ask SET body = json_remove(body, '$.from_routine') WHERE id = ?1", [ask.as_str()]).unwrap();
    assert_eq!(changed, 1, "{ask} is there to rewrite");
}

// ------------------------------------------------------------ the check

type Said = (EventKind, u64, Option<String>);

fn said(event: &Event) -> Said {
    (event.kind, event.seq, event.detail.get("routine").and_then(|r| r.as_str()).map(str::to_owned))
}

/// The one event of `kind` a step wrote.
fn one(applied: &Applied, kind: EventKind) -> Said {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind).collect();
    assert_eq!(found.len(), 1, "one {}: {:?}", kind.as_str(), applied.events);
    said(found[0])
}

/// The one event of `kind` a step wrote whose `detail[key]` is `value`.
fn one_where(applied: &Applied, kind: EventKind, key: &str, value: &str) -> Said {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && e.detail.get(key).and_then(|v| v.as_str()) == Some(value)).collect();
    assert_eq!(found.len(), 1, "one {} with {key} {value}: {:?}", kind.as_str(), applied.events);
    said(found[0])
}

/// A new routine of the workspace on `event`, set off by event `seq`.
fn trigger(w: &mut World, event: EventKind, seq: u64) -> Result<Applied, Rejected> {
    let name = event.as_str();
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: name.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("Watch {name} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: name.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// Event `seq` sets off no routine, refused as a routine's run's doing,
/// nor starts a run as its cause.
fn never_sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    let refused = trigger(w, event, seq);
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} sets a routine off: {refused:?}", event.as_str());
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    let refused = w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(seq) }));
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} starts a run as its cause: {refused:?}", event.as_str());
}

/// Event `seq` is a person's doing: it sets a routine off.
fn sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    match trigger(w, event, seq) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {} {seq}: {:?}", event.as_str(), ran.output),
        Err(refused) => panic!("{what}: {} {seq} sets off no routine: {refused:?}", event.as_str()),
    }
}

/// A routine's own event (`routine.*`): no routine runs on one, whoever
/// made it, so only its mark is read.
fn of_routines(kind: EventKind) -> bool {
    kind.as_str().starts_with("routine.")
}

/// Each of these says `routine`, and none sets a routine off.
fn the_runs(w: &mut World, said: &[Said], routine: &RoutineId, what: &str) {
    for (kind, seq, mark) in said {
        assert_eq!(mark.as_deref(), Some(routine.as_str()), "{what}: its {} says the routine", kind.as_str());
        if !of_routines(*kind) {
            never_sets_off(w, *kind, *seq, what);
        }
    }
}

/// None of these says a routine, and each sets routines off.
fn a_persons(w: &mut World, said: &[Said], what: &str) {
    for (kind, seq, mark) in said {
        assert_eq!(mark.as_deref(), None, "{what}: its {} says no routine", kind.as_str());
        if !of_routines(*kind) {
            sets_off(w, *kind, *seq, what);
        }
    }
}

/// What an `always` wrote: its standing approval and its first use.
fn always_added(applied: &Applied) -> [Said; 2] {
    [one(applied, EventKind::RuleAdded), one(applied, EventKind::RuleUsed)]
}

/// What an accepted outcome wrote: the outcome, the discussion linked to
/// it, and Hive told.
fn outcome_made(applied: &Applied) -> [Said; 3] {
    [one(applied, EventKind::OutcomeCreated), one(applied, EventKind::ThreadLinked), one(applied, EventKind::OutcomeAccepted)]
}

/// What an accepted routine wrote: the routine, made on.
fn routine_made(applied: &Applied) -> [Said; 2] {
    [one(applied, EventKind::RoutineCreated), one(applied, EventKind::RoutineTurnedOn)]
}

// ------------------------------------------------------ 1. `always`

#[test]
fn always_on_a_routines_ask_adds_a_standing_approval_as_that_runs() {
    let (mut w, o) = world("always-member");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, gated(&shared));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say(&ask, always()));
    the_runs(&mut w, &always_added(&yes), &poster, "an always the member gave a routine's ask");
}

#[test]
fn always_the_owners_assistant_gives_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("always-assistant");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let ask = asks(&mut w, &plans, gated(&plans));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    let yes = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, always()));
    the_runs(&mut w, &always_added(&yes), &brief, "an always the assistant gave on a routine's turn");
}

// ------------------------------------------------ 2. a proposed outcome

#[test]
fn an_outcome_proposed_on_a_routines_turn_is_made_or_declined_as_that_runs() {
    let (mut w, o) = world("outcome-member");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let kit = asks(&mut w, &shared, an_outcome("Press kit ready"));
    let event = asks(&mut w, &shared, an_outcome("A launch event"));
    assert_eq!((kit.from_routine.as_ref(), event.from_routine.as_ref()), (Some(&poster), Some(&poster)), "the asks keep the routine");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say(&kit, AnswerValue::Yes));
    the_runs(&mut w, &outcome_made(&yes), &poster, "an outcome the member accepted from a routine's turn");
    let no = w.ok(w.member(), say(&event, AnswerValue::No));
    the_runs(&mut w, &[one(&no, EventKind::OutcomeDeclined)], &poster, "an outcome the member declined from a routine's turn");
}

#[test]
fn an_outcome_the_owners_assistant_accepts_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("outcome-assistant");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let ask = asks(&mut w, &plans, an_outcome("Press kit ready"));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    let yes = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, AnswerValue::Yes));
    the_runs(&mut w, &outcome_made(&yes), &brief, "an outcome the assistant accepted on a routine's turn");
}

// ------------------------------------------------ 3. a proposed routine

#[test]
fn a_routine_proposed_on_a_routines_turn_is_made_or_declined_as_that_runs() {
    let (mut w, o) = world("routine-member");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let tidy = asks(&mut w, &shared, a_routine(&o.ops, "Tidy the board"));
    let sweep = asks(&mut w, &shared, a_routine(&o.ops, "Sweep the board"));
    assert_eq!((tidy.from_routine.as_ref(), sweep.from_routine.as_ref()), (Some(&poster), Some(&poster)), "the asks keep the routine");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say(&tidy, AnswerValue::Yes));
    the_runs(&mut w, &routine_made(&yes), &poster, "a routine the member accepted from a routine's turn");
    let no = w.ok(w.member(), say(&sweep, AnswerValue::No));
    the_runs(&mut w, &[one(&no, EventKind::RoutineDeclined)], &poster, "a routine the member declined from a routine's turn");
}

#[test]
fn a_routine_the_owners_assistant_accepts_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("routine-assistant");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let ask = asks(&mut w, &plans, a_routine(&o.ops, "Tidy the board"));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    let yes = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, AnswerValue::Yes));
    the_runs(&mut w, &routine_made(&yes), &brief, "a routine the assistant accepted on a routine's turn");
}

// --------------------------------------------------- 4. a held routine

#[test]
fn a_held_routine_the_owners_assistant_turns_off_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("held-assistant");
    let (held, ask) = a_held_routine(&mut w, &o.ops);
    let mine = his_assistant(&mut w);
    let brief = brief_into(&mut w, &mine);

    let off = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, off()));
    let row = w.store.find::<Routine>(held.as_str()).unwrap().unwrap();
    assert_eq!(row.state, RoutineState::Off, "turned off");
    the_runs(&mut w, &[one(&off, EventKind::RoutineTurnedOff)], &brief, "a held routine the assistant turned off on a routine's turn");
}

// ----------------------------------------------- 5. an item past its limit

#[test]
fn one_more_run_the_owners_assistant_allows_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("limit-assistant");
    let (audit, ask) = an_item_past_its_limit(&mut w, &o.ops);
    let mine = his_assistant(&mut w);
    let brief = brief_into(&mut w, &mine);

    let yes = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, AnswerValue::Yes));
    assert_eq!(w.item(&audit).state, ItemState::Open, "reopened");
    let told = sent_back(&w, &audit);
    assert_eq!(told.from_routine.as_ref(), Some(&brief), "what Hive is told is the run's");
    // Its Hive told (`hive.told`), the line queued for it the run's too.
    let marks = [one(&yes, EventKind::ItemLimitRaised), one(&yes, EventKind::ItemReopened), one(&yes, EventKind::HiveTold)];
    the_runs(&mut w, &marks, &brief, "one more run the assistant allowed on a routine's turn");
}

// ------------------------------------------------- 6. a project's memory

#[test]
fn memory_switched_on_a_routines_ask_is_that_runs() {
    let (mut w, o) = world("memory-member");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, memory(&o.ops, false));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say(&ask, AnswerValue::Yes));
    the_runs(&mut w, &[one(&yes, EventKind::ProjectMemorySet)], &poster, "memory the member switched on a routine's ask");
}

#[test]
fn memory_the_owners_assistant_switches_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("memory-assistant");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let ask = asks(&mut w, &plans, memory(&o.ops, false));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    let yes = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, AnswerValue::Yes));
    the_runs(&mut w, &[one(&yes, EventKind::ProjectMemorySet)], &brief, "memory the assistant switched on a routine's turn");
}

// ------------------------------------------- 7. which integration of a kind

#[test]
fn an_integration_chosen_for_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("choice-member");
    let work = inbox(&mut w, &o.ops, "Work email");
    let home = inbox(&mut w, &o.ops, "Home email");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = which_inbox(&mut w, &shared, [&work, &home]);
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "asked for the routine's turn");
    its_turn_ends(&mut w, &shared);

    let chose = w.ok(w.member(), say(&ask, picks(&home)));
    the_runs(&mut w, &[one(&chose, EventKind::ThreadIntegrationChosen)], &poster, "an inbox the member chose for a routine's turn");
}

#[test]
fn an_integration_the_owners_assistant_chooses_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("choice-assistant");
    let work = inbox(&mut w, &o.ops, "Work email");
    let home = inbox(&mut w, &o.ops, "Home email");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let ask = which_inbox(&mut w, &plans, [&work, &home]);
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    let chose = assistant_answers_on_the_briefs_turn(&mut w, &mine, &brief, say(&ask, picks(&work)));
    the_runs(&mut w, &[one(&chose, EventKind::ThreadIntegrationChosen)], &brief, "an inbox the assistant chose on a routine's turn");
}

// --------------------------------- 8. several answers, each its own run

#[test]
fn several_answers_in_one_step_never_share_a_runs_mark() {
    let (mut w, o) = world("many");
    // A routine's ask first, so it is answered first.
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let routines = asks(&mut w, &shared, an_outcome("Press kit ready"));
    its_turn_ends(&mut w, &shared);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let persons = asks(&mut w, &plans, an_outcome("A launch event"));
    assert_eq!((routines.from_routine.as_ref(), persons.from_routine.as_ref()), (Some(&poster), None));

    let both = AskAnswerMany {
        retention_sources: Default::default(),
        answers: [&routines, &persons].iter().map(|ask| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, note: String::new(), expect_rev: None }).collect(),
        through: "the app".into(),
        kept_files: Vec::new(),
    };
    let yes = w.ok(w.member(), Command::AskAnswerMany(both));
    let accepted = |thread: &ThreadId| one_where(&yes, EventKind::OutcomeAccepted, "thread", thread.as_str());
    let linked = |thread: &ThreadId| -> Said {
        let found: Vec<&Event> = yes.events.iter().filter(|e| e.kind == EventKind::ThreadLinked && e.row == RowRef::new(RowKind::Thread, thread.as_str())).collect();
        assert_eq!(found.len(), 1, "one thread.linked of {thread}: {:?}", yes.events);
        said(found[0])
    };
    let run = [accepted(&shared), linked(&shared)];
    let person = [accepted(&plans), linked(&plans)];
    the_runs(&mut w, &run, &poster, "the routine's ask, answered first");
    a_persons(&mut w, &person, "the person's ask, answered after it in the same step");
}

// ----------------------------------------- 9. an ask an older hub kept

#[test]
fn an_ask_raised_before_asks_kept_their_routine_is_read_from_its_history() {
    let (mut w, o) = world("legacy");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let kit = asks(&mut w, &shared, an_outcome("Press kit ready"));
    let switch = asks(&mut w, &shared, memory(&o.ops, false));
    its_turn_ends(&mut w, &shared);
    for ask in [&kit, &switch] {
        as_an_older_hub_kept(&o, &ask.id);
        assert_eq!(w.ask(&ask.id).from_routine, None, "kept as an older hub kept it");
    }

    let yes = w.ok(w.member(), say(&kit, AnswerValue::Yes));
    the_runs(&mut w, &outcome_made(&yes), &poster, "an outcome an older ask proposed");
    let yes = w.ok(w.member(), say(&switch, AnswerValue::Yes));
    the_runs(&mut w, &[one(&yes, EventKind::ProjectMemorySet)], &poster, "memory an older ask switched");
}

// ------------------------------------------------- 10. a person's work

#[test]
fn a_persons_answers_still_set_routines_off() {
    let (mut w, o) = world("persons");
    let mine = his_assistant(&mut w);
    let plans = a_persons_discussion(&mut w, &o.ops, "Plans");
    let work = inbox(&mut w, &o.ops, "Work email");
    let home = inbox(&mut w, &o.ops, "Home email");

    // `always`, by the member.
    let ask = asks(&mut w, &plans, gated(&plans));
    let yes = w.ok(w.member(), say(&ask, always()));
    a_persons(&mut w, &always_added(&yes), "the member's always to a person's ask");

    // An outcome, accepted by the member and by his assistant on his own
    // turn; another declined.
    let ask = asks(&mut w, &plans, an_outcome("Press kit ready"));
    let yes = w.ok(w.member(), say(&ask, AnswerValue::Yes));
    a_persons(&mut w, &outcome_made(&yes), "an outcome the member accepted from a person's discussion");
    let ask = asks(&mut w, &plans, an_outcome("Photographs chosen"));
    on_his_own_assistant_turn(&mut w, &mine);
    let yes = w.ok(World::agent(&mine), say(&ask, AnswerValue::Yes));
    ends(&mut w, &mine);
    a_persons(&mut w, &outcome_made(&yes), "an outcome the assistant accepted on his own turn");
    let ask = asks(&mut w, &plans, an_outcome("A launch event"));
    let no = w.ok(w.member(), say(&ask, AnswerValue::No));
    a_persons(&mut w, &[one(&no, EventKind::OutcomeDeclined)], "an outcome the member declined");

    // A routine, accepted and declined by the member.
    let ask = asks(&mut w, &plans, a_routine(&o.ops, "Tidy the board"));
    let yes = w.ok(w.member(), say(&ask, AnswerValue::Yes));
    a_persons(&mut w, &routine_made(&yes), "a routine the member accepted from a person's discussion");
    let ask = asks(&mut w, &plans, a_routine(&o.ops, "Sweep the board"));
    let no = w.ok(w.member(), say(&ask, AnswerValue::No));
    a_persons(&mut w, &[one(&no, EventKind::RoutineDeclined)], "a routine the member declined");

    // Memory, switched by the member, and back by his assistant on his own
    // turn.
    let ask = asks(&mut w, &plans, memory(&o.ops, false));
    let yes = w.ok(w.member(), say(&ask, AnswerValue::Yes));
    a_persons(&mut w, &[one(&yes, EventKind::ProjectMemorySet)], "memory the member switched");
    let ask = asks(&mut w, &plans, memory(&o.ops, true));
    on_his_own_assistant_turn(&mut w, &mine);
    let yes = w.ok(World::agent(&mine), say(&ask, AnswerValue::Yes));
    ends(&mut w, &mine);
    a_persons(&mut w, &[one(&yes, EventKind::ProjectMemorySet)], "memory the assistant switched on his own turn");

    // An inbox, chosen by the member.
    let ask = which_inbox(&mut w, &plans, [&work, &home]);
    let chose = w.ok(w.member(), say(&ask, picks(&home)));
    a_persons(&mut w, &[one(&chose, EventKind::ThreadIntegrationChosen)], "an inbox the member chose");

    // A held routine, turned off by the member.
    let (_, ask) = a_held_routine(&mut w, &o.ops);
    let off = w.ok(w.member(), say(&ask, off()));
    a_persons(&mut w, &[one(&off, EventKind::RoutineTurnedOff)], "a held routine the member turned off");

    // One more run, allowed by his assistant on his own turn.
    let (audit, ask) = an_item_past_its_limit(&mut w, &o.ops);
    on_his_own_assistant_turn(&mut w, &mine);
    let yes = w.ok(World::agent(&mine), say(&ask, AnswerValue::Yes));
    ends(&mut w, &mine);
    assert_eq!(sent_back(&w, &audit).from_routine, None, "what Hive is told is a person's");
    a_persons(&mut w, &[one(&yes, EventKind::ItemLimitRaised), one(&yes, EventKind::ItemReopened), one(&yes, EventKind::HiveTold)], "one more run the assistant allowed on his own turn");
}
