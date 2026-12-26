//! Invariant 9 for a turn that waits while its queue changes: the turn is
//! for whom heads the queue when it is let in, and that run's.
//!
//! A routine's message moved, cancelled or folded to the head of a queue
//! whose turn waited as a member's makes the turn that waits the
//! routine's: let in, it starts and is admitted as that run's, granted
//! nothing of the member's tags, and sets no routine off; stopped before
//! it starts, its end and its cancelled wait say the routine, whoever
//! stops it. A row an older record kept with the member's turn over a
//! routine's head is judged again as it is let in. The other way round,
//! a member's message brought ahead of a routine's makes the turn his,
//! with his tags, and it sets routines off.
//!
//! A workspace routine's hold follows the turn that starts, never one
//! that only waited at the head. The hub's carry-on of a turn cut short
//! keeps what it carried, whatever heads the queue, and a member's cut
//! turn kept for his carry-on stays kept while another message runs
//! ahead of it.
//!
//! Every other way a waiting turn's queue changes (a question, an answer,
//! a wake, a told line, a line's message, a fresh worker taking a failed
//! one's lines) keeps the turn for what heads the queue and its standing in
//! step; a member's message never takes over a carried Hive wait, and one
//! moved to the head of a Hive wait is let in at once. On a routine's
//! run's doing (a wake fired or joined, a board wake queued or re-marked,
//! a told line, a line's message joined to the run's) each makes the
//! turn that waits that run's at once; a told line of a run's never joins
//! one of nobody's, and has a turn of its own. A wait whose
//! history is lost keeps a routine's mark its head carries. A wait parked
//! with its project, or one its thread no longer has, says the routine as
//! it goes.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_queued_reorder::`.

use crate::common;

use std::sync::{Arc, Mutex};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, Said, SqliteStore, TOLD, Transcripts};

// ------------------------------------------------------------- the world

/// The messages members sent, as a transcript would have them.
#[derive(Clone, Default)]
struct Sent(Arc<Mutex<Vec<(ThreadId, u64, Said)>>>);

impl Sent {
    fn say(&self, thread: &ThreadId, seq: u64, member: &MemberId, text: &str) {
        self.0.lock().unwrap().push((thread.clone(), seq, Said { member: member.clone(), text: text.into(), at: None }));
    }
}

impl Transcripts for Sent {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<Said> {
        self.0.lock().unwrap().iter().find(|(t, s, _)| t == thread && *s == seq).map(|(_, _, said)| said.clone())
    }
}

/// A folder of its own for a test's record, removed when it ends.
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Home {
    /// Kept for as long as the test runs: the record lives in it.
    _dir: TempDir,
    path: std::path::PathBuf,
    /// A thread outside any project that people share, whose member's
    /// first turn ran and ended.
    home: ThreadId,
    /// A thread whose turn takes the machine's one slot, so whoever wants
    /// a turn after it waits in the queue.
    holder: ThreadId,
    /// A workspace routine that posts into `home`.
    poster: RoutineId,
    /// The member's tag of Opus in Claude.
    opus: TurnMention,
}

fn model_tag(model: &str, harness: Option<&str>, effort: Option<&str>) -> TurnMention {
    TurnMention::Model { model: model.into(), harness: harness.map(Into::into), effort: effort.map(Into::into), label: None }
}

/// Two harnesses and a model both run (Opus), for the member to tag.
fn models(w: &mut World) {
    w.harness("claude");
    w.harness("codex");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "Opus".into(),
            names: ModelNames {
                harnesses: ["claude", "codex"].into_iter().map(|h| HarnessName { harness: h.into(), name: "opus".into() }).collect(),
                providers: Vec::new(),
            },
            efforts: vec!["high".into(), "max".into()],
            accounts: Vec::new(),
        }),
    );
}

/// A workspace routine that posts into `shared`.
fn poster_into(w: &mut World, shared: &ThreadId, name: &str) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: shared.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// A record on disk (so a test may rewrite a row as an older record kept
/// it), its members' messages in a transcript, a machine with room for one
/// turn, and a Home thread whose member's first turn ran and ended.
fn world(name: &str) -> (World, Home) {
    let dir = std::env::temp_dir().join(format!("pill-inv9-reorder-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let sent = Sent::default();
    let mut w = World::with(SqliteStore::open(&path).unwrap().with_transcripts(Box::new(sent.clone())));
    models(&mut w);
    w.place("The machine", 1);
    let holder = w.thread(None, "Holds the machine");
    let home = w.thread(None, "Shared plans");
    let poster = poster_into(&mut w, &home, "Morning post");
    sent.say(&home, 2, &w.owner, "Draft the notes");
    says(&mut w, &home, "Draft the notes", Vec::new());
    assert_eq!(w.hub(wants(&home)).unwrap().output, Output::Started, "its first turn starts at once");
    finish(&mut w, &home);
    let opus = model_tag("Opus", Some("claude"), Some("high"));
    (w, Home { _dir: TempDir(dir), path, home, holder, poster, opus })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// The member writes to `thread`.
fn says(w: &mut World, thread: &ThreadId, text: &str, mentions: Vec<TurnMention>) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions, execution_target: None, draft: None }));
}

/// The running turn of `thread` takes what heads its queue and ends:
/// what the hub wrote as it ended.
fn finish(w: &mut World, thread: &ThreadId) -> Applied {
    let now = row(w, thread);
    assert_eq!(now.state, ThreadState::Running, "{thread} runs: {now:?}");
    if let Some(took) = now.turn_message.clone().or_else(|| now.queued.first().map(|m| m.id.clone())) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap()
}

/// The holder takes the machine's one slot.
fn occupy(w: &mut World, h: &Home) {
    says(w, &h.holder, "Keep going", Vec::new());
    assert_eq!(w.hub(wants(&h.holder)).unwrap().output, Output::Started, "the holder takes the machine");
}

/// The holder's turn ends: the queue lets the next turn in.
fn free(w: &mut World, h: &Home) -> Applied {
    finish(w, &h.holder)
}

/// `thread` wants a turn while the machine is full, and waits.
fn waits(w: &mut World, thread: &ThreadId, what: &str) {
    let wanted = w.hub(wants(thread)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "{what}: it waits: {:?}", wanted.output);
    assert_eq!(row(w, thread).state, ThreadState::Queued, "{what}");
}

/// The poster runs once: its message waits in `home`'s queue, last.
fn routine_posts(w: &mut World, h: &Home) -> String {
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: h.poster.clone() }));
    let last = row(w, &h.home).queued.last().cloned().expect("the routine's message waits");
    assert_eq!(last.from_routine.as_ref(), Some(&h.poster), "the premise: the routine's message: {last:?}");
    last.id
}

/// The member's message, tagging Opus: its id.
fn member_posts(w: &mut World, h: &Home) -> String {
    says(w, &h.home, "Have @Opus draft it", vec![h.opus.clone()]);
    let last = row(w, &h.home).queued.last().cloned().expect("the member's message waits");
    assert!(matches!(last.by, Actor::Member { .. }), "the premise: the member's message: {last:?}");
    last.id
}

fn move_to(w: &mut World, thread: &ThreadId, message: &str, to: u32) {
    w.ok(w.member(), Command::ThreadQueuedMove(QueuedMove { thread: thread.clone(), message: message.into(), to }));
}

fn cancel(w: &mut World, thread: &ThreadId, message: &str) {
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: message.into() }));
}

/// The member's turn, tagging Opus, waits for the machine with the
/// routine's message behind it: the routine's message.
fn members_turn_waits_ahead_of_a_routines(w: &mut World, h: &Home) -> (String, String) {
    occupy(w, h);
    let his = member_posts(w, h);
    waits(w, &h.home, "the member's turn");
    let theirs = routine_posts(w, h);
    let now = row(w, &h.home);
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })) && now.turn_routine.is_none(), "the premise: the member's turn waits: {now:?}");
    assert_eq!(now.granted_models, vec![h.opus.clone()], "the premise: with his tag");
    assert_eq!(now.queued.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), vec![his.clone(), theirs.clone()]);
    (his, theirs)
}

/// The turn that waits is the routine's: for it, granted nothing.
fn waits_as_the_routines(w: &World, h: &Home, what: &str) {
    let now = row(w, &h.home);
    assert_eq!(now.state, ThreadState::Queued, "{what}: it still waits");
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "{what}: the turn that waits is the routine's run: {now:?}");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: h.poster.clone() }), "{what}");
    assert!(now.granted_models.is_empty(), "{what}: nothing of the member's tags is granted: {:?}", now.granted_models);
}

/// The turn that waits is the member's, with his tag.
fn waits_as_the_members(w: &World, h: &Home, what: &str) {
    let now = row(w, &h.home);
    assert_eq!(now.state, ThreadState::Queued, "{what}: it still waits");
    assert!(now.turn_routine.is_none(), "{what}: no routine's run: {now:?}");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "{what}: {:?}", now.turn_by);
    assert_eq!(now.granted_models, vec![h.opus.clone()], "{what}: his tag is granted");
}

// ------------------------------------------------------------ the check

/// Why invariant 9 refuses what a routine's run made.
const INVARIANT_9: &str = "a routine's run never sets off a routine";

fn of(applied: &Applied, kind: EventKind, row: &RowRef, what: &str) -> Event {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && &e.row == row).collect();
    assert_eq!(found.len(), 1, "{what}: one {}: {:?}", kind.as_str(), applied.events);
    found[0].clone()
}

fn thread_ref(thread: &ThreadId) -> RowRef {
    RowRef::new(RowKind::Thread, thread.as_str())
}

fn entry_ref(thread: &ThreadId) -> RowRef {
    RowRef::new(RowKind::QueueEntry, Runner::Thread { thread: thread.clone() }.key())
}

/// A new routine of the workspace on `event`'s kind, set off by it.
fn trigger(w: &mut World, event: &Event) -> Result<Applied, Rejected> {
    let name = event.kind.as_str();
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: name.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("Watch {name} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: name.into(),
        payload: None,
        cause: Some(event.seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// A run of a new routine of the workspace started with `event` as its
/// cause.
fn run_started(w: &mut World, event: &Event) -> Result<Applied, Rejected> {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(event.seq) }))
}

