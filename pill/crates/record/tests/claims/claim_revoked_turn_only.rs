//! A claim taken from a thread is told durably only where something of the
//! thread outlives the turn it runs (`hub::notify_claim_revoked`): a job, a
//! helper, background work, a wait on a peer, a real message in its queue (a
//! line the hub told it or a steer folded back too, never one its failed turn
//! put back) or a blocking ask; or where its turn has yet to reach a node:
//! one that waits for room, or whose message is still in its queue. With
//! nothing in flight but a turn its node has, it is told for that turn alone
//! (`ephemeral: true`): a steer that misses the turn is dropped, never folded
//! into the thread's queue to start it again, and it is never queued itself.
//! With no turn running either, it is told nothing.
//!
//! `itm_01MAHHF0SB36AW5ACT13XH45QC`. The hub's half of it (the race with a
//! turn's end) is `pill-hub`'s `tests/limits/lease_lapse_no_wake.rs`.
//!
//! Run with `cargo test -p pill-record --test claims claim_revoked_turn_only::`.

use crate::common;

use std::path::PathBuf;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, FAILED, FOLDED, TOLD};
use serde_json::{json, Value};

const REVOKED: &str = "Claim revoked: ";
const ROUTINE: &str = "rtn_01JD0000000000000000000001";
const SECOND: Millis = 1_000;

/// A project's worker holding "Count the files", warm, its record kept in a
/// file so a test may write a row as the hub would.
struct Held {
    w: World,
    path: PathBuf,
    project: ProjectId,
    workhorse: RoleId,
    worker: ThreadId,
    item: ItemId,
}

