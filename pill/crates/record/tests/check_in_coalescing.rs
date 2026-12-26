//! Fewer, warmer Hive turns for the same events (Wave B):
//!
//! - **The window.** `CheckInPolicy::event_coalesce_secs`: how long after a
//!   check-in an event may open another, 180 s by default; a burst within it
//!   drains in one.
//! - **The owner.** An item's event goes to the Hive thread that owns the
//!   item, at work or its prompt cache still warm, not to a check-in opened
//!   cold for it (`route_item_events_to_owner`); with none there, one opens
//!   as before (HM-1 R4), and a member's own discussion is never told. What
//!   an owner never read is told on when it goes.
//! - **Held on purpose.** Ready work Hive holds in its check-in ledger wakes
//!   nobody as a slot frees or a burst of closes comes, until its hold runs
//!   out (by time with the periodic check-in off) or what it waited for came.
//! - **Nothing placed.** After two event check-ins in a row that placed
//!   nothing, none opens for `empty_micro_backoff_mins`, until Hive places
//!   work or work they were not shown is ready. What came meanwhile gets one
//!   once that is over.
//!
//! Run with `cargo nextest run -p pill-record --test check_in_coalescing`.

mod common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, EVENT_COALESCE_MS, OWNER_REACT_LINE, TOLD};
use serde_json::json;

const SECOND: Millis = 1_000;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

fn policy(w: &mut World, args: serde_json::Value) -> Result<Applied, Rejected> {
    w.send(w.member(), command("project.set_check_in_policy", args))
}

/// The project's hidden check-ins, archived ones too.
fn check_ins(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub()).collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// What the hub told a thread that no turn took yet.
fn told(w: &World, thread: &ThreadId) -> Vec<String> {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect()
}

fn begin(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: (how == HowEnded::Failed).then(|| "its provider is down".to_owned()) })).unwrap()
}

/// A whole turn, which takes what waits for it.
fn turn(w: &mut World, thread: &ThreadId) -> Applied {
    begin(w, thread);
    end(w, thread, HowEnded::Completed)
}

/// Every hidden check-in with something waiting run to its end, doing
/// nothing.
fn settle(w: &mut World, project: &ProjectId) {
    for _ in 0..8 {
        let waiting: Vec<ThreadId> = check_ins(w, project).into_iter().filter(|t| t.state != ThreadState::Archived && !t.queued.is_empty()).map(|t| t.id).collect();
        if waiting.is_empty() {
            return;
        }
        for thread in waiting {
            turn(w, &thread);
        }
    }
    panic!("check-ins go on opening");
}

fn micro(applied: &Applied) -> Vec<String> {
    events_of(&applied.events, EventKind::ProjectMicroCheckIn).iter().map(|e| e.detail["trigger"].as_str().unwrap().to_owned()).collect()
}

struct Launch {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: RoleId,
}

impl Launch {
    fn new() -> Launch {
        let mut w = World::new();
        let project = w.project("Spring launch");
        let outcome = w.outcome(&project, "The press kit");
        let (workhorse, hive) = (w.project_role(&project, ProjectRole::Workhorse), w.project_role(&project, ProjectRole::Hive));
        // No beat of its own: only events open check-ins here.
        w.hive(&project);
        w.ok(w.member(), command("project.set_hive_heartbeat", json!({ "project": project, "minutes": 0 })));
        w.ok(w.member(), command("role.update", json!({ "role": workhorse, "at_once": 4 })));
        Launch { w, project, outcome, workhorse, hive }
    }

    /// An item for the workhorse that only Hive places, filed by `by`.
    fn item(&mut self, by: Actor, title: &str) -> ItemId {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(self.workhorse.clone()) });
        file.auto_dispatch = Some(false);
        self.w.file(by, file).0
    }

    fn worker_on(&mut self, item: &ItemId) -> ThreadId {
        let worker = self.w.thread_in(&self.project, &self.workhorse, "Worker");
        self.w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
        worker
    }

    fn release(&mut self, worker: &ThreadId, item: &ItemId) -> Applied {
        self.w.ok(World::agent(worker), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }))
    }

    /// The worker lets go of the item with nothing left waiting of it: the
    /// owner's turn on it run.
    fn release_quietly(&mut self, worker: &ThreadId, item: &ItemId) {
        self.release(worker, item);
        for (thread, _) in waiting_for(&self.w, item) {
            turn(&mut self.w, &thread);
        }
    }

    /// Items filed by the member and left to Hive, their check-ins run.
    fn waiting(&mut self, titles: &[&str]) -> Vec<ItemId> {
        let member = self.w.member();
        let items = titles.iter().map(|title| self.item(member.clone(), title)).collect();
        settle(&mut self.w, &self.project);
        items
    }

    fn hold(&mut self, item: &ItemId, release: Option<&ItemId>) {
        let mut hold = json!({ "item": item, "reason": "The printer is booked", "recheck_condition": "The printer is free" });
        if let Some(release) = release {
            hold["release_item"] = json!(release);
        }
        let project = self.project.clone();
        self.w.ok(self.w.member(), command("project.set_check_in_ledger", json!({ "project": project, "upsert_holds": [hold] })));
    }

    /// A slot of the workhorse's freed: a worker of it ran a turn.
    fn slot_freed(&mut self) -> Applied {
        let worker = self.w.thread_in(&self.project, &self.workhorse, "Passing worker");
        turn(&mut self.w, &worker)
    }

    /// Three items the member filed, closed: a burst.
    fn burst(&mut self) -> Vec<String> {
        let member = self.w.member();
        let closing: Vec<ItemId> = (0..3).map(|n| self.item(member.clone(), &format!("Step {n}"))).collect();
        settle(&mut self.w, &self.project);
        self.w.pass(EVENT_COALESCE_MS);
        closing.iter().flat_map(|item| micro(&self.w.close(item, "done"))).collect()
    }

    /// The hub scores the turn `thread` ends now, begun at `start_rev`.
    fn scored(&mut self, thread: &ThreadId, start_rev: Revision, outcome: &str) {
        let args = json!({
            "project": self.project, "thread": thread, "started_at": self.w.now, "start_rev": start_rev.0,
            "tool_calls": 1, "read_calls": 1, "free_slots_before": 1, "outcome": outcome
        });
        self.w.hub(command("hub.check_in_scored", args)).unwrap();
    }

    /// The project's current check-in takes its turn, `act` in it, and is
    /// scored as the runner has it.
    fn check_in_turn(&mut self, how: HowEnded, act: impl FnOnce(&mut Launch, &ThreadId)) {
        let thread = project_row(&self.w, &self.project).check_in.expect("a check-in");
        begin(&mut self.w, &thread);
        let start = project_row(&self.w, &self.project).rev.max(thread_row(&self.w, &thread).rev);
        act(self, &thread);
        end(&mut self.w, &thread, how);
        self.scored(&thread, start, how.as_str());
    }

    fn empty_in_a_row(&self) -> u32 {
        project_row(&self.w, &self.project).micro_check_in_marks.empty_in_a_row
    }

    /// Right after the last check-in: past its window, whatever it was
    /// shown forgotten, a slot freed. What it opened.
    fn next_slot(&mut self) -> Vec<String> {
        let project = self.project.clone();
        forget_shown(&mut self.w, &project);
        self.w.pass(EVENT_COALESCE_MS);
        micro(&self.slot_freed())
    }

    /// Freed slots until two event check-ins in a row placed nothing.
    fn two_empty(&mut self) {
        for n in 1..=2 {
            assert_eq!(self.next_slot(), ["capacity_freed"], "check-in {n}");
            self.check_in_turn(HowEnded::Completed, |_, _| {});
            assert_eq!(self.empty_in_a_row(), n);
        }
        let project = self.project.clone();
        forget_shown(&mut self.w, &project);
    }
}