/// `event` is a routine's run's doing: it says so, sets off no routine,
/// refused as such, nor starts a run as its cause.
fn never_sets_off(w: &mut World, event: &Event, routine: &RoutineId, what: &str) {
    let kind = event.kind.as_str();
    assert_eq!(event.detail["routine"], serde_json::json!(routine), "{what}: its {kind} says the routine: {:?}", event.detail);
    w.pass(5_000);
    let refused = trigger(w, event);
    assert!(
        matches!(&refused, Err(Rejected::NotAllowed { reason }) if reason.contains(INVARIANT_9)),
        "{what}: {kind} {} sets a routine off: {refused:?}",
        event.seq
    );
    let refused = run_started(w, event);
    assert!(
        matches!(&refused, Err(Rejected::NotAllowed { reason }) if reason.contains(INVARIANT_9)),
        "{what}: {kind} {} starts a run as its cause: {refused:?}",
        event.seq
    );
}

/// `event` is a person's doing: it says no routine, sets a routine off,
/// and starts a run as its cause.
fn sets_off(w: &mut World, event: &Event, what: &str) {
    let kind = event.kind.as_str();
    assert!(event.detail.get("routine").is_none_or(|r| r.is_null()), "{what}: its {kind} says no routine: {:?}", event.detail);
    w.pass(5_000);
    match trigger(w, event) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {kind} {}: {:?}", event.seq, ran.output),
        Err(refused) => panic!("{what}: {kind} {} sets off no routine: {refused:?}", event.seq),
    }
    match run_started(w, event) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {kind} {}: {:?}", event.seq, ran.output),
        Err(refused) => panic!("{what}: {kind} {} starts no run as its cause: {refused:?}", event.seq),
    }
}

/// The machine frees up and the routine's turn that waited is let in as
/// that run's: its start, its admission and its end set no routine off.
fn let_in_as_the_routines(w: &mut World, h: &Home, what: &str) {
    let freed = free(w, h);
    let started = of(&freed, EventKind::TurnStarted, &thread_ref(&h.home), what);
    let admitted = of(&freed, EventKind::QueueAdmitted, &entry_ref(&h.home), what);
    let now = row(w, &h.home);
    assert_eq!(now.state, ThreadState::Running, "{what}: let in");
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "{what}: it runs as the routine's");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: h.poster.clone() }), "{what}");
    assert!(now.granted_models.is_empty(), "{what}: nothing of the member's tags is granted: {:?}", now.granted_models);
    never_sets_off(w, &started, &h.poster, &format!("{what}: its start"));
    never_sets_off(w, &admitted, &h.poster, &format!("{what}: its admission"));
    let ended = finish(w, &h.home);
    let ended = of(&ended, EventKind::TurnEnded, &thread_ref(&h.home), what);
    w.pass(5_000);
    let refused = trigger(w, &ended);
    assert!(matches!(&refused, Err(Rejected::NotAllowed { reason }) if reason.contains(INVARIANT_9)), "{what}: its end sets a routine off: {refused:?}");
    let refused = run_started(w, &ended);
    assert!(matches!(&refused, Err(Rejected::NotAllowed { reason }) if reason.contains(INVARIANT_9)), "{what}: its end starts a run: {refused:?}");
}

fn interrupt(thread: &ThreadId) -> Command {
    Command::ThreadInterrupt(OnThread { thread: thread.clone() })
}

/// The routine's turn that waits is interrupted before it starts by
/// `by`: its end and its cancelled wait say the routine and set no
/// routine off.
fn interrupted_as_the_routines(w: &mut World, h: &Home, by: Actor, what: &str) {
    let applied = w.send(by, interrupt(&h.home)).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let ended = of(&applied, EventKind::TurnEnded, &thread_ref(&h.home), what);
    let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    assert_ne!(row(w, &h.home).state, ThreadState::Running, "{what}: it never started");
    never_sets_off(w, &ended, &h.poster, &format!("{what}: its end"));
    never_sets_off(w, &cancelled, &h.poster, &format!("{what}: its cancelled wait"));
}

// ------------------- 1. a routine's message moved ahead of the member's

#[test]
fn a_routines_message_moved_ahead_of_the_members_is_let_in_as_that_runs() {
    let (mut w, h) = world("moved-admitted");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead");
    let_in_as_the_routines(&mut w, &h, "a routine's message moved ahead of the member's");
}

// ---------- 2. ... and stopped before it starts, by anyone, any way

#[test]
fn a_routines_message_moved_ahead_and_stopped_before_it_starts_never_sets_one_off() {
    for who in ["member", "hub", "thread"] {
        let (mut w, h) = world(&format!("moved-interrupted-{who}"));
        let boss = w.thread(None, "Runs the errands");
        let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
        move_to(&mut w, &h.home, &theirs, 0);
        waits_as_the_routines(&w, &h, "moved ahead");
        let by = match who {
            "member" => w.member(),
            "hub" => Actor::Hub,
            _ => World::agent(&boss),
        };
        interrupted_as_the_routines(&mut w, &h, by, &format!("moved ahead, interrupted by the {who}"));
    }

    // Edited away by the member.
    let (mut w, h) = world("moved-edited");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead");
    let what = "moved ahead, edited away by the member";
    let edit = Command::ThreadEdit(ThreadEdit { thread: h.home.clone(), message: 2, text: "Draft the notes for 4.2".into(), version: None });
    let applied = w.ok(w.member(), edit);
    let ended = of(&applied, EventKind::TurnEnded, &thread_ref(&h.home), what);
    let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    never_sets_off(&mut w, &ended, &h.poster, &format!("{what}: its end"));
    never_sets_off(&mut w, &cancelled, &h.poster, &format!("{what}: its cancelled wait"));

    // Its place in the queue cancelled, by the hub or the member.
    for who in ["hub", "member"] {
        let (mut w, h) = world(&format!("moved-queue-cancel-{who}"));
        let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
        move_to(&mut w, &h.home, &theirs, 0);
        waits_as_the_routines(&w, &h, "moved ahead");
        let what = format!("moved ahead, its wait cancelled by the {who}");
        let by = if who == "hub" { Actor::Hub } else { w.member() };
        let applied = w.send(by, Command::QueueCancel(OnQueued { who: Runner::Thread { thread: h.home.clone() } })).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&h.home), &what);
        assert_ne!(row(&w, &h.home).state, ThreadState::Running, "{what}: it never started");
        never_sets_off(&mut w, &cancelled, &h.poster, &format!("{what}: its cancelled wait"));
    }
}

// --------------- 3. the member's message cancelled, a routine's behind

#[test]
fn the_members_message_cancelled_ahead_of_a_routines_leaves_that_runs_turn() {
    for end in ["admitted", "interrupted"] {
        let (mut w, h) = world(&format!("cancelled-{end}"));
        let (his, _) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
        cancel(&mut w, &h.home, &his);
        waits_as_the_routines(&w, &h, "the member's message cancelled");
        let what = format!("the member's message cancelled ahead of a routine's, {end}");
        match end {
            "admitted" => let_in_as_the_routines(&mut w, &h, &what),
            _ => interrupted_as_the_routines(&mut w, &h, Actor::Hub, &what),
        }
    }
}

// ----------------- 4. a routine's steer folded to the head while it waits

#[test]
fn a_routines_steer_folded_to_the_head_while_it_waits_is_that_runs_turn() {
    for front in [true, false] {
        for end in ["admitted", "interrupted"] {
            let (mut w, h) = world(&format!("folded-{front}-{end}"));
            occupy(&mut w, &h);
            member_posts(&mut w, &h);
            waits(&mut w, &h.home, "the member's turn");
            waits_as_the_members(&w, &h, "the premise");
            let by = Actor::Routine { routine: h.poster.clone() };
            w.hub(Command::HubSteerFolded(SteerFolded { front, ..SteerFolded::plain(h.home.clone(), "The summary, folded back".into(), by, Vec::new(), None) })).unwrap();
            let head = row(&w, &h.home).queued[0].clone();
            assert_eq!(head.from_routine.as_ref(), Some(&h.poster), "the premise: the routine's steer heads the queue: {head:?}");
            waits_as_the_routines(&w, &h, "folded to the head");
            let what = format!("a routine's steer folded to the head (front: {front}), {end}");
            let member = w.member();
            match end {
                "admitted" => let_in_as_the_routines(&mut w, &h, &what),
                _ => interrupted_as_the_routines(&mut w, &h, member, &what),
            }
        }
    }
}

// ------------------- 5. a row an older record kept, judged as let in

/// Rewrites `thread`'s row as a record written before queue changes said
/// whose turn waits kept it: its first two messages swapped, nothing else.
fn swapped_as_an_older_record_kept_it(h: &Home, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(&h.path).unwrap();
    let body: String = raw.query_row("SELECT body FROM r_thread WHERE id = ?", [thread.as_str()], |r| r.get(0)).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
    let queued = body["queued"].as_array_mut().expect("its queue");
    assert_eq!(queued.len(), 2, "the premise: two messages wait");
    queued.swap(0, 1);
    let changed = raw.execute("UPDATE r_thread SET body = ? WHERE id = ?", rusqlite::params![body.to_string(), thread.as_str()]).unwrap();
    assert_eq!(changed, 1, "{thread} is in the record");
}

#[test]
fn a_member_turn_an_older_record_kept_over_a_routines_head_is_let_in_as_that_runs() {
    let (mut w, h) = world("stale-row");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    swapped_as_an_older_record_kept_it(&h, &h.home);
    let stale = row(&w, &h.home);
    assert_eq!(stale.queued[0].id, theirs, "the premise: the routine's message heads the queue");
    assert!(stale.turn_routine.is_none() && matches!(stale.turn_by, Some(Actor::Member { .. })), "the premise: the row says the member's turn: {stale:?}");
    let_in_as_the_routines(&mut w, &h, "a member's turn an older record kept over a routine's head");
}

// --------------- 6. the member's message brought ahead of a routine's