impl Held {
    fn new(tag: &str) -> Held {
        let dir = std::env::temp_dir().join(format!("pill-claim-revoked-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut w = World::with(SqliteStore::open(&path).unwrap());
        w.ok(
            w.member(),
            Command::SandboxProviderAdd(SandboxProviderAdd {
                kind: SandboxKind::Integrated,
                plugin: "boat.dev".into(),
                name: None,
                credential: Some("boat-api-key".into()),
                fields: None,
                key: None,
                setup_url: None,
                tier: None,
                use_for_heavy_jobs: true,
                capabilities: None,
            }),
        );
        let project = w.project("Spring launch");
        let outcome = w.outcome(&project, "The work");
        let workhorse = w.project_role(&project, ProjectRole::Workhorse);
        let mut file = item_under(&outcome, "Count the files");
        file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
        file.auto_dispatch = Some(false);
        let item = w.file(w.member(), file).0;
        let worker = w.thread_in(&project, &workhorse, "Worker");
        let mut held = Held { w, path, project, workhorse, worker, item };
        held.claims(&held.worker.clone(), 30 * MINUTE);
        held
    }

    fn claims(&mut self, by: &ThreadId, lease: Millis) {
        self.w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: self.item.clone(), thread: None, lease }));
    }

    fn row(&self) -> Thread {
        self.w.store.find::<Thread>(self.worker.as_str()).unwrap().unwrap()
    }

    fn queue(&self) -> Value {
        json!(self.row().queued)
    }

    /// A field of `thread`'s row, written as the hub would keep it.
    fn write(&self, thread: &ThreadId, field: &str, value: Value) {
        let raw = rusqlite::Connection::open(&self.path).unwrap();
        let written = raw.execute(&format!("UPDATE r_thread SET body = json_set(body, '$.{field}', json(?1)) WHERE id = ?2"), [value.to_string(), thread.as_str().to_owned()]).unwrap();
        assert_eq!(written, 1);
    }

    /// `item` left to the worker to place, as a settled ask of its leaves it.
    fn places(&self, item: &ItemId) {
        let raw = rusqlite::Connection::open(&self.path).unwrap();
        let written = raw.execute("UPDATE r_item SET body = json_set(body, '$.placing', ?1) WHERE id = ?2", [self.worker.as_str(), item.as_str()]).unwrap();
        assert_eq!(written, 1);
    }

    fn says(&mut self, text: &str) {
        self.w.ok(self.w.member(), Command::ThreadSend(ThreadText { thread: self.worker.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
    }

    /// A message of the hub's folded back into the queue: put back as its
    /// turn failed (`failed-`), or a steer that missed its turn.
    fn folded(&mut self, failed: bool) {
        let back = SteerFolded { front: failed, failed, ..SteerFolded::plain(self.worker.clone(), "What happened:\n- An answer came".into(), Actor::Hub, Vec::new(), None) };
        self.w.hub(Command::HubSteerFolded(back)).unwrap();
    }

    fn wants(&mut self, thread: &ThreadId) -> Output {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
    }

    /// Starts a turn: the message it takes stays queued until its node has
    /// it (`hub.queued_sent`), as here.
    fn runs(&mut self) -> TurnId {
        let worker = self.worker.clone();
        assert_eq!(self.wants(&worker), Output::Started);
        self.row().turn.expect("its running turn")
    }

    /// The node has the message its turn takes: off its queue.
    fn handed(&mut self) {
        let row = self.row();
        let message = row.may_take().expect("the message its turn takes").to_owned();
        self.w.hub(Command::HubQueuedSent(QueuedOne { thread: self.worker.clone(), message })).unwrap();
        let row = self.row();
        assert_eq!((row.state, row.may_take()), (ThreadState::Running, None), "the premise: its node has it");
    }

    /// Its queue holds one message of the hub's, its id starting `prefix`: a
    /// line it was told, a steer folded back or one its failed turn put back.
    fn holds(&mut self, prefix: &str) {
        self.folded(prefix == FAILED);
        if prefix == TOLD {
            self.write(&self.worker, "queued[0].id", json!(format!("{TOLD}01JD0000000000000000000001")));
        }
        let queued = self.queue();
        assert!(queued.as_array().is_some_and(|q| q.len() == 1) && queued[0]["id"].as_str().is_some_and(|id| id.starts_with(prefix)), "the premise: {queued}");
    }

    fn fails(&mut self, turn: TurnId) {
        self.w.hub(Command::HubTurnEnd(TurnEnd { thread: self.worker.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some("429 Too Many Requests".into()) })).unwrap();
    }

    fn job(&mut self) {
        let start = Command::JobStart(JobStart {
            secret_ask: None,
            secrets: Default::default(),
            id: None,
            thread: self.worker.clone(),
            command: "cargo test --locked".into(),
            place: None,
            sandbox: Some(JobSandbox::default()),
            notify_on_end: None,
            node: None,
            folder: None,
            if_allowed: false,
        });
        self.w.ok(World::agent(&self.worker), start);
    }

    /// The member hands the item on: the claim ends and its thread is
    /// fenced off. What that did.
    fn taken(&mut self) -> Vec<Event> {
        let hold: Command = serde_json::from_value(json!({ "name": "item.hold", "args": { "item": self.item, "holder": { "kind": "outside", "who": "Reviewer" }, "note": "Mine now" } })).unwrap();
        let events = self.w.ok(self.w.member(), hold).events;
        self.assert_fenced();
        events
    }

    fn assert_fenced(&self) {
        let item = self.w.item(&self.item);
        assert!(item.claim.is_none_or(|c| c.thread != self.worker) && item.fenced.is_some_and(|f| f.thread == self.worker), "the premise: taken, its thread fenced");
    }

    /// What `events` steered into the worker's turn.
    fn steered<'a>(&self, events: &'a [Event]) -> Vec<&'a Value> {
        events_of(events, EventKind::ThreadSteered).into_iter().filter(|e| e.row.id == self.worker.as_str()).map(|e| &e.detail).collect()
    }

    /// `events` neither steered nor queued the worker anything.
    fn assert_told_nothing(&self, events: &[Event], case: &str) {
        let told = [EventKind::ThreadSteered, EventKind::ThreadMessageQueued];
        assert!(events.iter().all(|e| !(told.contains(&e.kind) && e.row.id == self.worker.as_str())), "{case}: {events:?}");
        assert!(!self.queue().to_string().contains(REVOKED), "{case}: {}", self.queue());
    }

    /// `events` queued the worker the word, steered into no turn.
    fn assert_queued(&self, events: &[Event], case: &str) {
        assert!(self.steered(events).is_empty(), "{case}: {events:?}");
        let queued = self.row().queued;
        let told = queued.iter().filter(|m| m.id.starts_with(TOLD) && m.text.contains(REVOKED) && m.text.contains(self.item.as_str())).count();
        assert_eq!(told, 1, "{case}: {queued:?}");
    }

    /// `events` told the worker's `turn`, once, for itself alone.
    fn assert_told_for_the_turn_alone(&self, events: &[Event], turn: &TurnId, case: &str) {
        let steered = self.steered(events);
        assert_eq!(steered.len(), 1, "{case}: {steered:?}");
        let detail = steered[0];
        assert_eq!(detail["ephemeral"], true, "{case}: only for the turn that runs: {detail}");
        assert_eq!((&detail["turn"], &detail["by"], &detail["attached"]), (&json!(turn), &json!(Actor::Hub), &json!(false)), "{case}: {detail}");
        assert!(detail["message"].as_str().is_some_and(|id| id.starts_with(TOLD)), "{case}: {detail}");
        let text = detail["text"].as_str().unwrap_or_default();
        let head = format!("What happened:\n- {REVOKED}your claim on `{}` (Count the files) was taken: ", self.item);
        let rest = ". Stop your work on it now: cancel any job or helper you started for it, and do not push, deploy or close it unless you claim it again.";
        assert!(text.starts_with(&head) && text.ends_with(rest), "{case}: {text}");
        assert!(events_of(events, EventKind::ThreadMessageQueued).iter().all(|e| e.row.id != self.worker.as_str()), "{case}: queued nothing");
    }
}

