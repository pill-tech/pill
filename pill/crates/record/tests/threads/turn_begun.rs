//! A turn a thread's node began by itself (`hub.turn_begun`, B46
//! follow-up): let in over room where room is all it lacks, counted against
//! its role and its place so what waits behind it waits on, and from then a
//! turn like any other (stopped, ended, progress, stuck, turned off). Any
//! other reason a turn waits still keeps it out.
//!
//! Run with `cargo test -p pill-record --test threads turn_begun::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn begun(thread: &ThreadId) -> Command {
    Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })
}

/// Begun on a node the hub names: the one its transcript says runs it.
fn begun_on(thread: &ThreadId, node: &NodeId) -> Command {
    Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false })
}

fn pair(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })))
}

fn ends(thread: &ThreadId) -> Command {
    Command::HubTurnEnded(OnThread { thread: thread.clone() })
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn state(w: &World, id: &ThreadId) -> ThreadState {
    row(w, id).state
}

fn in_queue(w: &World, id: &ThreadId) -> Option<QueueEntry> {
    let key = Runner::Thread { thread: id.clone() }.key();
    w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key)
}

fn running_at(w: &World, place: &PlaceId) -> usize {
    w.store.all::<Thread>().unwrap().iter().filter(|t| t.state == ThreadState::Running && t.place.as_ref() == Some(place)).count()
}

fn running_in(w: &World, role: &RoleId) -> usize {
    w.store.all::<Thread>().unwrap().iter().filter(|t| t.state == ThreadState::Running && t.role.as_ref() == Some(role)).count()
}

fn model(w: &mut World, name: &str) {
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: name.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
}

fn one_place(w: &mut World, project: &ProjectId, place: &PlaceId) {
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: Some(vec![PlaceSwitch { place: place.clone(), on: true }]), jobs: None, job_box: None }),
    );
}

/// A place that runs one at once, for one project, on a model that is up.
struct Office {
    w: World,
    office: PlaceId,
    launch: ProjectId,
    quick: RoleId,
}

fn office() -> Office {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);
    Office { w, office, launch, quick }
}

/// The place is full and the thread already waits in its queue (its member's
/// message came as the last turn ended). Its node begins the turn: it is let
/// in over the place's room and counted, so a later thread waits until the
/// count is under the limit again, not merely back at it.
#[test]
fn a_turn_its_node_began_at_a_full_place_is_let_in_over_room_and_counted() {
    let Office { mut w, office, launch, quick } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let later = w.thread_in(&launch, &quick, "Comes later");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.pass(MINUTE);
    assert!(matches!(w.hub(wants(&woken)).unwrap().output, Output::Queued { waits_for: Capacity::Place { .. }, .. }));
    let waited_with = row(&w, &woken).turn.clone().expect("it waits with its turn");

    let began = w.hub(begun(&woken)).unwrap();
    assert_eq!(began.output, Output::Started);
    assert_eq!(state(&w, &woken), ThreadState::Running);
    assert_eq!(row(&w, &woken).turn, Some(waited_with.clone()), "the turn it waited with is the one let in");
    assert_eq!(row(&w, &woken).place, Some(office.clone()));
    assert!(in_queue(&w, &woken).is_none(), "it left the queue");
    let admitted = events_of(&began.events, EventKind::QueueAdmitted);
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].detail["over_room"], true);
    let started = events_of(&began.events, EventKind::TurnStarted);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].detail["over_room"], true);
    assert_eq!(started[0].detail["turn"], serde_json::json!(waited_with));
    assert_eq!(running_at(&w, &office), 2, "over the place's one at once, and counted");

    // What comes after waits, even once the count is back at the limit.
    w.pass(MINUTE);
    assert!(matches!(w.hub(wants(&later)).unwrap().output, Output::Queued { waits_for: Capacity::Place { .. }, .. }));
    w.hub(ends(&going)).unwrap();
    assert_eq!(running_at(&w, &office), 1);
    assert_eq!(state(&w, &later), ThreadState::Queued, "the place is at its limit still");
    // Under it: the queue goes on as ever.
    w.hub(ends(&woken)).unwrap();
    assert_eq!(state(&w, &later), ThreadState::Running);
    assert_eq!(running_at(&w, &office), 1);
}

/// Its harness session's clock starts at the first turn its node began, as
/// at one the hub sends: `hub.turn_started` may never come for it. A later
/// one keeps it.
#[test]
fn the_first_turn_a_node_began_starts_its_sessions_clock() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |_| {});
    let thread = w.thread_in(&launch, &research, "Woke itself");
    assert_eq!(row(&w, &thread).rotation.session_started_at, None, "the premise");
    assert_eq!(w.hub(begun(&thread)).unwrap().output, Output::Started);
    let first = row(&w, &thread);
    assert!(first.running_since.is_some());
    assert_eq!(first.rotation.session_started_at, first.running_since);
    w.hub(ends(&thread)).unwrap();
    w.pass(MINUTE);
    assert_eq!(w.hub(begun(&thread)).unwrap().output, Output::Started);
    let later = row(&w, &thread);
    assert_ne!(later.running_since, first.running_since);
    assert_eq!(later.rotation.session_started_at, first.rotation.session_started_at, "the same session's");
}

/// Not yet in the queue (a harness woke itself): let in over its role's
/// room straight away, never entering the queue, and counted in the role.
#[test]
fn a_turn_its_node_began_over_its_roles_room_starts_without_queueing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |role| role.at_once = Some(1));
    let hive = w.hive(&launch);
    let start = |w: &mut World, title: &str| -> ThreadId {
        let mut create = new_thread(Some(&launch), title);
        create.role = Some(research.clone());
        made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
    };
    let going = start(&mut w, "Already going");
    let woken = start(&mut w, "Woke itself");
    let later = start(&mut w, "Comes later");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);

    let began = w.hub(begun(&woken)).unwrap();
    assert_eq!(began.output, Output::Started);
    assert!(events_of(&began.events, EventKind::QueueEntered).is_empty(), "it never waited");
    assert_eq!(events_of(&began.events, EventKind::TurnStarted)[0].detail["over_room"], true);
    assert_eq!(running_in(&w, &research), 2);

    assert!(matches!(w.hub(wants(&later)).unwrap().output, Output::Queued { waits_for: Capacity::Role { .. }, .. }));
    w.hub(ends(&woken)).unwrap();
    assert_eq!(state(&w, &later), ThreadState::Queued, "the role is at its limit still");
    w.hub(ends(&going)).unwrap();
    assert_eq!(state(&w, &later), ThreadState::Running);
}

/// With room, a turn its node began starts as any turn does, and says
/// nothing of room. Asked again, the same command is the same answer; one
/// already running is left so.
#[test]
fn with_room_a_turn_its_node_began_starts_as_any_turn() {
    let Office { mut w, office, launch, quick } = office();
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let began = w.hub(begun(&woken)).unwrap();
    assert_eq!(began.output, Output::Started);
    assert!(events_of(&began.events, EventKind::TurnStarted)[0].detail.get("over_room").is_none());
    assert_eq!(running_at(&w, &office), 1);
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Skipped { .. }));
}