/// What the project's last check-in was shown and left is forgotten, as a
/// raised `at_once` has it: right after that check-in, so inside its window
/// and opening none. The backoff alone is then what holds a slot back.
fn forget_shown(w: &mut World, project: &ProjectId) {
    if project_row(w, project).check_in_shown.is_empty() {
        return;
    }
    let role = w.project_role(project, ProjectRole::Workhorse);
    let at_once = w.store.find::<Role>(role.as_str()).unwrap().unwrap().at_once.unwrap();
    let before = check_ins(w, project).len();
    w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": at_once + 1 })));
    assert!(project_row(w, project).check_in_shown.is_empty());
    assert_eq!(check_ins(w, project).len(), before, "the premise: inside the window");
}

// ----------------------------------------------------------------- the policy

/// Each new field reads as its default from a row before it, writes nothing
/// at it, is set alone, and is refused past its bounds.
#[test]
fn the_new_policy_fields_have_defaults_bounds_and_are_set_alone() {
    let fresh: CheckInPolicy = serde_json::from_value(json!({})).unwrap();
    assert!(fresh.is_default() && fresh.route_item_events_to_owner);
    assert_eq!(fresh.stale_work_idle_wakes, StaleIdleWakeMode::OverlapOnly);
    assert_eq!((fresh.event_coalesce_ms(), fresh.empty_micro_backoff_ms()), (180 * SECOND, Some(15 * MINUTE)));
    assert_eq!(serde_json::to_value(&fresh).unwrap(), json!({}));
    let marks: MicroCheckInMarks = serde_json::from_value(json!({ "last_fired": { "close_burst": 5 } })).unwrap();
    assert_eq!((marks.empty_in_a_row, marks.empty_at, marks.opened.clone()), (0, None, None));
    assert_eq!(serde_json::to_value(&marks).unwrap(), json!({ "last_fired": { "close_burst": 5 } }));

    let mut l = Launch::new();
    let project = l.project.clone();
    for bad in [json!({ "event_coalesce_secs": 29 }), json!({ "event_coalesce_secs": 601 }), json!({ "empty_micro_backoff_mins": 4 }), json!({ "empty_micro_backoff_mins": 61 })] {
        let mut args = bad.clone();
        args["project"] = json!(project);
        assert!(matches!(policy(&mut l.w, args), Err(Rejected::Invalid { .. })), "{bad}");
    }
    assert!(project_row(&l.w, &project).check_in_policy.is_default(), "nothing refused was kept");
    for (field, value) in [
        ("event_coalesce_secs", json!(600)),
        ("route_item_events_to_owner", json!(false)),
        ("stale_work_idle_wakes", json!("all")),
        ("empty_micro_backoff_mins", json!(5)),
    ] {
        let set = policy(&mut l.w, json!({ "project": project, field: value })).unwrap();
        let said = &events_of(&set.events, EventKind::ProjectCheckInPolicySet)[0].detail;
        assert_eq!((&said["changed"], &said["policy"][field]), (&json!([field]), &value), "{said}");
    }
    let kept = project_row(&l.w, &project).check_in_policy;
    assert_eq!((kept.event_coalesce_ms(), kept.empty_micro_backoff_ms()), (600 * SECOND, Some(5 * MINUTE)));
    // `0`: the least window, and no backoff.
    policy(&mut l.w, json!({ "project": project, "event_coalesce_secs": 0, "empty_micro_backoff_mins": 0 })).unwrap();
    let kept = project_row(&l.w, &project).check_in_policy;
    assert_eq!((kept.event_coalesce_ms(), kept.empty_micro_backoff_ms()), (30 * SECOND, None));
}

// ----------------------------------------------------------------- the window

/// Slots freed one after another just after a check-in open none until the
/// project's window is past, then one for them all; the window is the
/// policy's, 180 s by default and 30 s at `0`.
#[test]
fn a_burst_within_the_window_drains_in_one_check_in() {
    for (secs, window) in [(None, 180 * SECOND), (Some(0), 30 * SECOND), (Some(60), 60 * SECOND)] {
        let mut l = Launch::new();
        let project = l.project.clone();
        if let Some(secs) = secs {
            policy(&mut l.w, json!({ "project": project, "event_coalesce_secs": secs })).unwrap();
        }
        l.waiting(&["First"]);
        l.w.pass(HOUR);
        assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "{secs:?}: after a quiet while, at once");
        settle(&mut l.w, &project);
        let opened = check_ins(&l.w, &project).len();
        // New work comes, past the grace its own worker is given.
        let member = l.w.member();
        l.item(member, "Second");
        settle(&mut l.w, &project);
        let own = check_ins(&l.w, &project).len() - opened;
        for _ in 0..3 {
            assert!(micro(&l.slot_freed()).is_empty(), "{secs:?}: none inside the window");
            l.w.pass(5 * SECOND);
            l.w.tick();
        }
        assert_eq!(check_ins(&l.w, &project).len(), opened + own, "{secs:?}: nothing opened yet");
        assert!(project_row(&l.w, &project).dispatch_pending, "{secs:?}: it waits");
        l.w.pass(window - 16 * SECOND);
        l.w.tick();
        assert_eq!(check_ins(&l.w, &project).len(), opened + own, "{secs:?}: a second short of the window");
        l.w.pass(2 * SECOND);
        l.w.tick();
        assert_eq!(check_ins(&l.w, &project).len(), opened + own + 1, "{secs:?}: one for all three");
        l.w.tick();
        assert_eq!(check_ins(&l.w, &project).len(), opened + own + 1, "{secs:?}: once");
    }
}

// ------------------------------------------------------------------ the owner

/// A coordinator another Hive thread opened files two items, which workers
/// take; a minute after its last turn, its cache warm, it owns them.
fn owned(l: &mut Launch) -> (ThreadId, Vec<(ItemId, ThreadId)>) {
    let (project, hive) = (l.project.clone(), l.hive.clone());
    let coord = l.w.thread_in(&project, &hive, "Coord: print wave");
    let items: Vec<(ItemId, ThreadId)> = ["Print the kit", "Fold the kit"]
        .into_iter()
        .map(|title| {
            let item = l.item(World::agent(&coord), title);
            let worker = l.worker_on(&item);
            (item, worker)
        })
        .collect();
    turn(&mut l.w, &coord);
    settle(&mut l.w, &project);
    l.w.pass(HOUR);
    turn(&mut l.w, &coord);
    assert_eq!(thread_row(&l.w, &coord).state, ThreadState::Warm, "the premise");
    l.w.pass(MINUTE);
    (coord, items)
}