/// With nothing in flight but a turn its node has, that turn alone is told,
/// and the queue stays as it was: empty, or with a message its failed turn put
/// back, which it neither joins nor waits behind.
#[test]
fn a_running_turn_alone_is_told_for_itself_alone() {
    for waiting in [None, Some(FAILED)] {
        let case = waiting.unwrap_or("nothing queued");
        let mut h = Held::new(&format!("alone-{}", case.replace([' ', ':'], "-")));
        h.says("Count the files");
        let turn = h.runs();
        h.handed();
        if let Some(prefix) = waiting {
            h.holds(prefix);
        }
        let before = h.queue();
        let events = h.taken();
        h.assert_told_for_the_turn_alone(&events, &turn, case);
        assert_eq!(h.queue(), before, "{case}: its queue as it was");
    }
}

/// What the hub told the thread before, or a steer folded back, waits in its
/// queue for a turn after the one its node has: the word waits there with it,
/// for that turn to read, whatever becomes of the one that runs.
#[test]
fn a_line_waiting_behind_the_running_turn_keeps_the_word_durable() {
    for waiting in [TOLD, FOLDED] {
        let mut h = Held::new(&format!("behind-{}", waiting.replace([' ', ':'], "-")));
        h.says("Count the files");
        let turn = h.runs();
        h.handed();
        h.holds(waiting);
        let events = h.taken();
        h.assert_queued(&events, waiting);
        assert!(h.queue().to_string().contains("An answer came"), "{waiting}: beside what waited: {}", h.queue());
        // Its turn over, however it ends, the next reads the word.
        h.fails(turn);
        h.assert_queued(&[], waiting);
    }
}

/// A turn of the hub's own, with no message of its queue to take, is told
/// for itself alone too.
#[test]
fn a_turn_that_takes_no_message_is_told_for_itself_alone() {
    let mut h = Held::new("takes-none");
    let turn = h.runs();
    let events = h.taken();
    h.assert_told_for_the_turn_alone(&events, &turn, "no message");
    assert_eq!(h.queue(), json!([]));
}