/// Room is all that is gone over. A paused hub, a paused project that does
/// not keep it, a model that is not up, a place turned off, or an ask that
/// blocks it keeps the turn out as before: it waits (or is blocked), and the
/// hub stops what its node runs.
#[test]
fn whatever_else_keeps_a_turn_out_still_does() {
    // The hub paused.
    let Office { mut w, launch, quick, .. } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Queued { .. }));
    assert_eq!(state(&w, &woken), ThreadState::Queued);
    assert_eq!(in_queue(&w, &woken).unwrap().held, Some(QueueHold::Hub { state: HubState::Paused }));
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));

    // Its project paused, keeping nothing.
    let Office { mut w, launch, quick, .. } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold.".into(), keep: Keep { outcomes: Vec::new(), items: Vec::new(), routines: Vec::new() } }),
    );
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Queued { .. }));
    assert_eq!(state(&w, &woken), ThreadState::Queued);

    // Its model not up, while the place is full: it waits for the model.
    let Office { mut w, launch, quick, .. } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.hub(Command::HubModelState(ModelStateSet { model: "quick".into(), state: ModelState::Limited { until: None } })).unwrap();
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Queued { waits_for: Capacity::Model { .. }, .. }));
    assert_eq!(state(&w, &woken), ThreadState::Queued);

    // Its one place turned off: nowhere takes it.
    let Office { mut w, office: place, launch, quick } = office();
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once: None, when_full: None, state: Some(PlaceState::Off), keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }),
    );
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Queued { .. }));
    assert_eq!(state(&w, &woken), ThreadState::Queued);
    assert_eq!(running_at(&w, &place), 0);

    // An ask of its own that blocks it.
    let Office { mut w, launch, quick, .. } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    let mut ask = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: "Which venue?".into(),
        attachments: Vec::new(),
        blocking: true,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Text.example()).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    ask.thread = Some(woken.clone());
    w.ok(World::agent(&woken), Command::AskRaise(ask));
    assert!(matches!(w.hub(begun(&woken)).unwrap().output, Output::Blocked { .. }));
    assert_ne!(state(&w, &woken), ThreadState::Running);
}

/// Once let in, it is a turn like any other: its progress is kept, a stop
/// asks its node to stop it, its end is kept as its last turn, and a stuck
/// verdict releases what it claims.
#[test]
fn a_turn_let_in_over_room_is_stopped_watched_and_ended_as_any_turn() {
    let Office { mut w, launch, quick, .. } = office();
    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    assert_eq!(w.hub(begun(&woken)).unwrap().output, Output::Started);
    let turn = row(&w, &woken).turn.clone().unwrap();

    // Its progress is kept on its row.
    w.hub(Command::HubProgress(TurnProgress { thread: woken.clone(), turn: turn.clone(), last_seq: 42, last_line: Some("Reading the logs".into()), last_at: Some(w.now), context: None })).unwrap();
    assert_eq!(row(&w, &woken).last_seq, 42);
    assert_eq!(row(&w, &woken).last_line, "Reading the logs");

    // A stop asks the hub to stop its node's turn (not merely drop a wait).
    let stop = w.ok(w.member(), Command::ThreadInterrupt(OnThread { thread: woken.clone() }));
    let asked = events_of(&stop.events, EventKind::ThreadInterruptAsked);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].row.id, woken.to_string());
    assert_eq!(state(&w, &woken), ThreadState::Running, "running until its node ends it");

    // Its end is its last turn.
    w.hub(Command::HubTurnEnd(TurnEnd { thread: woken.clone(), turn: Some(turn.clone()), how: HowEnded::Interrupted, reason: Some("stopped".into()) })).unwrap();
    assert_ne!(state(&w, &woken), ThreadState::Running);
    assert_eq!(row(&w, &woken).last_turn.as_ref().map(|over| over.turn.clone()), Some(turn));

    // Its node begins another turn, the place still full: let in over room
    // again. Stuck, with a verdict: what it claimed is handed on and its run
    // fenced, as for any turn.
    let kit = w.outcome(&launch, "Press kit");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let (text, _) = w.file(w.member(), text);
    w.claim(&woken, &text, 4 * HOUR).unwrap();
    assert_eq!(w.hub(begun(&woken)).unwrap().output, Output::Started);
    let again = row(&w, &woken).turn.clone().unwrap();
    let on = OnTurn { thread: woken.clone(), turn: again, reason: Some("judged stuck: it waits on nothing that will come".into()) };
    w.hub(Command::HubNudged(OnTurn { reason: None, ..on.clone() })).unwrap();
    w.pass(30 * MINUTE);
    w.hub(Command::HubStuck(on)).unwrap();
    let item = w.item(&text);
    assert!(item.claim.is_none(), "the stuck turn's claim is let go");
    assert_eq!(item.fenced.map(|f| f.thread), Some(woken.clone()));
}

/// Turning its node off interrupts a turn let in over room with the rest
/// of the node's running turns. The hub never tells the record where a turn
/// its node began runs (no `hub.turn_started`): a thread that never ran a
/// turn the hub handed takes its node from `hub.turn_begun`.
#[test]
fn a_node_turned_off_stops_a_turn_let_in_over_room() {
    let mut w = World::new();
    let local: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "51".repeat(32)) })));
    w.hub(Command::HubLocalNode(HubLocalNode { node: local.clone() })).unwrap();
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("MacBook Pro".into()) }));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here).unwrap().id;
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &place);
    let research = w.role("research", |role| role.at_once = Some(1));
    let going = w.thread_in(&launch, &research, "Already going");
    let woken = w.thread_in(&launch, &research, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    // The record's own turn, handed to the node.
    let turn = row(&w, &going).turn.clone().unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: going.clone(), turn, node: Some(local.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert!(row(&w, &woken).node.is_none(), "it never ran a turn the hub handed");
    let began = w.hub(begun_on(&woken, &local)).unwrap();
    assert_eq!(began.output, Output::Started);
    assert_eq!(events_of(&began.events, EventKind::TurnStarted)[0].detail["over_room"], true);
    assert_eq!(row(&w, &woken).node, Some(local.clone()), "it takes the node running it");
    let off = w.ok(w.member(), Command::NodeTurnOff(OnNode { node: local.clone() }));
    let stopped: Vec<String> = events_of(&off.events, EventKind::ThreadInterruptAsked).iter().map(|e| e.row.id.clone()).collect();
    assert!(stopped.contains(&woken.to_string()), "{stopped:?}");
    assert!(stopped.contains(&going.to_string()), "{stopped:?}");
}

/// The node running the turn keeps it out when that node takes no work
/// (paused, or revoked), though another machine's place has room: the hub
/// then stops what it runs. Told nothing of the node, the record would
/// start it on that other place.
#[test]
fn a_turn_begun_on_a_node_that_takes_no_work_is_not_let_in() {
    for how in ["paused", "revoked"] {
        let mut w = World::new();
        model(&mut w, "quick");
        let quick = w.role("quick work", |role| role.model = Some("quick".into()));
        let studio = pair(&mut w, "Studio server", "1a");
        let lab = pair(&mut w, "Lab server", "2b");
        let launch = w.project("Spring launch");
        let switches: Vec<PlaceSwitch> = w
            .store
            .all::<Place>()
            .unwrap()
            .into_iter()
            .filter(|p| p.node.as_ref().is_some_and(|n| n == &studio || n == &lab))
            .map(|p| PlaceSwitch { place: p.id, on: true })
            .collect();
        assert_eq!(switches.len(), 2, "{how}");
        w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: launch.clone(), threads: Some(switches), jobs: None, job_box: None }));
        let woken = w.thread_in(&launch, &quick, "Woke itself");
        let on = OnNode { node: studio.clone() };
        w.ok(w.member(), if how == "paused" { Command::NodePause(on) } else { Command::NodeRevoke(on) });

        let refused = w.hub(begun_on(&woken, &studio)).unwrap_err();
        assert!(matches!(refused, Rejected::Conflict { .. }), "{how}: {refused:?}");
        assert_ne!(state(&w, &woken), ThreadState::Running, "{how}");
        assert!(row(&w, &woken).node.is_none(), "{how}");
        // The lab has room: only the node named keeps it out.
        assert_eq!(w.hub(begun(&woken)).unwrap().output, Output::Started, "{how}");
    }
}

