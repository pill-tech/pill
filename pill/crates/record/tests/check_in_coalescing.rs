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
    let reason = match how {
        HowEnded::Failed => Some("its provider is down".to_owned()),
        HowEnded::Interrupted => Some("stopped".to_owned()),
        _ => None,
    };
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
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
    routine_thread_named(l, "Morning sweep")
}

fn routine_thread_named(l: &mut Launch, name: &str) -> (RoutineId, ThreadId) {
    let create = json!({
        "scope": { "kind": "project", "project": l.project }, "name": name, "when": { "kind": "manual" },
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

// ------------------------------------------------- an answer its asker hears

/// How an item comes to wait for an ask's answer: its wait and the wake the
/// hub sets for it (which fires first), the wait alone, or parked on it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waits {
    Waked,
    Alone,
    Parked,
}

const WAITS: [Waits; 3] = [Waits::Waked, Waits::Alone, Waits::Parked];

/// `by` asks the member himself.
fn asks(w: &mut World, by: &ThreadId, more: serde_json::Value) -> AskId {
    let Actor::Member { member } = w.member() else { panic!("the member") };
    let mut args = json!({ "title": "Which stock?", "to": member, "context": "The kit goes to print on one of two stocks, and the printer needs to know which.", "parts": [{
        "id": "p1", "kind": "choice", "question": "Which stock?", "options": [
            { "id": "matte", "label": "Matte", "consequence": "It prints on matte." },
            { "id": "gloss", "label": "Gloss", "consequence": "It prints on gloss." },
        ]
    }] });
    args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    match w.ok(World::agent(by), command("ask.raise", args)).output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("nothing asked: {other:?}"),
    }
}

fn answers(w: &mut World, ask: &AskId) -> Applied {
    let applied = w.ok(w.member(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["matte"] } })));
    assert_eq!(w.ask(ask).state, AskState::Answered, "the premise");
    applied
}

impl Launch {
    fn waits_on(&mut self, item: &ItemId, ask: &AskId, waits: Waits) {
        let member = self.w.member();
        self.waits_on_by(member, item, ask, waits);
    }

    fn waits_on_by(&mut self, by: Actor, item: &ItemId, ask: &AskId, waits: Waits) {
        let event = format!("ask.answered:{ask}");
        if waits == Waits::Parked {
            self.w.ok(by, Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some(event), epoch: None }));
            assert_eq!(self.w.item(item).state, ItemState::Later, "the premise");
            return;
        }
        let on = vec![NewWait { on: WaitOn::Event { pattern: event }, stuck_after: None, when: None, on_skip: Default::default() }];
        self.w.ok(by, Command::ItemWait(ItemWait { item: item.clone(), on, replace: false }));
        if waits == Waits::Alone {
            self.wait_alone(item);
        }
    }

    /// The wake set for the item's wait is gone: the answer itself resolves it.
    fn wait_alone(&mut self, item: &ItemId) {
        let of = WakeTarget::Item { item: item.clone() };
        let wakes: Vec<Wake> = self.w.store.all::<Wake>().unwrap().into_iter().filter(|wake| wake.state == WakeState::Pending && wake.target == of).collect();
        assert_eq!(wakes.len(), 1, "the premise");
        self.w.ok(self.w.member(), Command::WakeCancel(OnWake { wake: wakes[0].id.clone() }));
    }

    /// A Hive thread that asked, its turn long over, and the item another
    /// Hive thread, archived since, left waiting for the answer: nothing
    /// but the ask ties the two.
    fn asked(&mut self, asker: &ThreadId, waits: Waits) -> (ItemId, AskId) {
        let (project, hive) = (self.project.clone(), self.hive.clone());
        let filer = self.w.thread_in(&project, &hive, "Earlier worker");
        let item = self.item(World::agent(&filer), "Post the kit");
        let ask = asks(&mut self.w, asker, json!({}));
        self.waits_on(&item, &ask, waits);
        turn(&mut self.w, &filer);
        self.w.ok(self.w.member(), command("thread.archive", json!({ "thread": filer })));
        self.rest(asker);
        (item, ask)
    }

    /// `thread`'s turn over, every check-in run, and an hour gone.
    fn rest(&mut self, thread: &ThreadId) {
        begin(&mut self.w, thread);
        self.rest_after(thread);
    }

    /// The same of the turn `thread` runs already.
    fn rest_after(&mut self, thread: &ThreadId) {
        end(&mut self.w, thread, HowEnded::Completed);
        let project = self.project.clone();
        settle(&mut self.w, &project);
        self.w.pass(HOUR);
    }

    fn coordinator(&mut self) -> ThreadId {
        let (project, hive) = (self.project.clone(), self.hive.clone());
        self.w.thread_in(&project, &hive, "Coord: print wave")
    }

    /// The answer went to `asker` alone, in one message that says nothing of
    /// the item, which is its to place.
    fn left_to(&self, answered: &Applied, asker: &ThreadId, item: &ItemId, before: usize, case: &str) {
        assert!(events_of(&answered.events, EventKind::HiveTold).is_empty(), "{case}: {:?}", answered.events);
        assert_eq!(check_ins(&self.w, &self.project).len(), before, "{case}: no check-in beside it");
        let waiting = thread_row(&self.w, asker).queued;
        assert_eq!(waiting.len(), 1, "{case}: the answer alone: {waiting:?}");
        assert!(waiting[0].text.contains("Which stock?") && !waiting[0].text.contains(OWNER_REACT_LINE) && !waiting[0].text.contains("Post the kit"), "{case}: {}", waiting[0].text);
        assert_eq!(self.w.item(item).placing.as_ref(), Some(asker), "{case}");
        assert!(!project_row(&self.w, &self.project).dispatch_pending, "{case}");
    }
}

/// A coordinator that asked and filed what waits for the answer hears it
/// once, however long its prompt cache is cold, and places the item: no
/// check-in is opened to race it.
#[test]
fn an_answer_wakes_the_coordinator_that_asked_and_no_check_in() {
    for waits in WAITS {
        for ran in [true, false] {
            let case = format!("{waits:?}, ran before: {ran}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let coord = l.coordinator();
            let item = l.item(World::agent(&coord), "Post the kit");
            let ask = asks(&mut l.w, &coord, json!({}));
            l.waits_on(&item, &ask, waits);
            if ran {
                turn(&mut l.w, &coord);
            }
            settle(&mut l.w, &project);
            l.w.pass(2 * HOUR);
            let state = if ran { ThreadState::Warm } else { ThreadState::Asleep };
            assert_eq!(thread_row(&l.w, &coord).state, state, "{case}: the premise");

            let before = check_ins(&l.w, &project).len();
            let answered = answers(&mut l.w, &ask);
            l.left_to(&answered, &coord, &item, before, &case);

            // It places the item in that turn: nobody else ever hears of it.
            begin(&mut l.w, &coord);
            let worker = l.w.thread_in(&project, &l.workhorse.clone(), "Poster");
            l.w.claim(&worker, &item, HOUR).unwrap();
            end(&mut l.w, &coord, HowEnded::Completed);
            assert_eq!(check_ins(&l.w, &project).len(), before, "{case}");
        }
    }
}

/// So too the member's own discussion, which filed nothing: it hears the
/// answer to its ask and not a word of the item (HM-1).
#[test]
fn an_answer_to_a_members_discussion_opens_no_check_in_beside_it() {
    for waits in WAITS {
        let case = format!("{waits:?}");
        let mut l = Launch::new();
        let project = l.project.clone();
        let discussion = l.w.hive(&project);
        assert!(thread_row(&l.w, &discussion).members_discussion(), "the premise");
        let (item, ask) = l.asked(&discussion, waits);
        let before = check_ins(&l.w, &project).len();
        let answered = answers(&mut l.w, &ask);
        l.left_to(&answered, &discussion, &item, before, &case);
        // Nor does a slot freed before its turn starts open one.
        l.slot_freed();
        assert_eq!(check_ins(&l.w, &project).len(), before, "{case}");
    }
}

/// What the asker leaves, however it goes, is not lost: a check-in opens for
/// it at once.
#[test]
fn what_an_asker_leaves_unplaced_wakes_a_check_in() {
    type Case = (&'static str, fn(&mut Launch, &ThreadId));
    let cases: [Case; 6] = [
        ("its turn did something else", |l, asker| drop(turn(&mut l.w, asker))),
        ("its turn failed", |l, asker| {
            begin(&mut l.w, asker);
            end(&mut l.w, asker, HowEnded::Failed);
        }),
        ("archived before its turn", |l, asker| {
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": asker })));
        }),
        ("archived in its turn", |l, asker| {
            begin(&mut l.w, asker);
            l.w.ok(World::agent(asker), command("thread.archive", json!({ "thread": asker })));
        }),
        ("moved away", |l, asker| {
            let other = l.w.project("Autumn launch");
            l.w.ok(l.w.member(), command("thread.move", json!({ "thread": asker, "project": other })));
        }),
        ("removed", |l, asker| {
            l.w.ok(l.w.member(), command("thread.remove", json!({ "thread": asker })));
        }),
    ];
    for waits in WAITS {
        for (goes, go) in cases {
            for discussion in [true, false] {
                let case = format!("{waits:?}, {goes}, a discussion: {discussion}");
                let mut l = Launch::new();
                let project = l.project.clone();
                let asker = if discussion { l.w.discussion(&project, "The kit") } else { l.coordinator() };
                let (item, ask) = l.asked(&asker, waits);
                answers(&mut l.w, &ask);
                assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: the premise");
                let before = check_ins(&l.w, &project).len();
                go(&mut l, &asker);
                assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: let go of");
                let opened = &check_ins(&l.w, &project)[before..];
                assert_eq!(opened.len(), 1, "{case}: one check-in for it");
                assert!(!told(&l.w, &opened[0].id).is_empty(), "{case}");
            }
        }
    }
}

/// An asker at work, whose answer waits behind what it was told before, has
/// not read it as that turn ends: the item stays its own till the turn that
/// does, and only then is anyone woken for it.
#[test]
fn an_answer_still_unread_keeps_the_item_as_a_turn_ends() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let (item, ask) = l.asked(&asker, waits);
        l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        // Another ask's answer, not handed over yet: this one waits with it.
        let first = asks(&mut l.w, &asker, json!({ "title": "Which size?" }));
        let second = asks(&mut l.w, &asker, json!({ "title": "Which ink?" }));
        let steered = answers(&mut l.w, &first);
        assert_eq!(events_of(&steered.events, EventKind::ThreadSteered).len(), 1, "{waits:?}: the premise: a turn at work hears at once");
        l.w.hub(command("hub.steer_folded", json!({ "thread": asker, "text": "What happened:\n- Which size? Matte", "by": Actor::Hub }))).unwrap();
        answers(&mut l.w, &second);
        let before = check_ins(&l.w, &project).len();
        answers(&mut l.w, &ask);
        assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{waits:?}");
        assert!(!thread_row(&l.w, &asker).queued.is_empty(), "{waits:?}: the premise: it waits");

        end(&mut l.w, &asker, HowEnded::Completed);
        assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{waits:?}: not read yet");
        l.slot_freed();
        assert_eq!(check_ins(&l.w, &project).len(), before, "{waits:?}: nobody else is woken");
        turn(&mut l.w, &asker);
        assert_eq!((l.w.item(&item).placing, check_ins(&l.w, &project).len()), (None, before + 1), "{waits:?}: read, and left");
    }
}