/// A turn no node has yet, the message it takes still in its queue (its
/// machine away, its sandbox booting), runs later whatever it is told now:
/// told durably, behind that message where the hub told it that one.
#[test]
fn a_turn_yet_to_reach_its_node_is_told_durably() {
    for taking in [None, Some(TOLD), Some(FOLDED), Some(FAILED)] {
        let case = taking.unwrap_or("a member's message");
        let mut h = Held::new(&format!("unhanded-{}", case.replace([' ', ':', '\''], "-")));
        match taking {
            Some(prefix) => h.holds(prefix),
            None => h.says("Count the files"),
        }
        let turn = h.runs();
        let head = h.queue()[0].clone();
        let events = h.taken();
        match taking {
            Some(_) => h.assert_queued(&events, case),
            None => {
                let steered = h.steered(&events);
                assert_eq!(steered.len(), 1, "{case}: {steered:?}");
                assert_eq!((&steered[0]["ephemeral"], &steered[0]["turn"]), (&json!(false), &json!(turn)), "{case}: {}", steered[0]);
                assert!(steered[0]["text"].as_str().is_some_and(|text| text.contains(REVOKED)), "{case}: {}", steered[0]);
            }
        }
        assert_eq!(h.queue()[0], head, "{case}: the message its turn takes, as it was");
    }
}

/// Whatever of the thread outlives its turn keeps the word durable: one
/// that misses the turn waits for the next.
#[test]
fn what_outlives_the_running_turn_keeps_the_word_durable() {
    type Sets = fn(&mut Held);
    let before_its_turn: [(&str, Sets); 1] = [("a message waits behind the one it takes", |h| {
        h.says("Count the files");
        h.says("Mind the margins");
    })];
    let in_its_turn: [(&str, Sets); 7] = [
        ("a message waits behind the one its node has", |h| {
            h.says("Count the files");
            h.handed();
            h.says("Mind the margins");
        }),
        ("a live job", Held::job),
        ("background work", |h| {
            let on = ThreadHoldsWork { thread: h.worker.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None };
            h.w.hub(Command::HubThreadHoldsWork(on)).unwrap();
        }),
        ("a wait on its helpers", |h| {
            let peer = h.w.thread_in(&h.project, &h.workhorse, "Helper");
            h.write(&h.worker, "waits_on_helpers", json!([peer]));
        }),
        ("a helper at work", |h| {
            let mut create = new_thread(Some(&h.project), "Look it up");
            create.parent = Some(ThreadParent { thread: h.worker.clone(), parent_as: ParentAs::Helper });
            let helper: ThreadId = made(&h.w.ok(World::agent(&h.worker), Command::ThreadCreate(create)));
            h.write(&helper, "holds_work", json!(true));
        }),
        ("a wait on a peer", |h| {
            let peer = h.w.thread_in(&h.project, &h.workhorse, "Peer");
            h.write(&h.worker, "waiting_on", json!({ "question": "q1", "thread": peer, "until": h.w.now + 100 * DAY }));
        }),
        ("a blocking ask", |h| {
            let ask = json!({
                "thread": h.worker,
                "title": "Ship the release notes?",
                "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
                "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
                "blocking": true,
            });
            h.w.ok(World::agent(&h.worker), Command::AskRaise(serde_json::from_value(ask).expect("an ask")));
        }),
    ];
    let cases = before_its_turn.iter().map(|case| (case, true)).chain(in_its_turn.iter().map(|case| (case, false)));
    for (at, ((case, sets), before)) in cases.enumerate() {
        let mut h = Held::new(&format!("durable-{at}"));
        if before {
            sets(&mut h);
        }
        let turn = h.runs();
        if !before {
            sets(&mut h);
        }
        assert_eq!((h.row().state, h.row().turn), (ThreadState::Running, Some(turn.clone())), "{case}: the premise: its turn runs");
        let events = h.taken();
        let steered = h.steered(&events);
        assert_eq!(steered.len(), 1, "{case}: {steered:?}");
        assert_eq!((&steered[0]["ephemeral"], &steered[0]["turn"]), (&json!(false), &json!(turn)), "{case}: it outlives its turn: {}", steered[0]);
        assert!(steered[0]["text"].as_str().is_some_and(|text| text.contains(REVOKED) && text.contains(h.item.as_str())), "{case}: {}", steered[0]);
    }
}