#[test]
fn the_members_message_brought_ahead_of_a_routines_is_let_in_as_his() {
    for how in ["moved", "cancelled"] {
        let (mut w, h) = world(&format!("his-{how}"));
        occupy(&mut w, &h);
        let theirs = routine_posts(&mut w, &h);
        waits(&mut w, &h.home, "the routine's turn");
        waits_as_the_routines(&w, &h, "the premise");
        let his = member_posts(&mut w, &h);
        match how {
            "moved" => move_to(&mut w, &h.home, &his, 0),
            _ => cancel(&mut w, &h.home, &theirs),
        }
        let what = format!("the member's message brought ahead of a routine's ({how})");
        waits_as_the_members(&w, &h, &what);
        let freed = free(&mut w, &h);
        let started = of(&freed, EventKind::TurnStarted, &thread_ref(&h.home), &what);
        let now = row(&w, &h.home);
        assert_eq!(now.state, ThreadState::Running, "{what}: let in");
        assert!(now.turn_routine.is_none() && matches!(now.turn_by, Some(Actor::Member { .. })), "{what}: his turn: {now:?}");
        assert_eq!(now.granted_models, vec![h.opus.clone()], "{what}: with his tag");
        sets_off(&mut w, &started, &format!("{what}: its start"));
        let ended = finish(&mut w, &h.home);
        let ended = of(&ended, EventKind::TurnEnded, &thread_ref(&h.home), &what);
        sets_off(&mut w, &ended, &format!("{what}: its end"));
    }
}

// ------------------------------------- 7. a workspace routine's hold

fn hold_of(w: &World, thread: &ThreadId) -> Option<RoutineId> {
    row(w, thread).routine_hold
}

/// `home` held by the poster's turn that ran and ended, the machine taken,
/// and the hub's turn waiting with the member's message behind it: his
/// message.
fn held_hubs_turn_waits_ahead_of_the_members(w: &mut World, h: &Home) -> String {
    routine_posts(w, h);
    assert_eq!(w.hub(wants(&h.home)).unwrap().output, Output::Started, "the routine's turn starts at once");
    finish(w, &h.home);
    assert_eq!(hold_of(w, &h.home), Some(h.poster.clone()), "the premise: the routine's turn holds it");
    occupy(w, h);
    w.hub(Command::HubSteerFolded(SteerFolded::plain(h.home.clone(), "A wake came.".into(), Actor::Hub, Vec::new(), None))).unwrap();
    waits(w, &h.home, "the hub's turn");
    assert_eq!(row(w, &h.home).turn_by, Some(Actor::Hub), "the premise: the hub's turn waits");
    let his = member_posts(w, h);
    assert_eq!(hold_of(w, &h.home), Some(h.poster.clone()), "the premise: still held");
    his
}

#[test]
fn a_members_message_only_waiting_at_the_head_lets_no_hold_go() {
    let (mut w, h) = world("hold-kept");
    let his = held_hubs_turn_waits_ahead_of_the_members(&mut w, &h);
    move_to(&mut w, &h.home, &his, 0);
    assert_eq!(hold_of(&w, &h.home), Some(h.poster.clone()), "a member's message that only waits at the head lets no hold go");
    cancel(&mut w, &h.home, &his);
    assert_eq!(row(&w, &h.home).turn_by, Some(Actor::Hub), "the hub's turn again");
    free(&mut w, &h);
    let now = row(&w, &h.home);
    assert_eq!(now.state, ThreadState::Running, "let in");
    assert_eq!(now.turn_by, Some(Actor::Hub));
    assert_eq!(hold_of(&w, &h.home), Some(h.poster.clone()), "the hub's turn that starts keeps the hold");
}

#[test]
fn a_members_message_moved_to_the_head_lets_the_hold_go_once_his_turn_starts() {
    let (mut w, h) = world("hold-let-go");
    let his = held_hubs_turn_waits_ahead_of_the_members(&mut w, &h);
    move_to(&mut w, &h.home, &his, 0);
    free(&mut w, &h);
    let now = row(&w, &h.home);
    assert_eq!(now.state, ThreadState::Running, "let in");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "his turn: {:?}", now.turn_by);
    assert_eq!(now.granted_models, vec![h.opus.clone()]);
    assert_eq!(hold_of(&w, &h.home), None, "his turn lets the hold go");
}

#[test]
fn a_workspace_routines_message_moved_to_the_head_holds_once_its_turn_starts() {
    let (mut w, h) = world("hold-taken");
    assert_eq!(hold_of(&w, &h.home), None, "the premise: nothing holds it");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    free(&mut w, &h);
    assert_eq!(row(&w, &h.home).state, ThreadState::Running, "let in");
    assert_eq!(hold_of(&w, &h.home), Some(h.poster.clone()), "the routine's turn that starts holds it");
}

// ------------------------- 8. carried cut turns, and a member's cut turn

/// The poster's newest run.
fn last_run(w: &World, routine: &RoutineId) -> Run {
    let mut all: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|r| &r.routine == routine).collect();
    all.sort_by_key(|r| (r.started, r.id.to_string()));
    all.pop().expect("a run")
}

fn run_row(w: &World, run: &RunId) -> Run {
    w.store.find::<Run>(run.as_str()).unwrap().expect("the run is there")
}

fn routine_row(w: &World, routine: &RoutineId) -> Routine {
    w.store.find::<Routine>(routine.as_str()).unwrap().expect("the routine is there")
}

fn failed_at_turn(run: &Run) -> bool {
    run.result == Some(RunResult::Failed) && matches!(run.outcome, Some(RoutineRunOutcome::Error { stage: RoutineErrorStage::Turn, .. }))
}

/// The running turn of `thread` takes what heads its queue and fails.
fn fails(w: &mut World, thread: &ThreadId) {
    let now = row(w, thread);
    assert_eq!(now.state, ThreadState::Running, "{thread} runs: {now:?}");
    if let Some(took) = now.may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: now.turn.clone(), how: HowEnded::Failed, reason: Some("the model's provider was unreachable".into()) })).unwrap();
}

/// The routine's turn, run `run`, running in `home`, cut short while the
/// hub is paused, so its carry-on waits with the member's message at the
/// head of the queue: what the cut wrote.
fn routines_cut_turn_waits(w: &mut World, h: &Home) -> (RunId, Applied) {
    routine_posts(w, h);
    let run = last_run(w, &h.poster).id;
    assert_eq!(w.hub(wants(&h.home)).unwrap().output, Output::Started, "the routine's turn starts at once");
    assert_eq!(row(w, &h.home).turn_routine_run.as_ref(), Some(&run), "the premise: the turn is its run's");
    let took = row(w, &h.home).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: h.home.clone(), message: took })).unwrap();
    member_posts(w, h);
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let turn = row(w, &h.home).turn.clone().expect("a turn runs");
    let cut = w.hub(Command::HubTurnCut(TurnCut { thread: h.home.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(cut.output, Output::Queued { .. }), "the carry-on waits while the hub is paused: {:?}", cut.output);
    (run, cut)
}

/// The carried turn that waits is still the routine's run `run`.
fn still_the_cut_runs(w: &World, h: &Home, run: &RunId, what: &str) {
    let now = row(w, &h.home);
    assert!(matches!(now.queued[0].by, Actor::Member { .. }), "{what}: the member's message heads the queue: {:?}", now.queued);
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "{what}: the carry-on is the cut turn's run");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: h.poster.clone() }), "{what}");
    assert_eq!(now.turn_routine_run.as_ref(), Some(run), "{what}: of the cut turn's run");
    assert!(now.granted_models.is_empty(), "{what}: nothing of the member's tags");
}

/// The hub resumes and lets the carried turn in: still the routine's run
/// `run`, and its failure is that run's.
fn carried_let_in(w: &mut World, h: &Home, run: &RunId, what: &str) {
    let resumed = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    let started = of(&resumed, EventKind::TurnStarted, &thread_ref(&h.home), what);
    let now = row(w, &h.home);
    assert_eq!(now.state, ThreadState::Running, "{what}: let in");
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "{what}: still the routine's run");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: h.poster.clone() }), "{what}");
    assert_eq!(now.turn_routine_run.as_ref(), Some(run), "{what}: still its run");
    assert!(now.granted_models.is_empty(), "{what}: nothing of the member's tags");
    never_sets_off(w, &started, &h.poster, what);
    fails(w, &h.home);
    assert!(failed_at_turn(&run_row(w, run)), "{what}: its run failed: {:?}", run_row(w, run));
    assert_eq!(routine_row(w, &h.poster).failures, 1, "{what}: counted once");
}

#[test]
fn a_routines_cut_turn_carried_on_keeps_its_run_whatever_heads_the_queue() {
    let (mut w, h) = world("carried");
    let (run, cut) = routines_cut_turn_waits(&mut w, &h);
    let queued = of(&cut, EventKind::ThreadQueued, &thread_ref(&h.home), "the carry-on");
    assert_eq!(queued.detail["carried"], serde_json::json!(true), "its wait says it is carried: {:?}", queued.detail);
    still_the_cut_runs(&w, &h, &run, "carried");

    // What heads the queue changes: the carried turn stays the cut one's.
    let his = row(&w, &h.home).queued[0].id.clone();
    let again = member_posts(&mut w, &h);
    move_to(&mut w, &h.home, &again, 0);
    still_the_cut_runs(&w, &h, &run, "another message of his moved to the head");
    cancel(&mut w, &h.home, &again);
    still_the_cut_runs(&w, &h, &run, "that message cancelled");
    assert_eq!(row(&w, &h.home).queued[0].id, his);
    carried_let_in(&mut w, &h, &run, "a routine's cut turn carried on, the member's message at the head");
}

#[test]
fn a_carried_turn_whose_wait_the_history_lost_is_left_as_it_was() {
    let (mut w, h) = world("carried-pruned");
    let (run, _) = routines_cut_turn_waits(&mut w, &h);
    let turn = row(&w, &h.home).turn.clone().expect("the carry-on waits with a turn");
    // Compacted away: the history keeps no `thread.queued` of that turn.
    let raw = rusqlite::Connection::open(&h.path).unwrap();
    let gone = raw
        .execute("DELETE FROM events WHERE row_kind = 'thread' AND row_id = ? AND kind = ? AND json_extract(detail, '$.turn') = ?", rusqlite::params![h.home.as_str(), EventKind::ThreadQueued.as_str(), turn.as_str()])
        .unwrap();
    assert_eq!(gone, 1, "the premise: its one thread.queued");
    let again = member_posts(&mut w, &h);
    move_to(&mut w, &h.home, &again, 0);
    still_the_cut_runs(&w, &h, &run, "a wait not known, its queue reordered");
    carried_let_in(&mut w, &h, &run, "a carried turn whose wait the history lost");
}

fn take(resource: &ResourceId) -> Command {
    Command::ResourceTake(ResourceTake { resource: resource.clone(), by: None, lease: None, amount: None })
}