/// Waiting in the queue for a resource is not waiting for room: refused as
/// a turn wanted is.
#[test]
fn a_thread_waiting_for_a_resource_is_not_let_in() {
    let Office { mut w, launch, quick, .. } = office();
    let holder = w.thread_in(&launch, &quick, "Holds the printer");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let printer = w.resource("The printer", 1);
    let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
    w.ok(World::agent(&holder), take());
    w.ok(World::agent(&woken), take());
    assert!(in_queue(&w, &woken).is_some_and(|e| matches!(e.waits_for, Capacity::Resource { .. })));
    let refused = w.hub(begun(&woken)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

/// The command reads and writes as plain fields; a person's flag left out
/// reads as false, and a node left out is written as none.
#[test]
fn a_turn_begun_reads_and_writes_plainly() {
    let thread = ThreadId::parse("thr_01M9C0K53K2QDXSEJMS303A861").unwrap();
    let read: TurnBegun = serde_json::from_value(serde_json::json!({ "thread": thread })).unwrap();
    assert!(!read.person_waiting);
    assert_eq!(serde_json::to_value(&read).unwrap(), serde_json::json!({ "thread": thread, "person_waiting": false }));
    let node = NodeId::parse("nod_01M9C0K53K2QDXSEJMS303A862").unwrap();
    let on: TurnBegun = serde_json::from_value(serde_json::json!({ "thread": thread, "node": node })).unwrap();
    assert_eq!(on.node, Some(node.clone()));
    assert_eq!(serde_json::to_value(&on).unwrap(), serde_json::json!({ "thread": thread, "person_waiting": false, "node": node }));
    // Begun in a sandbox, where; read back as sent.
    let there = serde_json::json!({ "thread": thread, "person_waiting": false, "node": node, "sandbox_provider": "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01", "sandbox_workspace": "/srv/sandbox/workspace" });
    let begun: TurnBegun = serde_json::from_value(there.clone()).unwrap();
    assert_eq!(serde_json::to_value(&begun).unwrap(), there);
    // As is where the work a thread holds runs; not said, not written.
    let held: ThreadHoldsWork = serde_json::from_value(serde_json::json!({ "thread": thread, "holds_work": true })).unwrap();
    assert_eq!(serde_json::to_value(&held).unwrap(), serde_json::json!({ "thread": thread, "holds_work": true }));
    let there = serde_json::json!({ "thread": thread, "holds_work": true, "sandbox_provider": "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01", "sandbox_workspace": "/srv/sandbox/workspace" });
    assert_eq!(serde_json::to_value(serde_json::from_value::<ThreadHoldsWork>(there.clone()).unwrap()).unwrap(), there);
    assert!(COMMAND_NAMES.contains(&"hub.turn_begun"));
}

// ------------------------- what waits in the queue waits on (P1-1)

/// What the members wrote, as a transcript has it.
#[derive(Clone, Default)]
struct Sent(std::sync::Arc<std::sync::Mutex<Vec<(ThreadId, u64, pill_record::Said)>>>);

impl pill_record::Transcripts for Sent {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<pill_record::Said> {
        self.0.lock().unwrap().iter().find(|(t, s, _)| t == thread && *s == seq).map(|(_, _, said)| said.clone())
    }
}

/// A machine with room for one turn, held by `holder`'s; a thread outside
/// any project (`home`) whose member's first turn ran and ended; a
/// workspace routine that posts into it; and the member's tag of Opus.
struct Home {
    w: World,
    home: ThreadId,
    holder: ThreadId,
    poster: RoutineId,
    opus: TurnMention,
}

fn says(w: &mut World, thread: &ThreadId, text: &str, mentions: Vec<TurnMention>) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions, execution_target: None, draft: None }));
}

/// The running turn of `thread` takes what heads its queue and ends.
fn finish(w: &mut World, thread: &ThreadId) {
    let now = row(w, thread);
    assert_eq!(now.state, ThreadState::Running, "{thread} runs: {now:?}");
    if let Some(took) = now.turn_message.clone().or_else(|| now.queued.first().map(|m| m.id.clone())) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(ends(thread)).unwrap();
}

fn home() -> Home {
    let sent = Sent::default();
    let mut w = World::with(pill_record::SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone())));
    w.harness("claude");
    w.harness("codex");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "Opus".into(),
            names: ModelNames { harnesses: ["claude", "codex"].into_iter().map(|h| HarnessName { harness: h.into(), name: "opus".into() }).collect(), providers: Vec::new() },
            efforts: vec!["high".into()],
            accounts: Vec::new(),
        }),
    );
    w.place("The machine", 1);
    let holder = w.thread(None, "Holds the machine");
    let home = w.thread(None, "Shared plans");
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Morning post".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: home.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let poster: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    sent.0.lock().unwrap().push((home.clone(), 2, pill_record::Said { member: w.owner.clone(), text: "Draft the notes".into(), at: None }));
    says(&mut w, &home, "Draft the notes", Vec::new());
    assert_eq!(w.hub(wants(&home)).unwrap().output, Output::Started, "its first turn starts at once");
    finish(&mut w, &home);
    let opus = TurnMention::Model { model: "Opus".into(), harness: Some("claude".into()), effort: Some("high".into()), label: None };
    Home { w, home, holder, poster, opus }
}

impl Home {
    /// The holder takes the machine's one slot.
    fn occupy(&mut self) {
        let holder = self.holder.clone();
        says(&mut self.w, &holder, "Keep going", Vec::new());
        assert_eq!(self.w.hub(wants(&holder)).unwrap().output, Output::Started, "the holder takes the machine");
    }