/// Whether the release of an owned item was told to `coord` alone, opening
/// nothing; else a check-in opened for it.
fn routed(l: &mut Launch, coord: &ThreadId, item: &ItemId, worker: &ThreadId) -> bool {
    let before = check_ins(&l.w, &l.project).len();
    let applied = l.release(worker, item);
    let heard = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(heard.len(), 1, "{:?}", applied.events);
    let detail = &heard[0].detail;
    let opened = check_ins(&l.w, &l.project).len() - before;
    if detail["thread"] == coord.as_str() {
        assert_eq!((opened, &detail["opened"], &detail["owner"]), (0, &json!(false), &json!(true)), "{detail}");
        return true;
    }
    assert_eq!((opened, &detail["opened"]), (1, &json!(true)), "{detail}");
    assert!(!told(&l.w, coord).iter().any(|text| text.contains(item.as_str())), "never both");
    false
}

/// Two owned items let go of within a minute: both told to the coordinator,
/// in one message that says once what to do, and it is given the time to
/// place them before a check-in counts them ready.
#[test]
fn an_items_events_fold_into_the_thread_that_owns_it() {
    let mut l = Launch::new();
    let (coord, items) = owned(&mut l);
    for (item, worker) in &items {
        assert!(routed(&mut l, &coord, item, worker));
        assert_eq!(l.w.item(item).placing.as_ref(), Some(&coord));
    }
    let waiting = told(&l.w, &coord);
    assert_eq!(waiting.len(), 1, "one message, one turn: {waiting:?}");
    assert_eq!(waiting[0].matches(OWNER_REACT_LINE).count(), 1, "{}", waiting[0]);
    assert!(items.iter().all(|(item, _)| waiting[0].contains(item.as_str())), "{}", waiting[0]);
    // A slot freed beside it counts neither: they are the coordinator's.
    let before = check_ins(&l.w, &l.project).len();
    l.slot_freed();
    assert_eq!(check_ins(&l.w, &l.project).len(), before);

    // It places one in its turn and leaves the other: that is nobody's now.
    begin(&mut l.w, &coord);
    let (placed, left) = (&items[0].0, &items[1].0);
    let worker = l.w.thread_in(&l.project.clone(), &l.workhorse.clone(), "Next worker");
    l.w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: placed.clone(), thread: None, lease: HOUR }));
    end(&mut l.w, &coord, HowEnded::Completed);
    assert_eq!(l.w.item(left).placing, None);
}

/// With the owner unable to take a turn soon, or not one to be told, a
/// check-in opens for the item as before.
#[test]
fn an_owner_that_cannot_hear_leaves_the_item_to_a_check_in() {
    type Case = (&'static str, bool, fn(&mut Launch, &ThreadId));
    let cases: [Case; 6] = [
        ("warm", true, |_, _| {}),
        ("running", true, |l, coord| begin(&mut l.w, coord)),
        ("turned off", false, |l, _| {
            let project = l.project.clone();
            policy(&mut l.w, json!({ "project": project, "route_item_events_to_owner": false })).unwrap();
        }),
        ("a member's now", false, |l, coord| {
            l.w.ok(l.w.member(), command("thread.send", json!({ "thread": coord, "text": "How is it going?" })));
        }),
        ("its last turn failed", false, |l, coord| {
            begin(&mut l.w, coord);
            end(&mut l.w, coord, HowEnded::Failed);
        }),
        ("archived", false, |l, coord| {
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": coord })));
        }),
    ];
    for (case, hears, set) in cases {
        let mut l = Launch::new();
        let (coord, items) = owned(&mut l);
        set(&mut l, &coord);
        let (item, worker) = &items[0];
        assert_eq!(routed(&mut l, &coord, item, worker), hears, "{case}");
    }
}

/// An owner blocked on an ask of its own takes no turn till it is answered:
/// a check-in opens (HM-1 R4).
#[test]
fn an_owner_blocked_on_an_ask_never_stalls_its_items() {
    let mut l = Launch::new();
    let (coord, items) = owned(&mut l);
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let ask = command("ask.raise", json!({ "thread": coord, "title": "Which stock?", "blocking": true, "parts": [part], "context": "A coordinator asks so its work can go on: a test fixture." }));
    l.w.ok(World::agent(&coord), ask);
    let (item, worker) = &items[0];
    assert!(!routed(&mut l, &coord, item, worker));
}

/// A member's own discussion with Hive owns nothing by filing it: what
/// happens to work is never told there (HM-1).
#[test]
fn a_members_discussion_is_never_told_of_the_items_it_filed() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let discussion = l.w.hive(&project);
    let item = l.item(World::agent(&discussion), "Print the kit");
    let worker = l.worker_on(&item);
    turn(&mut l.w, &discussion);
    settle(&mut l.w, &project);
    l.w.pass(HOUR);
    assert!(!routed(&mut l, &discussion, &item, &worker));
}

/// A thread stays `Warm` for good after its turn: past its prompt cache's
/// lifetime a turn there would read its whole context afresh, so a check-in
/// opens. Five minutes, or the hour it or its role is set to on Claude Code.
#[test]
fn an_owner_is_told_only_while_its_prompt_cache_is_warm() {
    let hour = |l: &mut Launch, coord: &ThreadId| {
        l.w.ok(l.w.member(), command("thread.set_prompt_cache_ttl", json!({ "thread": coord, "prompt_cache_ttl": "1h" })));
    };
    type Set<'a> = &'a dyn Fn(&mut Launch, &ThreadId);
    let role_hour: Set = &|l, _| {
        let hive = l.hive.clone();
        l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "prompt_cache_ttl": "1h" })));
    };
    let cases: [(&str, Option<&str>, Set, Millis); 4] = [
        ("the default", Some("claude-code"), &|_, _| {}, 5 * MINUTE),
        ("its own hour", Some("claude-code"), &hour, HOUR),
        ("its role's hour", Some("claude-code"), role_hour, HOUR),
        ("an hour a harness ignores", Some("codex"), &hour, 5 * MINUTE),
    ];
    for (case, harness, set, lives) in cases {
        let mut l = Launch::new();
        if let Some(harness) = harness {
            l.w.harness(harness);
            let hive = l.hive.clone();
            l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "harness": harness })));
        }
        let (coord, items) = owned(&mut l);
        set(&mut l, &coord);
        let ended = thread_row(&l.w, &coord).last_turn.unwrap().at;
        l.w.now = ended + lives - 1;
        assert!(routed(&mut l, &coord, &items[0].0, &items[0].1), "{case}: the last moment it is warm");
        turn(&mut l.w, &coord);
        l.w.pass(lives);
        assert!(!routed(&mut l, &coord, &items[1].0, &items[1].1), "{case}: cold");
    }
}

/// The messages naming `item` that wait to be told, and in which thread.
fn waiting_for(w: &World, item: &ItemId) -> Vec<(ThreadId, QueuedMessage)> {
    let threads = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.state != ThreadState::Archived);
    threads.flat_map(|t| t.queued.into_iter().map(move |m| (t.id.clone(), m))).filter(|(_, m)| m.text.contains(item.as_str())).collect()
}