/// An asker at work takes the answer in the turn it runs: the item is its
/// own till that turn ends.
#[test]
fn an_answer_steered_into_a_running_turn_leaves_the_item_to_it() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let (item, ask) = l.asked(&asker, waits);
        begin(&mut l.w, &asker);
        let before = check_ins(&l.w, &project).len();
        let answered = answers(&mut l.w, &ask);
        assert_eq!(events_of(&answered.events, EventKind::ThreadSteered).len(), 1, "{waits:?}: the premise");
        assert_eq!((l.w.item(&item).placing.as_ref(), check_ins(&l.w, &project).len()), (Some(&asker), before), "{waits:?}");
        end(&mut l.w, &asker, HowEnded::Completed);
        assert_eq!((l.w.item(&item).placing, check_ins(&l.w, &project).len()), (None, before + 1), "{waits:?}");
    }
}

/// An item that takes a gated action is left to its asker too, and one it
/// leaves still wakes Hive: the answer it waited for was never told to
/// anyone else.
#[test]
fn a_gated_item_an_asker_leaves_still_wakes_a_check_in() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.w.hive(&project);
        let mut file = item_under(&l.outcome, "Post the kit");
        file.auto_dispatch = Some(false);
        file.gate = vec!["outside".into()];
        let item = l.w.file(l.w.member(), file).0;
        let ask = asks(&mut l.w, &asker, json!({}));
        l.waits_on(&item, &ask, waits);
        l.rest(&asker);
        let before = check_ins(&l.w, &project).len();
        let answered = answers(&mut l.w, &ask);
        l.left_to(&answered, &asker, &item, before, "gated");
        turn(&mut l.w, &asker);
        assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{waits:?}");
    }
}

/// What the hub starts itself it starts as the answer comes, whoever asked.
#[test]
fn an_answer_still_starts_what_the_hub_starts_itself() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let coord = l.coordinator();
        let ask = asks(&mut l.w, &coord, json!({}));
        let mut file = item_under(&l.outcome, "Post the kit");
        file.holder = Some(Holder::Agent { role: Some(l.workhorse.clone()) });
        file.auto_dispatch = Some(true);
        let on = NewWait { on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, stuck_after: None, when: None, on_skip: Default::default() };
        file.waits_on = vec![on];
        let item = l.w.file(World::agent(&coord), file).0;
        match waits {
            Waits::Waked => {}
            Waits::Alone => l.wait_alone(&item),
            Waits::Parked => l.waits_on(&item, &ask, waits),
        }
        l.rest(&coord);
        let before = check_ins(&l.w, &project).len();
        answers(&mut l.w, &ask);
        let claim = l.w.item(&item).claim.unwrap_or_else(|| panic!("{waits:?}: started"));
        assert_eq!(thread_row(&l.w, &claim.thread).role.as_ref(), Some(&l.workhorse), "{waits:?}");
        assert_eq!(check_ins(&l.w, &project).len(), before, "{waits:?}");
    }
}