/// A told message waiting behind the one the turn takes is a turn to come:
/// the word joins it, as it always did.
#[test]
fn a_told_message_waiting_for_a_turn_takes_the_word() {
    let mut h = Held::new("joins-told");
    h.says("Count the files");
    h.says("Mind the margins");
    h.runs();
    h.write(&h.worker, "queued[1].id", json!(format!("{TOLD}01JD0000000000000000000001")));
    h.write(&h.worker, "queued[1].by", json!(Actor::Hub));
    let events = h.taken();
    assert!(h.steered(&events).is_empty(), "{events:?}");
    let queued = h.queue();
    assert!(queued.as_array().is_some_and(|q| q.iter().skip(1).any(|m| m["text"].as_str().is_some_and(|text| text.contains(REVOKED)))), "{queued}");
}

/// With no turn running and nothing in flight it is told nothing, idle or
/// failed; with a job under way the word waits in its queue.
#[test]
fn a_thread_with_no_turn_is_told_only_with_something_in_flight() {
    for failed in [false, true] {
        for in_flight in [false, true] {
            let case = format!("failed {failed}, a job {in_flight}");
            let mut h = Held::new(&format!("at-rest-{failed}-{in_flight}"));
            if failed {
                let turn = h.runs();
                h.fails(turn);
            }
            if in_flight {
                h.job();
            }
            let row = h.row();
            assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "{case}: the premise: {:?}", row.state);
            assert_eq!(row.last_turn.is_some_and(|last| last.how == HowEnded::Failed), failed, "{case}: the premise");
            let events = h.taken();
            assert!(h.steered(&events).is_empty(), "{case}");
            if in_flight {
                let queued = h.queue();
                assert!(queued[0]["id"].as_str().is_some_and(|id| id.starts_with(TOLD)) && queued[0]["text"].as_str().is_some_and(|text| text.contains(REVOKED)), "{case}: {queued}");
            } else {
                h.assert_told_nothing(&events, &case);
            }
        }
    }
}

/// A message its failed turn put back rests with it: at rest, the thread is
/// told nothing, and that message stays alone.
#[test]
fn a_thread_at_rest_with_only_a_message_put_back_is_told_nothing() {
    let mut h = Held::new("rests-put-back");
    let turn = h.runs();
    h.fails(turn);
    h.holds(FAILED);
    let (state, before) = (h.row().state, h.queue());
    assert!(matches!(state, ThreadState::Warm | ThreadState::Asleep), "the premise: {state:?}");
    let events = h.taken();
    h.assert_told_nothing(&events, "put back");
    assert_eq!((h.row().state, h.queue()), (state, before));
}