fn give_back(resource: &ResourceId) -> Command {
    Command::ResourceGiveBack(ResourceGiveBack { resource: resource.clone(), by: None })
}

#[test]
fn a_routines_message_moved_ahead_of_a_members_carry_on_runs_as_that_runs_and_leaves_his_cut_turn_kept() {
    let (mut w, h) = world("cut-for");
    let printer = w.resource("The printer", 1);
    let errands = w.thread(None, "Errands");
    w.ok(World::agent(&errands), take(&printer));
    // His turn, tagging Opus, takes its message, waits for the printer and
    // is cut short under its harness.
    member_posts(&mut w, &h);
    assert_eq!(w.hub(wants(&h.home)).unwrap().output, Output::Started);
    let took = row(&w, &h.home).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: h.home.clone(), message: took })).unwrap();
    w.ok(World::agent(&h.home), take(&printer));
    let turn = row(&w, &h.home).turn.clone().unwrap();
    let cut = w.hub(Command::HubTurnCut(TurnCut { thread: h.home.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(&cut.output, Output::Queued { waits_for: Capacity::Resource { .. }, .. }), "{:?}", cut.output);
    let kept = w
        .hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(h.home.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) }))
        .unwrap();
    let carry = events_of(&kept.events, EventKind::ThreadMessageQueued)[0].detail["message"].as_str().unwrap().to_owned();
    assert_eq!(row(&w, &h.home).cut_for.and_then(|cut| cut.message).as_deref(), Some(carry.as_str()), "the premise: the carry-on is his cut turn's");

    // The machine is taken: the printer given back, his carry-on waits.
    occupy(&mut w, &h);
    w.ok(World::agent(&errands), give_back(&printer));
    let now = row(&w, &h.home);
    assert_eq!(now.state, ThreadState::Queued, "the carry-on waits for the machine: {now:?}");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "the carry-on waits as his: {:?}", now.turn_by);
    assert_eq!(now.granted_models, vec![h.opus.clone()]);
    assert!(now.cut_for.is_some(), "kept while his carry-on only waits");

    // The routine's message moved ahead of it.
    let theirs = routine_posts(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead of his carry-on");
    assert_eq!(row(&w, &h.home).cut_for.and_then(|cut| cut.message).as_deref(), Some(carry.as_str()), "his cut turn is kept for his carry-on");

    let freed = free(&mut w, &h);
    let what = "a routine's message moved ahead of a member's carry-on";
    let started = of(&freed, EventKind::TurnStarted, &thread_ref(&h.home), what);
    let now = row(&w, &h.home);
    assert_eq!(now.state, ThreadState::Running, "{what}: let in");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: h.poster.clone() }), "{what}");
    assert!(now.granted_models.is_empty(), "{what}: nothing of his cut turn's tags");
    assert_eq!(now.cut_for.and_then(|cut| cut.message).as_deref(), Some(carry.as_str()), "{what}: his cut turn is kept still");
    never_sets_off(&mut w, &started, &h.poster, what);

    // Then his carry-on runs, as his, and uses up what his cut turn kept.
    finish(&mut w, &h.home);
    assert_eq!(w.hub(wants(&h.home)).unwrap().output, Output::Started);
    let his = row(&w, &h.home);
    assert_eq!(his.queued[0].id, carry);
    assert!(matches!(his.turn_by, Some(Actor::Member { .. })), "{:?}", his.turn_by);
    assert!(his.turn_routine.is_none());
    assert_eq!(his.granted_models, vec![h.opus.clone()]);
    assert!(his.cut_for.is_none(), "used up by the turn that carries it on");
}

// ------------------------------- 9. how a turn ends is the run's it takes

#[test]
fn a_routines_message_moved_ahead_is_let_in_as_its_run_and_its_failure_counts() {
    let (mut w, h) = world("run-moved");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    let run = last_run(&w, &h.poster).id;
    assert!(row(&w, &h.home).turn_routine_run.is_none(), "the premise: the member's turn is no run's");
    move_to(&mut w, &h.home, &theirs, 0);
    assert_eq!(row(&w, &h.home).turn_routine_run.as_ref(), Some(&run), "the turn that waits is the run's");
    free(&mut w, &h);
    let now = row(&w, &h.home);
    assert_eq!(now.state, ThreadState::Running);
    assert_eq!(now.turn_routine_run.as_ref(), Some(&run), "let in as its run");
    fails(&mut w, &h.home);
    assert!(failed_at_turn(&run_row(&w, &run)), "its run failed: {:?}", run_row(&w, &run));
    assert_eq!(routine_row(&w, &h.poster).failures, 1, "counted against the routine once");
}

#[test]
fn the_members_message_moved_ahead_of_a_routines_counts_nothing_against_it() {
    let (mut w, h) = world("run-his");
    occupy(&mut w, &h);
    routine_posts(&mut w, &h);
    let run = last_run(&w, &h.poster).id;
    waits(&mut w, &h.home, "the routine's turn");
    assert_eq!(row(&w, &h.home).turn_routine_run.as_ref(), Some(&run), "the premise: the run's turn waits");
    let his = member_posts(&mut w, &h);
    move_to(&mut w, &h.home, &his, 0);
    waits_as_the_members(&w, &h, "his message moved ahead");
    assert!(row(&w, &h.home).turn_routine_run.is_none(), "his turn is no run's");
    free(&mut w, &h);
    assert!(row(&w, &h.home).turn_routine_run.is_none(), "let in as no run's");
    fails(&mut w, &h.home);
    let ran = run_row(&w, &run);
    assert_eq!(ran.result, Some(RunResult::Ok), "his turn's failure is not the run's: {ran:?}");
    assert_eq!(routine_row(&w, &h.poster).failures, 0, "nothing counted against the routine");
}

// ------------------------- 10. each way the queue changes while it waits

/// The turn that waits is stopped before it starts, by the hub: its end
/// and its cancelled wait say the routine.
fn stopped_as_the_routines(w: &mut World, h: &Home, what: &str) {
    interrupted_as_the_routines(w, h, Actor::Hub, what);
}

#[test]
fn a_routines_message_into_an_empty_waiting_queue_makes_the_turn_its_own() {
    let (mut w, h) = world("empty-send");
    occupy(&mut w, &h);
    assert!(row(&w, &h.home).queued.is_empty(), "the premise: nothing waits");
    waits(&mut w, &h.home, "a turn wanted with nothing queued");
    assert_eq!(row(&w, &h.home).turn_by, None, "the premise: no one's yet");
    // A routine's run going now writes into it itself: no run's message
    // the record names afterwards (`routine_run_sent`), only the send.
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: "Night sweep".into(), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let sweep: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: sweep.clone(), asked: true, cause: None })).unwrap();
    assert!(row(&w, &h.home).queued.is_empty(), "the premise: its run sent nothing here yet");
    w.ok(Actor::Routine { routine: sweep.clone() }, Command::ThreadSend(ThreadText { thread: h.home.clone(), text: "The sweep found nothing.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let now = row(&w, &h.home);
    assert_eq!(now.queued.len(), 1, "the premise: its one message");
    assert_eq!(now.turn_routine.as_ref(), Some(&sweep), "the turn that waits is the routine's: {now:?}");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: sweep.clone() }));
    let what = "a routine's message into an empty waiting queue, interrupted by the hub";
    let applied = w.hub(interrupt(&h.home)).unwrap();
    let ended = of(&applied, EventKind::TurnEnded, &thread_ref(&h.home), what);
    let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    never_sets_off(&mut w, &ended, &sweep, &format!("{what}: its end"));
    never_sets_off(&mut w, &cancelled, &sweep, &format!("{what}: its cancelled wait"));
}

#[test]
fn new_tags_on_the_head_while_it_waits_are_granted_to_its_turn() {
    let (mut w, h) = world("edit-tags");
    occupy(&mut w, &h);
    says(&mut w, &h.home, "Draft it", Vec::new());
    let his = row(&w, &h.home).queued[0].id.clone();
    waits(&mut w, &h.home, "his turn");
    assert!(row(&w, &h.home).granted_models.is_empty(), "the premise: nothing granted");
    let edit = |mentions| Command::ThreadQueuedEdit(QueuedEdit { execution_target: None, thread: h.home.clone(), message: his.clone(), text: "Have @Opus draft it".into(), mentions });
    w.ok(w.member(), edit(Some(vec![h.opus.clone()])));
    assert_eq!(row(&w, &h.home).granted_models, vec![h.opus.clone()], "his new tag is granted to the turn that waits");
    w.ok(w.member(), edit(None));
    assert_eq!(row(&w, &h.home).granted_models, vec![h.opus.clone()], "an edit that says nothing of tags keeps them");
    w.ok(w.member(), edit(Some(Vec::new())));
    assert!(row(&w, &h.home).granted_models.is_empty(), "tags taken off, nothing granted");
}

#[test]
fn the_head_sent_while_it_waits_leaves_the_routines_turn_behind_it() {
    let (mut w, h) = world("sent");
    let (his, _) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    let run = last_run(&w, &h.poster).id;
    w.hub(Command::HubQueuedSent(QueuedOne { thread: h.home.clone(), message: his })).unwrap();
    waits_as_the_routines(&w, &h, "the member's message sent");
    assert_eq!(row(&w, &h.home).turn_routine_run.as_ref(), Some(&run));
    stopped_as_the_routines(&mut w, &h, "the member's message sent while it waits");
}