/// An asker that will take no turn on the item, or is not Hive's to leave it
/// to, never keeps a check-in from it.
#[test]
fn an_answer_no_live_hive_asker_hears_wakes_a_check_in() {
    type Case = (&'static str, fn(&mut Launch) -> ThreadId, fn(&mut Launch, &ThreadId));
    let coord: fn(&mut Launch) -> ThreadId = |l| l.coordinator();
    let cases: [Case; 5] = [
        ("a workhorse", |l| l.w.thread_in(&l.project.clone(), &l.workhorse.clone(), "Printer"), |_, _| {}),
        ("its last turn failed", coord, |l, asker| {
            begin(&mut l.w, asker);
            end(&mut l.w, asker, HowEnded::Failed);
        }),
        ("blocked on another ask", coord, |l, asker| {
            asks(&mut l.w, asker, json!({ "title": "Which ink?", "blocking": true }));
        }),
        ("turned off", coord, |l, _| {
            let project = l.project.clone();
            policy(&mut l.w, json!({ "project": project, "route_item_events_to_owner": false })).unwrap();
        }),
        ("another Hive thread placing it", coord, |l, _| {
            let rival = l.coordinator();
            begin(&mut l.w, &rival);
            let item = l.w.store.all::<Item>().unwrap().into_iter().find(|i| i.title == "Post the kit").unwrap();
            // Its own act on it mid-turn makes it that thread's to place.
            l.w.ok(World::agent(&rival), command("item.wait", json!({ "item": item.id, "on": [{ "on": { "kind": "time", "at": l.w.now } }] })));
            assert_eq!(l.w.item(&item.id).placing, Some(rival), "the premise");
        }),
    ];
    for waits in [Waits::Waked, Waits::Alone] {
        for (what, by, set) in cases {
            let case = format!("{waits:?}, {what}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let asker = by(&mut l);
            let (item, ask) = l.asked(&asker, waits);
            set(&mut l, &asker);
            settle(&mut l.w, &project);
            l.w.pass(HOUR);
            let before = check_ins(&l.w, &project).len();
            answers(&mut l.w, &ask);
            assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}");
            if what != "another Hive thread placing it" {
                assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: Hive is told");
            }
        }
    }
}

/// Nothing passes between a routine's run and the rest (invariant 9): the
/// run's item is never left to a clean asker, nor anyone's item to an asker
/// a run opened.
#[test]
fn a_routines_item_or_asker_is_never_left_the_others() {
    for waits in WAITS {
        for routines_item in [true, false] {
            let case = format!("{waits:?}, the item is the routine's: {routines_item}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (routine, run) = routine_thread(&mut l);
            let mut create = new_thread(Some(&project), "Coord: from the sweep");
            create.role = Some(l.hive.clone());
            let theirs: ThreadId = made(&l.w.ok(World::agent(&run), Command::ThreadCreate(create)));
            let (asker, filer) = if routines_item { (l.coordinator(), World::agent(&run)) } else { (theirs, l.w.member()) };
            let item = l.item(filer, "Post the kit");
            assert_eq!(l.w.item(&item).from_routine.as_ref(), routines_item.then_some(&routine), "{case}: the premise");
            let ask = asks(&mut l.w, &asker, json!({}));
            l.waits_on(&item, &ask, waits);
            l.rest(&asker);
            let answered = answers(&mut l.w, &ask);
            assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}");
            let heard = events_of(&answered.events, EventKind::HiveTold);
            let marked = project_row(&l.w, &project).dispatch_pending;
            assert!(marked || heard.iter().any(|e| e.detail["thread"] != asker.as_str()), "{case}: Hive has it: {:?}", answered.events);
        }
    }
}

/// What the runs of routines ask and file.
impl Launch {
    /// A Hive thread `by` opened.
    fn coordinator_of(&mut self, by: &ThreadId) -> ThreadId {
        let mut create = new_thread(Some(&self.project), "Coord: from the sweep");
        create.role = Some(self.hive.clone());
        made(&self.w.ok(World::agent(by), Command::ThreadCreate(create)))
    }

    /// `asker` files an item for Hive, asks about it, held up till it is
    /// told, and leaves the item waiting for the answer.
    fn files_and_asks(&mut self, asker: &ThreadId, waits: Waits) -> (ItemId, AskId) {
        let mut file = item_under(&self.outcome, "Post the kit");
        file.holder = Some(Holder::Agent { role: Some(self.hive.clone()) });
        file.auto_dispatch = Some(false);
        let item = self.w.file(World::agent(asker), file).0;
        let ask = asks(&mut self.w, asker, json!({ "item": item, "blocking": true }));
        self.waits_on_by(World::agent(asker), &item, &ask, waits);
        (item, ask)
    }

    /// Hive has the item, `asker` not: told of it in another thread, or the
    /// project marked for a check-in.
    fn hive_has(&self, answered: &Applied, asker: &ThreadId, item: &ItemId, case: &str) {
        assert_ne!(self.w.item(item).placing.as_ref(), Some(asker), "{case}");
        let told = events_of(&answered.events, EventKind::HiveTold).iter().any(|e| e.detail["thread"] != asker.as_str());
        assert!(told || project_row(&self.w, &self.project).dispatch_pending, "{case}: Hive has it: {:?}", answered.events);
    }

    /// The one hidden thread opened since `before`, on `routine`'s run's
    /// behalf, to place `item`.
    fn opened_for(&self, routine: &RoutineId, item: &ItemId, before: usize, case: &str) -> ThreadId {
        let opened = &check_ins(&self.w, &self.project)[before..];
        assert_eq!(opened.len(), 1, "{case}: one woken for it");
        let said = &opened[0].queued;
        assert!(said.iter().any(|m| m.text.contains(item.as_str())), "{case}: told of it: {said:?}");
        assert!(said.iter().all(|m| m.from_routine.as_ref() == Some(routine)), "{case}: as that run's: {said:?}");
        assert_eq!(self.w.item(item).placing.as_ref(), Some(&opened[0].id), "{case}: its to place");
        opened[0].id.clone()
    }
}

/// Which Hive thread of a routine's run asks: the one the run opened, or one
/// that thread opened in turn.
const OF_THE_RUN: [bool; 2] = [false, true];

/// A routine's run's item is left to the asker of that same run, as anyone
/// else's is to its own: however long at rest, it hears the answer alone, and
/// nobody is woken beside it.
#[test]
fn a_routines_item_is_left_to_the_asker_of_that_same_routine() {
    for waits in WAITS {
        for (child, ran) in [(false, true), (true, true), (true, false)] {
            let case = format!("{waits:?}, a thread the run's opened: {child}, ran before: {ran}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (routine, run) = routine_thread(&mut l);
            let asker = if child { l.coordinator_of(&run) } else { run };
            if ran {
                begin(&mut l.w, &asker);
            }
            let (item, ask) = l.files_and_asks(&asker, waits);
            if ran {
                end(&mut l.w, &asker, HowEnded::Completed);
            }
            settle(&mut l.w, &project);
            l.w.pass(2 * HOUR);
            let state = if ran { ThreadState::Warm } else { ThreadState::Asleep };
            assert_eq!((thread_row(&l.w, &asker).state, l.w.item(&item).from_routine.as_ref()), (state, Some(&routine)), "{case}: the premise");

            let before = check_ins(&l.w, &project).len();
            let answered = answers(&mut l.w, &ask);
            l.left_to(&answered, &asker, &item, before, &case);
            l.slot_freed();
            l.w.tick();
            assert_eq!(check_ins(&l.w, &project).len(), before, "{case}: nor before its turn starts");

            // It takes the item up in that turn: nobody else ever hears of it.
            begin(&mut l.w, &asker);
            l.w.claim(&asker, &item, HOUR).unwrap();
            end(&mut l.w, &asker, HowEnded::Completed);
            l.w.tick();
            assert_eq!((check_ins(&l.w, &project).len(), project_row(&l.w, &project).dispatch_pending), (before, false), "{case}");
        }
    }
}

/// An asker on its routine's turn never hears a person's answer in it: the
/// answer waits for a turn of its own, and the item with it, across the end of
/// the one it runs, till the turn that reads the answer ends.
#[test]
fn a_routines_asker_at_work_keeps_its_item_till_it_reads_the_answer() {
    for waits in WAITS {
        for child in OF_THE_RUN {
            let case = format!("{waits:?}, a thread the run's opened: {child}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (routine, run) = routine_thread(&mut l);
            let asker = if child {
                let asker = l.coordinator_of(&run);
                l.w.ok(World::agent(&run), command("thread.send", json!({ "thread": asker, "text": "Get the kit out." })));
                asker
            } else {
                run
            };
            begin(&mut l.w, &asker);
            assert_eq!(thread_row(&l.w, &asker).turn_routine.as_ref(), Some(&routine), "{case}: the premise");
            let (item, ask) = l.files_and_asks(&asker, waits);
            let before = check_ins(&l.w, &project).len();
            let answered = answers(&mut l.w, &ask);
            assert!(events_of(&answered.events, EventKind::ThreadSteered).is_empty(), "{case}: the premise: it waits");
            l.left_to(&answered, &asker, &item, before, &case);

            end(&mut l.w, &asker, HowEnded::Completed);
            assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: not read yet");
            l.slot_freed();
            l.w.tick();
            assert_eq!((check_ins(&l.w, &project).len(), project_row(&l.w, &project).dispatch_pending), (before, false), "{case}: nobody else is woken");

            turn(&mut l.w, &asker);
            l.opened_for(&routine, &item, before, &case);
        }
    }
}

/// What a routine's run's asker leaves, however it goes, is not lost: a turn
/// that read the answer wakes Hive on that run's behalf as it ends, and an
/// asker that never will read it leaves the item to the project's check-in.
#[test]
fn what_a_routines_asker_leaves_unplaced_wakes_hive() {
    type Case = (&'static str, bool, fn(&mut Launch, &ThreadId));
    let cases: [Case; 5] = [
        ("its turn did something else", true, |l, asker| drop(turn(&mut l.w, asker))),
        ("its turn failed", true, |l, asker| {
            begin(&mut l.w, asker);
            end(&mut l.w, asker, HowEnded::Failed);
        }),
        ("archived before its turn", false, |l, asker| {
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": asker })));
        }),
        ("removed", false, |l, asker| {
            l.w.ok(l.w.member(), command("thread.remove", json!({ "thread": asker })));
        }),
        ("parked before its turn", false, |l, asker| {
            let project = l.project.clone();
            l.w.ok(l.w.member(), command("project.stop", json!({ "project": project, "reason": "For the weekend" })));
            assert_eq!(thread_row(&l.w, asker).state, ThreadState::Parked, "the premise");
        }),
    ];
    for waits in WAITS {
        for (goes, read, go) in cases {
            for child in OF_THE_RUN {
                let case = format!("{waits:?}, {goes}, a thread the run's opened: {child}");
                let mut l = Launch::new();
                let project = l.project.clone();
                let (routine, run) = routine_thread(&mut l);
                let asker = if child { l.coordinator_of(&run) } else { run };
                begin(&mut l.w, &asker);
                let (item, ask) = l.files_and_asks(&asker, waits);
                end(&mut l.w, &asker, HowEnded::Completed);
                settle(&mut l.w, &project);
                l.w.pass(HOUR);
                answers(&mut l.w, &ask);
                assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: the premise");

                let before = check_ins(&l.w, &project).len();
                go(&mut l, &asker);
                if read {
                    l.opened_for(&routine, &item, before, &case);
                    continue;
                }
                assert_eq!((l.w.item(&item).placing, project_row(&l.w, &project).dispatch_pending), (None, true), "{case}: let go of, for a check-in");
                if project_row(&l.w, &project).state == ProjectState::Stopped {
                    l.w.ok(l.w.member(), command("project.start", json!({ "project": project })));
                }
                l.w.tick();
                let opened = &check_ins(&l.w, &project)[before..];
                assert_eq!(opened.len(), 1, "{case}: one check-in");
                assert!(told(&l.w, &opened[0].id).join("\n").contains(item.as_str()), "{case}: told of it");
            }
        }
    }
}

/// Nor is what the hidden worker told of it on that run's behalf leaves in
/// turn, however its turn ends: the project's own check-in is told of it, as
/// nobody's run, and what that one leaves wakes nobody again. Never where Hive
/// held it back on purpose meanwhile, nor for a routine that may not hand its
/// placing on (invariant 9): one in test, or gone. A worker that something
/// lasting shows as its turn ends (a board watch for good) is no exception.
#[test]
fn what_a_routines_hidden_worker_leaves_too_goes_to_the_projects_check_in_once() {
    const WATCHES: &str = "sets a lasting board watch";
    type Meanwhile = fn(&mut Launch, &ThreadId, &RoutineId, &ItemId);
    let cases: [(&str, HowEnded, bool, Meanwhile); 6] = [
        ("looked at, and left", HowEnded::Completed, true, |_, _, _, _| {}),
        ("failed", HowEnded::Failed, true, |_, _, _, _| {}),
        (WATCHES, HowEnded::Completed, true, |l, own, _, _| {
            l.w.ok(World::agent(own), command("board.watch", json!({ "scope": "dev/", "on": ["post"] })));
        }),
        ("held back on purpose", HowEnded::Completed, false, |l, _, _, item| l.hold(item, None)),
        ("its routine put in test", HowEnded::Completed, false, |l, _, routine, _| {
            l.w.ok(l.w.member(), command("routine.test", json!({ "routine": routine })));
        }),
        ("its routine removed", HowEnded::Completed, false, |l, _, routine, _| {
            l.w.ok(l.w.member(), command("routine.remove", json!({ "routine": routine })));
        }),
    ];
    for waits in WAITS {
        for (goes, how, handed_on, meanwhile) in cases {
            let case = format!("{waits:?}, {goes}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (routine, run) = routine_thread(&mut l);
            let asker = l.coordinator_of(&run);
            begin(&mut l.w, &asker);
            let (item, ask) = l.files_and_asks(&asker, waits);
            end(&mut l.w, &asker, HowEnded::Completed);
            settle(&mut l.w, &project);
            l.w.pass(HOUR);
            answers(&mut l.w, &ask);
            let before = check_ins(&l.w, &project).len();
            turn(&mut l.w, &asker);
            let own = l.opened_for(&routine, &item, before, &case);
            assert!(!project_row(&l.w, &project).dispatch_pending, "{case}: the premise");

            begin(&mut l.w, &own);
            meanwhile(&mut l, &own, &routine, &item);
            end(&mut l.w, &own, how);
            assert_eq!(thread_row(&l.w, &own).origin.is_hidden_hub(), goes != WATCHES, "{case}: the premise");
            // One shown is a check-in no more.
            let hidden = check_ins(&l.w, &project).len();
            assert_eq!((l.w.item(&item).placing, project_row(&l.w, &project).dispatch_pending), (None, handed_on), "{case}: let go of");
            l.w.tick();
            let opened = check_ins(&l.w, &project).split_off(hidden);
            assert_eq!(opened.len(), usize::from(handed_on), "{case}: the project's own check-in");
            let Some(check_in) = opened.first() else { continue };
            assert_eq!(project_row(&l.w, &project).check_in.as_ref(), Some(&check_in.id), "{case}");
            assert!(told(&l.w, &check_in.id).join("\n").contains(item.as_str()), "{case}: told of it");
            assert!(check_in.queued.iter().all(|m| m.from_routine.is_none()), "{case}: as nobody's run: {:?}", check_in.queued);

            turn(&mut l.w, &check_in.id);
            for _ in 0..2 {
                l.w.pass(EVENT_COALESCE_MS);
                l.slot_freed();
                l.w.tick();
            }
            assert_eq!((check_ins(&l.w, &project).len(), project_row(&l.w, &project).dispatch_pending), (hidden + 1, false), "{case}: once");
        }
    }
}

/// A routine's asker that will take no turn on the answer after all (moved
/// away, archived with its turn on it running, or its turn dropped as it waited
/// for room) loses nothing either.
#[test]
fn what_a_routines_asker_is_kept_from_wakes_hive() {
    type Case = (&'static str, fn(&mut Launch, &ThreadId));
    let cases: [Case; 3] = [
        ("moved away", |l, asker| {
            let other = l.w.project("Autumn launch");
            l.w.ok(l.w.member(), command("thread.move", json!({ "thread": asker, "project": other })));
        }),
        ("archived mid-turn", |l, asker| {
            begin(&mut l.w, asker);
            assert_eq!(thread_row(&l.w, asker).state, ThreadState::Running, "the premise");
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": asker })));
            assert_eq!(thread_row(&l.w, asker).state, ThreadState::Archived, "the premise");
        }),
        ("its queued turn dropped", |l, asker| {
            let (hive, busy) = (l.hive.clone(), l.coordinator());
            l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "at_once": 1 })));
            begin(&mut l.w, &busy);
            let wanted = l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
            assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: {:?}", wanted.output);
            l.w.ok(l.w.member(), command("queue.cancel", json!({ "who": { "kind": "thread", "thread": asker } })));
        }),
    ];
    for waits in WAITS {
        for (goes, go) in cases {
            let case = format!("{waits:?}, {goes}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (_, run) = routine_thread(&mut l);
            let asker = l.coordinator_of(&run);
            begin(&mut l.w, &asker);
            let (item, ask) = l.files_and_asks(&asker, waits);
            end(&mut l.w, &asker, HowEnded::Completed);
            settle(&mut l.w, &project);
            l.w.pass(HOUR);
            answers(&mut l.w, &ask);
            assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: the premise");

            let before = check_ins(&l.w, &project).len();
            go(&mut l, &asker);
            assert_eq!((l.w.item(&item).placing, project_row(&l.w, &project).dispatch_pending), (None, true), "{case}: let go of, for a check-in");
            l.w.tick();
            let opened = &check_ins(&l.w, &project)[before..];
            assert_eq!(opened.len(), 1, "{case}: one check-in");
            assert!(told(&l.w, &opened[0].id).join("\n").contains(item.as_str()), "{case}: told of it");
        }
    }
}

/// Whose the turn it ran last was says nothing of a routine's asker at rest:
/// though that was another routine's, the answer to its own item is read on
/// its next turn, the item its own till then, and nobody is woken beside it.
#[test]
fn a_routines_asker_at_rest_keeps_its_item_whosever_its_last_turn_was() {
    for waits in WAITS {
        let case = format!("{waits:?}");
        let mut l = Launch::new();
        let project = l.project.clone();
        let (routine, run) = routine_thread(&mut l);
        let (other, others) = routine_thread_named(&mut l, "Evening sweep");
        let asker = l.coordinator_of(&run);
        l.w.ok(World::agent(&others), command("thread.send", json!({ "thread": asker, "text": "Get the kit out." })));
        begin(&mut l.w, &asker);
        let (item, ask) = l.files_and_asks(&asker, waits);
        l.rest_after(&asker);
        let row = thread_row(&l.w, &asker);
        assert_eq!((row.state, row.turn_routine.as_ref(), row.queued.len()), (ThreadState::Warm, Some(&other), 0), "{case}: the premise");
        assert_eq!(l.w.item(&item).from_routine.as_ref(), Some(&routine), "{case}: the premise");

        let before = check_ins(&l.w, &project).len();
        let answered = answers(&mut l.w, &ask);
        l.left_to(&answered, &asker, &item, before, &case);
        l.slot_freed();
        l.w.tick();
        assert_eq!((check_ins(&l.w, &project).len(), project_row(&l.w, &project).dispatch_pending), (before, false), "{case}: nor before its turn starts");
        turn(&mut l.w, &asker);
        l.opened_for(&routine, &item, before, &case);
    }
}

/// On another routine's turn now, that asker is not left its item for the
/// answer: Hive is told on the item's own routine's behalf, and has the item
/// as that turn ends, though the answer still waits there unread. Never both.
#[test]
fn a_routines_asker_on_anothers_turn_never_keeps_its_item_past_it() {
    for waits in WAITS {
        let case = format!("{waits:?}");
        let mut l = Launch::new();
        let project = l.project.clone();
        let (routine, run) = routine_thread(&mut l);
        let (other, others) = routine_thread_named(&mut l, "Evening sweep");
        let asker = l.coordinator_of(&run);
        l.w.ok(World::agent(&others), command("thread.send", json!({ "thread": asker, "text": "Get the kit out." })));
        begin(&mut l.w, &asker);
        assert_eq!(thread_row(&l.w, &asker).turn_routine.as_ref(), Some(&other), "{case}: the premise");
        let (item, ask) = l.files_and_asks(&asker, waits);
        let before = check_ins(&l.w, &project).len();
        let answered = answers(&mut l.w, &ask);
        let row = l.w.item(&item);
        // Parked, it was let go of: the worker opened for it has it already.
        assert_eq!((row.from_routine.as_ref(), row.placing.as_ref() == Some(&asker)), (Some(&routine), waits != Waits::Parked), "{case}: the premise: its to place while that turn runs");
        let heard = events_of(&answered.events, EventKind::HiveTold);
        assert!(heard.iter().all(|e| e.detail["thread"] != asker.as_str()), "{case}: not the asker: {:?}", answered.events);
        assert!(!heard.is_empty() || project_row(&l.w, &project).dispatch_pending, "{case}: Hive has word of it: {:?}", answered.events);

        end(&mut l.w, &asker, HowEnded::Completed);
        let waiting = thread_row(&l.w, &asker).queued;
        assert!(waiting.len() == 1 && waiting[0].text.contains("Which stock?"), "{case}: the premise: not read yet: {waiting:?}");
        let own = l.opened_for(&routine, &item, before, &case);
        l.w.tick();
        turn(&mut l.w, &asker);
        l.w.tick();
        assert_eq!((check_ins(&l.w, &project).len(), l.w.item(&item).placing), (before + 1, Some(own)), "{case}: and nobody beside it");
    }
}

/// Another routine's run's answer leaves a routine's asker at rest nothing
/// (invariant 9): Hive is woken for its item, and it never has it.
#[test]
fn an_answer_of_another_routines_leaves_an_asker_at_rest_nothing() {
    for waits in WAITS {
        let case = format!("{waits:?}");
        let mut l = Launch::new();
        let project = l.project.clone();
        let assistant = owners_assistant(&mut l.w);
        let (sweep, run) = routine_thread(&mut l);
        let (routine, opener) = routine_thread_named(&mut l, "Evening sweep");
        let asker = l.coordinator_of(&opener);
        begin(&mut l.w, &asker);
        let (item, ask) = l.files_and_asks(&asker, waits);
        l.rest_after(&asker);
        l.w.ok(World::agent(&run), command("assistant.a2a.send", json!({ "text": "The kit's stock is still open." })));
        begin(&mut l.w, &assistant);
        assert_eq!(thread_row(&l.w, &assistant).turn_routine.as_ref(), Some(&sweep), "{case}: the premise");
        assert_eq!((thread_row(&l.w, &asker).state, l.w.item(&item).from_routine.as_ref()), (ThreadState::Warm, Some(&routine)), "{case}: the premise");

        let before = check_ins(&l.w, &project).len();
        let answered = l.w.ok(World::agent(&assistant), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["matte"] } })));
        l.hive_has(&answered, &asker, &item, &case);
        l.w.tick();
        let opened = &check_ins(&l.w, &project)[before..];
        assert_eq!(opened.len(), 1, "{case}: one woken for it");
        assert!(told(&l.w, &opened[0].id).join("\n").contains(item.as_str()), "{case}: told of it");
        turn(&mut l.w, &asker);
        assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: nor once it read the answer");
    }
}