/// A thread waiting for room runs once it comes, with a message its failed
/// turn put back as with any other: told durably, behind it, whichever it is.
#[test]
fn a_thread_waiting_for_room_is_told_durably() {
    for put_back in [true, false] {
        let case = format!("put back {put_back}");
        let mut h = Held::new(&format!("no-room-{put_back}"));
        // Its role runs one at a time, and another has that room.
        let one: Command = serde_json::from_value(json!({ "name": "role.update", "args": { "role": h.workhorse, "at_once": 1 } })).unwrap();
        h.w.ok(h.w.member(), one);
        let other = h.w.thread_in(&h.project, &h.workhorse, "Other");
        assert_eq!(h.wants(&other), Output::Started);
        if put_back {
            h.holds(FAILED);
        } else {
            h.says("Count the files");
        }
        let worker = h.worker.clone();
        assert!(matches!(h.wants(&worker), Output::Queued { .. }), "the premise: no room for it");
        let before = h.row();
        assert_eq!((before.state, before.queued.len()), (ThreadState::Queued, 1), "the premise");
        let events = h.taken();
        h.assert_queued(&events, &case);
        assert_eq!((h.row().state, &h.row().queued[0]), (ThreadState::Queued, &before.queued[0]), "{case}: behind what waits");
        // Room comes: it runs, the word still in its queue.
        h.w.hub(Command::HubTurnEnded(OnThread { thread: other })).unwrap();
        assert_eq!(h.row().state, ThreadState::Running, "{case}: let in");
        assert!(h.queue()[1]["text"].as_str().is_some_and(|text| text.contains(REVOKED)), "{case}: {}", h.queue());
    }
}

/// A turn carried over to wait for its sandbox's room has no message in its
/// queue, and runs all the same once there is room: told durably.
#[test]
fn a_carried_turn_waiting_for_room_is_told_durably() {
    let mut h = Held::new("carried");
    // It runs in a cloud sandbox: any other turn never waits for one's room.
    let cloud = h.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().next().expect("the provider added").id;
    let target: ExecTarget = serde_json::from_value(json!(format!("sandbox:{cloud}"))).unwrap();
    h.w.ok(h.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: h.worker.clone(), target: Some(target), continue_with: None }));
    let turn = h.runs();
    let waits = Command::HubTurnSandboxWait(TurnSandboxWait { thread: h.worker.clone(), turn: turn.clone(), provider: Some(cloud) });
    assert!(matches!(h.w.hub(waits).unwrap().output, Output::Queued { .. }), "the premise: no room for it");
    let row = h.row();
    assert_eq!((row.state, row.turn.as_ref(), row.queued.len()), (ThreadState::Queued, Some(&turn), 0), "the premise");
    let events = h.taken();
    h.assert_queued(&events, "carried");
    assert_eq!(h.row().state, ThreadState::Queued, "it waits on");
    h.w.hub(Command::HubSandboxAdmit(OnThread { thread: h.worker.clone() })).unwrap();
    let row = h.row();
    assert_eq!((row.state, row.turn.as_ref()), (ThreadState::Running, Some(&turn)), "the turn it carried");
    assert!(h.queue().to_string().contains(REVOKED), "{}", h.queue());
}

/// A routine's run taking a claim over never makes another's running turn
/// its own (invariant 9): with nothing else in flight that turn is told
/// nothing, and stays nobody's. The same routine's turn is told, as is a
/// routine's turn whose claim someone who is no routine's run takes.
#[test]
fn a_routines_word_never_goes_into_a_turn_that_is_not_its_own() {
    for (taker, turn_is, told) in [(Some(ROUTINE), None, false), (Some(ROUTINE), Some(ROUTINE), true), (None, Some(ROUTINE), true), (None, None, true)] {
        let case = format!("taken by {taker:?} from a turn of {turn_is:?}");
        let mut h = Held::new(&format!("routine-{}-{}", taker.is_some(), turn_is.is_some()));
        let turn = h.runs();
        if let Some(routine) = turn_is {
            h.write(&h.worker, "turn_routine", json!(routine));
        }
        let other = h.w.thread_in(&h.project, &h.workhorse, "Other");
        if let Some(routine) = taker {
            h.write(&other, "turn_routine", json!(routine));
        }
        h.w.pass(31 * MINUTE);
        let take = Command::ItemClaim(ItemClaim { item: h.item.clone(), thread: None, lease: HOUR });
        let events = h.w.ok(World::agent(&other), take).events;
        h.assert_fenced();
        if told {
            h.assert_told_for_the_turn_alone(&events, &turn, &case);
        } else {
            h.assert_told_nothing(&events, &case);
        }
        assert_eq!(h.row().turn_routine.map(|r| r.to_string()).as_deref(), turn_is, "{case}: whose run the turn is stays");
    }
}