#[test]
fn a_peer_question_answered_while_it_waits_leaves_the_routines_turn_behind_it() {
    let (mut w, h) = world("peer");
    let asker = w.thread(None, "Asks a question");
    let asked = w.ok(World::agent(&asker), Command::ThreadAskPeer(ThreadAskPeer { thread: h.home.clone(), text: "Is the draft done?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("asking gave {:?}", asked.output) };
    occupy(&mut w, &h);
    waits(&mut w, &h.home, "the question's turn");
    assert_eq!(row(&w, &h.home).turn_by, Some(World::agent(&asker)), "the premise: the asker's turn waits");
    routine_posts(&mut w, &h);
    w.ok(World::agent(&h.home), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Not yet".into() }));
    waits_as_the_routines(&w, &h, "the question answered before its turn");
    stopped_as_the_routines(&mut w, &h, "a peer question answered while it waits");
}

#[test]
fn a_routines_turn_that_waits_archived_with_its_thread_never_sets_one_off() {
    let (mut w, h) = world("archived");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead");
    let what = "a routine's turn that waits, its thread archived";
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: h.home.clone() }));
    let cancelled = of(&archived, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    never_sets_off(&mut w, &cancelled, &h.poster, what);
}

#[test]
fn a_routines_steer_joined_into_a_line_message_makes_its_turn_the_runs() {
    let (mut w, h) = world("joined");
    occupy(&mut w, &h);
    member_posts(&mut w, &h);
    waits(&mut w, &h.home, "his turn");
    let on_chat = |text: &str, after: Option<String>| Command::HubSteerFolded(SteerFolded { via: Some("Chat".into()), ..SteerFolded::plain(h.home.clone(), text.into(), Actor::Hub, Vec::new(), after) });
    // A line's message folded back while no routine's turn waits: no run's.
    w.hub(on_chat("The courier came.", None)).unwrap();
    let line = row(&w, &h.home).queued[0].clone();
    assert!(line.from_routine.is_none(), "the premise: no run's: {line:?}");
    let theirs = routine_posts(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead");
    // Another from that line, folded on the routine's turn, joins it.
    let joined = w.hub(on_chat("And signed for it.", Some(theirs.clone()))).unwrap();
    let queued = events_of(&joined.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued[0].detail["coalesced"], serde_json::json!(true), "the premise: joined: {:?}", queued[0].detail);
    assert_eq!(queued[0].detail["message"].as_str(), Some(line.id.as_str()));
    let now = row(&w, &h.home);
    let kept = now.queued.iter().find(|m| m.id == line.id).expect("the line's message");
    assert_eq!(kept.from_routine.as_ref(), Some(&h.poster), "the run's steer taints the message it joins");
    cancel(&mut w, &h.home, &theirs);
    let now = row(&w, &h.home);
    assert_eq!(now.queued[0].id, line.id, "the line's message heads the queue");
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "its turn is the run's: {now:?}");
    stopped_as_the_routines(&mut w, &h, "a routine's steer joined into a line's message");
}

#[test]
fn a_member_turn_an_older_record_kept_over_a_routines_head_stopped_before_it_starts_says_the_routine() {
    let (mut w, h) = world("stale-stopped");
    members_turn_waits_ahead_of_a_routines(&mut w, &h);
    swapped_as_an_older_record_kept_it(&h, &h.home);
    assert!(row(&w, &h.home).turn_routine.is_none(), "the premise: the row says the member's turn");
    stopped_as_the_routines(&mut w, &h, "a stale row interrupted by the hub");

    let (mut w, h) = world("stale-queue-cancel");
    members_turn_waits_ahead_of_a_routines(&mut w, &h);
    swapped_as_an_older_record_kept_it(&h, &h.home);
    let what = "a stale row, its wait cancelled";
    let applied = w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: h.home.clone() } })).unwrap();
    let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    never_sets_off(&mut w, &cancelled, &h.poster, what);

    let (mut w, h) = world("stale-archived");
    members_turn_waits_ahead_of_a_routines(&mut w, &h);
    swapped_as_an_older_record_kept_it(&h, &h.home);
    let what = "a stale row, its thread archived";
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: h.home.clone() }));
    let cancelled = of(&archived, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    never_sets_off(&mut w, &cancelled, &h.poster, what);
}

// ------------------------------------- 11. a Hive thread's standing

fn hive_room_of_one(w: &mut World, project: &ProjectId) {
    let hive = w.project_role(project, ProjectRole::Hive);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive,
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(1),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
}

/// A Hive turn for project maintenance, as the queue stands it.
const MAINTENANCE: u8 = 1;
/// A Hive turn for another agent calling on it.
const AGENT_CALL: u8 = 2;

/// What `thread`'s wait in the queue is for, as it stands there.
fn priority_of(w: &World, thread: &ThreadId) -> Option<u8> {
    let key = Runner::Thread { thread: thread.clone() }.key();
    w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key).unwrap_or_else(|| panic!("{thread} waits in the queue")).priority
}

#[test]
fn a_waiting_hive_turn_stands_for_what_heads_its_queue_now() {
    let mut w = World::new();
    let ops = w.project("Ops");
    hive_room_of_one(&mut w, &ops);
    let busy = w.discussion(&ops, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "another discussion takes Hive's one room");
    let talk = w.discussion(&ops, "Plans");
    let worker = w.thread(Some(&ops), "Does the work");
    w.ok(World::agent(&worker), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "The build is green.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let wanted = w.hub(wants(&talk)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "it waits for Hive's room: {:?}", wanted.output);
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "the premise: an agent calls on it");

    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: ops.clone() },
        name: "Morning post".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: talk.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let poster: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster }));
    let theirs = row(&w, &talk).queued.last().cloned().expect("the routine's message").id;
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "the agent's message still heads it");

    move_to(&mut w, &talk, &theirs, 0);
    assert_eq!(priority_of(&w, &talk), Some(MAINTENANCE), "moved: the routine's message heads it");
    cancel(&mut w, &talk, &theirs);
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "cancelled: the agent's message heads it again");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "The plan changed.".into(), Actor::Hub, Vec::new(), None))).unwrap();
    let told = row(&w, &talk).queued[0].id.clone();
    assert_eq!(priority_of(&w, &talk), Some(MAINTENANCE), "folded: the hub's message heads it");
    w.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: told })).unwrap();
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "sent: the agent's message heads it again");
}

// ---------- 12. every other way a waiting turn's queue changes, and Hive

/// A routine of `project` that posts into `thread`.
fn project_poster_into(w: &mut World, project: &ProjectId, thread: &ThreadId, name: &str) -> RoutineId {
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: project.clone() },
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: thread.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// Compacted away: the history keeps no `thread.queued` of the turn
/// `thread` waits with, so nothing says how that wait began.
fn wait_forgotten(w: &World, h: &Home, thread: &ThreadId) {
    let turn = row(w, thread).turn.clone().expect("a turn waits");
    let raw = rusqlite::Connection::open(&h.path).unwrap();
    let gone = raw
        .execute("DELETE FROM events WHERE row_kind = 'thread' AND row_id = ? AND kind = ? AND json_extract(detail, '$.turn') = ?", rusqlite::params![thread.as_str(), EventKind::ThreadQueued.as_str(), turn.as_str()])
        .unwrap();
    assert_eq!(gone, 1, "the premise: its one thread.queued");
}

#[test]
fn a_member_message_on_a_carried_hive_wait_leaves_it_the_cut_runs() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let talk = w.discussion(&ops, "Plans");
    let poster = project_poster_into(&mut w, &ops, &talk, "Morning post");
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    let run = last_run(&w, &poster).id;
    assert_eq!(w.hub(wants(&talk)).unwrap().output, Output::Started, "the routine's turn takes Hive's room");
    let took = row(&w, &talk).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: talk.clone(), message: took })).unwrap();
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let turn = row(&w, &talk).turn.clone().expect("a turn runs");
    let cut = w.hub(Command::HubTurnCut(TurnCut { thread: talk.clone(), turn, reason: "its node went down".into() })).unwrap();
    assert!(matches!(cut.output, Output::Queued { .. }), "the carry-on waits while the hub is paused: {:?}", cut.output);
    assert!(row(&w, &talk).queued.is_empty(), "the premise: the cut prompt is the hub's to carry, nothing queued");

    // The member writes to Hive while the cut turn's carry-on waits: it
    // stays the cut routine's turn, never taken over as his.
    says(&mut w, &talk, "What is the status?", Vec::new());
    let now = row(&w, &talk);
    assert_eq!(now.state, ThreadState::Queued, "it still waits");
    assert!(matches!(now.queued[0].by, Actor::Member { .. }), "his message waits: {:?}", now.queued);
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: poster.clone() }), "not taken over as his: {now:?}");
    assert_eq!(now.turn_routine.as_ref(), Some(&poster), "still the routine's run");
    assert_eq!(now.turn_routine_run.as_ref(), Some(&run), "of the cut turn's run");

    let what = "a carried Hive wait the member wrote into, let in";
    let resumed = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    let started = of(&resumed, EventKind::TurnStarted, &thread_ref(&talk), what);
    let now = row(&w, &talk);
    assert_eq!(now.state, ThreadState::Running, "{what}: let in");
    assert_eq!(now.turn_by, Some(Actor::Routine { routine: poster.clone() }), "{what}");
    never_sets_off(&mut w, &started, &poster, what);
}

#[test]
fn a_hive_wait_moved_to_a_members_message_is_let_in_at_once() {
    let mut w = World::new();
    let ops = w.project("Ops");
    hive_room_of_one(&mut w, &ops);
    let busy = w.discussion(&ops, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "another discussion takes Hive's one room");
    let talk = w.discussion(&ops, "Plans");
    let worker = w.thread(Some(&ops), "Does the work");
    w.ok(World::agent(&worker), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "The build is green.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    says(&mut w, &talk, "Ship it", Vec::new());
    let his = row(&w, &talk).queued[1].id.clone();
    let wanted = w.hub(wants(&talk)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the agent's turn waits for Hive's room: {:?}", wanted.output);
    assert_eq!(row(&w, &talk).turn_by, Some(World::agent(&worker)), "the premise: the agent's turn waits");

    // His message moved to the head: the turn that waits is his, and a
    // member talking with Hive never waits for Hive's room.
    let moved = w.ok(w.member(), Command::ThreadQueuedMove(QueuedMove { thread: talk.clone(), message: his, to: 0 }));
    of(&moved, EventKind::TurnStarted, &thread_ref(&talk), "his turn is let in with the move");
    let now = row(&w, &talk);
    assert_eq!(now.state, ThreadState::Running, "let in at once: {now:?}");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "{:?}", now.turn_by);
    assert_eq!(row(&w, &busy).state, ThreadState::Running, "Hive's room stays the other discussion's");
}

#[test]
fn a_wait_not_known_with_a_routines_message_moved_to_its_head_says_the_routine() {
    let (mut w, h) = world("unknown-moved");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    wait_forgotten(&w, &h, &h.home);
    move_to(&mut w, &h.home, &theirs, 0);
    let now = row(&w, &h.home);
    assert_eq!(now.turn_routine.as_ref(), Some(&h.poster), "the routine's message heads it: the routine's run, whatever else: {now:?}");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "otherwise left as it was: {:?}", now.turn_by);
    assert_eq!(now.granted_models, vec![h.opus.clone()], "otherwise left as it was");
    stopped_as_the_routines(&mut w, &h, "a wait not known, a routine's message moved to its head");
}