/// What an owner was told and never read goes on to a check-in as the owner
/// goes, once and whole: archived by itself in the very turn it was told in,
/// parked, moved away, removed, or its turn failed, what it had taken put
/// back or not.
#[test]
fn what_an_owner_never_read_is_told_on_as_it_goes() {
    type Case = (&'static str, bool, fn(&mut Launch, &ThreadId));
    let cases: [Case; 7] = [
        ("archived itself, told mid-turn", true, |l, coord| {
            l.w.ok(World::agent(coord), command("thread.archive", json!({ "thread": coord })));
        }),
        ("archived at rest", false, |l, coord| {
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": coord })));
        }),
        ("its turn failed, told mid-turn", true, |l, coord| {
            end(&mut l.w, coord, HowEnded::Failed);
        }),
        ("its turn failed, what it took put back", false, |l, coord| {
            let taken = told(&l.w, coord).join("\n");
            begin(&mut l.w, coord);
            assert!(told(&l.w, coord).is_empty(), "the premise: taken");
            l.w.hub(command("hub.steer_folded", json!({ "thread": coord, "text": taken, "by": Actor::Hub, "front": true, "failed": true }))).unwrap();
            end(&mut l.w, coord, HowEnded::Failed);
        }),
        ("parked", false, |l, _| {
            let project = l.project.clone();
            l.w.ok(l.w.member(), command("project.stop", json!({ "project": project, "reason": "For the weekend" })));
        }),
        ("moved away", false, |l, coord| {
            let other = l.w.project("Autumn launch");
            l.w.ok(l.w.member(), command("thread.move", json!({ "thread": coord, "project": other })));
        }),
        ("removed", false, |l, coord| {
            l.w.ok(l.w.member(), command("thread.remove", json!({ "thread": coord })));
        }),
    ];
    for (case, mid_turn, goes) in cases {
        let mut l = Launch::new();
        let (coord, items) = owned(&mut l);
        if mid_turn {
            begin(&mut l.w, &coord);
        }
        for (item, worker) in &items {
            assert!(routed(&mut l, &coord, item, worker), "{case}: the premise");
        }
        let before = check_ins(&l.w, &l.project).len();
        goes(&mut l, &coord);
        assert!(check_ins(&l.w, &l.project).len() > before, "{case}: a check-in opened");
        for (item, _) in &items {
            let waiting = waiting_for(&l.w, item);
            assert_eq!(waiting.len(), 1, "{case}: told on, once: {waiting:?}");
            let (thread, message) = &waiting[0];
            assert_ne!(thread, &coord, "{case}");
            let to = thread_row(&l.w, thread);
            assert!(to.origin.is_hidden_hub() && to.project.as_ref() == Some(&l.project), "{case}: {to:?}");
            assert!(message.text.contains("Let go of, and nobody has it: ") && message.from_routine.is_none(), "{case}: {message:?}");
        }
    }
}

/// That an item closed, or was skipped with nothing left owed, is news
/// though it is over: told on whole as its owner goes. What asked to place
/// it is not.
#[test]
fn a_close_an_owner_never_read_is_told_on() {
    for failed in [false, true] {
        for skipped in [false, true] {
            let case = format!("its turn failed: {failed}, skipped: {skipped}");
            let mut l = Launch::new();
            let (coord, items) = owned(&mut l);
            let ((first, worker), (second, _)) = (&items[0], &items[1]);
            if failed {
                begin(&mut l.w, &coord);
            }
            let (over, news) = if skipped {
                // The second goes on only with a word the first closes without.
                let wait = json!({ "on": { "kind": "item", "item": first }, "when": { "result_in": ["approve"] } });
                l.w.ok(l.w.member(), command("item.wait", json!({ "item": second, "on": [wait] })));
                (second, "Skipped, and nothing is left owed under its outcome: Fold the kit")
            } else {
                assert!(routed(&mut l, &coord, first, worker), "{case}: the premise");
                (first, "Closed: Print the kit")
            };
            l.w.close(first, "done");
            assert!(told(&l.w, &coord).join("\n").contains(news), "{case}: the premise: {:?}", told(&l.w, &coord));
            if failed {
                end(&mut l.w, &coord, HowEnded::Failed);
            } else {
                l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": coord })));
            }
            let waiting = waiting_for(&l.w, over);
            assert_eq!(waiting.len(), 1, "{case}: told on, once: {waiting:?}");
            assert_ne!(waiting[0].0, coord, "{case}");
            assert!(waiting[0].1.text.contains(news), "{case}: {waiting:?}");
            assert!(!waiting[0].1.text.contains("Let go of, and nobody has it: "), "{case}: moot: {waiting:?}");
        }
    }
}

/// Its turn over with an ask of its own that blocks it, an owner takes no
/// other till a person answers: what it was told meanwhile is told on.
#[test]
fn an_owner_that_blocks_on_an_ask_hands_on_what_it_never_read() {
    let mut l = Launch::new();
    let (coord, items) = owned(&mut l);
    begin(&mut l.w, &coord);
    assert!(routed(&mut l, &coord, &items[0].0, &items[0].1));
    l.w.close(&items[1].0, "done");
    let news = ["Let go of, and nobody has it: ", "Closed: Fold the kit"];
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let ask = command("ask.raise", json!({ "thread": coord, "title": "Which stock?", "blocking": true, "parts": [part], "context": "A coordinator asks so its work can go on: a test fixture." }));
    l.w.ok(World::agent(&coord), ask);
    let said = told(&l.w, &coord).join("\n");
    assert!(news.iter().all(|line| said.contains(line)), "the premise: its turn runs on, told: {said}");
    end(&mut l.w, &coord, HowEnded::Completed);
    assert!(told(&l.w, &coord).is_empty(), "{:?}", told(&l.w, &coord));
    for ((item, _), line) in items.iter().zip(news) {
        let heard: Vec<ThreadId> = waiting_for(&l.w, item).into_iter().filter(|(_, m)| m.text.contains(line)).map(|(thread, _)| thread).collect();
        assert!(heard.len() == 1 && heard[0] != coord, "{line}: told on, once: {heard:?}");
        assert!(thread_row(&l.w, &heard[0]).origin.is_hidden_hub(), "{line}");
    }
    assert_ne!(l.w.item(&items[0].0).placing.as_ref(), Some(&coord), "nor kept for it");
}

/// A turn of `thread` on a message sent with the hub's local key alone,
/// while a device is paired.
fn on_the_local_keys_word(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), command("device.pair", json!({ "name": "A phone", "public_key": format!("sha256:{}", "5d".repeat(32)) })));
    let mut sent = w.envelope(w.member(), command("thread.send", json!({ "thread": thread, "text": "Let go of it" })));
    sent.shown = Shown::LocalKey;
    w.store.apply(&sent, w.now).unwrap();
    begin(w, thread);
    assert!(thread_row(w, thread).local_key, "the premise");
}