/// A Hive thread whose first turn failed on its opening loses its claim: the
/// opening taken off its queue (`thread.queued_cancelled`) lets go of what the
/// thread was left to place, as no turn of it comes to place that, and starts
/// it for neither. The worker already woken for that item has it then, else
/// Hive is woken for it, once. With the member's words waiting behind that
/// opening its next turn comes all the same: it keeps what it places, and is
/// told.
#[test]
fn a_failed_opening_taken_with_its_claim_lets_go_of_what_its_thread_places() {
    for (words, another) in [(false, false), (false, true), (true, true)] {
        let case = match (words, another) {
            (true, _) => "words wait behind it",
            (_, true) => "nothing else waits, a worker of the item's does",
            _ => "nothing else waits",
        };
        let mut h = Held::new(&format!("opening-placing-{words}-{another}"));
        let hive = h.w.project_role(&h.project, ProjectRole::Hive);
        h.write(&h.worker, "role", json!(hive));
        h.folded(false);
        let opening = "dispatch:01JD0000000000000000000001";
        h.write(&h.worker, "queued[0].id", json!(opening));
        let turn = h.runs();
        h.w.pass(SECOND);
        h.fails(turn);
        h.w.pass(SECOND);
        if words {
            h.says("Mind the margins");
        }
        let outcome = h.w.item(&h.item).outcome.expect("its outcome");
        let mut file = item_under(&outcome, "Left to place");
        file.holder = Some(Holder::Agent { role: Some(h.workhorse.clone()) });
        file.auto_dispatch = Some(false);
        let left = h.w.file(h.w.member(), file).0;
        // Filed, it woke a worker of its own.
        let first = h.w.item(&left).placing.unwrap_or_else(|| panic!("{case}: the premise: a worker woken as it was filed"));
        assert_ne!(first, h.worker, "{case}: the premise");
        h.places(&left);
        if !another {
            h.w.ok(h.w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));
        }
        let before = h.row();
        assert!(before.queued[0].id == opening && before.queued.len() == 1 + usize::from(words), "{case}: the premise: {:?}", before.queued);
        assert_eq!(h.w.item(&left).placing.as_ref(), Some(&h.worker), "{case}: the premise");

        let events = h.taken();
        let cancelled: Vec<_> = events_of(&events, EventKind::ThreadQueuedCancelled).into_iter().map(|e| (e.row.id.clone(), e.detail["message"].clone())).collect();
        assert_eq!(cancelled, [(h.worker.to_string(), json!(opening))], "{case}: its opening goes, once");
        let row = h.row();
        assert_eq!((row.state, row.turn.as_ref()), (before.state, None), "{case}: started for neither");
        let placing = h.w.item(&left).placing.unwrap_or_else(|| panic!("{case}: left to nobody"));
        assert_eq!(placing == h.worker, words, "{case}: its to place only while a turn of it comes: {placing}");
        let woken: Vec<_> = events_of(&events, EventKind::HiveTold).into_iter().filter(|e| e.row.id == left.as_str()).map(|e| (e.detail["thread"].clone(), e.detail["opened"].clone())).collect();
        if another {
            assert!(words || placing == first, "{case}: the worker that waits for it has it: {placing}");
            assert!(woken.is_empty(), "{case}: woken again for it: {woken:?}");
        } else {
            assert_ne!(placing, first, "{case}: the one archived never has it");
            assert_eq!(woken, [(json!(placing), json!(true))], "{case}: Hive is woken for it, once");
        }
        if words {
            assert_eq!(row.queued[0], before.queued[1], "{case}: kept as they were, at the head");
            h.assert_queued(&events, case);
        } else {
            assert!(row.queued.is_empty(), "{case}: {:?}", row.queued);
            h.assert_told_nothing(&events, case);
        }
    }
}