#[test]
fn a_wait_not_known_an_older_record_kept_over_a_routines_head_is_let_in_as_that_runs() {
    let (mut w, h) = world("unknown-stale");
    members_turn_waits_ahead_of_a_routines(&mut w, &h);
    wait_forgotten(&w, &h, &h.home);
    swapped_as_an_older_record_kept_it(&h, &h.home);
    assert!(row(&w, &h.home).turn_routine.is_none(), "the premise: the row says the member's turn");
    let what = "a wait not known, a routine's message at its head, let in";
    let freed = free(&mut w, &h);
    let started = of(&freed, EventKind::TurnStarted, &thread_ref(&h.home), what);
    let admitted = of(&freed, EventKind::QueueAdmitted, &entry_ref(&h.home), what);
    assert_eq!(row(&w, &h.home).turn_routine.as_ref(), Some(&h.poster), "{what}: the routine's run");
    never_sets_off(&mut w, &started, &h.poster, &format!("{what}: its start"));
    never_sets_off(&mut w, &admitted, &h.poster, &format!("{what}: its admission"));
}

#[test]
fn a_question_or_an_answer_into_an_empty_waiting_queue_makes_the_turn_its_own() {
    let (mut w, h) = world("peer-empty");
    let asker = w.thread(None, "Asks a question");
    occupy(&mut w, &h);
    waits(&mut w, &h.home, "a turn wanted with nothing queued");
    assert_eq!(row(&w, &h.home).turn_by, None, "the premise: no one's yet");
    let asked = w.ok(World::agent(&asker), Command::ThreadAskPeer(ThreadAskPeer { thread: h.home.clone(), text: "Is the draft done?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("asking gave {:?}", asked.output) };
    assert_eq!(row(&w, &h.home).turn_by, Some(World::agent(&asker)), "the question heads the queue: the turn that waits is for it");

    waits(&mut w, &asker, "the asker's turn wanted with nothing queued");
    assert_eq!(row(&w, &asker).turn_by, None, "the premise: no one's yet");
    w.ok(World::agent(&h.home), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Not yet".into() }));
    assert_eq!(row(&w, &h.home).turn_by, None, "answered, nothing heads the asked thread's queue");
    assert_eq!(row(&w, &asker).turn_by, Some(World::agent(&h.home)), "the answer heads the asker's queue: the turn that waits is for it");
}

#[test]
fn a_waiting_hive_turn_stands_for_a_first_message_and_an_answer_back() {
    let mut w = World::new();
    let ops = w.project("Ops");
    hive_room_of_one(&mut w, &ops);
    let busy = w.discussion(&ops, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "another discussion takes Hive's one room");
    let talk = w.discussion(&ops, "Plans");
    let worker = w.thread(Some(&ops), "Does the work");
    let wanted = w.hub(wants(&talk)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "it waits for Hive's room: {:?}", wanted.output);
    assert_eq!(priority_of(&w, &talk), Some(MAINTENANCE), "the premise: nothing heads it");

    // An agent's first message into its empty queue.
    w.ok(World::agent(&worker), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "Merged.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "an agent's first message heads it");
    let merged = row(&w, &talk).queued[0].id.clone();
    cancel(&mut w, &talk, &merged);
    assert_eq!(priority_of(&w, &talk), Some(MAINTENANCE), "the premise: nothing heads it again");

    // Hive asked a worker while it waits: the answer comes back into its
    // empty queue.
    let asked = w.ok(World::agent(&talk), Command::ThreadAskPeer(ThreadAskPeer { thread: worker.clone(), text: "Is the build green?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("asking gave {:?}", asked.output) };
    assert_eq!(priority_of(&w, &talk), Some(MAINTENANCE), "the premise: still nothing heads it");
    w.ok(World::agent(&worker), Command::ThreadAnswerPeer(ThreadAnswerPeer { question, text: "Yes".into() }));
    assert_eq!(row(&w, &talk).turn_by, Some(World::agent(&worker)), "the answer heads its queue: the turn that waits is for it");
    assert_eq!(priority_of(&w, &talk), Some(AGENT_CALL), "the answer back heads it");
}

#[test]
fn a_routines_wait_parked_with_its_project_never_sets_one_off() {
    let (mut w, h) = world("project-stop");
    let ops = w.project("Ops");
    let work = w.discussion(&ops, "Ops talk");
    let poster = project_poster_into(&mut w, &ops, &work, "Ops post");
    occupy(&mut w, &h);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    waits(&mut w, &work, "the routine's turn");
    assert_eq!(row(&w, &work).turn_routine.as_ref(), Some(&poster), "the premise: the routine's turn waits");
    let what = "a routine's wait, its project stopped";
    let stopped = w.ok(w.member(), Command::ProjectStop(ProjectPause { project: ops, reason: "Stopped".into(), keep: Keep::default() }));
    let cancelled = of(&stopped, EventKind::QueueCancelled, &entry_ref(&work), what);
    assert_eq!(row(&w, &work).state, ThreadState::Parked, "{what}: parked");
    never_sets_off(&mut w, &cancelled, &poster, what);
}

#[test]
fn a_routines_wait_its_thread_no_longer_has_never_sets_one_off_as_it_goes() {
    let (mut w, h) = world("no-longer-waits");
    let (_, theirs) = members_turn_waits_ahead_of_a_routines(&mut w, &h);
    move_to(&mut w, &h.home, &theirs, 0);
    waits_as_the_routines(&w, &h, "moved ahead");
    // A row left at rest with its wait still in the queue.
    let raw = rusqlite::Connection::open(&h.path).unwrap();
    let changed = raw.execute("UPDATE r_thread SET state = 'warm', body = json_set(body, '$.state', 'warm') WHERE id = ?", [h.home.as_str()]).unwrap();
    assert_eq!(changed, 1);
    assert_eq!(row(&w, &h.home).state, ThreadState::Warm, "the premise: it no longer waits");
    let what = "a routine's wait its thread no longer has";
    let freed = free(&mut w, &h);
    let cancelled = of(&freed, EventKind::QueueCancelled, &entry_ref(&h.home), what);
    assert_eq!(cancelled.detail["why"], serde_json::json!("the thread no longer waits"), "{what}: {:?}", cancelled.detail);
    never_sets_off(&mut w, &cancelled, &h.poster, what);
}

// ------- 12b. each push into a waiting queue, on a routine's run's doing

/// A project with a check routine mid-run (`routine`, which sets wakes),
/// a thread `work` that waits for the machine, and the thread a turn
/// routine's run opened (`runs`, by `opener`, its own message cancelled
/// so nothing waits in it): what that one does is `opener`'s run's. Made
/// once the holder has the machine, so `runs` never takes it.
struct Ops {
    project: ProjectId,
    work: ThreadId,
    routine: RoutineId,
    runs: ThreadId,
    opener: RoutineId,
}

fn ops(w: &mut World) -> Ops {
    let project = w.project("Ops");
    let work = w.thread(Some(&project), "Does the work");
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: project.clone() },
        name: "CI watch".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look at CI.".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let opener: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: opener.clone() }));
    let runs = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine: r, .. } if *r == opener))
        .expect("the run opens a thread")
        .id;
    for message in row(w, &runs).queued {
        cancel(w, &runs, &message.id);
    }
    let check = serde_json::json!({ "name": "routine.create", "args": {
        "scope": { "kind": "project", "project": project },
        "name": "CI check", "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    } });
    let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(check).unwrap()));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    Ops { project, work, routine, runs, opener }
}

/// `thread` waits for the machine with nothing queued: no one's turn yet.
fn waits_empty(w: &mut World, thread: &ThreadId, what: &str) {
    assert!(row(w, thread).queued.is_empty(), "{what}: the premise: nothing waits");
    waits(w, thread, what);
    let now = row(w, thread);
    assert!(now.turn_routine.is_none(), "{what}: the premise: no routine's run: {now:?}");
}

/// The turn `thread` waits with is no routine's run, though a message
/// heads its queue.
fn waits_as_no_routines(w: &World, thread: &ThreadId, what: &str) {
    let now = row(w, thread);
    assert_eq!(now.state, ThreadState::Queued, "{what}: the premise: it waits");
    assert!(!now.queued.is_empty() && now.turn_routine.is_none(), "{what}: the premise: no routine's run heads it: {now:?}");
}

fn wake_at(thread: &ThreadId, due_at: Millis) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due_at), event: None })
}

/// Every wake due now fires.
fn wakes_fire(w: &mut World) {
    w.pass(2 * MINUTE);
    w.tick();
}

fn handle_of(w: &World, thread: &ThreadId) -> String {
    row(w, thread).handle
}

/// `by` posts on the board asking `thread` to read it (`wake=`): the
/// post's seq.
fn posts_waking(w: &mut World, by: &ThreadId, thread: &ThreadId) -> u64 {
    let wake = handle_of(w, thread);
    let post = Command::BoardPost(BoardPostArgs { channel: Some("ci".into()), body: "The build broke.".into(), labels: [("wake".to_owned(), wake)].into(), ..BoardPostArgs::default() });
    let applied = w.ok(World::agent(by), post);
    match applied.output {
        Output::Board { board } => board.seq.expect("a seq"),
        other => panic!("posting gave {other:?}"),
    }
}

/// A routine's run's wake fires into a turn waiting with nothing queued
/// (`hub::deliver_to_thread`, a new message).
fn a_wake_fired(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    occupy(w, h);
    let o = ops(w);
    waits_empty(w, &o.work, what);
    made::<WakeId>(&w.ok(Actor::Routine { routine: o.routine.clone() }, wake_at(&o.work, w.now + MINUTE)));
    wakes_fire(w);
    (o.work, o.routine)
}

/// A routine's run's wake fires and joins the member's wake message
/// waiting at the head (`hub::deliver_to_thread`, joined).
fn a_wake_joined(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    occupy(w, h);
    let o = ops(w);
    waits_empty(w, &o.work, what);
    made::<WakeId>(&w.ok(w.member(), wake_at(&o.work, w.now + MINUTE)));
    wakes_fire(w);
    waits_as_no_routines(w, &o.work, what);
    made::<WakeId>(&w.ok(Actor::Routine { routine: o.routine.clone() }, wake_at(&o.work, w.now + MINUTE)));
    wakes_fire(w);
    (o.work, o.routine)
}

/// The routine's run asks on the board for a turn waiting with nothing
/// queued (`board::queue_hub_wake`, a new message).
fn a_board_wake(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    occupy(w, h);
    let o = ops(w);
    waits_empty(w, &o.work, what);
    posts_waking(w, &o.runs, &o.work);
    (o.work, o.opener)
}

/// Another agent's board wake waits at the head; the routine's run puts
/// the same wake on that post again (`board::queue_hub_wake`, re-marked).
fn a_board_wake_re_marked(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    occupy(w, h);
    let o = ops(w);
    let peer = w.thread(Some(&o.project), "Watches CI");
    waits_empty(w, &o.work, what);
    let seq = posts_waking(w, &peer, &o.work);
    waits_as_no_routines(w, &o.work, what);
    let wake = handle_of(w, &o.work);
    w.ok(World::agent(&o.runs), Command::BoardLabel(BoardLabelArgs { seq, set: [("wake".to_owned(), wake)].into(), ..BoardLabelArgs::default() }));
    let now = row(w, &o.work);
    assert_eq!(now.queued.len(), 1, "{what}: the same wake stands for it: {:?}", now.queued);
    (o.work, o.opener)
}

/// `thread` asks a question with two choices: the ask.
fn asks(w: &mut World, thread: &ThreadId, title: &str) -> AskId {
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: Some("pick".into()),
            spec: PartSpec::Choice {
                question: title.into(),
                options: vec![
                    ChoiceOption { id: "a".into(), label: "The first".into(), consequence: "First.".into(), blocks: Vec::new() },
                    ChoiceOption { id: "b".into(), label: "The second".into(), consequence: "Second.".into(), blocks: Vec::new() },
                ],
                several: false,
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
        together: false,
        brief: Brief { context: "The work asks which to use: a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    made(&w.ok(World::agent(thread), Command::AskRaise(raise)))
}

fn picks(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "pick".into(), value: AnswerValue::Chosen { options: vec!["a".into()] }, through: "web".into(), note: String::new(), expect_rev: None })
}

/// Hive answers `work`'s first ask on no routine's turn while `work`
/// waits with nothing queued: its told line heads the queue, no run's
/// (`hub::told_anyway`, a new message): the project, `work`, Hive's
/// thread and `work`'s second ask, still open.
fn hive_tells(w: &mut World, h: &Home, what: &str) -> (Ops, ThreadId, AskId) {
    occupy(w, h);
    let o = ops(w);
    let first = asks(w, &o.work, "Which runner?");
    let second = asks(w, &o.work, "Which cache?");
    let hive = w.ask(&first).for_hive.expect("the ask goes to Hive");
    waits_empty(w, &o.work, what);
    w.ok(World::agent(&hive), picks(&first));
    let now = row(w, &o.work);
    let told: Vec<&QueuedMessage> = now.queued.iter().filter(|m| m.id.starts_with(TOLD)).collect();
    assert_eq!(told.len(), 1, "{what}: the premise: the answer is told: {:?}", now.queued);
    assert!(told[0].from_routine.is_none(), "{what}: the premise: an answer on no routine's turn is no run's: {:?}", told[0]);
    (o, hive, second)
}

/// A routine sets Hive's thread off, and Hive's turn is that run's.
fn hive_on_a_run(w: &mut World, o: &Ops, hive: &ThreadId, what: &str) -> RoutineId {
    let digest = project_poster_into(w, &o.project, hive, "Hive digest");
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: digest.clone() }));
    // What Hive was told of the asks waits ahead of it: Hive's turn takes
    // the routine's message first.
    if row(w, hive).state == ThreadState::Running {
        finish(w, hive);
    }
    let theirs = row(w, hive).queued.iter().rev().find(|m| m.from_routine.as_ref() == Some(&digest)).expect("the routine's message waits in Hive").id.clone();
    move_to(w, hive, &theirs, 0);
    if row(w, hive).state != ThreadState::Queued {
        w.hub(wants(hive)).unwrap();
    }
    let now = row(w, hive);
    assert_eq!(now.turn_routine.as_ref(), Some(&digest), "{what}: the premise: Hive's turn is the routine's run: {:?} {:?}", now.state, now.queued);
    digest
}