/// What an owner is told on the doing of a thread the local key's word set
/// off goes back to that key ([`QueuedMessage::local_key`]): told first, or
/// joined to what waits already; and it does wherever it is told on, never
/// read, as the owner goes.
#[test]
fn what_an_owner_hears_of_the_local_keys_doing_keeps_its_mark() {
    for keys in [Some(0), Some(1), None] {
        let mut l = Launch::new();
        let (coord, items) = owned(&mut l);
        if let Some(keys) = keys {
            on_the_local_keys_word(&mut l.w, &items[keys].1);
        }
        let mut marked = false;
        for (n, (item, worker)) in items.iter().enumerate() {
            assert!(routed(&mut l, &coord, item, worker), "{keys:?}: the premise");
            marked |= keys == Some(n);
            let marks: Vec<bool> = thread_row(&l.w, &coord).queued.iter().map(|m| m.local_key).collect();
            assert_eq!(marks, [marked], "{keys:?}, after {n}: one message");
        }
        l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": coord })));
        for (item, _) in &items {
            let waiting = waiting_for(&l.w, item);
            assert_eq!(waiting.len(), 1, "{keys:?}: told on, once: {waiting:?}");
            assert_eq!(waiting[0].1.local_key, marked, "{keys:?}: told on: {waiting:?}");
        }
    }
}

/// Interrupted, its turn goes on: it is still told what it was told.
#[test]
fn an_owner_cut_short_keeps_what_it_was_told() {
    let mut l = Launch::new();
    let (coord, items) = owned(&mut l);
    begin(&mut l.w, &coord);
    assert!(routed(&mut l, &coord, &items[0].0, &items[0].1));
    let turn = thread_row(&l.w, &coord).turn;
    l.w.hub(Command::HubTurnEnd(TurnEnd { thread: coord.clone(), turn, how: HowEnded::Interrupted, reason: Some("steered".into()) })).unwrap();
    // A check-in may look at what the turn left unplaced; the line itself
    // waits with its owner alone.
    let line = "Let go of, and nobody has it: ";
    let heard: Vec<ThreadId> = waiting_for(&l.w, &items[0].0).into_iter().filter(|(_, m)| m.text.contains(line)).map(|(thread, _)| thread).collect();
    assert_eq!(heard, [coord]);
}

/// Told on, a line is still nobody's run's though a routine's run archived
/// its owner (invariant 9).
#[test]
fn a_routine_archiving_an_owner_never_makes_its_lines_its_own() {
    let mut l = Launch::new();
    let (_, run) = routine_thread(&mut l);
    let (coord, items) = owned(&mut l);
    assert!(routed(&mut l, &coord, &items[0].0, &items[0].1));
    l.w.ok(World::agent(&run), command("thread.archive", json!({ "thread": coord })));
    let waiting = waiting_for(&l.w, &items[0].0);
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].1.from_routine, None, "{waiting:?}");
}

/// A routine of the project, and the thread its run opened with Hive.
fn routine_thread(l: &mut Launch) -> (RoutineId, ThreadId) {
    let create = json!({
        "scope": { "kind": "project", "project": l.project }, "name": "Morning sweep", "when": { "kind": "manual" },
        "does": { "kind": "turn", "text": "Hand the work on.", "to": { "kind": "same_thread" } }
    });
    let routine: RoutineId = made(&l.w.ok(l.w.member(), command("routine.create", create)));
    l.w.ok(l.w.member(), command("routine.run_now", json!({ "routine": routine })));
    let of = |t: &Thread| matches!(&t.origin, ThreadOrigin::Routine { routine: by, .. } if *by == routine);
    let thread = l.w.store.all::<Thread>().unwrap().into_iter().find(of).expect("its thread").id;
    (routine, thread)
}

/// A coordinator a routine's run opened does that run's work for good:
/// a person's or an agent's item it filed never goes there (invariant 9).
#[test]
fn an_owner_a_routine_opened_is_never_told() {
    let mut l = Launch::new();
    let (project, hive) = (l.project.clone(), l.hive.clone());
    let (_, run) = routine_thread(&mut l);
    let mut create = new_thread(Some(&project), "Coord: from the sweep");
    create.role = Some(hive);
    let coord: ThreadId = made(&l.w.ok(World::agent(&run), Command::ThreadCreate(create)));
    let item = l.item(World::agent(&coord), "Print the kit");
    let worker = l.worker_on(&item);
    turn(&mut l.w, &coord);
    settle(&mut l.w, &project);
    let row = thread_row(&l.w, &coord);
    assert!(row.state == ThreadState::Warm && !row.members_discussion(), "the premise: else an owner: {row:?}");
    assert!(!routed(&mut l, &coord, &item, &worker));
}

/// An owner at work may be long at something else: an item it is told of
/// meanwhile stays anyone's to place, till its own turn on it is next.
#[test]
fn a_busy_owner_never_locks_an_item_it_has_not_read_of() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let (coord, items) = owned(&mut l);
    begin(&mut l.w, &coord);
    for (item, worker) in &items {
        assert!(routed(&mut l, &coord, item, worker));
        assert_eq!(l.w.item(item).placing, None, "told, not reserved");
    }
    // Another Hive thread places one meanwhile.
    let (placed, left) = (&items[0].0, &items[1].0);
    let (discussion, workhorse) = (l.w.hive(&project), l.workhorse.clone());
    l.w.ok(World::agent(&discussion), command("item.batch", json!({ "action": "dispatch", "items": [placed], "role": workhorse })));
    assert!(l.w.item(placed).claim.is_some(), "placed: {:?}", l.w.item(placed));

    // Its turn over, its next is on what is left: no check-in beside it.
    let before = check_ins(&l.w, &project).len();
    end(&mut l.w, &coord, HowEnded::Completed);
    assert_eq!(l.w.item(left).placing.as_ref(), Some(&coord));
    assert_eq!(check_ins(&l.w, &project).len(), before);
}