/// One routine's run's item never goes to another's asker, nor to a thread
/// people share that only runs a turn of that routine's now: it reads a
/// person's answer on its next, which is no run's (invariant 9).
#[test]
fn a_routines_item_is_never_left_to_an_asker_not_its_own_for_good() {
    for waits in WAITS {
        for shared in [false, true] {
            let case = format!("{waits:?}, a shared thread on its turn: {shared}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let (routine, run) = routine_thread(&mut l);
            let asker = if shared { l.coordinator() } else { routine_thread_named(&mut l, "Evening sweep").1 };
            let item = l.item(World::agent(&run), "Post the kit");
            assert_eq!(l.w.item(&item).from_routine.as_ref(), Some(&routine), "{case}: the premise");
            let ask = asks(&mut l.w, &asker, json!({}));
            l.waits_on(&item, &ask, waits);
            l.rest(&asker);
            turn(&mut l.w, &run);
            settle(&mut l.w, &project);
            l.w.pass(HOUR);
            if shared {
                l.w.ok(World::agent(&run), command("thread.send", json!({ "thread": asker, "text": "Get the kit out." })));
                begin(&mut l.w, &asker);
                assert_eq!(thread_row(&l.w, &asker).turn_routine.as_ref(), Some(&routine), "{case}: the premise");
            }
            let answered = answers(&mut l.w, &ask);
            l.hive_has(&answered, &asker, &item, &case);
            if shared {
                end(&mut l.w, &asker, HowEnded::Completed);
                assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}: nor as that turn ends");
            }
        }
    }
}

/// An answer the owner's assistant gives on a routine's turn is that run's
/// word (invariant 9): its own asker's item is left to it, across the turn it
/// runs as the answer comes too; another routine's asker's is not.
#[test]
fn an_answer_given_on_a_routines_turn_leaves_only_that_routines_item() {
    for waits in WAITS {
        for own in [true, false] {
            let case = format!("{waits:?}, on its own routine's turn: {own}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let assistant = owners_assistant(&mut l.w);
            let (sweep, run) = routine_thread(&mut l);
            l.w.ok(World::agent(&run), command("assistant.a2a.send", json!({ "text": "The kit's stock is still open." })));
            begin(&mut l.w, &assistant);
            assert_eq!(thread_row(&l.w, &assistant).turn_routine.as_ref(), Some(&sweep), "{case}: the premise");
            let (routine, opener) = if own { (sweep.clone(), run) } else { routine_thread_named(&mut l, "Evening sweep") };
            let asker = l.coordinator_of(&opener);
            // On a turn of nobody's run: the answer, marked, waits.
            begin(&mut l.w, &asker);
            assert_eq!(thread_row(&l.w, &asker).turn_routine, None, "{case}: the premise");
            let (item, ask) = l.files_and_asks(&asker, waits);
            assert_eq!(l.w.item(&item).from_routine.as_ref(), Some(&routine), "{case}: the premise");
            let before = check_ins(&l.w, &project).len();
            let answered = l.w.ok(World::agent(&assistant), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["matte"] } })));
            let waiting = thread_row(&l.w, &asker).queued;
            assert!(waiting.len() == 1 && waiting[0].from_routine.as_ref() == Some(&sweep), "{case}: the premise: {waiting:?}");
            if !own {
                // It filed the item this turn, so it places it till that ends.
                // Hive has word of it at once all the same, told in another
                // thread or marked for a check-in, and has it from then on.
                let heard = events_of(&answered.events, EventKind::HiveTold);
                assert!(heard.iter().all(|e| e.detail["thread"] != asker.as_str()), "{case}: not the asker: {:?}", answered.events);
                assert!(!heard.is_empty() || project_row(&l.w, &project).dispatch_pending, "{case}: Hive has word of it: {:?}", answered.events);
                end(&mut l.w, &asker, HowEnded::Completed);
                l.opened_for(&routine, &item, before, &case);
                l.w.tick();
                assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: and nobody beside it");
                continue;
            }
            l.left_to(&answered, &asker, &item, before, &case);
            end(&mut l.w, &asker, HowEnded::Completed);
            assert_eq!((l.w.item(&item).placing.as_ref(), check_ins(&l.w, &project).len()), (Some(&asker), before), "{case}: not read yet");
            turn(&mut l.w, &asker);
            l.opened_for(&routine, &item, before, &case);
        }
    }
}

/// An owner whose prompt cache is long cold but that has a message waiting is
/// about to pay for that turn anyway: it is told of its item too, where one
/// at rest leaves it to a check-in.
#[test]
fn a_cold_owner_about_to_wake_is_told_of_its_item() {
    for waiting in [true, false] {
        let mut l = Launch::new();
        let (coord, items) = owned(&mut l);
        let ask = asks(&mut l.w, &coord, json!({}));
        l.w.pass(2 * HOUR);
        if waiting {
            answers(&mut l.w, &ask);
            assert_eq!((thread_row(&l.w, &coord).state, told(&l.w, &coord).len()), (ThreadState::Warm, 1), "the premise");
        }
        let (item, worker) = &items[0];
        assert_eq!(routed(&mut l, &coord, item, worker), waiting, "a message waits: {waiting}");
    }
}

/// What an answer woke that still waits on something else, or is stuck, is
/// not its asker's to place yet: Hive is told at once, as ever, while what is
/// ready is left to the asker.
#[test]
fn only_what_is_ready_is_left_to_the_asker() {
    for stuck in [false, true] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.w.hive(&project);
        let member = l.w.member();
        let (ready, other, step) = (l.item(member.clone(), "Post the kit"), l.item(member.clone(), "Fold the kit"), l.item(member.clone(), "Proof the kit"));
        let ask = asks(&mut l.w, &asker, json!({}));
        l.waits_on(&ready, &ask, Waits::Waked);
        l.waits_on(&other, &ask, Waits::Waked);
        if stuck {
            l.w.ok(member, command("item.stuck", json!({ "item": other, "reason": "The folder is broken" })));
        } else {
            l.w.ok(member, Command::ItemWait(ItemWait { item: other.clone(), on: vec![waits_on_item(&step)], replace: false }));
        }
        l.rest(&asker);
        let answered = answers(&mut l.w, &ask);
        let heard = events_of(&answered.events, EventKind::HiveTold);
        assert_eq!(heard.len(), 1, "stuck {stuck}: {:?}", answered.events);
        assert_eq!((heard[0].row.id.as_str(), &heard[0].detail["why"]), (other.as_str(), &json!("Woken: Fold the kit")), "stuck {stuck}");
        assert_ne!(l.w.item(&other).placing.as_ref(), Some(&asker), "stuck {stuck}");
        assert_eq!(l.w.item(&ready).placing.as_ref(), Some(&asker), "stuck {stuck}");
    }
}