    /// The holder's turn ends: the queue lets the next turn in.
    fn free(&mut self) {
        let holder = self.holder.clone();
        finish(&mut self.w, &holder);
    }

    /// The poster runs once: its message waits in `home`'s queue, last.
    fn routine_posts(&mut self) -> String {
        self.w.ok(self.w.member(), Command::RoutineRunNow(OnRoutine { routine: self.poster.clone() }));
        let last = row(&self.w, &self.home).queued.last().cloned().expect("the routine's message waits");
        assert_eq!(last.from_routine.as_ref(), Some(&self.poster), "the premise: the routine's message: {last:?}");
        last.id
    }

    /// The member's message, tagging Opus: its id.
    fn member_posts(&mut self) -> String {
        let (home, opus) = (self.home.clone(), self.opus.clone());
        says(&mut self.w, &home, "Have @Opus draft it", vec![opus]);
        let last = row(&self.w, &self.home).queued.last().cloned().expect("the member's message waits");
        assert!(matches!(last.by, Actor::Member { .. }), "the premise: the member's message: {last:?}");
        last.id
    }

    /// `home`'s turn waits for the machine.
    fn waits(&mut self, what: &str) {
        let wanted = self.w.hub(wants(&self.home)).unwrap();
        assert!(matches!(wanted.output, Output::Queued { waits_for: Capacity::Place { .. }, .. }), "{what}: it waits for the machine: {:?}", wanted.output);
    }

    /// Its node begins `home`'s turn over the machine's room: started, no
    /// one's, granting nothing, the run of no routine's message, and what
    /// waits in its queue still there.
    fn begun_over_room(&mut self, what: &str) -> Thread {
        let waiting: Vec<String> = row(&self.w, &self.home).queued.iter().map(|m| m.id.clone()).collect();
        let began = self.w.hub(begun(&self.home)).unwrap();
        assert_eq!(began.output, Output::Started, "{what}");
        assert_eq!(events_of(&began.events, EventKind::TurnStarted)[0].detail["over_room"], true, "{what}");
        let now = row(&self.w, &self.home);
        assert_eq!(now.state, ThreadState::Running, "{what}");
        assert_eq!(now.turn_by, None, "{what}: no one's turn: its node took no message of the queue");
        assert!(now.granted_models.is_empty(), "{what}: grants nothing: {:?}", now.granted_models);
        assert!(now.turn_routine_run.is_none(), "{what}: the run of no message of the queue");
        assert_eq!(now.queued.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), waiting, "{what}: what waits in the queue waits on");
        now
    }
}

/// A workspace routine's turn held the thread; a member's message waits in
/// its queue. A turn its node began is no member's: the hold stays through
/// it, and is let go only once the member's message is let in as his turn.
#[test]
fn a_turn_its_node_began_leaves_a_workspace_routines_hold_for_the_members_waiting_turn() {
    let mut h = home();
    h.routine_posts();
    assert_eq!(h.w.hub(wants(&h.home)).unwrap().output, Output::Started, "the routine's turn starts at once");
    finish(&mut h.w, &h.home);
    assert_eq!(row(&h.w, &h.home).routine_hold, Some(h.poster.clone()), "the premise: the routine's turn holds it");
    h.occupy();
    let his = h.member_posts();
    h.waits("the member's turn");
    let waiting = row(&h.w, &h.home);
    assert!(matches!(waiting.turn_by, Some(Actor::Member { .. })), "the premise: his turn waits: {:?}", waiting.turn_by);
    assert_eq!(waiting.granted_models, vec![h.opus.clone()], "the premise: with his tag");

    let now = h.begun_over_room("begun ahead of his message");
    assert_eq!(now.routine_hold, Some(h.poster.clone()), "the hold stays: the turn is no member's");
    assert_eq!(now.turn_routine, Some(h.poster.clone()), "held, it is the routine's turn still (fail-closed)");
    assert_eq!(now.queued.first().map(|m| m.id.clone()), Some(his.clone()));
    h.w.hub(ends(&h.home)).unwrap();
    assert_eq!(row(&h.w, &h.home).routine_hold, Some(h.poster.clone()), "its end lets no hold go");

    // His message is let in as his turn: then the hold goes.
    h.waits("his message, after the begun turn");
    h.free();
    let his_turn = row(&h.w, &h.home);
    assert_eq!(his_turn.state, ThreadState::Running, "let in");
    assert!(matches!(his_turn.turn_by, Some(Actor::Member { .. })), "his turn: {:?}", his_turn.turn_by);
    assert_eq!(his_turn.granted_models, vec![h.opus.clone()], "with his tag");
    assert_eq!(his_turn.routine_hold, None, "his turn lets the hold go");
}

/// A member's turn tagging Opus was cut short; its carry-on waits in the
/// queue, tagged. A turn its node began ahead of it keeps what the cut turn
/// kept for the carry-on and is granted none of its tags; the carry-on then
/// runs as his, with his tag, and uses it up.
#[test]
fn a_turn_its_node_began_keeps_a_cut_turn_for_its_carry_on_and_grants_none_of_its_tags() {
    let mut h = home();
    let printer = h.w.resource("The printer", 1);
    let take = |r: &ResourceId| Command::ResourceTake(ResourceTake { resource: r.clone(), by: None, lease: None, amount: None });
    let errands = h.w.thread(None, "Errands");
    h.w.ok(World::agent(&errands), take(&printer));
    // His turn, tagging Opus, takes its message, waits for the printer and
    // is cut short.
    h.member_posts();
    assert_eq!(h.w.hub(wants(&h.home)).unwrap().output, Output::Started);
    let took = row(&h.w, &h.home).queued[0].id.clone();
    h.w.hub(Command::HubQueuedSent(QueuedOne { thread: h.home.clone(), message: took })).unwrap();
    h.w.ok(World::agent(&h.home), take(&printer));
    let turn = row(&h.w, &h.home).turn.clone().unwrap();
    let cut = h.w.hub(Command::HubTurnCut(TurnCut { thread: h.home.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(&cut.output, Output::Queued { waits_for: Capacity::Resource { .. }, .. }), "{:?}", cut.output);
    let kept = h
        .w
        .hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(h.home.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) }))
        .unwrap();
    let carry = events_of(&kept.events, EventKind::ThreadMessageQueued)[0].detail["message"].as_str().unwrap().to_owned();
    // The machine taken, the printer given back: his carry-on waits for
    // the machine.
    h.occupy();
    h.w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
    let waiting = row(&h.w, &h.home);
    assert_eq!(waiting.state, ThreadState::Queued, "the premise: the carry-on waits: {waiting:?}");
    assert!(matches!(in_queue(&h.w, &h.home).map(|e| e.waits_for), Some(Capacity::Place { .. })));
    assert_eq!(waiting.granted_models, vec![h.opus.clone()], "the premise: his carry-on, tagged");
    let cut_for = waiting.cut_for.clone();
    assert_eq!(cut_for.as_ref().and_then(|c| c.message.as_deref()), Some(carry.as_str()), "the premise: kept for his carry-on");

    let now = h.begun_over_room("begun ahead of his carry-on");
    assert_eq!(now.cut_for, cut_for, "what his cut turn kept stays for his carry-on");
    h.w.hub(ends(&h.home)).unwrap();
    let after = row(&h.w, &h.home);
    assert_eq!(after.cut_for, cut_for, "and still once it ended");
    assert!(after.granted_models.is_empty());

    // His carry-on runs as his, with his tag, and uses it up.
    h.waits("his carry-on, after the begun turn");
    h.free();
    let his = row(&h.w, &h.home);
    assert_eq!(his.state, ThreadState::Running, "let in");
    assert_eq!(his.queued[0].id, carry);
    assert!(matches!(his.turn_by, Some(Actor::Member { .. })), "{:?}", his.turn_by);
    assert_eq!(his.granted_models, vec![h.opus.clone()]);
    assert!(his.cut_for.is_none(), "used up by the turn that carries it on");
}