/// So too when another Hive thread's close, mid-turn, readied the item: it is
/// the owner's to place at once only when the owner is at rest.
#[test]
fn an_item_a_hive_threads_close_readied_is_never_locked_to_a_busy_owner() {
    for busy in [false, true] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let (coord, _) = owned(&mut l);
        let member = l.w.member();
        let step = l.item(member.clone(), "Proof the kit");
        let next = l.item(World::agent(&coord), "Post the kit");
        l.w.ok(member, Command::ItemWait(ItemWait { item: next.clone(), on: vec![waits_on_item(&step)], replace: false }));
        settle(&mut l.w, &project);
        assert!(told(&l.w, &coord).is_empty(), "the premise: nothing waits for it yet");
        turn(&mut l.w, &coord);
        // A merge train, say, closes the step in its own turn.
        let train = l.w.thread_in(&project, &l.hive.clone(), "Merge train");
        begin(&mut l.w, &train);
        if busy {
            begin(&mut l.w, &coord);
        }
        let marked = project_row(&l.w, &project).dispatch_pending;
        let close = ItemClose { retention_sources: Default::default(), item: step, proof: ProofOf::Manual { note: "merged".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
        l.w.ok(World::agent(&train), Command::ItemClose(close));
        let said = told(&l.w, &coord).join("\n");
        assert!(said.contains("Ready, and nobody has it: Post the kit"), "busy {busy}: the premise: {said}");
        assert_eq!(l.w.item(&next).placing.as_ref(), (!busy).then_some(&coord), "busy {busy}");
        assert_eq!(project_row(&l.w, &project).dispatch_pending, marked, "busy {busy}: told, so no check-in is marked for it");
        if busy {
            end(&mut l.w, &coord, HowEnded::Completed);
            assert_eq!(l.w.item(&next).placing.as_ref(), Some(&coord), "its next turn is on it");
        }
    }
}

/// An owner told of a lapse hears no more of it once the item is claimed
/// again; what else it was told stays.
#[test]
fn a_lapse_settled_since_is_taken_back_from_the_owner() {
    let mut l = Launch::new();
    let (coord, items) = owned(&mut l);
    let (lapsing, other) = (&items[0], &items[1]);
    let next = l.w.thread_in(&l.project.clone(), &l.workhorse.clone(), "Next worker");
    let claim = |l: &mut Launch, by: &ThreadId, lease: Millis| {
        l.w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: lapsing.0.clone(), thread: None, lease }));
    };
    for beside in [false, true] {
        l.release_quietly(&lapsing.1, &lapsing.0);
        claim(&mut l, &lapsing.1, MINUTE);
        turn(&mut l.w, &coord);
        l.w.pass(2 * MINUTE);
        l.w.tick();
        let said = told(&l.w, &coord);
        assert!(said.len() == 1 && said[0].contains("A lease lapsed: "), "the premise: {said:?}");
        if beside {
            assert!(routed(&mut l, &coord, &other.0, &other.1));
        }
        claim(&mut l, &next, HOUR);
        let said = told(&l.w, &coord);
        assert!(said.iter().all(|text| !text.contains("A lease lapsed: ") && !text.contains(lapsing.0.as_str())), "{said:?}");
        assert_eq!(said.len(), usize::from(beside), "{said:?}");
        assert!(said.iter().all(|text| text.contains(other.0.as_str()) && text.contains(OWNER_REACT_LINE)), "{said:?}");
        l.release_quietly(&next, &lapsing.0);
        claim(&mut l, &lapsing.1, HOUR);
    }
}

// ------------------------------------------------------------ held on purpose

/// A freed slot wakes nobody while all that is ready is held in the ledger,
/// however often it frees and whatever the last check-in was shown; one more
/// ready item not held does, and the digest names that one alone.
#[test]
fn a_freed_slot_wakes_nobody_for_work_held_in_the_ledger() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let held = l.waiting(&["Held back"]).remove(0);
    l.w.pass(HOUR);
    l.hold(&held, None);
    let before = check_ins(&l.w, &project).len();
    for _ in 0..3 {
        assert!(micro(&l.slot_freed()).is_empty());
        l.w.pass(EVENT_COALESCE_MS);
        l.w.tick();
    }
    assert_eq!(check_ins(&l.w, &project).len(), before, "no check-in at all, micro or not");
    assert!(!project_row(&l.w, &project).dispatch_pending, "nor one left to follow");

    let free = l.waiting(&["Ready to print"]).remove(0);
    l.w.pass(EVENT_COALESCE_MS);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"]);
    let check_in = project_row(&l.w, &project).check_in.unwrap();
    let text = told(&l.w, &check_in).join("\n");
    let digest = &text[text.find("Ready for Hive to place").expect("its line")..];
    let digest = &digest[..digest.find("\n- ").unwrap_or(digest.len())];
    assert!(digest.contains(free.as_str()) && !digest.contains(held.as_str()), "{digest}");
}

/// The hold gone, by hand or as the item it waited for closed, the work is
/// ready as any.
#[test]
fn a_hold_that_ended_holds_nothing_back() {
    for by_close in [false, true] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let mut items = l.waiting(&["Held back", "The printer"]);
        let (printer, held) = (items.pop().unwrap(), items.pop().unwrap());
        // The other is at work, so only the held one is ready.
        let worker = l.worker_on(&printer);
        l.w.pass(HOUR);
        l.hold(&held, Some(&printer));
        assert!(micro(&l.slot_freed()).is_empty(), "held");
        if by_close {
            let close = ItemClose { retention_sources: Default::default(), item: printer.clone(), proof: ProofOf::Manual { note: "free".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
            l.w.ok(World::agent(&worker), Command::ItemClose(close));
            settle(&mut l.w, &project);
        } else {
            l.w.ok(l.w.member(), command("project.set_check_in_ledger", json!({ "project": project, "remove_holds": [held] })));
        }
        l.w.pass(HOUR);
        assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "by its close: {by_close}");
    }
}

/// A burst of closes opens none while everything ready for Hive is held in
/// the ledger; it does with nothing ready at all, and with work not held.
#[test]
fn a_burst_of_closes_opens_none_while_all_that_is_ready_is_held() {
    let mut l = Launch::new();
    assert_eq!(l.burst(), ["close_burst"], "nothing ready: as before");
    let project = l.project.clone();
    settle(&mut l.w, &project);
    let held = l.waiting(&["Held back"]).remove(0);
    l.w.pass(HOUR);
    l.hold(&held, None);
    // The three closing are ready themselves until each closes.
    let burst = l.burst();
    assert!(burst.is_empty(), "all held: {burst:?}");
    l.waiting(&["Ready to print"]);
    l.w.pass(EVENT_COALESCE_MS);
    assert_eq!(l.burst(), ["close_burst"], "one not held");
}

/// Three items a worker closes itself, with nothing for Hive to do after:
/// none unblocked, none ready, and no outcome ready to close (none at all,
/// or one with work still under way). No micro check-in, and the closes are
/// done with: they count towards no later burst. Work ready for Hive, or
/// the outcome's last items closing, opens one as before.
#[test]
fn a_burst_of_closes_with_nothing_to_do_after_opens_none() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let member = l.w.member();
    // Its outcome stays owed: another worker is on this one.
    let under_way = l.item(member.clone(), "Under way");
    let other = l.worker_on(&under_way);
    let closing = |l: &mut Launch, under: bool, named: &str| -> Vec<Applied> {
        let member = l.w.member();
        let items: Vec<ItemId> = (0..3)
            .map(|n| {
                let mut file = item_under(&l.outcome, &format!("{named} {n}"));
                if !under {
                    (file.outcome, file.project) = (None, Some(l.project.clone()));
                }
                file.auto_dispatch = Some(false);
                l.w.file(member.clone(), file).0
            })
            .collect();
        let worker = l.worker_on(&items[0]);
        for item in &items[1..] {
            l.w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
        }
        settle(&mut l.w, &l.project);
        l.w.pass(EVENT_COALESCE_MS);
        let close = |item: &ItemId| Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "done".into() }, version: None, epoch: None, result: None, tags: Vec::new() });
        items.iter().map(|item| l.w.ok(World::agent(&worker), close(item))).collect()
    };
    for (under, named) in [(false, "Loose"), (true, "Under it")] {
        let closed = closing(&mut l, under, named);
        assert!(closed.iter().all(|applied| micro(applied).is_empty()), "{named}: nothing to do after them");
        assert!(project_row(&l.w, &project).micro_check_in_marks.recent_closes.is_empty(), "{named}: done with");
        if !under {
            let woken = |applied: &Applied| events_of(&applied.events, EventKind::ThreadCreated).len() + events_of(&applied.events, EventKind::HiveTold).len();
            assert_eq!(closed.iter().map(woken).sum::<usize>(), 0, "{named}: no Hive thread of any kind opened or told");
        }
    }
    // Work ready for Hive to place: one opens.
    l.waiting(&["Ready to print"]);
    let closed = closing(&mut l, false, "Beside it");
    assert_eq!(closed.iter().flat_map(micro).collect::<Vec<_>>(), ["close_burst"]);
    let said: Vec<String> = check_ins(&l.w, &l.project).iter().flat_map(|thread| told(&l.w, &thread.id)).collect();
    assert!(!said.is_empty() && said.iter().all(|text| !text.contains("Ready to close")), "said only where it is why one opened: {said:?}");

    // The outcome's last items: ready to close, so one opens.
    let mut l = Launch::new();
    let closed = closing(&mut l, true, "The last");
    assert_eq!(closed.iter().flat_map(micro).collect::<Vec<_>>(), ["close_burst"], "its outcome is ready to close");
    // Named, as nothing else in the digest says what there is to do.
    let digest = |l: &Launch| check_ins(&l.w, &l.project).iter().flat_map(|thread| told(&l.w, &thread.id)).collect::<Vec<_>>().join("\n");
    let said = digest(&l);
    assert!(said.lines().any(|line| line == format!("  Ready to close: The press kit `{}`", l.outcome)), "{said}");
    let _ = other;
}