/// Hive's turn out of the way, so the machine freed lets another in.
fn hive_out_of_the_way(w: &mut World, hive: &ThreadId) {
    match row(w, hive).state {
        ThreadState::Running => {
            finish(w, hive);
        }
        ThreadState::Queued => {
            w.ok(w.member(), interrupt(hive));
        }
        _ => {}
    }
}

fn told_lines(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    row(w, thread).queued.into_iter().filter(|m| m.id.starts_with(TOLD)).collect()
}

/// Hive, on a routine's turn, answers both of `work`'s asks while `work`
/// waits with nothing queued: the first is a new told line, that run's
/// (`hub::told_anyway`, a new message), and the second joins it. An answer
/// is told as its answerer's doing: Hive's on a routine's turn is that
/// run's (`routine_mark` gives Hive's own `turn_routine`), as a setting's
/// yes is its ask's run's (`acting_for`).
fn a_told_line_of_the_runs(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    occupy(w, h);
    let o = ops(w);
    let (first, second) = (asks(w, &o.work, "Which runner?"), asks(w, &o.work, "Which cache?"));
    let hive = w.ask(&first).for_hive.expect("the ask goes to Hive");
    waits_empty(w, &o.work, what);
    let digest = hive_on_a_run(w, &o, &hive, what);
    for ask in [&first, &second] {
        w.ok(World::agent(&hive), picks(ask));
    }
    let told = told_lines(w, &o.work);
    assert_eq!(told.len(), 1, "{what}: the premise: the run's second answer joins its first: {told:?}");
    assert_eq!(told[0].from_routine.as_ref(), Some(&digest), "{what}: the premise: the run's");
    hive_out_of_the_way(w, &hive);
    (o.work, digest)
}

/// The owner's iMessage line, answered by their assistant.
fn imessage_line(w: &mut World) {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    let me = ChannelAddress { kind: "phone".into(), address: "+1 555 0100".into() };
    let line = ChannelAdd { name: "iMessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(me), ..ChannelAdd::default() };
    w.ok(w.member(), Command::ChannelAdd(line));
}

/// A contact's line message waits in her conversation, marked a
/// routine's run's as a record kept it; her next line joins it
/// (`channel::deliver_to`, joined). A line the hub delivers is no
/// routine's doing of itself: it is marked only by what joins it (a
/// routine's steer folded into it, `keep_routine_mark`: see
/// `a_routines_steer_joined_into_a_line_message_makes_its_turn_the_runs`),
/// and that join already makes the turn the run's, so the mark is set as
/// an older record kept it. (The owner's assistant thread never waits for
/// a place's room, so it is a contact's.)
fn a_line_joined(w: &mut World, h: &Home, what: &str) -> (ThreadId, RoutineId) {
    imessage_line(w);
    let ana = ChannelAddress { kind: "phone".into(), address: "+1 555 0199".into() };
    let contact = ContactAdd { id: None, name: "Ana".into(), addresses: vec![Address { channel: "iMessage".into(), address: ana.address.clone(), kind: Some("phone".into()) }], place: None, projects: Vec::new() };
    made::<ContactId>(&w.ok(w.member(), Command::ContactAdd(contact)));
    occupy(w, h);
    let came = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", ana.clone(), "Book the table", w.now))).unwrap();
    let heard = events_of(&came.events, EventKind::ChannelReceived);
    assert_eq!(heard.len(), 1, "{what}: {:?}", came.events);
    let thread: ThreadId = serde_json::from_value(heard[0].detail["thread"].clone()).unwrap();
    waits(w, &thread, what);
    let raw = rusqlite::Connection::open(&h.path).unwrap();
    let changed = raw.execute("UPDATE r_thread SET body = json_set(body, '$.queued[0].from_routine', ?) WHERE id = ?", [h.poster.as_str(), thread.as_str()]).unwrap();
    assert_eq!(changed, 1);
    let now = row(w, &thread);
    assert_eq!(now.queued.len(), 1, "{what}: the premise: her one line: {:?}", now.queued);
    assert_eq!(now.queued[0].from_routine.as_ref(), Some(&h.poster), "{what}: the premise: the line is the run's");
    assert!(now.turn_routine.is_none(), "{what}: the premise: the row says no routine's run: {now:?}");
    w.pass(1_000);
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", ana, "For two", w.now))).unwrap();
    let now = row(w, &thread);
    assert_eq!(now.queued.len(), 1, "{what}: the premise: her next line joins it: {:?}", now.queued);
    (thread, h.poster.clone())
}

/// Invariant 9 at every push into a waiting queue that no command of its
/// own keeps in step (`put_queue_changed`): on a routine's run's doing it
/// makes the turn that waits that run's at once, and that turn's start
/// and admission set no routine off (or, for a contact's conversation the
/// freed machine does not let in, its end and cancelled wait as the hub
/// stops it before it starts). Reverting any of these sites to a bare
/// `ctx.put` leaves the waiting turn no routine's.
#[test]
fn a_routines_push_into_a_waiting_queue_makes_the_turn_its_run_at_once() {
    type Push = fn(&mut World, &Home, &str) -> (ThreadId, RoutineId);
    // The case's name, what it is, how it gets there, and whether the
    // turn is let in (else it is stopped before it starts).
    let cases: [(&str, &str, Push, bool); 6] = [
        ("wake-fired", "a routine's wake fired into an empty waiting queue", a_wake_fired, true),
        ("wake-joined", "a routine's wake joining the member's waiting wake", a_wake_joined, true),
        ("board-wake", "a routine's board wake into an empty waiting queue", a_board_wake, true),
        ("board-re-marked", "a routine's run re-marking a waiting board wake", a_board_wake_re_marked, true),
        ("told-line", "a routine's run's told lines into an empty waiting queue", a_told_line_of_the_runs, true),
        ("line-joined", "a line joining a routine's run's waiting line", a_line_joined, false),
    ];
    for (name, what, push, let_in) in cases {
        let (mut w, h) = world(&format!("push-{name}"));
        let (thread, routine) = push(&mut w, &h, what);
        let now = row(&w, &thread);
        assert_eq!(now.state, ThreadState::Queued, "{what}: it still waits");
        assert_eq!(now.turn_routine.as_ref(), Some(&routine), "{what}: the turn that waits is the routine's run at once: {now:?}");
        if let_in {
            let freed = free(&mut w, &h);
            let started = of(&freed, EventKind::TurnStarted, &thread_ref(&thread), what);
            let admitted = of(&freed, EventKind::QueueAdmitted, &entry_ref(&thread), what);
            assert_eq!(row(&w, &thread).turn_routine.as_ref(), Some(&routine), "{what}: it runs as the routine's");
            never_sets_off(&mut w, &started, &routine, &format!("{what}: its start"));
            never_sets_off(&mut w, &admitted, &routine, &format!("{what}: its admission"));
        } else {
            let applied = w.hub(interrupt(&thread)).unwrap();
            let ended = of(&applied, EventKind::TurnEnded, &thread_ref(&thread), what);
            let cancelled = of(&applied, EventKind::QueueCancelled, &entry_ref(&thread), what);
            never_sets_off(&mut w, &ended, &routine, &format!("{what}: its end"));
            never_sets_off(&mut w, &cancelled, &routine, &format!("{what}: its cancelled wait"));
        }
    }
}

/// Hive's told answer waits in an ordinary thread's queue, no run's; its next
/// answer, given on a routine's turn, never joins it: the turn that waits
/// stays nobody's, and the run's word has the turn after.
#[test]
fn a_routines_told_line_never_joins_a_waiting_one_of_nobodys() {
    let what = "a routine's told line behind a waiting one of nobody's";
    let (mut w, h) = world("told-line-apart");
    let (o, hive, second) = hive_tells(&mut w, &h, what);
    let digest = hive_on_a_run(&mut w, &o, &hive, what);
    w.ok(World::agent(&hive), picks(&second));
    let marks: Vec<Option<RoutineId>> = told_lines(&w, &o.work).into_iter().map(|m| m.from_routine).collect();
    assert_eq!(marks, [None, Some(digest.clone())], "{what}: each in a message of its own");
    assert_eq!((row(&w, &o.work).state, row(&w, &o.work).turn_routine), (ThreadState::Queued, None), "{what}: the turn that waits is nobody's run");
    hive_out_of_the_way(&mut w, &hive);
    free(&mut w, &h);
    let now = row(&w, &o.work);
    assert_eq!((now.state, now.turn_routine), (ThreadState::Running, None), "{what}: it runs as nobody's");
    finish(&mut w, &o.work);
    if row(&w, &o.work).state != ThreadState::Running {
        w.hub(wants(&o.work)).unwrap();
    }
    assert_eq!(row(&w, &o.work).turn_routine.as_ref(), Some(&digest), "{what}: the next is the run's");
}

// --- 12c. each push into an empty waiting queue, with no routine's mark

/// Hive answers `work`'s ask while its turn waits with nothing queued: the
/// answer is a new told line (`hub::told_anyway`, a new message).
fn a_told_line(w: &mut World, h: &Home, what: &str) -> (ThreadId, Actor) {
    let (o, _, _) = hive_tells(w, h, what);
    (o.work, Actor::Hub)
}

/// A Hive discussion of `project` takes Hive's one room, so another waits
/// for it: the one that holds it.
fn hives_room_taken(w: &mut World, project: &ProjectId) -> ThreadId {
    hive_room_of_one(w, project);
    let busy = w.discussion(project, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started, "another discussion takes Hive's one room");
    busy
}

/// The member starts a wiki review: the discussion it goes to.
fn reviews(w: &mut World, project: &ProjectId) -> ThreadId {
    match w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(project.clone()), note: None })).output {
        Output::WikiReview { thread, .. } => thread,
        other => panic!("not a review: {other:?}"),
    }
}