/// What an answer woke that someone outside holds is never left to its
/// asker: that thread's turn leaving it as it is would be the last anyone
/// heard of it. Hive is told at once, once: in the asker itself where it owns
/// the item, else in a worker beside it.
#[test]
fn an_outside_held_item_an_answer_woke_is_never_left_to_the_asker() {
    for waits in [Waits::Waked, Waits::Parked] {
        for owns in [false, true] {
            let case = format!("{waits:?}, the asker owns it: {owns}");
            let mut l = Launch::new();
            let asker = l.coordinator();
            let mut file = item_under(&l.outcome, "Post the kit");
            file.holder = Some(Holder::Outside { who: "The printer".into() });
            let by = if owns { World::agent(&asker) } else { l.w.member() };
            let item = l.w.file(by, file).0;
            let ask = asks(&mut l.w, &asker, json!({}));
            l.waits_on(&item, &ask, waits);
            l.rest(&asker);
            let answered = answers(&mut l.w, &ask);
            let heard = events_of(&answered.events, EventKind::HiveTold);
            assert_eq!(heard.len(), 1, "{case}: {:?}", answered.events);
            assert_eq!((heard[0].row.id.as_str(), &heard[0].detail["why"]), (item.as_str(), &json!("Woken: Post the kit")), "{case}");
            assert_eq!(heard[0].detail["thread"] == asker.as_str(), owns, "{case}: {}", heard[0].detail);

            // Its turn over, nobody has the item, and nobody is told again.
            let told: ThreadId = heard[0].detail["thread"].as_str().unwrap().parse().unwrap();
            let ended = turn(&mut l.w, &told);
            assert_eq!(l.w.item(&item).placing, None, "{case}");
            assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "{case}: {:?}", ended.events);
        }
    }
}

/// How a thread comes to rest on a message no turn is coming for.
type Rests = fn(&mut Launch, &ThreadId);

/// `asker`'s turn cut short with a message left waiting: words put back as
/// failed, as a member's stop keeps them, or what it was told, never taken.
fn cut_short(l: &mut Launch, asker: &ThreadId, put_back: bool) {
    if put_back {
        begin(&mut l.w, asker);
        end(&mut l.w, asker, HowEnded::Interrupted);
        l.w.pass(SECOND);
        l.w.hub(command("hub.steer_folded", json!({ "thread": asker, "text": "Hold on a moment.", "by": Actor::Hub, "front": true, "failed": true }))).unwrap();
    } else {
        let first = asks(&mut l.w, asker, json!({ "title": "Which size?" }));
        answers(&mut l.w, &first);
        l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        end(&mut l.w, asker, HowEnded::Interrupted);
        assert_eq!(told(&l.w, asker).len(), 1, "the premise: it rests, never taken");
    }
    let row = thread_row(&l.w, asker);
    assert!(row.queued.len() == 1 && matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: at rest: {row:?}");
}

/// `asker` told something and waiting for room behind a full role, then taken
/// out of the queue by `out`, a command on it: what it was told stays, at rest.
fn out_of_the_queue(l: &mut Launch, asker: &ThreadId, out: Command) {
    let first = asks(&mut l.w, asker, json!({ "title": "Which size?" }));
    answers(&mut l.w, &first);
    let hive = l.hive.clone();
    l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "at_once": 1 })));
    let busy = l.coordinator();
    begin(&mut l.w, &busy);
    let wanted = l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: {:?}", wanted.output);
    l.w.ok(l.w.member(), out);
    let row = thread_row(&l.w, asker);
    assert_eq!((told(&l.w, asker).len(), row.queued.len()), (1, 1), "the premise: what it was told stays");
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: at rest: {row:?}");
    end(&mut l.w, &busy, HowEnded::Completed);
    l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "at_once": 50 })));
}

const RESTS: [(&str, Rests); 4] = [
    ("words a stop kept", |l, asker| cut_short(l, asker, true)),
    ("a told message at rest", |l, asker| cut_short(l, asker, false)),
    ("its wait for a turn cancelled", |l, asker| out_of_the_queue(l, asker, command("queue.cancel", json!({ "who": { "kind": "thread", "thread": asker } })))),
    ("its turn stopped as it waited", |l, asker| out_of_the_queue(l, asker, command("thread.interrupt", json!({ "thread": asker })))),
];

/// Taken out of the queue or stopped as it waited there, a thread whose
/// notice stays says so on its row, from then on. (What follows from it is
/// the next tests': they fail by themselves where the row does not say so.)
#[test]
fn a_wait_that_ends_with_a_notice_kept_is_said_on_the_row() {
    for (what, rest) in &RESTS[2..] {
        let mut l = Launch::new();
        let asker = l.coordinator();
        l.rest(&asker);
        assert_eq!(thread_row(&l.w, &asker).wait_cancelled_at, None, "{what}: the premise");
        rest(&mut l, &asker);
        assert_eq!(thread_row(&l.w, &asker).wait_cancelled_at, Some(l.w.now), "{what}");
    }
}

/// A thread at rest on a message nobody will start a turn for takes no
/// answer up either: what its answer readied goes to a check-in, never into
/// a queue that does not run.
#[test]
fn an_asker_at_rest_on_what_no_turn_will_take_is_left_nothing() {
    for waits in WAITS {
        for (what, rest) in RESTS {
            let case = format!("{waits:?}, {what}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let asker = l.coordinator();
            let (item, ask) = l.asked(&asker, waits);
            rest(&mut l, &asker);
            settle(&mut l.w, &project);
            l.w.pass(HOUR);
            let before = check_ins(&l.w, &project).len();
            answers(&mut l.w, &ask);
            assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "{case}");
            assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: Hive is told");
        }
    }
}

/// Nor is such a thread, its prompt cache cold, told of an item it owns.
#[test]
fn a_cold_owner_at_rest_on_what_no_turn_will_take_is_not_told() {
    for (what, rest) in RESTS {
        let mut l = Launch::new();
        let (project, (coord, items)) = (l.project.clone(), owned(&mut l));
        rest(&mut l, &coord);
        settle(&mut l.w, &project);
        l.w.pass(2 * HOUR);
        let (item, worker) = &items[0];
        assert!(!routed(&mut l, &coord, item, worker), "{what}");
    }
}

/// Nor is one whose prompt cache is still warm: what it is told would rest
/// behind what rests there already. With nothing waiting, it is told, and
/// that is its next turn.
#[test]
fn a_warm_owner_is_told_only_where_nothing_rests() {
    let nothing: (&str, Rests) = ("nothing waiting", |_, _| {});
    for (what, rest) in RESTS.into_iter().chain([nothing]) {
        let mut l = Launch::new();
        let (project, (coord, items)) = (l.project.clone(), owned(&mut l));
        rest(&mut l, &coord);
        settle(&mut l.w, &project);
        l.w.pass(SECOND);
        let row = thread_row(&l.w, &coord);
        let ended = row.last_turn.as_ref().expect("it ran").at;
        assert!(l.w.now - ended < 5 * MINUTE, "{what}: the premise: its cache is warm");
        let empty = row.queued.is_empty();
        assert_eq!(empty, what == nothing.0, "{what}: the premise");
        let (item, worker) = &items[0];
        assert_eq!(routed(&mut l, &coord, item, worker), empty, "{what}");
        assert_eq!(l.w.item(item).placing.as_ref() == Some(&coord), empty, "{what}");
    }
}