/// With the periodic check-in off nothing counts a hold's check-ins down:
/// each lasts the default interval instead, so it never hides work for good.
#[test]
fn a_hold_runs_out_by_time_with_the_periodic_check_in_off() {
    let mut l = Launch::new();
    let held = l.waiting(&["Held back"]).remove(0);
    l.w.pass(HOUR);
    l.hold(&held, None);
    let lasts = 2 * Millis::from(DEFAULT_HIVE_HEARTBEAT_MINS) * MINUTE;
    l.w.pass(lasts - 1);
    assert!(micro(&l.slot_freed()).is_empty(), "held to the last");
    l.w.pass(1);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "run out");
}

/// What a held item waited for comes on a routine's run's doing: the next
/// check-in opens for it all the same, once, its hold standing for Hive to
/// judge.
#[test]
fn a_held_item_whose_wait_came_wakes_hive_once() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let held = l.waiting(&["Held back"]).remove(0);
    let member = l.w.member();
    // Any agent's to take, the run's too.
    let mut file = item_under(&l.outcome, "The printer");
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    let printer = l.w.file(member.clone(), file).0;
    l.w.ok(member, Command::ItemWait(ItemWait { item: held.clone(), on: vec![waits_on_item(&printer)], replace: false }));
    let (_, run) = routine_thread(&mut l);
    l.w.ok(World::agent(&run), Command::ItemClaim(ItemClaim { item: printer.clone(), thread: None, lease: 50 * HOUR }));
    settle(&mut l.w, &project);
    l.w.pass(HOUR);
    l.hold(&held, None);
    let before = check_ins(&l.w, &project).len();
    let close = ItemClose { retention_sources: Default::default(), item: printer, proof: ProofOf::Manual { note: "free".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
    l.w.ok(World::agent(&run), Command::ItemClose(close));
    let row = project_row(&l.w, &project);
    assert!(row.dispatch_pending && row.check_in_ledger.holds.iter().any(|h| h.item == held), "the premise: marked, its hold standing");
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + 1, "opened for it");
    let row = project_row(&l.w, &project);
    let text = told(&l.w, row.check_in.as_ref().unwrap()).join("\n");
    assert!(text.contains(held.as_str()), "{text}");
    assert!(row.check_in_ledger.holds.iter().any(|h| h.item == held), "Hive's to judge");
    settle(&mut l.w, &project);
    l.w.pass(EVENT_COALESCE_MS);
    assert!(micro(&l.slot_freed()).is_empty(), "once: held again");
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + 1);
}

// ------------------------------------------------------------- nothing placed

/// A slot freed while events are held back marks the project: the check-in
/// it waits for opens by itself once that is over, never before, even with
/// the periodic check-in off.
#[test]
fn work_held_back_gets_its_check_in_once_the_backoff_is_over() {
    let mut l = Launch::new();
    let project = l.project.clone();
    l.waiting(&["Not yet"]);
    l.two_empty();
    let before = check_ins(&l.w, &project).len();
    let empty_at = project_row(&l.w, &project).micro_check_in_marks.empty_at.unwrap();
    l.w.pass(EVENT_COALESCE_MS);
    assert!(micro(&l.slot_freed()).is_empty());
    assert!(project_row(&l.w, &project).dispatch_pending, "it waits");
    while l.w.now < empty_at + 15 * MINUTE - 30 * SECOND {
        l.w.tick();
        assert_eq!(check_ins(&l.w, &project).len(), before, "never through the backoff");
        assert!(project_row(&l.w, &project).dispatch_pending, "nor forgotten");
        l.w.pass(20 * SECOND);
    }
    l.w.now = empty_at + 15 * MINUTE + 10 * SECOND;
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + 1, "once it is over");
    assert!(!project_row(&l.w, &project).dispatch_pending);
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + 1, "once");
}

/// A burst's check-in is told to act on its digest alone: the mark work was
/// waiting on outlives it, and that work gets a check-in of its own after.
#[test]
fn a_bursts_check_in_leaves_a_waiting_mark_as_it_is() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let item = l.waiting(&["Not yet"]).remove(0);
    let member = l.w.member();
    let closing: Vec<ItemId> = (0..3).map(|n| l.item(member.clone(), &format!("Step {n}"))).collect();
    settle(&mut l.w, &project);
    l.two_empty();
    l.w.pass(EVENT_COALESCE_MS);
    l.slot_freed();
    assert!(project_row(&l.w, &project).dispatch_pending, "the premise: it waits");
    l.w.pass(15 * MINUTE);
    let fired: Vec<String> = closing.iter().flat_map(|item| micro(&l.w.close(item, "done"))).collect();
    assert_eq!(fired, ["close_burst"]);
    assert!(project_row(&l.w, &project).dispatch_pending, "it waits still");
    settle(&mut l.w, &project);
    let before = check_ins(&l.w, &project).len();
    l.w.pass(EVENT_COALESCE_MS);
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + 1);
    let check_in = project_row(&l.w, &project).check_in.unwrap();
    assert!(told(&l.w, &check_in).join("\n").contains(item.as_str()));
}

/// New ready work gets its check-in at once, a mark waiting for the backoff
/// or not.
#[test]
fn new_work_never_waits_behind_a_mark_held_back() {
    let mut l = Launch::new();
    let project = l.project.clone();
    l.waiting(&["Not yet"]);
    l.two_empty();
    l.w.pass(EVENT_COALESCE_MS);
    l.slot_freed();
    l.w.tick();
    assert!(project_row(&l.w, &project).dispatch_pending, "the premise: it waits");
    let before = check_ins(&l.w, &project).len();
    l.waiting(&["Ready to print"]);
    let own = check_ins(&l.w, &project).len() - before;
    l.w.pass(SECOND);
    l.w.tick();
    assert_eq!(check_ins(&l.w, &project).len(), before + own + 1);
}