/// A routine's message waits in the queue with its run. A turn its node
/// began ahead of it is not that run's: it fails, and the run neither fails
/// nor counts against the routine. Let in later, the message's own turn is
/// the run's, and its failure is.
#[test]
fn a_turn_its_node_began_ahead_of_a_routines_message_ends_no_run_of_it() {
    let mut h = home();
    h.occupy();
    h.routine_posts();
    h.waits("the routine's turn");
    let run_id = row(&h.w, &h.home).turn_routine_run.clone().expect("the premise: the turn that waits is the run's");
    let run_of = |w: &World| w.store.find::<Run>(run_id.as_str()).unwrap().expect("the run is there");
    let failures = |w: &World, r: &RoutineId| w.store.find::<Routine>(r.as_str()).unwrap().expect("the routine is there").failures;
    let before = serde_json::to_value(run_of(&h.w)).unwrap();

    let now = h.begun_over_room("begun ahead of the routine's message");
    assert_eq!(now.turn_routine, Some(h.poster.clone()), "it stays the routine's turn (fail-closed)");
    h.w.hub(Command::HubTurnEnd(TurnEnd { thread: h.home.clone(), turn: now.turn.clone(), how: HowEnded::Failed, reason: Some("the model's provider was unreachable".into()) })).unwrap();
    assert_eq!(serde_json::to_value(run_of(&h.w)).unwrap(), before, "the run is not ended by a turn not its own");
    assert_eq!(failures(&h.w, &h.poster), 0, "nothing counts against the routine");
    assert_eq!(row(&h.w, &h.home).routine_runs.values().cloned().collect::<Vec<_>>(), vec![run_id.clone()], "its message waits with its run");

    // The message's own turn is the run's, and its failure is.
    h.waits("the routine's message, after the begun turn");
    h.free();
    let theirs = row(&h.w, &h.home);
    assert_eq!(theirs.state, ThreadState::Running, "let in");
    assert_eq!(theirs.turn_routine_run.as_ref(), Some(&run_id), "let in as its run");
    if let Some(took) = theirs.may_take().map(str::to_owned) {
        h.w.hub(Command::HubQueuedSent(QueuedOne { thread: h.home.clone(), message: took })).unwrap();
    }
    h.w.hub(Command::HubTurnEnd(TurnEnd { thread: h.home.clone(), turn: theirs.turn.clone(), how: HowEnded::Failed, reason: Some("the model's provider was unreachable".into()) })).unwrap();
    assert_eq!(run_of(&h.w).result, Some(RunResult::Failed), "its own turn's failure is the run's");
    assert_eq!(failures(&h.w, &h.poster), 1, "counted once");
}

// --------------------------- bound to the node running it (P1-2)

/// Two paired machines, the studio and the lab, each with room for one,
/// both the project's places, the lab listed first.
struct Machines {
    w: World,
    studio: NodeId,
    lab: NodeId,
    at_studio: PlaceId,
    at_lab: PlaceId,
    launch: ProjectId,
    quick: RoleId,
}

fn machines() -> Machines {
    let mut w = World::new();
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let studio = pair(&mut w, "Studio server", "1a");
    let lab = pair(&mut w, "Lab server", "2b");
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine is a place").id;
    let (at_studio, at_lab) = (place_of(&w, &studio), place_of(&w, &lab));
    for place in [&at_studio, &at_lab] {
        w.ok(
            w.member(),
            Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once: Some(1), when_full: None, state: None, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }),
        );
    }
    let launch = w.project("Spring launch");
    let switches = [&at_lab, &at_studio].into_iter().map(|p| PlaceSwitch { place: p.clone(), on: true }).collect();
    w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: launch.clone(), threads: Some(switches), jobs: None, job_box: None }));
    Machines { w, studio, lab, at_studio, at_lab, launch, quick }
}

/// The studio's place is off, its machine still running; the lab has
/// room. A turn the studio runs is not let in at the lab: the lab runs
/// nothing of it. The lab's own turn is let in there.
#[test]
fn a_turn_begun_on_a_node_whose_place_is_off_is_not_let_in_at_another_nodes_place() {
    let Machines { mut w, studio, lab, at_studio, at_lab, launch, quick } = machines();
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate { place: at_studio.clone(), name: None, kind: None, at_once: None, when_full: None, state: Some(PlaceState::Off), keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }),
    );
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    assert!(!matches!(began.output, Output::Started), "{:?}", began.output);
    assert!(events_of(&began.events, EventKind::TurnStarted).is_empty());
    assert_ne!(state(&w, &woken), ThreadState::Running);
    assert_eq!(running_at(&w, &at_lab), 0, "the lab runs nothing of the studio's turn");
    assert_ne!(row(&w, &woken).node, Some(studio.clone()));

    // Begun on the lab, it is let in there.
    assert_eq!(w.hub(begun_on(&woken, &lab)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &woken).place, Some(at_lab.clone()));
    assert_eq!(row(&w, &woken).node, Some(lab));
}

/// Both machines' places are on and cover it, the lab's listed first. A
/// turn the studio runs is let in at the studio, never the lab, and counts
/// against the studio's room: a second, the studio full and the lab with
/// room, is let in over the studio's room, at the studio.
#[test]
fn a_turn_begun_on_a_node_is_let_in_at_that_nodes_place_and_counts_there() {
    let Machines { mut w, studio, at_studio, at_lab, launch, quick, .. } = machines();
    let first = w.thread_in(&launch, &quick, "Woke first");
    let second = w.thread_in(&launch, &quick, "Woke second");
    assert!(row(&w, &first).place.is_none(), "the premise: kept to no place");

    let began = w.hub(begun_on(&first, &studio)).unwrap();
    assert_eq!(began.output, Output::Started);
    assert!(events_of(&began.events, EventKind::TurnStarted)[0].detail.get("over_room").is_none(), "the studio had room");
    assert_eq!(row(&w, &first).place, Some(at_studio.clone()), "at the studio, though the lab is listed first");
    assert_eq!((running_at(&w, &at_studio), running_at(&w, &at_lab)), (1, 0));

    let again = w.hub(begun_on(&second, &studio)).unwrap();
    assert_eq!(again.output, Output::Started);
    assert_eq!(events_of(&again.events, EventKind::TurnStarted)[0].detail["over_room"], true, "over the studio's room, not into the lab's");
    assert_eq!(row(&w, &second).place, Some(at_studio.clone()));
    assert_eq!((running_at(&w, &at_studio), running_at(&w, &at_lab)), (2, 0));
}