/// One that holds the item's claim is told all the same, at rest or not.
/// What it is told joins the notice that rests there, and is said as a
/// message that came: the hub lets its rest go by that event. The notice
/// stays its own, never told on to a check-in, and the row says its wait was
/// cancelled until the turn that takes both lines runs.
#[test]
fn a_notice_joined_to_one_at_rest_is_said_and_stays_with_its_owner() {
    let mut l = Launch::new();
    let (project, hive, member) = (l.project.clone(), l.hive.clone(), l.w.member());
    let coord = l.coordinator();
    let held: Vec<ItemId> = ["Print the kit", "Fold the kit"]
        .into_iter()
        .map(|title| {
            let mut file = item_under(&l.outcome, title);
            file.holder = Some(Holder::Agent { role: Some(hive.clone()) });
            file.auto_dispatch = Some(false);
            let item = l.w.file(member.clone(), file).0;
            l.w.ok(World::agent(&coord), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
            item
        })
        .collect();
    l.rest(&coord);
    let stuck = |l: &mut Launch, item: &ItemId| {
        let applied = l.w.ok(member.clone(), command("item.stuck", json!({ "item": item, "reason": "The folder is broken" })));
        let heard = events_of(&applied.events, EventKind::HiveTold);
        assert_eq!(heard.len(), 1, "{:?}", applied.events);
        let detail = &heard[0].detail;
        assert_eq!((&detail["thread"], &detail["opened"], &detail["owner"]), (&json!(coord), &json!(false), &json!(true)), "the premise: its owner is told: {detail}");
        applied
    };

    // Told of the first, it waits behind a full role, and is taken out.
    stuck(&mut l, &held[0]);
    l.w.ok(member.clone(), command("role.update", json!({ "role": hive, "at_once": 1 })));
    let busy = l.coordinator();
    begin(&mut l.w, &busy);
    let wanted = l.w.hub(Command::HubTurnWanted(TurnWanted { thread: coord.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: {:?}", wanted.output);
    l.w.ok(member.clone(), command("queue.cancel", json!({ "who": { "kind": "thread", "thread": coord } })));
    let (cancelled, row) = (l.w.now, thread_row(&l.w, &coord));
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: at rest: {row:?}");
    assert_eq!((row.queued.len(), row.wait_cancelled_at), (1, Some(cancelled)), "the premise: its notice rests");
    let notice = row.queued[0].id.clone();

    // The second joins it.
    l.w.pass(SECOND);
    let before = check_ins(&l.w, &project).len();
    let joined = stuck(&mut l, &held[1]);
    let said = events_of(&joined.events, EventKind::ThreadMessageQueued);
    assert_eq!(said.len(), 1, "said once: {:?}", joined.events);
    assert_eq!((said[0].row.id.as_str(), &said[0].detail), (coord.as_str(), &json!({ "message": notice, "waiting": 1, "coalesced": true })), "never as one put back (`folded`)");
    assert!(events_of(&joined.events, EventKind::ThreadQueuedCancelled).is_empty(), "never told on: {:?}", joined.events);
    assert_eq!(check_ins(&l.w, &project).len(), before, "nor to a check-in");
    let row = thread_row(&l.w, &coord);
    assert_eq!((row.queued.len(), &row.queued[0].id), (1, &notice), "one message: {:?}", row.queued);
    for line in ["Stuck: Print the kit", "Stuck: Fold the kit"] {
        assert_eq!(row.queued[0].text.matches(line).count(), 1, "{line}: {}", row.queued[0].text);
    }
    assert_eq!(row.wait_cancelled_at, Some(cancelled), "the notice is from before the cancel still");

    // Its next turn takes both, and ends the rest.
    end(&mut l.w, &busy, HowEnded::Completed);
    begin(&mut l.w, &coord);
    let row = thread_row(&l.w, &coord);
    assert_eq!((row.state, row.queued.len(), row.wait_cancelled_at), (ThreadState::Running, 0, None));
}

/// An owner asleep (it never ran) with a message waiting is told too.
#[test]
fn an_owner_asleep_about_to_wake_is_told_of_its_item() {
    for waiting in [true, false] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let coord = l.coordinator();
        let item = l.item(World::agent(&coord), "Print the kit");
        let worker = l.worker_on(&item);
        let ask = asks(&mut l.w, &coord, json!({}));
        settle(&mut l.w, &project);
        l.w.pass(HOUR);
        if waiting {
            answers(&mut l.w, &ask);
        }
        assert_eq!(thread_row(&l.w, &coord).state, ThreadState::Asleep, "the premise");
        assert_eq!(routed(&mut l, &coord, &item, &worker), waiting, "a message waits: {waiting}");
    }
}

/// What an asker leaves while its project is paused, or as its project is
/// stopped, gets its check-in once the project goes on.
#[test]
fn what_an_asker_leaves_in_a_project_at_a_stand_wakes_hive_as_it_goes_on() {
    for waits in WAITS {
        for stopped in [false, true] {
            let case = format!("{waits:?}, stopped: {stopped}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let asker = l.coordinator();
            let (item, ask) = l.asked(&asker, waits);
            let member = l.w.member();
            let before = check_ins(&l.w, &project).len();
            if stopped {
                answers(&mut l.w, &ask);
                l.w.ok(member.clone(), command("project.stop", json!({ "project": project, "reason": "For the weekend" })));
                assert_eq!(thread_row(&l.w, &asker).state, ThreadState::Parked, "{case}: the premise");
            } else {
                begin(&mut l.w, &asker);
                answers(&mut l.w, &ask);
                l.w.ok(member.clone(), command("project.pause", json!({ "project": project, "reason": "For lunch" })));
                end(&mut l.w, &asker, HowEnded::Completed);
            }
            assert_eq!((l.w.item(&item).placing, check_ins(&l.w, &project).len()), (None, before), "{case}: let go of, nobody woken yet");
            l.w.pass(HOUR);
            l.w.tick();
            assert_eq!(check_ins(&l.w, &project).len(), before, "{case}: nor while it stands");
            l.w.ok(member, command(if stopped { "project.start" } else { "project.resume" }, json!({ "project": project })));
            l.w.tick();
            let opened = &check_ins(&l.w, &project)[before..];
            assert_eq!(opened.len(), 1, "{case}: one check-in");
            assert!(told(&l.w, &opened[0].id).join("\n").contains(item.as_str()), "{case}: told of it");
        }
    }
}

/// What an item waited for coming is news of it: though Hive's last check-in
/// was shown it and left it, or its ledger holds it, a check-in opens when
/// its asker leaves it or fails, once.
#[test]
fn what_hive_had_put_aside_is_news_once_its_answer_came() {
    for held in [false, true] {
        for how in [HowEnded::Completed, HowEnded::Failed] {
            let case = format!("held {held}, {how:?}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let asker = l.coordinator();
            let item = l.waiting(&["Post the kit"]).remove(0);
            l.w.pass(HOUR);
            l.slot_freed();
            settle(&mut l.w, &project);
            assert!(project_row(&l.w, &project).check_in_shown.contains(&item), "{case}: the premise: shown, and left");
            let ask = asks(&mut l.w, &asker, json!({}));
            l.waits_on(&item, &ask, Waits::Waked);
            // Not settled again: what the check-in was shown stands.
            turn(&mut l.w, &asker);
            l.w.pass(HOUR);
            // Held only now: with no periodic check-in, a hold runs out.
            if held {
                l.hold(&item, None);
            }
            let before = check_ins(&l.w, &project).len();
            answers(&mut l.w, &ask);
            assert_eq!(project_row(&l.w, &project).micro_check_in_marks.readied.contains(&item), held, "{case}: the premise: held as its answer came");
            assert_eq!((l.w.item(&item).placing.as_ref(), check_ins(&l.w, &project).len()), (Some(&asker), before), "{case}");
            begin(&mut l.w, &asker);
            end(&mut l.w, &asker, how);
            assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: a check-in for it");
            let row = project_row(&l.w, &project);
            assert_eq!(row.check_in_ledger.holds.iter().any(|h| h.item == item), held, "{case}: its hold is Hive's to judge");
            settle(&mut l.w, &project);
            l.w.pass(EVENT_COALESCE_MS);
            assert!(micro(&l.slot_freed()).is_empty(), "{case}: once");
            l.w.tick();
            assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: once, however another might open");
        }
    }
}

/// A check-in that opens for other work while the asker is on the item, or
/// the hub's look that finds nothing else to open one for, was shown nothing
/// of it: held in the ledger, it is news still once the asker leaves it.
#[test]
fn a_check_in_meanwhile_never_takes_in_what_an_asker_is_on() {
    for passed_over in [false, true] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let (item, other) = (l.waiting(&["Post the kit"]).remove(0), l.waiting(&["Fold the kit"]).remove(0));
        let ask = asks(&mut l.w, &asker, json!({}));
        l.waits_on(&item, &ask, Waits::Waked);
        turn(&mut l.w, &asker);
        l.w.pass(HOUR);
        // Held only now, and in force to the end: with no periodic check-in,
        // a hold runs out.
        l.hold(&item, None);
        let runs_out = l.w.now + 2 * Millis::from(DEFAULT_HIVE_HEARTBEAT_MINS) * MINUTE;
        begin(&mut l.w, &asker);
        answers(&mut l.w, &ask);
        let readied = |l: &Launch| project_row(&l.w, &project).micro_check_in_marks.readied;
        assert_eq!((l.w.item(&item).placing.as_ref(), readied(&l)), (Some(&asker), vec![item.clone()]), "{passed_over}: the premise");

        let before = check_ins(&l.w, &project).len();
        l.slot_freed();
        let opened = &check_ins(&l.w, &project)[before..];
        assert_eq!(opened.len(), 1, "{passed_over}: the premise: a check-in for the other");
        assert!(!told(&l.w, &opened[0].id).join("\n").contains(item.as_str()), "{passed_over}: the premise: not shown it");
        settle(&mut l.w, &project);
        if passed_over {
            // Within its window a slot frees for new work, claimed since.
            let next = l.waiting(&["Proof the kit"]).remove(0);
            l.slot_freed();
            assert!(project_row(&l.w, &project).dispatch_pending, "the premise: marked");
            l.worker_on(&next);
            l.worker_on(&other);
            l.w.pass(EVENT_COALESCE_MS);
            l.w.tick();
            assert!(!project_row(&l.w, &project).dispatch_pending, "the premise: passed over");
        }
        assert_eq!(readied(&l), vec![item.clone()], "{passed_over}: news still");

        l.w.pass(EVENT_COALESCE_MS);
        assert!(l.w.now < runs_out, "{passed_over}: the premise: held still");
        let before = check_ins(&l.w, &project).len();
        end(&mut l.w, &asker, HowEnded::Completed);
        assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{passed_over}: a check-in for it");
        assert!(readied(&l).is_empty(), "{passed_over}: taken in by it");
    }
}

/// Another word of the hub's, steered and put back, is no answer: the item an
/// asker read of and left is let go of as that turn ends.
#[test]
fn another_word_put_back_never_keeps_what_an_asker_left() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let (item, ask) = l.asked(&asker, waits);
        begin(&mut l.w, &asker);
        let answered = answers(&mut l.w, &ask);
        assert_eq!(events_of(&answered.events, EventKind::ThreadSteered).len(), 1, "{waits:?}: the premise: read in this turn");
        l.w.hub(command("hub.steer_folded", json!({ "thread": asker, "text": "What happened:\n- The press is warm.", "by": Actor::Hub }))).unwrap();
        let before = check_ins(&l.w, &project).len();
        end(&mut l.w, &asker, HowEnded::Completed);
        assert!(!thread_row(&l.w, &asker).queued.is_empty(), "{waits:?}: the premise: a turn is to come");
        assert_eq!((l.w.item(&item).placing, check_ins(&l.w, &project).len()), (None, before + 1), "{waits:?}");
    }
}

/// An asker's turn dropped as it waited for room: what was left to it goes to
/// a check-in at once.
#[test]
fn an_askers_turn_dropped_from_the_queue_wakes_a_check_in() {
    for waits in WAITS {
        let mut l = Launch::new();
        let (project, hive) = (l.project.clone(), l.hive.clone());
        let asker = l.coordinator();
        let (item, ask) = l.asked(&asker, waits);
        l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "at_once": 1 })));
        let busy = l.coordinator();
        begin(&mut l.w, &busy);
        answers(&mut l.w, &ask);
        let wanted = l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert!(matches!(wanted.output, Output::Queued { .. }), "{waits:?}: the premise: {:?}", wanted.output);
        assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "{waits:?}");
        let before = check_ins(&l.w, &project).len();
        l.w.ok(l.w.member(), command("queue.cancel", json!({ "who": { "kind": "thread", "thread": asker } })));
        let opened: Vec<ThreadId> = check_ins(&l.w, &project)[before..].iter().map(|t| t.id.clone()).collect();
        assert_eq!((opened.len(), l.w.item(&item).placing.as_ref()), (1, opened.first()), "{waits:?}: its own worker's now");
    }
}

/// A hidden worker archived before its turn frees its item and wakes nobody:
/// the one that opened for it would be archived in turn, without end.
#[test]
fn archiving_an_items_own_worker_never_opens_another() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let item = l.item(l.w.member(), "Post the kit");
    let worker = check_ins(&l.w, &project).pop().expect("its worker");
    assert_eq!((worker.origin.hub_scope(), l.w.item(&item).placing), (Some(&ReactionScope::Item { item: item.clone() }), Some(worker.id.clone())), "the premise");
    let before = check_ins(&l.w, &project).len();
    l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": worker.id })));
    assert_eq!((l.w.item(&item).placing, check_ins(&l.w, &project).len()), (None, before));
}

/// Two asks of one thread under one title, one item waiting on each. An
/// answer read and left lets go of its item as that turn ends, though the
/// other's, in the same words, waits unread; that one keeps its own.
#[test]
fn an_unread_answer_never_keeps_the_item_of_another_ask_of_its_title() {
    for waits in WAITS {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let ((read, first), (unread, second)) = (l.asked(&asker, waits), l.asked(&asker, waits));
        assert!(first != second && l.w.ask(&first).title == l.w.ask(&second).title, "{waits:?}: the premise");
        answers(&mut l.w, &first);
        l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let taken = thread_row(&l.w, &asker).queued[0].id.clone();
        l.w.pass(SECOND);
        answers(&mut l.w, &second);
        l.w.hub(Command::HubQueuedSent(QueuedOne { thread: asker.clone(), message: taken })).unwrap();
        assert_eq!(told(&l.w, &asker).len(), 1, "{waits:?}: the premise: the second alone waits");
        for item in [&read, &unread] {
            assert_eq!(l.w.item(item).placing.as_ref(), Some(&asker), "{waits:?}: the premise");
        }

        let before = check_ins(&l.w, &project).len();
        end(&mut l.w, &asker, HowEnded::Completed);
        assert_ne!(l.w.item(&read).placing.as_ref(), Some(&asker), "{waits:?}: read, and left");
        assert_eq!(l.w.item(&unread).placing.as_ref(), Some(&asker), "{waits:?}: not read yet");
        let opened = &check_ins(&l.w, &project)[before..];
        assert_eq!(opened.len(), 1, "{waits:?}: a check-in for the one left");
        let text = told(&l.w, &opened[0].id).join("\n");
        assert!(text.contains(read.as_str()) && !text.contains(unread.as_str()), "{waits:?}: {text}");
    }
}