/// Work the empty check-ins left, then held, is news once its hold ends:
/// it ends the backoff.
#[test]
fn work_released_from_its_hold_ends_the_backoff() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let item = l.waiting(&["Not yet"]).remove(0);
    l.two_empty();
    assert_eq!(project_row(&l.w, &project).micro_check_in_marks.left, std::slice::from_ref(&item), "the premise: left");
    l.hold(&item, None);
    l.w.pass(EVENT_COALESCE_MS);
    assert!(micro(&l.slot_freed()).is_empty(), "held");
    l.w.ok(l.w.member(), command("project.set_check_in_ledger", json!({ "project": project, "remove_holds": [item] })));
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "released");
    assert_eq!(l.empty_in_a_row(), 0, "counted afresh");
}

/// Work held as an empty check-in ends is never counted among what it left.
#[test]
fn work_held_as_a_check_in_ends_is_not_left() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let items = l.waiting(&["Not yet", "Held back"]);
    assert_eq!(l.next_slot(), ["capacity_freed"]);
    l.hold(&items[1], None);
    l.check_in_turn(HowEnded::Completed, |_, _| {});
    assert_eq!(project_row(&l.w, &project).micro_check_in_marks.left, std::slice::from_ref(&items[0]));
}

/// Two bursts of closes told of nothing but their digest: ready work those
/// never named holds nothing back.
#[test]
fn work_a_micro_digest_never_named_is_not_left() {
    let mut l = Launch::new();
    let project = l.project.clone();
    l.waiting(&["Never shown"]);
    l.w.pass(HOUR);
    for n in 1..=2 {
        assert_eq!(l.burst(), ["close_burst"], "burst {n}");
        l.check_in_turn(HowEnded::Completed, |_, _| {});
        assert_eq!(l.empty_in_a_row(), n);
    }
    assert!(project_row(&l.w, &project).micro_check_in_marks.left.is_empty());
    l.w.pass(EVENT_COALESCE_MS);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "it was never shown");
}

/// A question to answer in it, however the two came: placing nothing in that
/// turn says nothing of the events.
#[test]
fn a_check_in_with_a_question_to_answer_never_counts_as_empty() {
    for question_first in [false, true] {
        let mut l = Launch::new();
        let project = l.project.clone();
        // No micro digest: the question alone says it.
        policy(&mut l.w, json!({ "project": project, "micro_check_ins": false })).unwrap();
        l.waiting(&["Not yet"]);
        l.w.pass(HOUR);
        let worker = l.w.thread_in(&project, &l.workhorse.clone(), "Asking worker");
        let mut part = PartKind::Text.example();
        part["id"] = "p1".into();
        let ask = command("ask.raise", json!({ "thread": worker, "title": "Which stock?", "blocking": true, "parts": [part], "context": "A worker asks its project's Hive so its work can go on: a test fixture." }));
        if question_first {
            l.w.ok(World::agent(&worker), ask);
            l.slot_freed();
        } else {
            l.slot_freed();
            let opened = project_row(&l.w, &project).micro_check_in_marks.opened;
            assert!(opened.is_some(), "the premise: an event opened it");
            l.w.ok(World::agent(&worker), ask);
        }
        let check_in = project_row(&l.w, &project).check_in.unwrap();
        assert!(told(&l.w, &check_in).join("\n").contains("A question from "), "the premise: asked there");
        assert_eq!(project_row(&l.w, &project).micro_check_in_marks.opened, None, "question first: {question_first}");
        l.check_in_turn(HowEnded::Completed, |_, _| {});
        assert_eq!(l.empty_in_a_row(), 0, "question first: {question_first}");
    }
}

/// Two event check-ins in a row that placed nothing: slots freed and bursts
/// of closes open none for fifteen minutes, then one does again, and one
/// more empty holds them back again at once.
#[test]
fn two_empty_check_ins_hold_events_back_for_a_while() {
    let mut l = Launch::new();
    l.waiting(&["Not yet"]);
    l.two_empty();
    let project = l.project.clone();
    let before = check_ins(&l.w, &project).len();
    l.w.pass(14 * MINUTE);
    assert!(micro(&l.slot_freed()).is_empty());
    assert_eq!(check_ins(&l.w, &project).len(), before, "held back");
    for n in 0..3 {
        let failed = l.w.hub(command("hub.sandbox_job_failed", json!({ "project": project, "job": format!("job_01JD000000000000000000000{n}") }))).unwrap();
        assert!(micro(&failed).is_empty(), "nor for failing sandbox jobs");
    }
    l.w.pass(MINUTE);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"], "fifteen minutes on");
    l.check_in_turn(HowEnded::Completed, |_, _| {});
    assert_eq!(l.empty_in_a_row(), 3);
    assert!(l.next_slot().is_empty(), "held back again");
}

/// With `empty_micro_backoff_mins: 0` none is ever held back.
#[test]
fn a_backoff_turned_off_holds_nothing_back() {
    let mut l = Launch::new();
    let project = l.project.clone();
    policy(&mut l.w, json!({ "project": project, "empty_micro_backoff_mins": 0 })).unwrap();
    l.waiting(&["Not yet"]);
    l.two_empty();
    l.w.pass(EVENT_COALESCE_MS);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"]);
}

/// New ready work ends it at once; work held in the ledger is not new.
#[test]
fn new_ready_work_ends_the_backoff() {
    let mut l = Launch::new();
    l.waiting(&["Not yet"]);
    l.two_empty();
    let held = l.waiting(&["Held back"]).remove(0);
    l.hold(&held, None);
    l.w.pass(EVENT_COALESCE_MS);
    assert!(micro(&l.slot_freed()).is_empty(), "held: not new work to place");
    l.waiting(&["Ready to print"]);
    l.w.pass(EVENT_COALESCE_MS);
    assert_eq!(micro(&l.slot_freed()), ["capacity_freed"]);
    assert_eq!(l.empty_in_a_row(), 0, "counted afresh");
}

/// Hive placing work forgets what was counted: in the check-in's own turn,
/// or from any other Hive thread as it claims for a worker. A turn that
/// failed counts neither way.
#[test]
fn placing_work_forgets_the_empty_check_ins() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let items = l.waiting(&["One", "Two", "Three"]);
    let place = |l: &mut Launch, by: &ThreadId, item: &ItemId| {
        let workhorse = l.workhorse.clone();
        l.w.ok(World::agent(by), command("item.batch", json!({ "action": "dispatch", "items": [item], "role": workhorse })));
    };
    assert_eq!(l.next_slot(), ["capacity_freed"]);
    l.check_in_turn(HowEnded::Completed, |_, _| {});
    assert_eq!(l.empty_in_a_row(), 1);
    // Another Hive thread places one.
    let discussion = l.w.hive(&project);
    place(&mut l, &discussion, &items[0]);
    assert_eq!(l.empty_in_a_row(), 0);

    for (how, placing, counted) in [(HowEnded::Completed, false, 1), (HowEnded::Failed, false, 1), (HowEnded::Completed, true, 0)] {
        assert_eq!(l.next_slot(), ["capacity_freed"], "{how:?}");
        let item = items[1].clone();
        l.check_in_turn(how, |l, thread| {
            if placing {
                place(l, thread, &item);
            }
        });
        assert_eq!(l.empty_in_a_row(), counted, "{how:?}, placing: {placing}");
    }
}