/// A thread whose last turn ran on the lab is begun on the studio: it runs
/// at the studio's place and on the studio, so turning the studio off stops
/// it and turning the lab off does not.
#[test]
fn a_turn_begun_on_another_node_than_its_last_runs_on_that_node() {
    let Machines { mut w, studio, lab, at_studio, at_lab, launch, quick } = machines();
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&woken)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &woken).place, Some(at_lab.clone()), "the premise: its last turn at the lab, listed first");
    let turn = row(&w, &woken).turn.clone().unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: woken.clone(), turn, node: Some(lab.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(ends(&woken)).unwrap();
    assert_eq!(row(&w, &woken).node, Some(lab.clone()), "the premise: it ran on the lab");

    assert_eq!(w.hub(begun_on(&woken, &studio)).unwrap().output, Output::Started);
    let now = row(&w, &woken);
    assert_eq!(now.place, Some(at_studio.clone()), "at the studio's place, not where it last ran");
    assert_eq!(now.node, Some(studio.clone()), "on the node running it, not the one it last ran on");

    let lab_off = w.ok(w.member(), Command::NodeTurnOff(OnNode { node: lab.clone() }));
    let stopped: Vec<String> = events_of(&lab_off.events, EventKind::ThreadInterruptAsked).iter().map(|e| e.row.id.clone()).collect();
    assert!(!stopped.contains(&woken.to_string()), "the lab runs nothing of it: {stopped:?}");
    let studio_off = w.ok(w.member(), Command::NodeTurnOff(OnNode { node: studio.clone() }));
    let stopped: Vec<String> = events_of(&studio_off.events, EventKind::ThreadInterruptAsked).iter().map(|e| e.row.id.clone()).collect();
    assert!(stopped.contains(&woken.to_string()), "turning the studio off stops it: {stopped:?}");
}

// ------------------- a turn its node began is said of as it starts (P2-1)

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// A workspace with the owner's iMessage assistant line, no place yet.
fn assistant_world() -> World {
    let mut w = World::new();
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() }),
    );
    w
}

/// What `from` writes on the iMessage line, with its provider id.
fn heard(from: &str, text: &str, id: &str) -> Command {
    let mut came = ChannelReceived::text("imessage", at("phone", from), text, 1);
    came.id = Some(id.into());
    Command::HubChannelReceived(came)
}

/// The cannot-place notices the record keeps.
fn cannot_place_notices(w: &World) -> usize {
    w.store.all::<Notice>().unwrap().iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with("cannot-place:"))).count()
}

/// The member's message waits on his assistant thread's line; its node
/// begins a turn of its own. No `hub.turn_started` follows a turn a node
/// began, so the turn is said of as it starts: running from now, taking
/// none of the queue (nothing queued is what it may take), bound where the
/// thread last answered, never to the head's conversation. What he sends
/// next on the line never overtakes the head: it joins it, where it waits.
#[test]
fn a_turn_its_node_began_is_said_to_take_none_of_the_queue_as_it_starts() {
    let mut w = assistant_world();
    let home = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");
    w.hub(heard(OWNER_PHONE, "X", "x-1")).unwrap();
    let prev = row(&w, &home);
    assert_eq!(prev.queued.len(), 1, "the premise: his message waits: {:?}", prev.queued);
    let x = prev.queued[0].id.clone();

    assert_eq!(w.hub(begun(&home)).unwrap().output, Output::Started);
    let now = row(&w, &home);
    assert_eq!(now.state, ThreadState::Running);
    assert_eq!(now.running_since, Some(w.now), "running from now");
    assert_eq!(now.turn_message, None, "it took none of the queue");
    assert!(!now.turn_unsaid, "said of as it starts: no `hub.turn_started` follows");
    assert_eq!(now.may_take(), None, "nothing queued is what it may take");
    assert_eq!(now.turn_reply_on, prev.turn_binding(None), "bound as a turn taking none, never to the head's conversation");
    assert_eq!(now.queued.first().map(|m| m.id.clone()), Some(x.clone()), "his message waits on");

    // He writes again on the line: never steered past his waiting message,
    // it joins it where it waits.
    let applied = w.hub(heard(OWNER_PHONE, "Y", "x-2")).unwrap();
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty(), "never steered past X");
    let queued = events_of(&applied.events, EventKind::ThreadMessageQueued);
    assert!(queued.iter().any(|e| e.detail.get("coalesced").is_some()), "joined onto X: {queued:?}");
    let after = row(&w, &home);
    assert_eq!(after.queued.iter().map(|m| (m.id.as_str(), m.text.as_str())).collect::<Vec<_>>(), [(x.as_str(), "X\n\nY")]);
}