/// So too the other way round: whichever of the two was read before, one
/// whose answer waits stays its asker's, and both do while neither is read,
/// in one message or put back in two.
#[test]
fn an_unread_answer_keeps_its_item_whatever_its_title() {
    for (case, read_first, put_back) in [("the first read long ago", true, false), ("neither read", false, false), ("both steered and put back", false, true)] {
        let mut l = Launch::new();
        let project = l.project.clone();
        let asker = l.coordinator();
        let ((one, first), (two, second)) = (l.asked(&asker, Waits::Waked), l.asked(&asker, Waits::Waked));
        if put_back {
            begin(&mut l.w, &asker);
        }
        let mut said = Vec::new();
        for ask in [&first, &second] {
            let steered = events_of(&answers(&mut l.w, ask).events, EventKind::ThreadSteered).iter().map(|e| e.detail["text"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
            assert_eq!(steered.len(), usize::from(put_back), "{case}: the premise");
            said.extend(steered);
            if read_first && ask == &first {
                turn(&mut l.w, &asker);
                settle(&mut l.w, &project);
            }
            l.w.pass(SECOND);
        }
        for text in said {
            l.w.hub(command("hub.steer_folded", json!({ "thread": asker, "text": text, "by": Actor::Hub }))).unwrap();
        }
        if put_back {
            end(&mut l.w, &asker, HowEnded::Completed);
        }
        let before = check_ins(&l.w, &project).len();
        l.slot_freed();
        assert_eq!(l.w.item(&two).placing.as_ref(), Some(&asker), "{case}");
        assert_eq!(l.w.item(&one).placing.as_ref() == Some(&asker), !read_first, "{case}");
        if !read_first {
            assert_eq!(check_ins(&l.w, &project).len(), before, "{case}: nobody else is woken");
        }
    }
}

/// An answer its asker was never told by the hub (its own node handed it, to
/// a question its harness asked) keeps no item: what waits unread under that
/// title is another ask's. The item goes as the turn that read the answer it
/// was told ends.
#[test]
fn an_answer_the_asker_was_never_told_keeps_no_item() {
    let mut l = Launch::new();
    let project = l.project.clone();
    let asker = l.coordinator();
    let (item, told_of) = l.asked(&asker, Waits::Waked);
    let Actor::Member { member } = l.w.member() else { panic!("the member") };
    let ink = json!({ "thread": asker, "title": "Which ink?", "to": member, "context": "Its harness asks in the middle of a turn: a test fixture.", "parts": [{
        "id": "p1", "kind": "choice", "question": "Which ink?", "options": [
            { "id": "matte", "label": "Matte", "consequence": "It prints matte." },
            { "id": "gloss", "label": "Gloss", "consequence": "It prints gloss." },
        ]
    }] });
    let handed = match l.w.hub(command("ask.raise", ink)).unwrap().output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("nothing asked: {other:?}"),
    };
    assert_eq!(l.w.ask(&handed).from, AskFrom::Harness, "the premise");
    l.waits_on(&item, &handed, Waits::Waked);
    let sibling = asks(&mut l.w, &asker, json!({ "title": "Which ink?" }));
    answers(&mut l.w, &handed);
    assert!(told(&l.w, &asker).is_empty(), "the premise: its node hands it");
    settle(&mut l.w, &project);
    l.w.pass(HOUR);

    answers(&mut l.w, &told_of);
    assert_eq!(l.w.item(&item).placing.as_ref(), Some(&asker), "the premise: left to it");
    l.w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let taken = thread_row(&l.w, &asker).queued[0].id.clone();
    l.w.pass(SECOND);
    answers(&mut l.w, &sibling);
    l.w.hub(Command::HubQueuedSent(QueuedOne { thread: asker.clone(), message: taken })).unwrap();
    let waiting = told(&l.w, &asker);
    assert!(waiting.len() == 1 && waiting[0].contains("your ask \u{201c}Which ink?\u{201d}"), "the premise: the sibling's alone waits: {waiting:?}");

    let before = check_ins(&l.w, &project).len();
    end(&mut l.w, &asker, HowEnded::Completed);
    assert_ne!(l.w.item(&item).placing.as_ref(), Some(&asker), "read, and left");
    let opened = &check_ins(&l.w, &project)[before..];
    assert_eq!(opened.len(), 1, "a check-in for it");
    assert!(told(&l.w, &opened[0].id).join("\n").contains(item.as_str()));
}

impl Launch {
    fn readied(&self) -> Vec<ItemId> {
        project_row(&self.w, &self.project).micro_check_in_marks.readied
    }

    /// The item's own hidden worker, the item its to place.
    fn own_worker(&self, item: &ItemId) -> ThreadId {
        let own = check_ins(&self.w, &self.project).into_iter().rev().find(|t| t.origin.hub_scope() == Some(&ReactionScope::Item { item: item.clone() })).expect("its worker");
        assert_eq!(self.w.item(item).placing.as_ref(), Some(&own.id), "the premise: its to place");
        own.id
    }

    /// Past the last check-in's window a slot frees, twice: how many
    /// check-ins of the project's that opened for `item`.
    fn looked_at_again(&mut self, item: &ItemId) -> usize {
        let project = self.project.clone();
        let before = check_ins(&self.w, &project).len();
        for _ in 0..2 {
            self.w.pass(EVENT_COALESCE_MS);
            self.slot_freed();
            self.w.tick();
            for opened in check_ins(&self.w, &project).into_iter().skip(before).filter(|t| t.state != ThreadState::Archived && !t.queued.is_empty()) {
                assert!(told(&self.w, &opened.id).join("\n").contains(item.as_str()), "opened for it");
            }
            settle(&mut self.w, &project);
        }
        assert!(project_row(&self.w, &project).check_in_ledger.holds.iter().any(|h| h.item == *item), "its hold is Hive's to judge");
        check_ins(&self.w, &project).len() - before
    }
}

/// An item the ledger holds whose answer came, its asker gone, goes to its
/// own hidden worker, and stays news while that worker is on it, though a
/// check-in opens for other work. Looked at and left, it is news no more;
/// where the worker never got to it, however it went, the next check-in is
/// still opened for it, once.
#[test]
fn what_its_own_worker_left_is_looked_at_again_only_if_that_worker_failed() {
    type Case = (&'static str, usize, fn(&mut Launch, &ThreadId));
    let cases: [Case; 5] = [
        ("looked at, and left", 0, |l, own| drop(turn(&mut l.w, own))),
        ("failed", 1, |l, own| {
            begin(&mut l.w, own);
            end(&mut l.w, own, HowEnded::Failed);
        }),
        ("cut short", 1, |l, own| {
            begin(&mut l.w, own);
            end(&mut l.w, own, HowEnded::Interrupted);
        }),
        ("archived before its turn", 1, |l, own| {
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": own })));
        }),
        ("never given a turn", 1, |_, _| {}),
    ];
    for (goes, again, go) in cases {
        for meanwhile in [false, true] {
            let case = format!("{goes}, a check-in meanwhile: {meanwhile}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let asker = l.coordinator();
            let item = l.waiting(&["Post the kit"]).remove(0);
            let other = meanwhile.then(|| l.waiting(&["Fold the kit"]).remove(0));
            let ask = asks(&mut l.w, &asker, json!({}));
            l.waits_on(&item, &ask, Waits::Waked);
            turn(&mut l.w, &asker);
            l.w.pass(HOUR);
            l.hold(&item, None);
            answers(&mut l.w, &ask);
            l.w.ok(l.w.member(), command("thread.archive", json!({ "thread": asker })));
            let own = l.own_worker(&item);
            assert_eq!(l.readied(), vec![item.clone()], "{case}: the premise");
            if let Some(other) = &other {
                let before = check_ins(&l.w, &project).len();
                l.slot_freed();
                assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: the premise: one for the other");
                let check_in = project_row(&l.w, &project).check_in.unwrap();
                assert!(!told(&l.w, &check_in).join("\n").contains(item.as_str()), "{case}: the premise: not shown it");
                turn(&mut l.w, &check_in);
                l.worker_on(other);
                assert_eq!(l.readied(), vec![item.clone()], "{case}: news still");
            }
            go(&mut l, &own);
            assert_eq!(l.readied().len(), again, "{case}");
            if goes == "never given a turn" {
                // Past its grace, it is anyone's again.
                l.w.pass(EVENT_COALESCE_MS);
                let before = check_ins(&l.w, &project).len();
                l.slot_freed();
                assert_eq!(check_ins(&l.w, &project).len(), before + 1, "{case}: a check-in for it");
                assert!(l.readied().is_empty(), "{case}: taken in by it");
                continue;
            }
            assert_eq!(l.looked_at_again(&item), again, "{case}");
            assert!(l.readied().is_empty(), "{case}");
        }
    }
}

/// An item's own worker takes in only the news it heard: the answer it was
/// told itself, never what a routine's run brought about as it was at work,
/// which went to the project's check-in alone (invariant 9).
#[test]
fn an_items_own_worker_takes_in_only_the_news_it_heard() {
    for heard in [true, false] {
        let mut l = Launch::new();
        let member = l.w.member();
        let mut file = item_under(&l.outcome, "The printer");
        file.holder = Some(Holder::Agent { role: None });
        file.auto_dispatch = Some(false);
        let printer = l.w.file(member.clone(), file).0;
        let (_, run) = routine_thread(&mut l);
        l.w.ok(World::agent(&run), Command::ItemClaim(ItemClaim { item: printer.clone(), thread: None, lease: 50 * HOUR }));
        let project = l.project.clone();
        settle(&mut l.w, &project);
        l.w.pass(HOUR);
        let item = l.item(member.clone(), "Post the kit");
        let own = l.own_worker(&item);
        begin(&mut l.w, &own);
        l.hold(&item, None);
        if heard {
            let ask = asks(&mut l.w, &own, json!({}));
            l.waits_on(&item, &ask, Waits::Waked);
            answers(&mut l.w, &ask);
        } else {
            l.w.ok(member, Command::ItemWait(ItemWait { item: item.clone(), on: vec![waits_on_item(&printer)], replace: false }));
            let close = ItemClose { retention_sources: Default::default(), item: printer, proof: ProofOf::Manual { note: "free".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
            l.w.ok(World::agent(&run), Command::ItemClose(close));
        }
        l.w.tick();
        assert_eq!((l.readied(), l.own_worker(&item)), (vec![item.clone()], own.clone()), "heard {heard}: the premise");
        end(&mut l.w, &own, HowEnded::Completed);
        assert_eq!(l.readied().is_empty(), heard, "heard {heard}");
        assert_eq!(l.looked_at_again(&item), usize::from(!heard), "heard {heard}");
    }
}

/// What a routine's run brought about is the project's own check-in's to look
/// at. A worker opened for the item before that check-in, on an agent's
/// question, looks at it as well as any; on a question of a routine's run, its
/// turn is that run's, and the check-in still opens (invariant 9).
#[test]
fn a_worker_opened_on_a_routines_word_never_takes_in_the_projects_news() {
    for routines in [true, false] {
        let mut l = Launch::new();
        let (member, project, workhorse) = (l.w.member(), l.project.clone(), l.workhorse.clone());
        let mut file = item_under(&l.outcome, "The printer");
        file.holder = Some(Holder::Agent { role: None });
        file.auto_dispatch = Some(false);
        let printer = l.w.file(member.clone(), file).0;
        let (_, run) = routine_thread(&mut l);
        l.w.ok(World::agent(&run), Command::ItemClaim(ItemClaim { item: printer.clone(), thread: None, lease: 50 * HOUR }));
        // Its asker: a worker the run opened, or anyone's.
        let asker: ThreadId = if routines {
            let mut create = new_thread(Some(&project), "Asking worker");
            create.role = Some(workhorse);
            made(&l.w.ok(World::agent(&run), Command::ThreadCreate(create)))
        } else {
            l.w.thread_in(&project, &workhorse, "Asking worker")
        };
        let item = l.item(member.clone(), "Post the kit");
        let first = l.own_worker(&item);
        settle(&mut l.w, &project);
        l.w.ok(member.clone(), command("thread.archive", json!({ "thread": first })));
        l.w.pass(HOUR);
        l.hold(&item, None);
        l.w.ok(member, Command::ItemWait(ItemWait { item: item.clone(), on: vec![waits_on_item(&printer)], replace: false }));
        let close = ItemClose { retention_sources: Default::default(), item: printer, proof: ProofOf::Manual { note: "free".into() }, version: None, epoch: None, result: None, tags: Vec::new() };
        l.w.ok(World::agent(&run), Command::ItemClose(close));
        assert_eq!((l.readied(), l.w.item(&item).placing), (vec![item.clone()], None), "routine's {routines}: the premise: the project's news");

        let mut part = PartKind::Text.example();
        part["id"] = "p1".into();
        let question = json!({ "thread": asker, "item": item, "title": "Which envelope?", "blocking": false, "parts": [part], "context": "A worker asks its project's Hive about the item: a test fixture." });
        l.w.ok(World::agent(&asker), command("ask.raise", question));
        let own = l.own_worker(&item);
        assert!(own != first && thread_row(&l.w, &own).queued.iter().all(|m| m.from_routine.is_some() == routines), "routine's {routines}: the premise");
        turn(&mut l.w, &own);
        assert_eq!(l.w.item(&item).placing, None, "routine's {routines}: the premise: left");
        assert_eq!(l.readied().is_empty(), !routines, "routine's {routines}");
        assert_eq!(l.looked_at_again(&item), usize::from(routines), "routine's {routines}");
        assert!(l.readied().is_empty(), "routine's {routines}: once");
    }
}

/// The owner's assistant thread, which answers for him.
fn owners_assistant(w: &mut World) -> ThreadId {
    let plugin = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: plugin.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{plugin}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    }))
    .unwrap();
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(plugin.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    w.ok(w.member(), Command::ChannelAdd(line));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread")
}

/// An answer the owner's assistant gives on a routine's turn is that run's
/// word, though the item's own worker asked and is told it: the turn that
/// reads it takes in nothing for the project, whose check-in still opens
/// (invariant 9). The member's own answer that worker takes in.
#[test]
fn an_answer_given_on_a_routines_turn_is_never_taken_in_for_the_project() {
    for routines in [true, false] {
        let case = format!("on a routine's turn: {routines}");
        let mut l = Launch::new();
        let member = l.w.member();
        let assistant = owners_assistant(&mut l.w);
        let brief: RoutineId = made(&l.w.ok(
            member.clone(),
            command(
                "routine.create",
                json!({
                    "scope": { "kind": "workspace" }, "name": "Morning brief", "when": { "kind": "manual" },
                    "does": { "kind": "turn", "text": "Look over what came in overnight.", "to": { "kind": "thread", "thread": assistant } }
                }),
            ),
        ));
        let item = l.item(member.clone(), "Post the kit");
        let own = l.own_worker(&item);
        begin(&mut l.w, &own);
        l.hold(&item, None);
        let ask = asks(&mut l.w, &own, json!({ "blocking": false }));
        // Its wait alone: a wake that a routine's answer fires is told to that
        // run's turn, and is no news of the project's.
        l.waits_on(&item, &ask, Waits::Alone);
        let answered = if routines {
            l.w.ok(member, command("routine.run_now", json!({ "routine": brief })));
            begin(&mut l.w, &assistant);
            assert_eq!(thread_row(&l.w, &assistant).turn_routine.as_ref(), Some(&brief), "{case}: the premise");
            l.w.ok(World::agent(&assistant), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["matte"] } })))
        } else {
            answers(&mut l.w, &ask)
        };
        assert_eq!(l.w.ask(&ask).state, AskState::Answered, "{case}: the premise");
        assert!(events_of(&answered.events, EventKind::ItemWaitResolved).iter().any(|e| e.detail["told"] == own.as_str()), "{case}: the premise: told it in that change: {:?}", answered.events);
        l.w.tick();
        assert_eq!((l.readied(), l.own_worker(&item)), (vec![item.clone()], own.clone()), "{case}: the premise: news, and its to place");

        end(&mut l.w, &own, HowEnded::Completed);
        if routines {
            let waiting = thread_row(&l.w, &own).queued;
            assert!(waiting.len() == 1 && waiting[0].from_routine.as_ref() == Some(&brief), "{case}: the premise: for a turn of its own: {waiting:?}");
            assert_eq!(l.readied(), vec![item.clone()], "{case}: unread");
            begin(&mut l.w, &own);
            assert_eq!(thread_row(&l.w, &own).turn_routine.as_ref(), Some(&brief), "{case}: the premise: that run's turn");
            end(&mut l.w, &own, HowEnded::Completed);
        }
        assert!(thread_row(&l.w, &own).queued.is_empty(), "{case}: the premise: read");
        assert_eq!(l.w.item(&item).placing, None, "{case}: the premise: left");
        assert_eq!(l.readied().is_empty(), !routines, "{case}");
        assert_eq!(l.looked_at_again(&item), usize::from(routines), "{case}");
        assert!(l.readied().is_empty(), "{case}: once");
    }
}