/// The last review's discussion, done with it, waits for Hive's room with
/// nothing queued; the next review goes into it (`wiki::start_review`).
fn a_wiki_review(w: &mut World, _: &Home, what: &str) -> (ThreadId, Actor) {
    let ops = w.project("Ops");
    let talk = reviews(w, &ops);
    assert_eq!(w.hub(wants(&talk)).unwrap().output, Output::Started, "{what}: the premise: the first review runs");
    finish(w, &talk);
    hives_room_taken(w, &ops);
    waits_empty(w, &talk, what);
    assert_eq!(reviews(w, &ops), talk, "{what}: the premise: the next review goes into the same discussion");
    (talk, Actor::Hub)
}

/// A Hive discussion asks to change a role, the role changes, and it
/// waits for Hive's room with nothing queued; the member's yes lapses and
/// it is told so (`setting::lapsed`).
fn a_lapsed_settings_word(w: &mut World, _: &Home, what: &str) -> (ThreadId, Actor) {
    let ops = w.project("Ops");
    let reviewer = w.role("Reviewer", |r| r.scope = Scope::Project { project: ops.clone() });
    hives_room_taken(w, &ops);
    let talk = w.discussion(&ops, "Plans");
    let role_update = |args: serde_json::Value| Command::RoleUpdate(serde_json::from_value(args).expect("a role's change"));
    let asked = w.ok(World::agent(&talk), role_update(serde_json::json!({ "role": reviewer, "at_once": 3 })));
    let Output::Raised { ask } = asked.output else { panic!("{what}: asked of the member: {:?}", asked.output) };
    w.ok(w.member(), role_update(serde_json::json!({ "role": reviewer, "reads_only": true })));
    waits_empty(w, &talk, what);
    let yes = AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: ask.parts[0].id.clone(),
        value: AnswerValue::Yes,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    };
    w.ok(w.member(), Command::AskAnswer(yes));
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn, "{what}: the premise: the yes lapsed");
    (talk, Actor::Hub)
}

/// A sender the owner did not know is let in, their held message taken;
/// their conversation waits with nothing queued (it takes no slot of the
/// machine's, so only the hub paused holds it), and the file they sent
/// while held comes in, fetched where they run (`assistant::attached`, a
/// message of its own).
fn a_held_attachment(w: &mut World, _: &Home, what: &str) -> (ThreadId, Actor) {
    imessage_line(w);
    let mut first = ChannelReceived::text("iMessage", ChannelAddress { kind: "phone".into(), address: "+1 555 0199".into() }, "Look at this", w.now);
    first.id = Some("m1".into());
    w.hub(Command::HubChannelReceived(first)).unwrap();
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().next().expect("the sender is held").id;
    let machine = w.store.all::<Place>().unwrap().into_iter().find(|p| p.name == "The machine").expect("the machine").id;
    let runs_at = RunsAt::Place(machine);
    let approve = ContactApprove {
        request: request.clone(),
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(runs_at.clone()),
        name: Some("Sara".into()),
        contact: None,
        confirm_preapproval: false,
        messages: Vec::new(),
        change_access: false,
    };
    let sara: ContactId = made(&w.ok(w.member(), Command::AssistantContactApprove(approve)));
    let thread = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == sara)).expect("her conversation").id;
    if row(w, &thread).state == ThreadState::Running {
        finish(w, &thread);
    }
    for message in row(w, &thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    waits_empty(w, &thread, what);
    let file = AttachmentMeta { pages: None, encrypted: false,
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
        sha256: "00".into(),
        size: 10,
        mime: "image/jpeg".into(),
        declared_mime: None,
        name: "cat.jpg".into(),
        class: AttachmentClass::Image,
        dims: None,
        runs_at: Some(runs_at),
        path: "uploads/cat.jpg".into(),
        derivatives: Vec::new(),
    };
    w.hub(Command::HubAssistantAttached(AssistantAttached { request, message: "m1".into(), part: 0, attachment: file })).unwrap();
    (thread, Actor::Outside { name: "Sara".into() })
}

/// The member writes to `home`, agent to agent, while it waits with
/// nothing queued (`assistant::land`, a new message).
fn an_agent_message(w: &mut World, h: &Home, what: &str) -> (ThreadId, Actor) {
    occupy(w, h);
    waits_empty(w, &h.home, what);
    let send = A2aSend { id: None, to: Some(A2aParty::Thread { thread: h.home.clone() }), on_behalf: None, kind: A2aKind::Request, text: "What is left?".into(), urgent: false, spend: None };
    made::<A2aId>(&w.ok(w.member(), Command::AssistantA2aSend(send)));
    (h.home.clone(), w.member())
}

/// Invariant 9's other half at the pushes that carry no routine's mark
/// (`put_queue_changed`): a message pushed into a queue whose turn waits
/// with nothing queued makes that turn its head's at once (`turn_by`),
/// granted nothing and no routine's run. Reverting any of these sites to a
/// bare `ctx.put` leaves the waiting turn no one's. Two sites only ever
/// write a thread at rest, so they are plain writes and have no case: the
/// hub's first message to a worker it opens (`hub::start_as_hub`: made
/// asleep, no turn wanted) and a fresh worker taking a failed one's lines
/// (`check_ins::retire_failed`: retired only warm or asleep).
#[test]
fn a_push_into_an_empty_waiting_queue_makes_the_turn_its_heads_at_once() {
    type Push = fn(&mut World, &Home, &str) -> (ThreadId, Actor);
    let cases: [(&str, &str, Push); 5] = [
        ("told-line", "a told line into an empty waiting queue", a_told_line),
        ("held-attachment", "a held sender's file into their conversation's empty waiting queue", a_held_attachment),
        ("agent-message", "an agent-to-agent message into an empty waiting queue", an_agent_message),
        ("wiki-review", "a wiki review into its discussion's empty waiting queue", a_wiki_review),
        ("lapsed-setting", "a lapsed setting's word into the asker's empty waiting queue", a_lapsed_settings_word),
    ];
    for (name, what, push) in cases {
        let (mut w, h) = world(&format!("plain-{name}"));
        let (thread, by) = push(&mut w, &h, what);
        let now = row(&w, &thread);
        assert_eq!(now.state, ThreadState::Queued, "{what}: it still waits");
        assert_eq!(now.queued.first().map(|m| &m.by), Some(&by), "{what}: the premise: it heads the queue: {:?}", now.queued);
        assert_eq!(now.turn_by, Some(by), "{what}: the turn that waits is its head's at once: {now:?}");
        assert!(now.turn_routine.is_none(), "{what}: no routine's run: {now:?}");
        assert!(now.granted_models.is_empty(), "{what}: granted nothing: {:?}", now.granted_models);
    }
}