/// A peer's question waits at the head of the thread's queue; its node
/// begins a turn of its own, which takes none of it. Answered in that turn,
/// the question's copy leaves the queue: never delivered again after.
#[test]
fn a_question_answered_in_a_turn_its_node_began_leaves_no_copy() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let asked = w.ok(World::agent(&kit), Command::ThreadAskPeer(ThreadAskPeer { thread: quotes.clone(), text: "Which photos?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("asking gave {:?}", asked.output) };
    assert_eq!(row(&w, &quotes).queued.first().map(|m| m.id.clone()), Some(question.clone()), "the premise: it heads the queue");

    assert_eq!(w.hub(begun(&quotes)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &quotes).may_take(), None);
    w.ok(World::agent(&quotes), Command::ThreadAnswerPeer(ThreadAnswerPeer { question: question.clone(), text: "The first three.".into() }));
    let now = row(&w, &quotes);
    assert!(now.queued.iter().all(|m| m.id != question), "its copy left the queue: {:?}", now.queued);
    assert!(now.peer_questions.iter().all(|q| q.id != question), "answered");
}

// --------- kept out on its node, it waits as any turn wanted (P2-2, M1)

fn place_update(w: &mut World, place: &PlaceId, at_once: Option<u32>, state: Option<PlaceState>) {
    w.ok(
        w.member(),
        Command::PlaceUpdate(PlaceUpdate { place: place.clone(), name: None, kind: None, at_once, when_full: None, state, keeps_idle: None, updates: None, clear_keeps_idle: false, region: None }),
    );
}

/// Why a turn the studio began waits when another place would take it:
/// its node may not run it, never that a place is full or not offered.
const STUDIO_REFUSED: &str = "its turn began on Studio server, which may not run it here";

fn says_studio_refused(w: &World, thread: &ThreadId) {
    let entry = in_queue(w, thread).expect("in the queue");
    assert_eq!(entry.why.as_deref(), Some(STUDIO_REFUSED), "{entry:?}");
}

/// Queued, waiting for what: the output's and the queue entry's alike.
fn queued_for(w: &World, thread: &ThreadId, output: &Output) -> Capacity {
    let Output::Queued { waits_for, .. } = output else { panic!("queued: {output:?}") };
    assert_eq!(state(w, thread), ThreadState::Queued);
    assert_eq!(in_queue(w, thread).expect("in the queue").waits_for, *waits_for);
    waits_for.clone()
}

/// The studio's place is off; the lab has room. A turn the studio began is
/// kept out, as before, but it waits as any turn wanted would: for no
/// place of the studio's, and never said to be unplaceable, since the lab
/// would take it. The queue lets it in at the lab once it is weighed again.
#[test]
fn a_turn_kept_out_on_its_node_waits_for_no_place_of_that_node() {
    let Machines { mut w, studio, at_studio, at_lab, launch, quick, .. } = machines();
    place_update(&mut w, &at_studio, None, Some(PlaceState::Off));
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    let waits = queued_for(&w, &woken, &began.output);
    assert!(!matches!(waits, Capacity::Place { .. }), "never kept to a place: {waits:?}");
    assert!(matches!(waits, Capacity::Model { .. }), "{waits:?}");
    assert_eq!(cannot_place_notices(&w), 0, "the lab would take it: never said to be nowhere");
    says_studio_refused(&w, &woken);
    assert_eq!(running_at(&w, &at_lab), 0, "not started: its node runs the turn the hub stops");

    // Weighed again (the lab's room changed): let in at the lab.
    place_update(&mut w, &at_lab, Some(2), None);
    let now = row(&w, &woken);
    assert_eq!(now.state, ThreadState::Running, "{:?}", in_queue(&w, &woken));
    assert_eq!(now.place, Some(at_lab));
    assert_eq!(cannot_place_notices(&w), 0);
}

/// Its role runs only at the lab: a turn the studio began is kept out
/// there, never said to be unplaceable (the lab takes the role), and the
/// queue lets it in at the lab.
#[test]
fn a_turn_kept_out_on_its_node_by_its_roles_places_is_never_said_to_be_nowhere() {
    let Machines { mut w, studio, at_lab, launch, .. } = machines();
    let lab_only = w.role("lab work", |role| {
        role.model = Some("quick".into());
        role.may_use = MayUse { connections: Vec::new(), places: vec![at_lab.clone()] };
    });
    let woken = w.thread_in(&launch, &lab_only, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    let waits = queued_for(&w, &woken, &began.output);
    assert!(!matches!(waits, Capacity::Place { .. }), "{waits:?}");
    assert_eq!(cannot_place_notices(&w), 0);
    says_studio_refused(&w, &woken);
    place_update(&mut w, &at_lab, Some(2), None);
    assert_eq!(state(&w, &woken), ThreadState::Running);
    assert_eq!(row(&w, &woken).place, Some(at_lab));
}

/// What would keep any turn out keeps it out, and is what it waits for: its
/// project paused, it waits held by the pause; its role running only at a
/// place the project does not offer, nowhere takes it and that is said.
#[test]
fn a_turn_kept_out_on_its_node_waits_for_what_keeps_any_turn_out() {
    let Machines { mut w, studio, at_studio, launch, quick, .. } = machines();
    place_update(&mut w, &at_studio, None, Some(PlaceState::Off));
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold.".into(), keep: Keep::default() }));
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    queued_for(&w, &woken, &began.output);
    assert!(matches!(in_queue(&w, &woken).unwrap().held, Some(QueueHold::Project { .. })), "{:?}", in_queue(&w, &woken));

    let Machines { mut w, studio, launch, .. } = machines();
    let elsewhere = w.place("Not offered", 1);
    let stray = w.role("stray work", |role| {
        role.model = Some("quick".into());
        role.may_use = MayUse { connections: Vec::new(), places: vec![elsewhere.clone()] };
    });
    let woken = w.thread_in(&launch, &stray, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    assert_eq!(queued_for(&w, &woken, &began.output), Capacity::Role { role: stray });
    assert_eq!(cannot_place_notices(&w), 1, "nowhere takes it, and that is said");
}

/// Pinned to the lab, a turn the studio began is kept out and waits for the
/// lab, where it is pinned; the queue lets it in there.
#[test]
fn a_turn_begun_on_a_node_other_than_its_pin_waits_for_its_pin() {
    let Machines { mut w, studio, at_lab, launch, quick, .. } = machines();
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: woken.clone(), place: Some(at_lab.clone()) }));
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    assert_eq!(queued_for(&w, &woken, &began.output), Capacity::Place { place: at_lab.clone() });
    assert_eq!(cannot_place_notices(&w), 0);
    says_studio_refused(&w, &woken);
    place_update(&mut w, &at_lab, Some(2), None);
    assert_eq!(state(&w, &woken), ThreadState::Running);
    assert_eq!(row(&w, &woken).place, Some(at_lab));
}

/// A contact's conversation runs only at the lab: a turn the studio began
/// for it is kept out (never at the studio), never said to be unplaceable,
/// and the queue lets it in at the lab.
#[test]
fn a_contacts_turn_begun_on_another_node_is_kept_out_and_let_in_where_they_run() {
    let mut w = assistant_world();
    let studio = pair(&mut w, "Studio server", "1a");
    let lab = pair(&mut w, "Lab server", "2b");
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine is a place").id;
    let (at_studio, at_lab) = (place_of(&w, &studio), place_of(&w, &lab));
    for place in [&at_studio, &at_lab] {
        place_update(&mut w, place, Some(1), None);
    }
    w.hub(heard("+15550123", "hi it's Ana", "a-1")).unwrap();
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "+15550123").expect("her request").id;
    let ana: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(at_lab.clone())),
            name: Some("Ana".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let theirs = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == ana)).expect("their conversation").id;

    let began = w.hub(begun_on(&theirs, &studio)).unwrap();
    let waits = queued_for(&w, &theirs, &began.output);
    assert_ne!(waits, Capacity::Place { place: at_studio.clone() }, "never kept to the studio");
    assert_eq!(cannot_place_notices(&w), 0, "where they run takes them: never said to be nowhere");
    says_studio_refused(&w, &theirs);
    assert_eq!(running_at(&w, &at_studio), 0);
    place_update(&mut w, &at_lab, Some(2), None);
    assert_eq!(state(&w, &theirs), ThreadState::Running);
    assert_eq!(row(&w, &theirs).place, Some(at_lab));
}