/// What a Hive thread had to place and the hub may start itself, the hub
/// starts as that thread goes, or once the claimed work beside it is done:
/// its pass comes first, so Hive is woken for neither.
#[test]
fn what_a_hive_thread_lets_go_of_is_started_before_anyone_is_woken_for_it() {
    type Case = (&'static str, fn(&mut Launch, &ThreadId) -> Applied);
    let cases: [Case; 3] = [
        ("moved away", |l, by| {
            let other = l.w.project("Autumn launch");
            l.w.ok(l.w.member(), command("thread.move", json!({ "thread": by, "project": other })))
        }),
        ("removed", |l, by| l.w.ok(l.w.member(), command("thread.remove", json!({ "thread": by })))),
        ("its queued turn dropped", |l, by| {
            // Cut short with its role full, its carry-on waits for room.
            let (hive, busy) = (l.hive.clone(), l.coordinator());
            begin(&mut l.w, &busy);
            l.w.ok(l.w.member(), command("role.update", json!({ "role": hive, "at_once": 1 })));
            let turn = thread_row(&l.w, by).turn.expect("its turn");
            l.w.hub(Command::HubTurnCut(TurnCut { thread: by.clone(), turn, reason: "its node went down".into() })).unwrap();
            assert_eq!(thread_row(&l.w, by).state, ThreadState::Queued, "the premise");
            l.w.ok(l.w.member(), command("queue.cancel", json!({ "who": { "kind": "thread", "thread": by } })))
        }),
    ];
    for (goes, go) in cases {
        for beside in [false, true] {
            let case = format!("{goes}, beside claimed work: {beside}");
            let mut l = Launch::new();
            let project = l.project.clone();
            let footage = beside.then(|| {
                let mut file = item_under(&l.outcome, "Cut the film");
                file.holder = Some(Holder::Agent { role: Some(l.workhorse.clone()) });
                file.auto_dispatch = Some(false);
                file.paths = vec!["/srv/footage".into()];
                let film = l.w.file(l.w.member(), file).0;
                settle(&mut l.w, &project);
                (l.worker_on(&film), film)
            });
            let by = l.coordinator();
            begin(&mut l.w, &by);
            let mut file = item_under(&l.outcome, "Post the kit");
            file.holder = Some(Holder::Agent { role: Some(l.workhorse.clone()) });
            file.auto_dispatch = Some(true);
            file.paths = vec!["/srv/footage".into()];
            let item = l.w.file(World::agent(&by), file).0;
            let row = l.w.item(&item);
            assert_eq!((row.placing.as_ref(), row.claim.is_none()), (Some(&by), true), "{case}: the premise: its to place");
            let before = check_ins(&l.w, &project).len();
            let applied = go(&mut l, &by);
            assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{case}: {:?}", applied.events);
            assert_eq!((check_ins(&l.w, &project).len(), project_row(&l.w, &project).dispatch_pending), (before, false), "{case}: nobody is woken");
            if let Some((worker, film)) = footage {
                let row = l.w.item(&item);
                assert_eq!((row.placing, row.claim), (None, None), "{case}: the hub's, once the folder is free");
                l.release(&worker, &film);
                l.w.close(&film, "done");
            }
            let claim = l.w.item(&item).claim.unwrap_or_else(|| panic!("{case}: started: {:?}", applied.events));
            assert_eq!(thread_row(&l.w, &claim.thread).role.as_ref(), Some(&l.workhorse), "{case}");
        }
    }
}

/// What a thread is told as it rests on a cancelled wait, or a stopped one,
/// joins what waits there and is said as a message queued, once, so the hub
/// hears something new came for it. Joined where a turn is coming anyway, it
/// is not said.
#[test]
fn what_joins_a_notice_at_rest_is_said_as_queued() {
    for (what, rest) in &RESTS[2..] {
        let mut l = Launch::new();
        let asker = l.coordinator();
        l.rest(&asker);
        let ask = asks(&mut l.w, &asker, json!({}));
        rest(&mut l, &asker);
        let waiting = thread_row(&l.w, &asker).queued[0].id.clone();
        l.w.pass(SECOND);
        let answered = answers(&mut l.w, &ask);
        let row = thread_row(&l.w, &asker);
        assert_eq!((row.queued.len(), &row.queued[0].id), (1, &waiting), "{what}: the premise: joined");
        let said: Vec<_> = events_of(&answered.events, EventKind::ThreadMessageQueued).into_iter().filter(|e| e.row.id == asker.as_str()).collect();
        assert_eq!(said.len(), 1, "{what}: {:?}", answered.events);
        assert_eq!((&said[0].detail["message"], &said[0].detail["coalesced"]), (&json!(waiting), &json!(true)), "{what}");
    }
    let mut l = Launch::new();
    let asker = l.coordinator();
    l.rest(&asker);
    let (first, then) = (asks(&mut l.w, &asker, json!({ "title": "Which size?" })), asks(&mut l.w, &asker, json!({})));
    answers(&mut l.w, &first);
    let answered = answers(&mut l.w, &then);
    assert_eq!(told(&l.w, &asker).len(), 1, "the premise: joined");
    assert!(!events_of(&answered.events, EventKind::ThreadMessageQueued).iter().any(|e| e.row.id == asker.as_str()), "{:?}", answered.events);
}