/// The owner's thread whose target is a cloud sandbox of its own: a turn a
/// paired machine began runs on that machine, at its place, in no sandbox;
/// one with no machine named is let in at no place, as for its sandbox.
#[test]
fn a_turn_a_machine_began_for_a_sandbox_thread_runs_on_that_machine() {
    let mut w = World::new();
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
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::SandboxAuto) }));
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: "careful".into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: "careful".into(), names, efforts: Vec::new(), accounts: Vec::new() }));
    w.hub(Command::HubModelState(ModelStateSet { model: "careful".into(), state: ModelState::Up })).unwrap();
    let studio = pair(&mut w, "Studio server", "0d");
    let at_studio = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("a paired machine is a place").id;
    let cloud_thread = |w: &mut World, title: &str| -> ThreadId {
        let mut create = new_thread(None, title);
        create.model = Some("careful".into());
        made(&w.ok(w.member(), Command::ThreadCreate(create)))
    };

    let on_studio = cloud_thread(&mut w, "Begun on the studio");
    assert_eq!(w.hub(begun_on(&on_studio, &studio)).unwrap().output, Output::Started);
    let now = row(&w, &on_studio);
    assert_eq!((now.place.clone(), now.node.clone(), now.sandbox_provider.clone(), now.turn_in_sandbox), (Some(at_studio), Some(studio), None, false), "{now:?}");

    let anywhere = cloud_thread(&mut w, "Begun with no machine named");
    assert_eq!(w.hub(begun(&anywhere)).unwrap().output, Output::Started);
    let now = row(&w, &anywhere);
    assert_eq!((now.place.clone(), now.node.clone()), (None, None), "at no place, as for its sandbox: {now:?}");
}

/// Where no place takes threads, a turn its paired machine began starts at
/// no place, on that machine.
#[test]
fn with_no_place_for_threads_a_turn_begun_on_a_node_starts_at_none_on_it() {
    let mut w = World::new();
    let studio = pair(&mut w, "Studio server", "1a");
    let at_studio = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("a paired machine is a place").id;
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: at_studio }));
    assert!(w.store.all::<Place>().unwrap().iter().all(|p| !p.kind.takes_threads()), "the premise: no place takes threads");
    let launch = w.project("Spring launch");
    let woken = w.thread(Some(&launch), "Woke itself");
    assert_eq!(w.hub(begun_on(&woken, &studio)).unwrap().output, Output::Started);
    let now = row(&w, &woken);
    assert_eq!((now.place.clone(), now.node.clone()), (None, Some(studio)), "{now:?}");
}

// ---- weighed again once the turn its node was refused is over (#48821 M1)

/// The hub's word, once a turn its node began and it refused is over, that
/// the queue be weighed again for the thread: only if it waits, for no one
/// new.
fn reweigh(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: true })
}

/// The studio's place is off; the lab has room. A turn the studio began is
/// kept out and waits, and nothing of the room changes. Asked again as the
/// studio's turn (still running there) it is kept out still. The hub's word
/// that the studio's turn is over
/// weighs the queue again: it is let in at the lab, with no other change of
/// room. That word for a thread no longer waiting is refused, and starts
/// nothing.
#[test]
fn the_hubs_word_that_a_refused_turn_is_over_lets_the_thread_in_where_there_is_room() {
    let Machines { mut w, studio, at_studio, at_lab, launch, quick, .. } = machines();
    place_update(&mut w, &at_studio, None, Some(PlaceState::Off));
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    queued_for(&w, &woken, &began.output);
    says_studio_refused(&w, &woken);

    // Its node runs the turn still: never let in beside it.
    let again = w.hub(begun_on(&woken, &studio)).unwrap();
    queued_for(&w, &woken, &again.output);
    assert!(events_of(&again.events, EventKind::TurnStarted).is_empty());
    assert_eq!(running_at(&w, &at_lab), 0);

    // Over: weighed again, let in at the lab.
    let weighed = w.hub(reweigh(&woken)).unwrap();
    assert_eq!(events_of(&weighed.events, EventKind::QueueAdmitted).len(), 1, "{:?}", weighed.events);
    assert_eq!(events_of(&weighed.events, EventKind::TurnStarted).len(), 1);
    let now = row(&w, &woken);
    assert_eq!((now.state, now.place.clone()), (ThreadState::Running, Some(at_lab.clone())));
    assert!(in_queue(&w, &woken).is_none());

    // Running now: the word is passed over, and starts or queues nothing.
    let running = w.hub(reweigh(&woken)).unwrap();
    assert!(matches!(running.output, Output::Skipped { .. }), "{:?}", running.output);
    assert!(events_of(&running.events, EventKind::TurnStarted).is_empty());
    assert_eq!((state(&w, &woken), running_at(&w, &at_lab)), (ThreadState::Running, 1));
    w.hub(ends(&woken)).unwrap();
    assert!(w.hub(reweigh(&woken)).is_err(), "idle: never started or queued again");
    assert_ne!(state(&w, &woken), ThreadState::Queued);
    assert_eq!(running_at(&w, &at_lab), 0);
}

/// With no place that has room (the lab full, the studio off), the hub's
/// word leaves the thread waiting, starting nothing; the lab's room, once
/// it frees, lets it in as any thread waiting in the queue.
#[test]
fn with_no_room_anywhere_the_hubs_word_leaves_a_refused_turn_waiting() {
    let Machines { mut w, studio, at_studio, at_lab, launch, quick, .. } = machines();
    place_update(&mut w, &at_studio, None, Some(PlaceState::Off));
    let busy = w.thread_in(&launch, &quick, "Busy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    assert_eq!(row(&w, &busy).place, Some(at_lab.clone()), "the premise: the lab is full");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let began = w.hub(begun_on(&woken, &studio)).unwrap();
    queued_for(&w, &woken, &began.output);

    let weighed = w.hub(reweigh(&woken)).unwrap();
    queued_for(&w, &woken, &weighed.output);
    assert!(events_of(&weighed.events, EventKind::TurnStarted).is_empty(), "{:?}", weighed.events);
    assert!(events_of(&weighed.events, EventKind::QueueAdmitted).is_empty());
    assert_eq!(running_at(&w, &at_lab), 1);

    // The lab frees: let in there.
    w.hub(ends(&busy)).unwrap();
    let now = row(&w, &woken);
    assert_eq!((now.state, now.place), (ThreadState::Running, Some(at_lab)));
}

/// Waiting for a resource, the hub's word is refused as any turn wanted is,
/// and moves nothing.
#[test]
fn the_hubs_word_never_weighs_a_thread_waiting_for_a_resource() {
    let Office { mut w, launch, quick, .. } = office();
    let holder = w.thread_in(&launch, &quick, "Holds the printer");
    let waiting = w.thread_in(&launch, &quick, "Needs the printer");
    let printer = w.resource("The printer", 1);
    let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
    w.ok(World::agent(&holder), take());
    w.ok(World::agent(&waiting), take());
    assert!(in_queue(&w, &waiting).is_some_and(|e| matches!(e.waits_for, Capacity::Resource { .. })), "the premise");
    let refused = w.hub(reweigh(&waiting)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(in_queue(&w, &waiting).is_some_and(|e| matches!(e.waits_for, Capacity::Resource { .. })));
}
