//! Auto-settle (`workspace.set_auto_settle`): off by default; once on, a
//! quiet Home thread or project discussion with nothing of its own open or
//! waiting is settled by the hub's sweep, and nothing else is.
//!
//! - the setting: off by default, checked from a minute to 365 days, and
//!   set again unchanged is skipped;
//! - which threads: Home threads and discussions, warm or asleep, settle
//!   once quiet for the whole inactivity, never before; pinned, running,
//!   queued, parked, waiting, snoozed, hidden, routine, Assistant, helper
//!   and task threads never do;
//! - a fresh window: brought back, its background work ended, or its snooze
//!   over, a thread waits the whole inactivity again;
//! - the four guards, each alone: while it stands the thread stays, and once
//!   it is cleared the thread settles;
//! - helpers: an active one holds its parent; finished, idle ones are
//!   settled with it, all the way down, and come back with it (Restore or
//!   a member's message to it; or alone,
//!   for a new task from it), never into an archived project nor from
//!   under one settled by hand;
//! - a settle that fails undoes only itself: the rest of the sweep and of
//!   the tick goes on.
//!
//! Some states and fields no command sets directly (a thread warm, pinned
//! by its body, a question put to it) are written into the record's file
//! here, as an upgraded or busy record would hold them.
//!
//! Run with `cargo test -p pill-record --test threads auto_settle::`.

use crate::common;

use std::path::PathBuf;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use rusqlite::Connection;
use serde_json::json;

/// Longer than the record's auto-settle cadence
/// (`DEFAULT_AUTO_SETTLE_SWEEP_MS`).
const SWEEP: Millis = pill_record::DEFAULT_AUTO_SETTLE_SWEEP_MS + 1_000;

struct Rec {
    w: World,
    path: PathBuf,
}

impl Rec {
    fn new(name: &str) -> Rec {
        let dir = std::env::temp_dir().join(format!("pill-auto-settle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        Rec { w, path }
    }

    /// Auto-settle on, after `after` of inactivity.
    fn on(name: &str, after: Millis) -> Rec {
        let mut r = Rec::new(name);
        let member = r.w.member();
        r.w.ok(member, set(Some(after)));
        r
    }

    fn raw(&self) -> Connection {
        Connection::open(&self.path).unwrap()
    }

    fn sql(&self, sql: &str, params: impl rusqlite::Params) {
        self.raw().execute(sql, params).unwrap();
    }

    /// Writes `value` (JSON) at `path` in the thread's body.
    fn set_json(&self, thread: &ThreadId, path: &str, value: serde_json::Value) {
        self.sql("UPDATE r_thread SET body = json_set(body, ?1, json(?2)) WHERE id = ?3", rusqlite::params![path, value.to_string(), thread.as_str()]);
    }

    fn set_state(&self, thread: &ThreadId, state: &str) {
        self.sql("UPDATE r_thread SET state = ?1, body = json_set(body, '$.state', ?1) WHERE id = ?2", rusqlite::params![state, thread.as_str()]);
    }

    /// A row of any kind gone, as if ended.
    fn gone(&self, table: &str, id: &str) {
        self.sql(&format!("UPDATE {table} SET gone = 1 WHERE id = ?1"), [id]);
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn settled(&self, thread: &ThreadId) -> bool {
        self.row(thread).state == ThreadState::Archived
    }

    /// The hub's tick at `at`, when the sweep runs.
    fn tick_at(&mut self, at: Millis) -> Vec<Event> {
        assert!(at >= self.w.now, "time only moves on");
        self.w.now = at;
        self.w.tick()
    }

    fn home(&mut self, title: &str) -> ThreadId {
        self.w.thread(None, title)
    }

    /// `thread` stays while the guard stands, and settles once it is cleared.
    fn guarded(&mut self, thread: &ThreadId, what: &str, clear: impl FnOnce(&mut Rec)) {
        let late = self.w.now.max(START) + 3 * HOUR;
        self.tick_at(late);
        assert!(!self.settled(thread), "{what}: settled while it stands");
        clear(self);
        let events = self.tick_at(late + SWEEP);
        assert!(self.settled(thread), "{what}: not settled once cleared: {:?}", self.row(thread).state);
        let archived = events_of(&events, EventKind::ThreadArchived);
        assert!(archived.iter().any(|e| e.row.id == thread.as_str() && e.detail["reason"] == "auto-settled after inactivity"), "{what}: {archived:?}");
    }

    /// Quiet for the whole inactivity from `at`, not before.
    fn fresh_from(&mut self, thread: &ThreadId, at: Millis, after: Millis, what: &str) {
        assert_eq!(self.row(thread).settle_after_at, Some(at), "{what}: a fresh window");
        self.tick_at(at + after - MINUTE);
        assert!(!self.settled(thread), "{what}: settled before a whole window");
        self.tick_at(at + after);
        assert!(self.settled(thread), "{what}: not settled after a whole window");
    }
}

fn set(after_ms: Option<Millis>) -> Command {
    Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms })
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

const CONTEXT: &str = "The supplier wrote this morning asking whether we accept the revised delivery terms; a yes lets the spring order ship this week.";

fn raise(thread: &ThreadId) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Accept the terms?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Approve.example()).unwrap()],
        together: false,
        brief: Brief { context: CONTEXT.into(), ..Brief::default() },
        blocks: Vec::new(),
    }
}

fn created_id(applied: &Applied) -> String {
    match &applied.output {
        Output::Created { row } => row.id.clone(),
        Output::Raised { ask } => ask.id.to_string(),
        other => panic!("nothing made: {other:?}"),
    }
}

// ---------------------------------------------------------------- setting

#[test]
fn auto_settle_is_off_by_default_and_settles_nothing() {
    let mut r = Rec::new("off");
    assert_eq!(workspace(&r.w).auto_settle_after_ms, None);
    // A record from before has no field: off.
    let mut old = serde_json::to_value(workspace(&r.w)).unwrap();
    assert!(old.get("auto_settle_after_ms").is_none(), "left out while off: {old}");
    old.as_object_mut().unwrap().remove("auto_settle_after_ms");
    assert_eq!(serde_json::from_value::<Workspace>(old).unwrap().auto_settle_after_ms, None);
    let t = r.home("Old notes");
    r.tick_at(START + 400 * DAY);
    assert!(!r.settled(&t));
}

#[test]
fn the_setting_is_a_minute_to_a_year_and_off_and_unchanged_is_skipped() {
    let mut r = Rec::new("setting");
    let member = r.w.member();
    for bad in [0, -1, 59_999, AUTO_SETTLE_MOST_MS + 1] {
        let refused = r.w.refused(member.clone(), set(Some(bad)));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad}: {refused:?}");
    }
    assert_eq!(workspace(&r.w).auto_settle_after_ms, None);
    let done = r.w.ok(member.clone(), set(Some(MINUTE)));
    assert_eq!(done.output, Output::Done);
    let said = events_of(&done.events, EventKind::WorkspaceAutoSettleSet);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["after_ms"], MINUTE);
    assert_eq!(workspace(&r.w).auto_settle_after_ms, Some(MINUTE));
    assert!(matches!(r.w.ok(member.clone(), set(Some(MINUTE))).output, Output::Skipped { .. }));
    r.w.ok(member.clone(), set(Some(AUTO_SETTLE_MOST_MS)));
    assert_eq!(workspace(&r.w).auto_settle_after_ms, Some(AUTO_SETTLE_MOST_MS));
    let off = r.w.ok(member.clone(), set(None));
    assert_eq!(off.output, Output::Done);
    assert_eq!(events_of(&off.events, EventKind::WorkspaceAutoSettleSet)[0].detail["after_ms"], serde_json::Value::Null);
    assert_eq!(workspace(&r.w).auto_settle_after_ms, None);
    assert!(matches!(r.w.ok(member, set(None)).output, Output::Skipped { .. }));
    // The hub's own command is the hub's alone.
    let t = r.home("Notes");
    assert!(r.w.send(r.w.member(), Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).is_err());
    assert!(r.w.send(World::agent(&t), Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).is_err());
}

/// `after_ms` is always said: left out or misspelt is refused, never read
/// as off; null is off.
#[test]
fn after_ms_must_be_said() {
    for wrong in [json!({}), json!({ "after": 3_600_000 })] {
        let read = serde_json::from_value::<SetAutoSettle>(wrong.clone());
        assert!(read.is_err(), "{wrong} read as {read:?}");
    }
    assert_eq!(serde_json::from_value::<SetAutoSettle>(json!({ "after_ms": null })).unwrap().after_ms, None);
    assert_eq!(serde_json::from_value::<SetAutoSettle>(json!({ "after_ms": 60_000 })).unwrap().after_ms, Some(60_000));
    let command = serde_json::from_value::<Command>(json!({ "name": "workspace.set_auto_settle", "args": {} }));
    assert!(command.is_err(), "{command:?}");
}

/// A thread's call to change it asks the member first, in plain words.
#[test]
fn a_threads_change_is_asked_of_the_member() {
    let mut r = Rec::new("asked");
    let t = r.home("Helper");
    let asked = r.w.ok(World::agent(&t), set(Some(6 * HOUR)));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    assert_eq!(ask.title, "Change when quiet threads are settled");
    assert_eq!(workspace(&r.w).auto_settle_after_ms, None, "not before his yes");
}

// ------------------------------------------------------------ happy path

#[test]
fn a_quiet_home_thread_settles_once_the_inactivity_has_passed_never_before() {
    let mut r = Rec::on("home", HOUR);
    let asleep = r.home("Asleep");
    let warm = r.home("Warm");
    r.set_state(&warm, "warm");
    r.tick_at(START + HOUR - MINUTE);
    assert!(!r.settled(&asleep) && !r.settled(&warm), "not before the hour");
    let events = r.tick_at(START + HOUR);
    assert!(r.settled(&asleep) && r.settled(&warm));
    let archived = events_of(&events, EventKind::ThreadArchived);
    assert_eq!(archived.len(), 2);
    for e in archived {
        assert_eq!(e.detail["by"], json!({ "kind": "hub" }));
        assert_eq!(e.detail["reason"], "auto-settled after inactivity");
    }
    // The manual command stays the member's or an agent's: never the hub's.
    let other = r.home("Other");
    assert!(matches!(r.w.hub(Command::ThreadArchive(OnThread { thread: other })), Err(Rejected::NotAllowed { .. })));
}

#[test]
fn its_last_piece_counts_from_when_it_came() {
    let mut r = Rec::on("last-at", HOUR);
    let t = r.home("Talked");
    r.set_json(&t, "$.last_at", json!(START + 30 * MINUTE));
    r.tick_at(START + HOUR + MINUTE);
    assert!(!r.settled(&t), "quiet only since its last piece");
    r.tick_at(START + 90 * MINUTE);
    assert!(r.settled(&t));
    assert_eq!(r.row(&t).last_at, Some(START + 30 * MINUTE), "its last piece stays as lists show it");
}

#[test]
fn a_projects_discussions_settle_and_its_task_threads_never() {
    let mut r = Rec::on("project", HOUR);
    let p = r.w.project("Spring launch");
    let hive = r.w.discussion(&p, "Plan the launch");
    let warm_hive = r.w.discussion(&p, "Pricing");
    r.set_state(&warm_hive, "warm");
    // No role yet: a discussion the hub has not named Hive's.
    let unnamed = r.w.discussion(&p, "Unnamed");
    r.sql("UPDATE r_thread SET role = NULL, body = json_remove(body, '$.role') WHERE id = ?1", [unnamed.as_str()]);
    let task = r.w.thread(Some(&p), "Build the page");
    // A member's own thread moved in from Home in a workspace role: a
    // discussion while it has no outcomes, a task once it has.
    let ws_role = r.w.role("Writer", |_| {});
    let moved = r.home("Moved in");
    let tasked = r.home("Moved in with work");
    let outcome = r.w.outcome(&p, "Launch");
    for t in [&moved, &tasked] {
        r.sql("UPDATE r_thread SET project = ?1, role = ?2 WHERE id = ?3", rusqlite::params![p.as_str(), ws_role.as_str(), t.as_str()]);
        r.set_json(t, "$.project", json!(p));
        r.set_json(t, "$.role", json!(ws_role));
    }
    r.set_json(&tasked, "$.outcomes", json!([outcome]));
    r.tick_at(START + 2 * HOUR);
    for t in [&hive, &warm_hive, &unnamed, &moved] {
        assert!(r.settled(t), "{:?} is a discussion", r.row(t).title);
    }
    for t in [&task, &tasked] {
        assert!(!r.settled(t), "{:?} is a task", r.row(t).title);
    }
}

// -------------------------------------------------- fresh windows

#[test]
fn a_thread_brought_back_waits_the_whole_inactivity_again() {
    let mut r = Rec::on("restore", HOUR);
    let t = r.home("Old");
    r.tick_at(START + 5 * DAY);
    assert!(r.settled(&t));
    let back_at = r.w.now + MINUTE;
    r.w.now = back_at;
    let member = r.w.member();
    r.w.ok(member, Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    assert_eq!(r.row(&t).settle_after_at, Some(back_at));
    assert_eq!(r.row(&t).last_at, None, "its last piece is not moved");
    r.tick_at(back_at + SWEEP);
    assert!(!r.settled(&t), "not again on the next tick");
    r.tick_at(back_at + HOUR - MINUTE);
    assert!(!r.settled(&t));
    r.tick_at(back_at + HOUR);
    assert!(r.settled(&t), "settled once quiet for the whole inactivity again");
}

#[test]
fn a_snoozed_thread_waits_and_then_the_whole_inactivity_after_its_snooze() {
    let mut r = Rec::on("snooze", HOUR);
    let t = r.home("Later");
    let until = START + 2 * HOUR;
    r.w.ok(r.w.member(), Command::ThreadSnooze(ThreadSnooze { thread: t.clone(), until: Some(until) }));
    r.tick_at(START + 90 * MINUTE);
    assert!(!r.settled(&t), "snoozed now");
    r.tick_at(until + HOUR - MINUTE);
    assert!(!r.settled(&t), "its snooze ended under an hour ago");
    r.tick_at(until + HOUR);
    assert!(r.settled(&t));
}

#[test]
fn background_work_keeps_it_and_its_end_starts_a_fresh_window() {
    let mut r = Rec::on("holds-work", HOUR);
    let t = r.home("Long build");
    let held = r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert_eq!(events_of(&held.events, EventKind::ThreadHoldsWorkSet).len(), 1);
    assert!(r.row(&t).holds_work);
    assert!(matches!(r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap().output, Output::Skipped { .. }));
    r.tick_at(START + 5 * HOUR);
    assert!(!r.settled(&t), "its harness holds background work");
    let ended_at = r.w.now + MINUTE;
    r.w.now = ended_at;
    r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert!(!r.row(&t).holds_work);
    assert_eq!(r.row(&t).settle_after_at, Some(ended_at));
    r.tick_at(ended_at + SWEEP);
    assert!(!r.settled(&t), "not the moment its work ends");
    r.tick_at(ended_at + HOUR);
    assert!(r.settled(&t));
    assert!(!r.row(&t).holds_work);
    // Settled, word of background work is not taken; brought back, it is.
    assert!(matches!(r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap().output, Output::Skipped { .. }));
    // A thread the record does not have is skipped, not refused.
    let removed: ThreadId = "thr_01JD0000000000000000000099".parse().unwrap();
    assert!(matches!(r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: removed, holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap().output, Output::Skipped { .. }));
}

fn holds(r: &mut Rec, t: &ThreadId, holds_work: bool, drains: bool) -> Applied {
    r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work, drains, sandbox_provider: None, sandbox_workspace: None })).unwrap()
}

fn claim_on(r: &Rec, item: &ItemId) -> Claim {
    r.w.item(item).claim.expect("the premise: claimed")
}

/// An item under `outcome` any agent may hold, never started by the hub.
fn open_item(r: &mut Rec, outcome: &OutcomeId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    r.w.file(r.w.member(), file).0
}

/// Writes `value` (JSON) at `path` in the item's claim, as a check-in
/// leaves it.
fn set_claim_json(r: &Rec, item: &ItemId, path: &str, value: serde_json::Value) {
    r.sql("UPDATE r_item SET body = json_set(body, ?1, json(?2)) WHERE id = ?3", rusqlite::params![format!("$.claim.{path}"), value.to_string(), item.as_str()]);
}

/// `holds_work: true -> false` is activity on each claim its thread holds:
/// active from the work's end, its stalled count cleared, so the
/// check-in's idle clock (its nudge and idle reclaim) never counts the
/// hours the work ran; no watchdog lets a live claim of a thread that ran
/// go (only its lease lapsing, its own release or close, or a check-in's
/// reclaim does). Work starting, or only its draining changing, is not.
#[test]
fn background_works_end_is_activity_on_the_threads_claims() {
    let mut r = Rec::new("holds-work-claims");
    let p = r.w.project("Spring launch");
    // Nudged after 30 minutes idle, taken back after 40: shorter than the
    // work runs.
    let policy: Command = serde_json::from_value(json!({ "name": "project.set_check_in_policy", "args": { "project": p, "nudge_idle_mins": 30, "reclaim_idle_mins": 40 } })).unwrap();
    r.w.ok(r.w.member(), policy);
    let outcome = r.w.outcome(&p, "Launch");
    let t = r.w.thread(Some(&p), "Worker");
    let item = open_item(&mut r, &outcome, "Build the release");
    r.w.claim(&t, &item, 30 * DAY).unwrap();
    let claimed_at = r.w.now;
    assert_eq!(claim_on(&r, &item).active_at, Some(claimed_at));

    // Work starts: no activity.
    r.w.pass(MINUTE);
    assert!(matches!(holds(&mut r, &t, true, false).output, Output::Done));
    assert_eq!(claim_on(&r, &item).active_at, Some(claimed_at), "work starting is no activity");
    // Only its draining changes while it holds work: no activity.
    r.w.pass(5 * MINUTE);
    assert!(matches!(holds(&mut r, &t, true, true).output, Output::Done));
    assert!(r.row(&t).holds_work_drains);
    assert_eq!(claim_on(&r, &item).active_at, Some(claimed_at), "draining alone is no activity");
    assert!(matches!(holds(&mut r, &t, true, false).output, Output::Done));
    assert_eq!(claim_on(&r, &item).active_at, Some(claimed_at), "draining alone is no activity");

    // The work runs past every idle threshold; check-ins counted it stalled.
    set_claim_json(&r, &item, "idle_check_ins", json!(3));
    r.w.pass(45 * MINUTE);
    let ended_at = r.w.now;
    assert!(matches!(holds(&mut r, &t, false, false).output, Output::Done));
    let claim = claim_on(&r, &item);
    assert_eq!(claim.active_at, Some(ended_at), "active from the work's end");
    assert_eq!(claim.idle_check_ins, 0, "its stalled count cleared");
    assert_eq!(claim.nudged_at, None);
    assert_eq!(r.row(&t).settle_after_at, Some(ended_at), "and a fresh window");
    // The hub's next tick, before the turn the work ends in starts: past
    // both idle timers counted from the claim, yet neither nudged nor taken
    // back.
    let ticked = r.w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty(), "not nudged as the work ends");
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty(), "not taken back as the work ends");
    let kept = claim_on(&r, &item);
    assert_eq!((kept.thread.clone(), kept.nudged_at), (t.clone(), None), "still held, not nudged");

    // Said again unchanged: skipped, nothing moves.
    r.w.pass(MINUTE);
    assert!(matches!(holds(&mut r, &t, false, false).output, Output::Skipped { .. }));
    assert_eq!(claim_on(&r, &item).active_at, Some(ended_at));

    // Idle from the work's end, the check-in governs it as ever: nudged
    // once a whole nudge time has passed since then.
    r.tick_at(ended_at + 30 * MINUTE - MINUTE);
    assert_eq!(claim_on(&r, &item).nudged_at, None, "not before a whole nudge time");
    let ticked = r.tick_at(ended_at + 30 * MINUTE + MINUTE);
    assert_eq!(events_of(&ticked, EventKind::ItemClaimNudged).len(), 1, "nudged a whole nudge time after the work's end");
}

/// A nudged claim is left as it was when its thread's background work ends:
/// only the claim's own word on its item clears a nudge, so its idle clock
/// stays frozen. Its thread's fresh window still starts (`settle_after_at`),
/// holding a failed turn's reclaim off for its hand-off grace; no watchdog
/// lets the live claim go (only its lease lapsing, its own release or
/// close, or a check-in's reclaim).
#[test]
fn background_works_end_never_resets_a_nudged_claim() {
    let mut r = Rec::new("holds-work-nudged");
    let p = r.w.project("Spring launch");
    let outcome = r.w.outcome(&p, "Launch");
    let t = r.w.thread(Some(&p), "Worker");
    let item = open_item(&mut r, &outcome, "Build the release");
    r.w.claim(&t, &item, 30 * DAY).unwrap();
    let claimed_at = r.w.now;
    r.w.pass(40 * MINUTE);
    let nudged_at = r.w.now;
    set_claim_json(&r, &item, "nudged_at", json!(nudged_at));
    set_claim_json(&r, &item, "idle_check_ins", json!(2));
    holds(&mut r, &t, true, false);
    r.w.pass(30 * MINUTE);
    let ended_at = r.w.now;
    holds(&mut r, &t, false, false);
    let claim = claim_on(&r, &item);
    assert_eq!(claim.nudged_at, Some(nudged_at), "the nudge stands");
    assert_eq!(claim.active_at, Some(claimed_at), "its idle clock stays frozen");
    assert_eq!(claim.idle_check_ins, 2, "its stalled count stays");
    assert_eq!(r.row(&t).settle_after_at, Some(ended_at), "the fresh window still starts");
}

/// The end of background work of one of the assistant's conversations is
/// no word on a project's item, nor is a thread's on an item it no longer
/// sees across a sealed wall.
#[test]
fn background_works_end_crosses_no_wall_and_no_private_conversation() {
    let mut r = Rec::new("holds-work-walls");
    let open = r.w.project("Spring launch");
    let open_work = r.w.outcome(&open, "Launch");
    let sealed = r.w.project("Client A");
    let sealed_work = r.w.outcome(&sealed, "Client work");
    let vault: CompartmentId = made(&r.w.ok(r.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    r.w.ok(r.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(vault) }));

    // A Home thread on open work, its item then moved behind the sealed wall.
    let home = r.home("Home, sealed work");
    let away = open_item(&mut r, &open_work, "Goes sealed");
    r.w.claim(&home, &away, 30 * DAY).unwrap();
    let move_to: Command = serde_json::from_value(json!({ "name": "item.move", "args": { "item": away, "outcome": sealed_work } })).unwrap();
    r.w.ok(r.w.member(), move_to);
    assert_eq!(r.w.item(&away).outcome.as_ref(), Some(&sealed_work), "the premise: moved");
    assert_eq!(claim_on(&r, &away).thread, home, "the premise: its claim kept");

    // The owner's assistant on open work.
    let owners = owners_assistant(&mut r.w);
    let theirs = open_item(&mut r, &open_work, "Book the van");
    r.w.claim(&owners, &theirs, 30 * DAY).unwrap();
    assert_eq!(claim_on(&r, &theirs).thread, owners, "the premise: the assistant's claim");

    let before = [(home.clone(), away.clone(), claim_on(&r, &away)), (owners.clone(), theirs.clone(), claim_on(&r, &theirs))];
    for (thread, _, _) in &before {
        assert!(matches!(holds(&mut r, thread, true, false).output, Output::Done), "{thread}: its work starts");
    }
    r.w.pass(45 * MINUTE);
    for (thread, item, claim) in &before {
        assert!(matches!(holds(&mut r, thread, false, false).output, Output::Done), "{thread}: its work ends");
        assert!(!r.row(thread).holds_work);
        assert_eq!(r.row(thread).settle_after_at, Some(r.w.now), "{thread}: a fresh window, so its end was taken");
        assert_eq!(&claim_on(&r, item), claim, "{item}: left as it was");
    }
}

#[test]
fn a_settled_threads_background_work_is_cleared_with_it() {
    let mut r = Rec::new("archive-clears");
    let t = r.home("Done");
    r.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    r.w.ok(r.w.member(), Command::ThreadArchive(OnThread { thread: t.clone() }));
    assert!(!r.row(&t).holds_work);
    r.w.ok(r.w.member(), Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    assert!(!r.row(&t).holds_work);
}

// -------------------------------------------------------------- exclusions

#[test]
fn only_listed_idle_threads_settle() {
    let mut r = Rec::on("exclusions", HOUR);
    let p = r.w.project("Spring launch");
    let pinned = r.home("Pinned");
    r.w.ok(r.w.member(), Command::ThreadPin(ThreadPin { thread: pinned.clone(), on: true }));
    let running = r.home("Running");
    r.set_state(&running, "running");
    let queued = r.home("Queued");
    r.set_state(&queued, "queued");
    let parked = r.home("Parked");
    r.set_state(&parked, "parked");
    let waiting = r.home("Has a message waiting");
    r.set_json(&waiting, "$.queued", json!([{ "id": "m1", "text": "hello", "by": { "kind": "member", "member": r.w.owner }, "at": START }]));
    let check_in = r.w.discussion(&p, "Hive check-in");
    r.set_json(&check_in, "$.origin", json!({ "kind": "hub", "why": "Hive check-in", "hidden": true }));
    let routine = r.home("A routine's run");
    r.set_json(&routine, "$.origin", json!({ "kind": "routine", "routine": "rtn_01JD0000000000000000000000", "listed": true }));
    let channel = r.home("A contact's conversation");
    r.set_json(&channel, "$.origin", json!({ "kind": "channel", "channel": "iMessage", "contact": "ctc_01JD0000000000000000000000" }));
    let tagged = r.home("Tagged for a contact");
    r.set_json(
        &tagged,
        "$.assistant",
        json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000000", "contact_name": "Noor", "contact_tier": "trusted", "line": "iMessage" }),
    );
    let assistant = r.home("The assistant thread");
    r.sql("UPDATE r_workspace SET body = json_set(body, '$.assistant_thread', ?1)", [assistant.as_str()]);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    let task = r.w.thread(Some(&p), "Task");
    let plain = r.home("Plain");
    r.tick_at(START + 30 * DAY);
    for t in [&pinned, &running, &queued, &parked, &waiting, &check_in, &routine, &channel, &tagged, &assistant, &task] {
        assert!(!r.settled(t), "{:?} settled", r.row(t).title);
    }
    assert!(r.settled(&plain));
    // An idle helper holds nothing: its parent settles, and it goes too.
    assert!(r.settled(&parent), "an idle helper does not hold its parent");
}

/// The member's `Don't auto settle` (`thread.set_auto_settle`): the sweep
/// passes it by however long it is quiet; it is still settled by hand and
/// keeps the choice when brought back; let settle again, it waits a whole
/// window from then. `false` is left out of the row's JSON.
#[test]
fn dont_auto_settle_keeps_it_until_let_settle_again() {
    let mut r = Rec::on("no-auto-settle", HOUR);
    let kept = r.home("Kept open");
    let by_hand = r.home("Settled by hand");
    let plain = r.home("Plain");
    let off = |t: &ThreadId| Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: t.clone(), auto_settle: false });
    let on = |t: &ThreadId| Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: t.clone(), auto_settle: true });
    assert!(serde_json::to_value(r.row(&kept)).unwrap().get("no_auto_settle").is_none(), "false is left out");
    r.w.ok(r.w.member(), off(&kept));
    r.w.ok(r.w.member(), off(&by_hand));
    assert!(r.row(&kept).no_auto_settle);
    assert_eq!(serde_json::to_value(r.row(&kept)).unwrap()["no_auto_settle"], json!(true));
    // Kept out: no fresh window is given for it.
    assert_eq!(r.row(&kept).settle_after_at, None);

    r.tick_at(START + 30 * DAY);
    assert!(!r.settled(&kept), "kept out of auto-settle");
    assert!(!r.settled(&by_hand), "kept out of auto-settle");
    assert!(r.settled(&plain), "a plain thread still settles");

    // Settled by hand all the same, and brought back with the choice kept.
    r.w.ok(r.w.member(), Command::ThreadArchive(OnThread { thread: by_hand.clone() }));
    assert!(r.settled(&by_hand));
    r.w.ok(r.w.member(), Command::ThreadUnarchive(OnThread { thread: by_hand.clone() }));
    assert!(r.row(&by_hand).no_auto_settle, "brought back, it keeps Don't auto settle");
    r.tick_at(START + 60 * DAY);
    assert!(!r.settled(&by_hand), "brought back, still kept out");

    // Let settle again after a long quiet: a whole window from then, not at once.
    let at = r.w.now + MINUTE;
    r.w.now = at;
    r.w.ok(r.w.member(), on(&kept));
    assert!(!r.row(&kept).no_auto_settle);
    assert!(serde_json::to_value(r.row(&kept)).unwrap().get("no_auto_settle").is_none(), "false is left out again");
    r.fresh_from(&kept, at, HOUR, "let settle again");

    // Allowed already: nothing moves.
    let t = r.home("Never kept");
    let before = r.row(&t).settle_after_at;
    r.w.ok(r.w.member(), on(&t));
    assert_eq!(r.row(&t).settle_after_at, before, "no window for one never kept out");
}

// ------------------------------------------------------------- the guards

#[test]
fn guard_a_open_asks_keep_it() {
    // Raised on it.
    let mut r = Rec::on("ask-on", HOUR);
    let t = r.home("Asking");
    let ask = created_id(&r.w.ok(World::agent(&t), Command::AskRaise(raise(&t))));
    r.guarded(&t, "an open ask on it", |r| r.gone("r_ask", &ask));

    // Put to it to answer (`for_hive`).
    let mut r = Rec::on("ask-for-hive", HOUR);
    let t = r.home("Answering");
    let other = r.home("Asker");
    let ask = created_id(&r.w.ok(World::agent(&other), Command::AskRaise(raise(&other))));
    r.sql("UPDATE r_ask SET body = json_set(body, '$.for_hive', ?1) WHERE id = ?2", [t.as_str(), ask.as_str()]);
    // The asker itself is held by its own ask: only `t` is watched here.
    r.guarded(&t, "an open ask put to it", |r| r.gone("r_ask", &ask));

    // The ask it was opened to discuss.
    let mut r = Rec::on("ask-discussed", HOUR);
    let t = r.home("Discussing");
    let other = r.home("Raiser");
    let ask = created_id(&r.w.ok(World::agent(&other), Command::AskRaise(raise(&other))));
    r.set_json(&t, "$.ask", json!(ask));
    r.guarded(&t, "the open ask it discusses", |r| {
        r.sql("UPDATE r_ask SET state = 'withdrawn', body = json_set(body, '$.state', 'withdrawn') WHERE id = ?1", [ask.as_str()]);
    });
}

#[test]
fn guard_b_background_work_a_wait_and_jobs_keep_it() {
    // Its harness's background work.
    let mut r = Rec::on("holds", HOUR);
    let t = r.home("Holding");
    r.set_json(&t, "$.holds_work", json!(true));
    r.guarded(&t, "background work", |r| r.set_json(&t, "$.holds_work", json!(false)));

    // A blocking wait on a peer.
    let mut r = Rec::on("waiting-on", HOUR);
    let t = r.home("Waiting");
    let peer = r.home("Peer");
    r.set_json(&t, "$.waiting_on", json!({ "question": "q1", "thread": peer, "until": START + 30 * DAY }));
    r.guarded(&t, "a blocking wait", |r| {
        r.sql("UPDATE r_thread SET body = json_remove(body, '$.waiting_on') WHERE id = ?1", [t.as_str()]);
    });

    // A job queued, then running.
    for (name, running) in [("job-queued", false), ("job-running", true)] {
        let mut r = Rec::on(name, HOUR);
        let t = r.home("Building");
        let job = created_id(&r.w.ok(r.w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })));
        let jid = JobId::parse(&job).unwrap();
        if running {
            r.w.hub(Command::HubJobState(JobStateSet { job: jid.clone(), state: JobState::Running, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
        }
        r.guarded(&t, name, |r| {
            r.w.hub(Command::HubJobState(JobStateSet { job: jid, state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
        });
    }

    // A job of another thread whose end would wake it (`notify_thread`):
    // settled, it would never be told.
    let mut r = Rec::on("job-wakes-it", HOUR);
    let t = r.home("Waiting on a build");
    let other = r.home("Building elsewhere");
    let job = created_id(&r.w.ok(r.w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: other.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })));
    r.sql("UPDATE r_job SET body = json_set(body, '$.notify_on_end', json('true'), '$.notify_thread', ?1) WHERE id = ?2", rusqlite::params![t.as_str(), job.as_str()]);
    r.guarded(&t, "a job whose end wakes it", |r| r.gone("r_job", &job));
}

#[test]
fn guard_c_helpers_peers_and_claims_keep_it() {
    // Helpers it waits on, still to go on: a wait on one that is not, or is
    // no helper of its, is let go of on the tick
    // (`run::sweep_settled_helpers`). One at work keeps it by itself too;
    // one at rest, its turn cut short for now, only as it is waited on.
    for running in [true, false] {
        let mut r = Rec::on(&format!("waits-on-helpers-{running}"), HOUR);
        let t = r.home("Waiting on helpers");
        let helper = r.home("Its helper");
        r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
        if running {
            r.set_state(&helper, "running");
        } else {
            r.set_json(&helper, "$.last_turn", json!({ "turn": "trn_01JD0000000000000000000077", "how": "interrupted", "at": START }));
        }
        r.set_json(&t, "$.waits_on_helpers", json!([helper]));
        r.guarded(&t, "helpers it waits on", |r| {
            r.set_json(&t, "$.waits_on_helpers", json!([]));
            if running {
                r.set_state(&helper, "warm");
            }
        });
    }

    // A helper of its own still at work: running, holding background work,
    // or held itself (a wake of its own).
    for (name, busy) in [("helper-running", "running"), ("helper-holds", "holds"), ("helper-held", "wake")] {
        let mut r = Rec::on(name, HOUR);
        let t = r.home("Parent");
        let helper = r.home("Helper");
        r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
        let wake = match busy {
            "running" => {
                r.set_state(&helper, "running");
                None
            }
            "holds" => {
                r.set_json(&helper, "$.holds_work", json!(true));
                None
            }
            _ => Some(created_id(&r.w.ok(World::agent(&helper), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: helper.clone() }, due_at: Some(START + 30 * DAY), event: None })))),
        };
        r.guarded(&t, name, |r| match busy {
            "running" => r.set_state(&helper, "warm"),
            "holds" => r.set_json(&helper, "$.holds_work", json!(false)),
            _ => r.gone("r_wake", wake.as_deref().unwrap()),
        });
        // Idle once its work ended, it went with its parent.
        assert!(r.settled(&helper), "{name}: the idle helper settled with its parent");
    }

    // A question put to it.
    let mut r = Rec::on("peer-in", HOUR);
    let t = r.home("Asked");
    let asker = r.home("Asker");
    r.set_json(&t, "$.peer_questions", json!([{ "id": "pq1", "from": asker, "text": "Which port?", "at": START }]));
    r.guarded(&t, "a question put to it", |r| r.set_json(&t, "$.peer_questions", json!([])));

    // A question it put to a peer, still open there.
    let mut r = Rec::on("peer-out", HOUR);
    let t = r.home("Asker");
    let peer = r.home("Peer");
    r.set_json(&peer, "$.peer_questions", json!([{ "id": "pq2", "from": t, "text": "Which port?", "at": START }]));
    r.set_json(&peer, "$.pinned", json!(true));
    r.guarded(&t, "a question it put", |r| r.set_json(&peer, "$.peer_questions", json!([])));

    // An item it claims.
    let mut r = Rec::on("item-claim", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Claimer");
    let outcome = r.w.outcome(&p, "Launch");
    let (item, _) = r.w.file(r.w.member(), item_under(&outcome, "Write the copy"));
    r.w.claim(&t, &item, 30 * DAY).unwrap();
    r.sql("UPDATE r_item SET lease_until = ?1 WHERE id = ?2", rusqlite::params![START + 400 * DAY, item.as_str()]);
    r.guarded(&t, "an item it claims", |r| {
        r.sql("UPDATE r_item SET claim_thread = NULL WHERE id = ?1", [item.as_str()]);
    });

    // A board task it claims.
    let mut r = Rec::on("board-claim", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Claimer");
    let task = BoardTaskCreate { id: None, project: Some(p.clone()), channel: "dev/hub".into(), task: BoardTaskSpec { text: "Do the thing".into(), ..BoardTaskSpec::default() }, retention_sources: Vec::new() };
    let seq = match r.w.ok(r.w.member(), Command::BoardTaskCreate(task)).output {
        Output::Board { board } => board.seq.unwrap(),
        other => panic!("{other:?}"),
    };
    r.w.ok(World::agent(&t), Command::BoardTaskClaim(BoardTaskClaim { seq: Some(seq), ..BoardTaskClaim::default() }));
    r.sql("UPDATE r_board_claim SET until = ?1 WHERE holder = ?2", rusqlite::params![START + 400 * DAY, t.as_str()]);
    r.guarded(&t, "a board task it claims", |r| {
        r.sql("UPDATE r_board_claim SET state = 'released' WHERE holder = ?1", [t.as_str()]);
    });
}

#[test]
fn guard_d_what_would_wake_it_keeps_it() {
    // A board watch.
    let mut r = Rec::on("watch", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Watcher");
    r.w.ok(World::agent(&t), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }));
    r.guarded(&t, "a board watch", |r| r.sql("UPDATE r_board_watch SET gone = 1 WHERE thread = ?1", [t.as_str()]));

    // A board schedule.
    let mut r = Rec::on("schedule", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Scheduler");
    r.w.ok(World::agent(&t), Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Check in".into(), in_secs: Some(30 * 24 * 3600), ..BoardScheduleArgs::default() }));
    r.guarded(&t, "a board schedule", |r| r.sql("UPDATE r_board_schedule SET state = 'canceled' WHERE by = ?1", [t.as_str()]));

    // A wake at a time, and one on an event.
    for (name, due_at, event) in [("wake-time", Some(START + 30 * DAY), None), ("wake-event", None, Some("deploy.done".to_owned()))] {
        let mut r = Rec::on(name, HOUR);
        let t = r.home("Woken");
        let wake = created_id(&r.w.ok(World::agent(&t), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: t.clone() }, due_at, event })));
        r.guarded(&t, name, |r| r.gone("r_wake", &wake));
    }

    // A subscription on it, and one it made.
    let mut r = Rec::on("subscribed-on", HOUR);
    let t = r.home("Watched");
    let sub = created_id(&r.w.ok(
        r.w.member(),
        Command::AssistantSubscriptionUpsert(SubscriptionUpsert { id: None, target: SubTarget::Thread { thread: t.clone() }, note: "Tell me when it ends".into(), on: true }),
    ));
    r.guarded(&t, "a subscription on it", |r| {
        r.sql("UPDATE r_subscription SET body = json_set(body, '$.on', json('false')) WHERE id = ?1", [sub.as_str()]);
    });

    let mut r = Rec::on("subscribed-by", HOUR);
    let t = r.home("Subscriber");
    let sub = created_id(&r.w.ok(r.w.member(), Command::AssistantSubscriptionUpsert(SubscriptionUpsert { id: None, target: SubTarget::NeedsYou, note: "Needs you".into(), on: true })));
    r.sql("UPDATE r_subscription SET body = json_set(body, '$.by', json(?1)) WHERE id = ?2", [json!({ "kind": "thread", "thread": t }).to_string(), sub.clone()]);
    r.guarded(&t, "a subscription it made", |r| r.gone("r_subscription", &sub));

    // A routine that is on and runs in it.
    let mut r = Rec::on("routine", HOUR);
    let t = r.home("Kept by a routine");
    let routine = created_id(&r.w.ok(
        r.w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Morning brief".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Sum up the night.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    let rid = RoutineId::parse(&routine).unwrap();
    assert_eq!(r.w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().state, RoutineState::On);
    r.sql("UPDATE r_routine SET body = json_set(body, '$.last_thread', ?1) WHERE id = ?2", [t.as_str(), routine.as_str()]);
    r.guarded(&t, "a routine that runs in it", |r| {
        let member = r.w.member();
        r.w.ok(member, Command::RoutineTurnOff(OnRoutine { routine: rid }));
    });
}

/// One sweep settles at most fifty; the rest follow on the next.
#[test]
fn a_sweep_settles_fifty_at_most_and_the_next_the_rest() {
    let mut r = Rec::on("bounded", HOUR);
    let threads: Vec<ThreadId> = (0..60).map(|i| r.home(&format!("Thread {i}"))).collect();
    r.tick_at(START + 2 * HOUR);
    assert_eq!(threads.iter().filter(|t| r.settled(t)).count(), 50);
    r.tick_at(START + 2 * HOUR + SWEEP);
    assert_eq!(threads.iter().filter(|t| r.settled(t)).count(), 60);
}

#[test]
fn a_finished_helper_never_holds_its_parent_and_is_settled_with_it() {
    let mut r = Rec::on("idle-helper", HOUR);
    let parent = r.home("Parent");
    let warm = r.home("Done helper");
    let asleep = r.home("Older helper");
    for h in [&warm, &asleep] {
        r.set_json(h, "$.parent", json!({ "thread": parent, "as": "helper" }));
    }
    r.set_state(&warm, "warm");
    let events = r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&warm) && r.settled(&asleep));
    let archived = events_of(&events, EventKind::ThreadArchived);
    for h in [&warm, &asleep] {
        assert!(archived.iter().any(|e| e.row.id == h.as_str() && e.detail["reason"] == "auto-settled with its parent"), "{archived:?}");
    }
}

#[test]
fn guard_replies_awaited_and_agent_messages_unread_keep_it() {
    // It wrote to someone on a channel and waits for their answer.
    let mut r = Rec::on("awaiting-reply", HOUR);
    let t = r.home("Asked a contact");
    r.set_json(&t, "$.wrote_to", json!([{ "channel": "iMessage", "contact": "ctc_01JD0000000000000000000000", "at": START, "awaiting": START + 2 * HOUR }]));
    r.guarded(&t, "a reply it waits for", |r| r.set_json(&t, "$.wrote_to", json!([{ "channel": "iMessage", "contact": "ctc_01JD0000000000000000000000", "at": START }])));

    // Past the reply window, the wait no longer holds it.
    let mut r = Rec::on("reply-window", HOUR);
    let t = r.home("Asked long ago");
    r.set_json(&t, "$.wrote_to", json!([{ "channel": "iMessage", "contact": "ctc_01JD0000000000000000000000", "at": START, "awaiting": START }]));
    r.tick_at(START + REPLY_WINDOW);
    assert!(!r.settled(&t), "within the window");
    r.tick_at(START + REPLY_WINDOW + MINUTE);
    assert!(r.settled(&t), "past the window");

    // An agent-to-agent message it sent, not yet looked at: as the owner's
    // assistant's line keeps one (sending needs that line, which this
    // small world has not).
    let mut r = Rec::on("a2a", HOUR);
    let t = r.home("Needs the owner");
    let message = A2aMessage {
        id: A2aId::parse("aam_01JD0000000000000000000000").unwrap(),
        from: A2aParty::Thread { thread: t.clone() },
        to: A2aParty::Owner,
        kind: A2aKind::Request,
        text: "Read my mail for the code".into(),
        urgent: false,
        spend: None,
        reply_to: None,
        state: A2aState::New,
        note: None,
        at: START,
        rev: Revision(1),
        created_rev: Revision(1),
    };
    r.sql(
        "INSERT INTO r_a2a_message (id, rev, created_rev, gone, body, state, at) VALUES (?1, 1, 1, 0, ?2, 'new', ?3)",
        rusqlite::params![message.id.as_str(), serde_json::to_string(&message).unwrap(), START],
    );
    assert_eq!(r.w.store.find::<A2aMessage>(message.id.as_str()).unwrap().unwrap().state, A2aState::New);
    let id = message.id.to_string();
    r.guarded(&t, "an agent message not yet looked at", |r| {
        r.sql("UPDATE r_a2a_message SET state = 'handled', body = json_set(body, '$.state', 'handled') WHERE id = ?1", [id.as_str()]);
    });
}

#[test]
fn guard_a_routine_naming_it_keeps_it_though_it_never_ran() {
    let mut r = Rec::on("routine-named", HOUR);
    let t = r.home("Named by a routine");
    let routine = created_id(&r.w.ok(
        r.w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Evening wrap".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Wrap up.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: t.clone() }, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    let row = r.w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    assert_eq!(row.last_thread, None, "never ran");
    assert_eq!(row.does.named_thread(), Some(t.clone()));
    let rid = RoutineId::parse(&routine).unwrap();
    r.guarded(&t, "a routine naming it", |r| {
        let member = r.w.member();
        r.w.ok(member, Command::RoutineTurnOff(OnRoutine { routine: rid }));
    });
}

#[test]
fn guard_an_item_it_owes_and_a_board_task_reserved_for_it_keep_it() {
    // An open item that is its own (`thread`), with no outcome.
    let mut r = Rec::on("item-owed", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Owes an item");
    let outcome = r.w.outcome(&p, "Launch");
    let (item, _) = r.w.file(r.w.member(), item_under(&outcome, "Write the copy"));
    r.sql("UPDATE r_item SET thread = ?1, body = json_set(body, '$.thread', ?1) WHERE id = ?2", [t.as_str(), item.as_str()]);
    r.guarded(&t, "an item it owes", |r| {
        r.sql("UPDATE r_item SET state = 'closed', body = json_set(body, '$.state', 'closed') WHERE id = ?1", [item.as_str()]);
    });

    // A board task reserved for it, not done.
    let mut r = Rec::on("board-reserved", HOUR);
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Reserved for");
    let task = BoardTaskCreate {
        id: None,
        project: Some(p.clone()),
        channel: "dev/hub".into(),
        task: BoardTaskSpec { text: "Only you".into(), for_thread: Some(t.to_string()), ..BoardTaskSpec::default() },
        retention_sources: Vec::new(),
    };
    r.w.ok(r.w.member(), Command::BoardTaskCreate(task));
    r.guarded(&t, "a board task reserved for it", |r| {
        r.sql("UPDATE r_board_post SET task_state = 'canceled' WHERE json_extract(body, '$.task.for_thread') = ?1", [t.as_str()]);
    });
}

// ----------------------------------------------------- more fresh windows

#[test]
fn unpinned_woken_early_or_moved_it_waits_a_whole_window_again() {
    // Unpinned after long quiet.
    let mut r = Rec::on("unpin", HOUR);
    let t = r.home("Was pinned");
    r.w.ok(r.w.member(), Command::ThreadPin(ThreadPin { thread: t.clone(), on: true }));
    r.tick_at(START + 5 * HOUR);
    assert!(!r.settled(&t), "pinned");
    let at = r.w.now + MINUTE;
    r.w.now = at;
    r.w.ok(r.w.member(), Command::ThreadPin(ThreadPin { thread: t.clone(), on: false }));
    r.fresh_from(&t, at, HOUR, "unpinned");

    // A snooze ended early.
    let mut r = Rec::on("unsnooze", HOUR);
    let t = r.home("Snoozed");
    r.w.ok(r.w.member(), Command::ThreadSnooze(ThreadSnooze { thread: t.clone(), until: Some(START + 30 * DAY) }));
    r.tick_at(START + 5 * HOUR);
    assert!(!r.settled(&t), "snoozed");
    let at = r.w.now + MINUTE;
    r.w.now = at;
    r.w.ok(r.w.member(), Command::ThreadSnooze(ThreadSnooze { thread: t.clone(), until: None }));
    r.fresh_from(&t, at, HOUR, "woken early");

    // Moved from Home into a project, and from one project to another.
    let mut r = Rec::on("move", HOUR);
    let p = r.w.project("Spring launch");
    let q = r.w.project("Autumn launch");
    let t = r.home("Moving");
    r.set_json(&t, "$.last_at", json!(START));
    let at = START + 5 * HOUR;
    r.w.now = at;
    r.w.ok(r.w.member(), Command::ThreadMove(ThreadMove { thread: t.clone(), project: Some(p.clone()) }));
    r.fresh_from(&t, at, HOUR, "moved into a project");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    let at = r.w.now + 5 * HOUR;
    r.w.now = at;
    r.w.ok(member, Command::ThreadMove(ThreadMove { thread: t.clone(), project: Some(q.clone()) }));
    r.fresh_from(&t, at, HOUR, "moved to another project");
}

// ------------------------------------------------- follow-up polish

/// An agent-to-agent message, written as the record keeps one (sending
/// needs the owner's assistant's line, which this small world has not).
fn put_a2a(r: &Rec, id: &str, from: A2aParty, to: A2aParty, state: A2aState, at: Millis) {
    put_a2a_as(r, id, from, to, A2aKind::Request, None, state, at);
}

/// One of a `kind`, answering `reply_to` when it names one, as
/// `a2a_reply` always does and `a2a_send` never.
#[allow(clippy::too_many_arguments)]
fn put_a2a_as(r: &Rec, id: &str, from: A2aParty, to: A2aParty, kind: A2aKind, reply_to: Option<&str>, state: A2aState, at: Millis) {
    let message = A2aMessage {
        id: A2aId::parse(id).unwrap(),
        from,
        to,
        kind,
        text: "Read my mail for the code".into(),
        urgent: false,
        spend: None,
        reply_to: reply_to.map(|other| A2aId::parse(other).unwrap()),
        state,
        note: None,
        at,
        rev: Revision(1),
        created_rev: Revision(1),
    };
    let state = serde_json::to_value(message.state).unwrap();
    r.sql(
        "INSERT INTO r_a2a_message (id, rev, created_rev, gone, body, state, at) VALUES (?1, 1, 1, 0, ?2, ?3, ?4)",
        rusqlite::params![id, serde_json::to_string(&message).unwrap(), state.as_str().unwrap(), at],
    );
    assert_eq!(r.w.store.find::<A2aMessage>(id).unwrap().unwrap().state, message.state);
}

#[test]
fn guard_a_message_taken_to_the_owner_keeps_it_until_answered_or_the_window_ends() {
    // Taken to the owner: the owner's answer comes later, as a new message
    // to it; one past the window brings the settled thread back (below:
    // `a_late_answer_from_the_owner_brings_back_a_thread_settled_past_the_window`).
    let mut r = Rec::on("a2a-escalated", HOUR);
    let t = r.home("Needs the owner");
    let to_it = A2aParty::Thread { thread: t.clone() };
    put_a2a(&r, "aam_01JD0000000000000000000000", to_it.clone(), A2aParty::Owner, A2aState::Escalated, START);
    // Something from the owner's assistant before it answers nothing.
    put_a2a(&r, "aam_01JD0000000000000000000001", A2aParty::Owner, to_it.clone(), A2aState::Handled, START - MINUTE);
    // Nor does a reply (`a2a_reply`, naming `reply_to`) to some other
    // message of its, though it comes after, and even of kind `reply`.
    put_a2a_as(
        &r,
        "aam_01JD0000000000000000000002",
        A2aParty::Owner,
        to_it.clone(),
        A2aKind::Reply,
        Some("aam_01JD0000000000000000000009"),
        A2aState::Replied,
        START + MINUTE,
    );
    r.guarded(&t, "a message taken to the owner, not answered", |r| {
        // A new message from the owner's assistant (`a2a_send`, with no
        // `reply_to`) answers it, whatever kind its sender chose.
        let now = r.w.now;
        put_a2a_as(r, "aam_01JD0000000000000000000003", A2aParty::Owner, to_it, A2aKind::Reply, None, A2aState::New, now);
    });

    // A plain request sent the same way answers it too.
    let mut r = Rec::on("a2a-escalated-request", HOUR);
    let t = r.home("Needs the owner too");
    let to_it = A2aParty::Thread { thread: t.clone() };
    put_a2a(&r, "aam_01JD0000000000000000000000", to_it.clone(), A2aParty::Owner, A2aState::Escalated, START);
    r.guarded(&t, "answered by a request", |r| {
        let now = r.w.now;
        put_a2a(r, "aam_01JD0000000000000000000001", A2aParty::Owner, to_it, A2aState::New, now);
    });

    // Not answered, it holds it no longer than a channel's reply window.
    let mut r = Rec::on("a2a-escalated-window", HOUR);
    let t = r.home("Asked the owner long ago");
    put_a2a(&r, "aam_01JD0000000000000000000000", A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, A2aState::Escalated, START);
    r.tick_at(START + REPLY_WINDOW);
    assert!(!r.settled(&t), "within the window");
    r.tick_at(START + REPLY_WINDOW + MINUTE);
    assert!(r.settled(&t), "past the window");

    // Handled or answered by the assistant itself, it holds nothing.
    for (name, state) in [("a2a-handled", A2aState::Handled), ("a2a-replied", A2aState::Replied)] {
        let mut r = Rec::on(name, HOUR);
        let t = r.home("Done with");
        put_a2a(&r, "aam_01JD0000000000000000000000", A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, state, START);
        r.tick_at(START + 2 * HOUR);
        assert!(r.settled(&t), "{name}");
    }
}

fn a2a_to(thread: &ThreadId, text: &str) -> Command {
    Command::AssistantA2aSend(A2aSend {
        id: None,
        to: Some(A2aParty::Thread { thread: thread.clone() }),
        on_behalf: None,
        kind: A2aKind::Reply,
        text: text.into(),
        urgent: false,
        spend: None,
    })
}

fn queued_texts(r: &Rec, thread: &ThreadId) -> Vec<String> {
    r.row(thread).queued.into_iter().map(|m| m.text).collect()
}

fn a2a_count(r: &Rec) -> i64 {
    r.raw().query_row("SELECT COUNT(*) FROM r_a2a_message", [], |row| row.get(0)).unwrap()
}

#[test]
fn a_late_answer_from_the_owner_brings_back_a_thread_settled_past_the_window() {
    // Taken to the owner, never answered within the window: it settles.
    let mut r = Rec::on("a2a-late-answer", HOUR);
    let t = r.home("Asked the owner long ago");
    let helper = r.home("Its idle helper");
    r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
    put_a2a(&r, "aam_01JD0000000000000000000000", A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, A2aState::Escalated, START);
    r.tick_at(START + REPLY_WINDOW + MINUTE);
    assert!(r.settled(&t) && r.settled(&helper), "settled past the window");

    // The owner's answer comes after: it is sent, and it lands in the
    // thread, brought back for it with a fresh window, not dropped.
    let late = START + REPLY_WINDOW + HOUR;
    r.w.now = late;
    let member = r.w.member();
    let applied = r.w.ok(member, a2a_to(&t, "Yes, accept the revised terms"));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
    let row = r.row(&t);
    assert_eq!(row.state, ThreadState::Asleep, "brought back");
    assert_eq!(row.settle_after_at, Some(late), "with a fresh window");
    let texts = queued_texts(&r, &t);
    assert!(texts.iter().any(|text| text.contains("Yes, accept the revised terms")), "the answer waits in it: {texts:?}");
    let back = events_of(&applied.events, EventKind::ThreadUnarchived);
    assert!(back.iter().any(|e| e.row.id == t.as_str() && e.detail["reason"] == "brought back for an agent-to-agent message"), "{back:?}");
    assert!(events_of(&applied.events, EventKind::ThreadMessageQueued).iter().any(|e| e.row.id == t.as_str()));
    // Its helper settled with it comes back with it.
    assert_eq!(r.row(&helper).state, ThreadState::Asleep, "its helper too");
    assert!(back.iter().any(|e| e.row.id == helper.as_str() && e.detail["reason"] == "brought back with its parent"), "{back:?}");

    // A reply (`a2a_reply`) to a message of a thread auto-settled since
    // lands the same way.
    let mut r = Rec::on("a2a-late-reply", HOUR);
    let t = r.home("Asked the assistant");
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&t));
    put_a2a(&r, "aam_01JD0000000000000000000000", A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, A2aState::New, START);
    let member = r.w.member();
    r.w.ok(
        member,
        Command::AssistantA2aReply(A2aReply {
            message: A2aId::parse("aam_01JD0000000000000000000000").unwrap(),
            decision: A2aState::Replied,
            text: "Done, booked it".into(),
        }),
    );
    assert_eq!(r.row(&t).state, ThreadState::Asleep, "brought back for the reply");
    assert!(queued_texts(&r, &t).iter().any(|text| text.contains("Done, booked it")));
}

#[test]
fn a_message_to_a_thread_archived_by_hand_or_in_an_archived_project_is_refused() {
    // Archived by hand: refused, nothing sent, and it stays archived.
    let mut r = Rec::on("a2a-by-hand", HOUR);
    let t = r.home("Archived by hand");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: t.clone() }));
    let before = a2a_count(&r);
    let refused = r.w.refused(member.clone(), a2a_to(&t, "Late answer"));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("archived"), "{refused}");
    assert_eq!(a2a_count(&r), before, "nothing was sent");
    assert!(r.settled(&t) && queued_texts(&r, &t).is_empty());

    // Brought back by hand and auto-settled again: it is the hub's settle
    // that counts, and the message brings it back.
    r.w.now += MINUTE;
    r.w.ok(member.clone(), Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    r.tick_at(r.w.now + HOUR);
    assert!(r.settled(&t));
    r.w.ok(member, a2a_to(&t, "Late answer"));
    assert_eq!(r.row(&t).state, ThreadState::Asleep);

    // Auto-settled, then its project archived: refused, and left settled.
    let mut r = Rec::on("a2a-archived-project", HOUR);
    let t = r.home("In an old project");
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&t));
    let project = r.w.project("Old launch");
    r.set_json(&t, "$.project", json!(project));
    archive_project(&r, &project);
    let member = r.w.member();
    let refused = r.w.refused(member, a2a_to(&t, "Late answer"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert!(r.settled(&t));
}

fn card_action(thread: &ThreadId, text: &str) -> Command {
    Command::HubCardAction(CardActionTold { thread: thread.clone(), text: text.into() })
}

fn hubs_message(thread: &ThreadId) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: "A word of the hub's".into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn takes_card_actions(r: &Rec, thread: &ThreadId) -> bool {
    r.w.store.takes_card_actions(thread).unwrap()
}

/// A card's action brings back a thread the hub auto-settled, with the
/// helpers settled with it, and waits in it as the hub's message; no other
/// word of the hub's does, and nobody but the hub sends one.
#[test]
fn a_cards_action_brings_back_an_auto_settled_thread_and_no_other_word_of_the_hubs_does() {
    let mut r = Rec::on("card-action", HOUR);
    let t = r.home("Runs a poll");
    let helper = r.home("Its idle helper");
    r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
    assert!(takes_card_actions(&r, &t), "live");
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&t) && r.settled(&helper));

    let refused = r.w.hub(hubs_message(&t)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    let member = r.w.member();
    let refused = r.w.refused(member, card_action(&t, "A vote"));
    assert!(matches!(refused, Rejected::HubOnly { .. }), "{refused}");
    // One that is refused after all brings nothing back.
    assert!(r.w.hub(card_action(&t, " ")).is_err(), "it says nothing");
    assert!(r.settled(&t) && r.settled(&helper) && queued_texts(&r, &t).is_empty());

    let late = r.w.now + MINUTE;
    r.w.now = late;
    assert!(takes_card_actions(&r, &t));
    let applied = r.w.hub(card_action(&t, "A vote")).unwrap();
    assert!(matches!(applied.output, Output::MessageQueued { .. }), "{:?}", applied.output);
    let row = r.row(&t);
    assert_eq!((row.state, row.settle_after_at), (ThreadState::Asleep, Some(late)), "back, with a fresh window");
    assert_eq!(row.queued.iter().map(|m| (m.text.as_str(), &m.by, m.directed_by.is_some())).collect::<Vec<_>>(), [("A vote", &Actor::Hub, false)]);
    assert_eq!(unarchived_for(&applied.events, &t)[0].detail["reason"], "brought back for a card's action");
    assert_eq!(unarchived_for(&applied.events, &helper)[0].detail["reason"], "brought back with its parent");
    r.tick_at(late + SWEEP);
    assert!(!r.settled(&t), "not settled again at once");

    // To a live thread it is a message like any other.
    let applied = r.w.hub(card_action(&t, "Another vote")).unwrap();
    assert!(unarchived_for(&applied.events, &t).is_empty());
    assert_eq!(queued_texts(&r, &t), ["A vote", "Another vote"]);
}

/// A helper settled with its parent takes a card's action with the whole
/// chain back; under a parent settled by hand since, it takes none.
#[test]
fn a_cards_action_for_a_helper_comes_back_with_its_parent_or_not_at_all() {
    for by_hand in [false, true] {
        let mut r = Rec::on(&format!("card-action-helper-{by_hand}"), HOUR);
        let parent = r.home("Parent");
        let helper = r.home("Helper");
        r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
        r.tick_at(START + 2 * HOUR);
        assert!(r.settled(&parent) && r.settled(&helper));
        if by_hand {
            r.set_state(&parent, "asleep");
            let member = r.w.member();
            r.w.ok(member, Command::ThreadArchive(OnThread { thread: parent.clone() }));
        }
        assert_eq!(takes_card_actions(&r, &helper), !by_hand);
        assert_eq!(r.w.hub(card_action(&helper, "A vote")).is_ok(), !by_hand);
        assert_eq!((r.settled(&parent), r.settled(&helper)), (by_hand, by_hand));
    }
}

/// A card's action never brings back a thread settled by hand (one thread,
/// or all the idle ones at once), nor reaches one in an archived project,
/// settled or not; and `takes_card_actions` says so before.
#[test]
fn a_cards_action_is_refused_by_a_thread_settled_by_hand_or_in_an_archived_project() {
    fn refuses(r: &mut Rec, t: &ThreadId, what: &str) {
        let before = r.row(t).state;
        assert!(!takes_card_actions(r, t), "{what}");
        let refused = r.w.hub(card_action(t, "A vote")).unwrap_err();
        assert!(matches!(refused, Rejected::Conflict { .. }), "{what}: {refused}");
        assert_eq!(r.row(t).state, before, "{what}: left as it was");
        assert!(queued_texts(r, t).is_empty(), "{what}");
    }

    let mut r = Rec::on("card-action-by-hand", HOUR);
    let t = r.home("Settled by hand");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: t.clone() }));
    refuses(&mut r, &t, "by hand");
    // Settled by the hub once and by hand since: the last settle counts.
    r.w.ok(member.clone(), Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    r.tick_at(r.w.now + HOUR);
    assert!(r.settled(&t) && takes_card_actions(&r, &t), "auto-settled");
    r.w.ok(member.clone(), Command::ThreadUnarchive(OnThread { thread: t.clone() }));
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: t.clone() }));
    refuses(&mut r, &t, "by hand after the hub");

    let mut r = Rec::new("card-action-settle-idle");
    let t = r.home("Settled with the idle ones");
    let member = r.w.member();
    r.w.ok(member, Command::ThreadsSettleIdle(ThreadsSettleIdle { project: None, exclude: Vec::new() }));
    assert!(r.settled(&t));
    refuses(&mut r, &t, "Settle idle threads");

    for auto_settled in [false, true] {
        let mut r = Rec::on(&format!("card-action-archived-project-{auto_settled}"), HOUR);
        let t = r.home("In an old project");
        if auto_settled {
            r.tick_at(START + 2 * HOUR);
        }
        assert_eq!(r.settled(&t), auto_settled);
        let project = r.w.project("Old launch");
        r.set_json(&t, "$.project", json!(project));
        archive_project(&r, &project);
        refuses(&mut r, &t, "in an archived project");
    }
    let nobody = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    assert!(!takes_card_actions(&r, &nobody), "no such thread");
}

fn a2a_state(r: &Rec, id: &str) -> A2aState {
    r.w.store.find::<A2aMessage>(id).unwrap().unwrap().state
}

fn reply(id: &str, decision: A2aState, text: &str) -> Command {
    Command::AssistantA2aReply(A2aReply { message: A2aId::parse(id).unwrap(), decision, text: text.into() })
}

fn unarchived_for<'a>(events: &'a [Event], thread: &ThreadId) -> Vec<&'a Event> {
    events_of(events, EventKind::ThreadUnarchived).into_iter().filter(|e| e.row.id == thread.as_str()).collect()
}

#[test]
fn a_helper_target_comes_back_with_the_ancestor_it_settled_under() {
    // A helper (and its own helper) settled with their auto-settled parent.
    let mut r = Rec::on("a2a-helper-target", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.set_json(&under, "$.parent", json!({ "thread": helper, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));

    // A late message to the deepest one brings back the whole chain from the
    // ancestor the hub settled, never the helper alone under a settled parent.
    let late = r.w.now + MINUTE;
    r.w.now = late;
    let member = r.w.member();
    let applied = r.w.ok(member, a2a_to(&under, "Here is the answer"));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
    for t in [&parent, &helper, &under] {
        let row = r.row(t);
        assert_eq!(row.state, ThreadState::Asleep, "{t} back");
        assert_eq!(row.settle_after_at, Some(late), "{t} with a fresh window");
    }
    assert!(unarchived_for(&applied.events, &parent).iter().any(|e| e.detail["reason"] == "brought back for an agent-to-agent message"));
    for t in [&helper, &under] {
        assert!(unarchived_for(&applied.events, t).iter().any(|e| e.detail["reason"] == "brought back with its parent"), "{t}");
    }
    assert!(queued_texts(&r, &under).iter().any(|text| text.contains("Here is the answer")), "the message waits in the helper");
    assert!(queued_texts(&r, &parent).is_empty() && queued_texts(&r, &helper).is_empty(), "and only there");
    // The next sweep settles none of them again before the message is taken.
    r.tick_at(late + SWEEP);
    assert!(!r.settled(&parent) && !r.settled(&helper) && !r.settled(&under), "not settled again at once");

    // Its parent live (back by some other way): the helper comes back alone,
    // not orphaned.
    let mut r = Rec::on("a2a-helper-live-parent", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper));
    r.set_state(&parent, "asleep");
    let member = r.w.member();
    let applied = r.w.ok(member, a2a_to(&helper, "Answer"));
    assert_eq!(r.row(&helper).state, ThreadState::Asleep);
    assert!(unarchived_for(&applied.events, &helper).iter().any(|e| e.detail["reason"] == "brought back for an agent-to-agent message"));
    assert!(unarchived_for(&applied.events, &parent).is_empty(), "a live parent is left as it is");

    // A broken chain: its parent settled again by hand since.
    let mut r = Rec::on("a2a-helper-hand-parent", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    r.set_state(&parent, "asleep");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: parent.clone() }));
    assert!(r.settled(&parent) && r.settled(&helper));
    let before = a2a_count(&r);
    let refused = r.w.refused(member, a2a_to(&helper, "Answer"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert_eq!(a2a_count(&r), before, "nothing was sent");
    assert!(r.settled(&parent) && r.settled(&helper), "nothing brought back");

    // A broken chain: its parent in a project archived since.
    let mut r = Rec::on("a2a-helper-archived-project", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    let project = r.w.project("Old launch");
    r.set_json(&parent, "$.project", json!(project));
    archive_project(&r, &project);
    let member = r.w.member();
    let refused = r.w.refused(member, a2a_to(&helper, "Answer"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert!(r.settled(&parent) && r.settled(&helper), "nothing brought back");
}

#[test]
fn a_reply_to_a_thread_that_cannot_take_it_is_refused_and_the_message_stays_new() {
    const ID: &str = "aam_01JD0000000000000000000000";
    // Archived by hand: refused, no reply written, the message still new,
    // and then handled.
    let mut r = Rec::on("a2a-reply-by-hand", HOUR);
    let t = r.home("Archived by hand");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: t.clone() }));
    put_a2a(&r, ID, A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, A2aState::New, START);
    let before = a2a_count(&r);
    let refused = r.w.refused(member.clone(), reply(ID, A2aState::Replied, "Done, booked it"));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("archived"), "{refused}");
    assert_eq!(a2a_count(&r), before, "no reply was written");
    assert_eq!(a2a_state(&r, ID), A2aState::New, "still to decide");
    assert!(queued_texts(&r, &t).is_empty() && r.settled(&t));
    r.w.ok(member, reply(ID, A2aState::Handled, ""));
    assert_eq!(a2a_state(&r, ID), A2aState::Handled);

    // Auto-settled, then its project archived: refused, then escalated.
    let mut r = Rec::on("a2a-reply-archived-project", HOUR);
    let t = r.home("In an old project");
    r.tick_at(START + 2 * HOUR);
    let project = r.w.project("Old launch");
    r.set_json(&t, "$.project", json!(project));
    archive_project(&r, &project);
    put_a2a(&r, ID, A2aParty::Thread { thread: t.clone() }, A2aParty::Owner, A2aState::New, START);
    let before = a2a_count(&r);
    let member = r.w.member();
    let refused = r.w.refused(member.clone(), reply(ID, A2aState::Replied, "Done"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert_eq!(a2a_count(&r), before, "no reply was written");
    assert_eq!(a2a_state(&r, ID), A2aState::New);
    r.w.ok(member, reply(ID, A2aState::Escalated, "The old launch thread asked for you; it is archived"));
    assert_eq!(a2a_state(&r, ID), A2aState::Escalated);
    assert!(r.settled(&t));
}

/// The owner's assistant thread, made by his first message on his
/// assistant line (as `sealed_a2a_send_guard` makes it).
fn owners_assistant(w: &mut World) -> ThreadId {
    const SENDBLUE: &str = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: ["phone", "email", "group_id"].iter().map(|k| (*k).to_owned()).collect(),
            voices: false,
            ..PluginOffers::default()
        },
    }))
    .unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "hi", 1)));
    workspace(w).assistant_thread.expect("the owner's assistant thread")
}

#[test]
fn the_owners_assistant_brings_back_a_settled_thread_and_is_refused_one_archived_by_hand() {
    let mut r = Rec::on("a2a-from-assistant", HOUR);
    let mine = owners_assistant(&mut r.w);
    let settled = r.home("Auto-settled");
    let by_hand = r.home("Archived by hand");
    let member = r.w.member();
    r.w.ok(member, Command::ThreadArchive(OnThread { thread: by_hand.clone() }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&settled) && !r.settled(&mine));

    let late = r.w.now + MINUTE;
    r.w.now = late;
    let applied = r.w.ok(World::agent(&mine), a2a_to(&settled, "The owner says yes"));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
    assert_eq!(r.row(&settled).state, ThreadState::Asleep, "brought back");
    assert!(queued_texts(&r, &settled).iter().any(|text| text.contains("The owner says yes")));
    r.tick_at(late + SWEEP);
    assert!(!r.settled(&settled), "not settled again before it takes the message");

    let before = a2a_count(&r);
    let refused = r.w.refused(World::agent(&mine), a2a_to(&by_hand, "The owner says yes"));
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("only the owner"), "{refused}");
    assert_eq!(a2a_count(&r), before, "nothing was sent");
    assert!(r.settled(&by_hand));
}

#[test]
fn a_message_on_a_task_brings_back_its_auto_settled_thread_and_refuses_one_archived_by_hand() {
    let mut r = Rec::on("a2a-item", HOUR);
    let p = r.w.project("Spring launch");
    let outcome = r.w.outcome(&p, "Launch");
    let settled = r.home("Auto-settled");
    let by_hand = r.home("Archived by hand");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: by_hand.clone() }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&settled));
    // Tasks owed by each, as a record may hold them past a settle.
    let mut owed = Vec::new();
    for (t, title) in [(&settled, "Write the copy"), (&by_hand, "Check the copy")] {
        let (item, _) = r.w.file(member.clone(), item_under(&outcome, title));
        r.sql("UPDATE r_item SET thread = ?1, body = json_set(body, '$.thread', ?1) WHERE id = ?2", [t.as_str(), item.as_str()]);
        owed.push(item);
    }
    let on = |item: &ItemId, text: &str| {
        Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Item { item: item.clone() }), on_behalf: None, kind: A2aKind::Reply, text: text.into(), urgent: false, spend: None })
    };

    let applied = r.w.ok(member.clone(), on(&owed[0], "Go ahead"));
    assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
    assert_eq!(r.row(&settled).state, ThreadState::Asleep, "brought back");
    assert!(queued_texts(&r, &settled).iter().any(|text| text.contains("Go ahead")));

    let before = a2a_count(&r);
    let refused = r.w.refused(member, on(&owed[1], "Go ahead"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert_eq!(a2a_count(&r), before, "nothing was sent");
    assert!(r.settled(&by_hand));
}

#[test]
fn idle_helpers_settle_with_their_parent_all_the_way_down() {
    let mut r = Rec::on("grandchild", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.set_json(&under, "$.parent", json!({ "thread": helper, "as": "helper" }));
    r.set_state(&under, "warm");
    let events = r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper), "parent and helper");
    assert!(r.settled(&under), "the helper's own idle helper goes too");
    let archived = events_of(&events, EventKind::ThreadArchived);
    for h in [&helper, &under] {
        assert!(archived.iter().any(|e| e.row.id == h.as_str() && e.detail["reason"] == "auto-settled with its parent"), "{archived:?}");
    }

    // An active helper's helper keeps the helper, and so its parent.
    let mut r = Rec::on("grandchild-active", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.set_json(&under, "$.parent", json!({ "thread": helper, "as": "helper" }));
    r.set_state(&under, "running");
    r.tick_at(START + 2 * HOUR);
    assert!(!r.settled(&parent) && !r.settled(&helper) && !r.settled(&under), "a running grandchild holds them all");
    r.set_state(&under, "warm");
    r.tick_at(START + 2 * HOUR + SWEEP);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under), "once it is idle, all go");
}

#[test]
fn helpers_settled_with_their_parent_come_back_with_it_and_others_stay() {
    let mut r = Rec::on("revive", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    let by_hand = r.home("Settled by hand");
    for (h, p) in [(&helper, &parent), (&under, &helper), (&by_hand, &parent)] {
        r.set_json(h, "$.parent", json!({ "thread": p, "as": "helper" }));
    }
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: by_hand.clone() }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));

    let back_at = r.w.now + MINUTE;
    r.w.now = back_at;
    let applied = r.w.ok(member, Command::ThreadUnarchive(OnThread { thread: parent.clone() }));
    for h in [&helper, &under] {
        let row = r.row(h);
        assert_eq!(row.state, ThreadState::Asleep, "back with its parent");
        assert_eq!(row.settle_after_at, Some(back_at), "with a fresh window");
    }
    let back = events_of(&applied.events, EventKind::ThreadUnarchived);
    for h in [&helper, &under] {
        assert!(back.iter().any(|e| e.row.id == h.as_str() && e.detail["reason"] == "brought back with its parent"), "{back:?}");
    }
    assert!(r.settled(&by_hand), "one settled by hand stays settled");
    // Back, the three wait a whole window again, and go together.
    r.tick_at(back_at + HOUR - MINUTE);
    assert!(!r.settled(&parent) && !r.settled(&helper));
    r.tick_at(back_at + HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));
}

#[test]
fn a_members_message_brings_back_helpers_settled_with_their_parent() {
    let mut r = Rec::on("revive-on-send", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    let by_hand = r.home("Settled by hand");
    for (h, p) in [(&helper, &parent), (&under, &helper), (&by_hand, &parent)] {
        r.set_json(h, "$.parent", json!({ "thread": p, "as": "helper" }));
    }
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: by_hand.clone() }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));

    // The member writes in the settled parent: it comes back with the
    // message, and its helpers with it, as Restore brings them.
    let back_at = r.w.now + MINUTE;
    r.w.now = back_at;
    let send = Command::ThreadSend(ThreadText { thread: parent.clone(), text: "Carry on".into(), mentions: Vec::new(), execution_target: None, draft: None });
    let applied = r.w.ok(member, send);
    assert_ne!(r.row(&parent).state, ThreadState::Archived, "back with the message");
    for h in [&helper, &under] {
        let row = r.row(h);
        assert_eq!(row.state, ThreadState::Asleep, "back with its parent");
        assert_eq!(row.settle_after_at, Some(back_at), "with a fresh window");
    }
    let back = events_of(&applied.events, EventKind::ThreadUnarchived);
    assert_eq!(back.first().map(|e| e.row.id.as_str()), Some(parent.as_str()), "the parent is told first: {back:?}");
    for h in [&helper, &under] {
        assert!(back.iter().any(|e| e.row.id == h.as_str() && e.detail["reason"] == "brought back with its parent"), "{back:?}");
    }
    assert!(r.settled(&by_hand), "one settled by hand stays settled");

    // One in an archived project stays settled, the parent's message or not.
    let mut r = Rec::on("revive-on-send-archived-project", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper elsewhere");
    let other = r.home("Helper at home");
    for h in [&helper, &other] {
        r.set_json(h, "$.parent", json!({ "thread": parent, "as": "helper" }));
    }
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&other));
    let project = r.w.project("Old launch");
    r.set_json(&helper, "$.project", json!(project));
    archive_project(&r, &project);
    r.w.now += MINUTE;
    let member = r.w.member();
    r.w.ok(member, Command::ThreadSend(ThreadText { thread: parent.clone(), text: "Carry on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(r.row(&other).state, ThreadState::Asleep, "one outside it comes back");
    assert!(r.settled(&helper), "one in an archived project stays settled");
}

#[test]
fn a_new_task_brings_back_a_helper_settled_with_its_parent() {
    let mut r = Rec::on("helper-again", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper));
    // Its parent running again (back on a record from before helpers came
    // back with it), with its helper left settled.
    r.set_state(&parent, "running");
    let wanted = HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: String::new(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let applied = r.w.hub(Command::HubHelperWanted(wanted.clone())).expect("a later task for it");
    assert_ne!(r.row(&helper).state, ThreadState::Archived, "back for the task");
    let back = events_of(&applied.events, EventKind::ThreadUnarchived);
    assert!(back.iter().any(|e| e.row.id == helper.as_str() && e.detail["reason"] == "brought back for a new task from its parent"), "{back:?}");

    // One settled by hand is not brought back by a task.
    let mut r = Rec::on("helper-again-by-hand", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    let member = r.w.member();
    r.w.ok(member, Command::ThreadArchive(OnThread { thread: helper.clone() }));
    r.set_state(&parent, "running");
    let wanted = HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: String::new(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    assert!(r.w.hub(Command::HubHelperWanted(wanted)).is_err(), "it stays settled");
    assert!(r.settled(&helper));
}

/// A thread the hub settled under one that is live comes back with no word of
/// the member's: one handed on by an agent's message, a helper by a new task.
/// So a thread that moves the one over it, which lets go of its pin, is held to
/// where it runs then as while it was not settled, and it comes back on that
/// one's word.
#[test]
fn a_move_is_held_to_where_a_settled_thread_under_it_would_come_back() {
    for helps in [false, true] {
        let mut r = Rec::on(if helps { "moved-over-helper" } else { "moved-over-handed-on" }, HOUR);
        let member = r.w.member();
        let pair = |r: &mut Rec, name: &str, n: u8| -> (NodeId, PlaceId) {
            let node: NodeId = made(&r.w.ok(member.clone(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })));
            let place = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&node)).expect("its place").id;
            (node, place)
        };
        let (mac, _) = pair(&mut r, "MacBook", 1);
        let (_, theirs) = pair(&mut r, "Studio", 2);
        // The Studio takes no project's work.
        let reach = Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
        r.w.ok(member.clone(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: theirs.clone() }, reach: Some(reach), force: true }));
        let office = r.w.project("Office");
        let reader = r.w.role("Reader", |role| role.reads_only = true);
        let writing = r.home("Writing");
        let mut over = new_thread(None, "Parent");
        over.role = Some(r.w.role("Working", |_| ()));
        let parent: ThreadId = made(&r.w.ok(World::agent(&writing), Command::ThreadCreate(over)));
        let mut reads = new_thread(None, "Reading");
        reads.role = Some(reader);
        let reading: ThreadId = made(&r.w.ok(World::agent(&writing), Command::ThreadCreate(reads)));
        let mut under = new_thread(None, "Under it");
        under.parent = Some(ThreadParent { thread: parent.clone(), parent_as: if helps { ParentAs::Helper } else { ParentAs::Handoff } });
        let under: ThreadId = made(&r.w.ok(World::agent(&parent), Command::ThreadCreate(under)));
        r.w.ok(member.clone(), Command::ThreadPinPlace(ThreadPinPlace { thread: under.clone(), place: Some(theirs.clone()) }));
        for kept in [&writing, &reading].into_iter().chain((!helps).then_some(&parent)) {
            r.w.ok(member.clone(), Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: kept.clone(), auto_settle: false }));
        }
        r.tick_at(START + 2 * HOUR);
        if helps {
            // Back with its helper left settled, as one in a project archived
            // meanwhile is.
            r.set_state(&parent, "asleep");
        }
        assert!(r.settled(&under) && !r.settled(&parent), "helps {helps}: the premise");
        let before = [r.row(&parent), r.row(&under)];
        let moves = Command::ThreadMove(ThreadMove { thread: parent.clone(), project: Some(office.clone()) });

        let refused = r.w.refused(World::agent(&reading), moves.clone());
        assert!(refused.to_string().contains("only reads"), "helps {helps}: {refused}");
        let remote = |enabled| Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac.clone(), enabled });
        r.w.ok(member.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
        let applied = r.w.ok(World::agent(&writing), moves.clone());
        let Output::Raised { ask } = &applied.output else { panic!("helps {helps}: not asked: {:?}", applied.output) };
        assert!(serde_json::to_string(ask).unwrap().contains("Under it"), "helps {helps}: {ask:?}");
        r.w.ok(member.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Nothing }));
        r.w.ok(member.clone(), remote(false));
        let refused = r.w.refused(World::agent(&writing), moves.clone());
        assert!(refused.to_string().contains("Remote commands are off"), "helps {helps}: {refused}");
        assert_eq!([r.row(&parent), r.row(&under)], before, "helps {helps}: nothing changed");

        r.w.ok(member.clone(), remote(true));
        r.w.ok(World::agent(&writing), moves);
        let moved = r.row(&under);
        assert_eq!((moved.state, moved.pinned_place, moved.placed_by), (ThreadState::Archived, None, Some(World::agent(&writing))), "helps {helps}: settled still, on its mover's word");
        if helps {
            r.set_state(&parent, "running");
            let wanted = HelperWanted { id: Some(under.clone()), parent: parent.clone(), title: String::new(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
            r.w.hub(Command::HubHelperWanted(wanted)).expect("a later task for it");
        } else {
            r.w.ok(member.clone(), a2a_to(&under, "Here is the answer"));
        }
        assert_ne!(r.row(&under).state, ThreadState::Archived, "helps {helps}: back");
        assert_eq!(r.row(&under).placed_by, Some(World::agent(&writing)), "helps {helps}: on its mover's word yet");
    }
}

/// The member's own move of the thread over one the hub settled unbinds it from
/// the place, the account and the integration that no longer reach it, as one not
/// settled, and leaves whose word it runs on. One archived by hand under the same
/// thread stays as it was, whoever moves it: nothing but the member brings it
/// back, and a thread that only reads is held to nothing for it.
#[test]
fn a_move_unbinds_a_thread_the_hub_settled_and_none_archived_by_hand() {
    for by_hand in [false, true] {
        for by_member in [true, false] {
            if !by_hand && !by_member {
                continue;
            }
            let mut r = Rec::on(&format!("unbinds-{by_hand}-{by_member}"), HOUR);
            let member = r.w.member();
            let node: NodeId = made(&r.w.ok(member.clone(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
            r.w.ok(member.clone(), Command::NodePair(NodePair { id: None, name: "MacBook".into(), public_key: format!("sha256:{}", "01".repeat(32)) }));
            let place = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&node)).expect("its place").id;
            r.w.account("theirs");
            let inbox: ConnectionId = made(&r.w.ok(
                member.clone(),
                Command::ConnectionMake(ConnectionMake {
                    id: None,
                    name: "Work email".into(),
                    reader: "blob:reader-1".into(),
                    runs_on: RunsOn::Kind { kind: "any".into() },
                    declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
                    credential: Some("mail/work".into()),
                    kind: None,
                    backend: ConnectionBackend::Reader,
                    summary: None,
                    use_when: None,
                    reach: None,
                    reader_text: None,
                }),
            ));
            let office = r.w.project("Office");
            let writing = r.home("Writing");
            let mut reads = new_thread(None, "Reading");
            reads.role = Some(r.w.role("Reader", |role| role.reads_only = true));
            let reading: ThreadId = made(&r.w.ok(World::agent(&writing), Command::ThreadCreate(reads)));
            let mut over = new_thread(None, "Parent");
            over.role = Some(r.w.role("Working", |_| ()));
            let parent: ThreadId = made(&r.w.ok(World::agent(&writing), Command::ThreadCreate(over)));
            let mut under = new_thread(None, "Under it");
            under.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Handoff });
            let under: ThreadId = made(&r.w.ok(World::agent(&parent), Command::ThreadCreate(under)));
            r.w.ok(member.clone(), Command::ThreadPinPlace(ThreadPinPlace { thread: under.clone(), place: Some(place.clone()) }));
            let chosen = Integration::Connection { connection: inbox };
            r.set_json(&under, "$.account", json!({ "name": "theirs", "since": START }));
            r.set_json(&under, "$.integration_choices", json!([IntegrationChoice { kind: "email".into(), among: vec![chosen.clone()], ask: None, chosen: Some(chosen.clone()) }]));
            // Kept to threads outside projects: each reaches it until the move.
            let outside = Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
            for target in [ReachTarget::Place { place: place.clone() }, ReachTarget::Account { account: "theirs".into() }, ReachTarget::from(&chosen)] {
                r.w.ok(member.clone(), Command::ReachSet(ReachSet { inherit: false, target, reach: Some(outside.clone()), force: false }));
            }
            for kept in [&writing, &reading, &parent] {
                r.w.ok(member.clone(), Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: kept.clone(), auto_settle: false }));
            }
            if by_hand {
                r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: under.clone() }));
            } else {
                r.tick_at(START + 2 * HOUR);
            }
            let before = r.row(&under);
            assert!(before.state == ThreadState::Archived && !r.settled(&parent), "by hand {by_hand}: the premise");
            assert!(before.pinned_place.is_some() && before.account.is_some() && before.integration_choices.len() == 1, "by hand {by_hand}: the premise: {before:?}");

            let by = if by_member { member.clone() } else { World::agent(&reading) };
            let moved = r.w.ok(by, Command::ThreadMove(ThreadMove { thread: parent.clone(), project: Some(office.clone()) }));
            assert_eq!(r.row(&parent).project, Some(office), "by hand {by_hand}, by the member {by_member}");
            let (after, told) = (r.row(&under), events_of(&moved.events, EventKind::ThreadReachMoved));
            if by_hand {
                assert_eq!(after, before, "by the member {by_member}: left as it was");
                assert!(told.iter().all(|event| event.row.id != under.as_str()), "{told:?}");
                continue;
            }
            assert_eq!((after.state, &after.pinned_place, &after.account, after.integration_choices.len()), (ThreadState::Archived, &None, &None, 0), "let go of all three, settled still");
            assert_eq!(after.placed_by, before.placed_by, "on whose word it was");
            let said = told.iter().find(|event| event.row.id == under.as_str()).expect("said of it");
            assert_eq!((&said.detail["account"], &said.detail["place"], &said.detail["integrations"]), (&json!(true), &json!(true), &json!(["email"])));
        }
    }
}

/// Marks a project archived in the record's file, its threads left as they
/// are (`project.archive` would settle those it holds itself).
fn archive_project(r: &Rec, project: &ProjectId) {
    r.sql(
        "UPDATE r_project SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1",
        [project.as_str()],
    );
    let row = r.w.store.find::<Project>(project.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ProjectState::Archived);
}

#[test]
fn a_helper_in_an_archived_project_is_not_brought_back() {
    // With its parent: one in an archived project stays, the rest come back.
    let mut r = Rec::on("revive-archived-project", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper elsewhere");
    let other = r.home("Helper at home");
    for h in [&helper, &other] {
        r.set_json(h, "$.parent", json!({ "thread": parent, "as": "helper" }));
    }
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&other));
    let project = r.w.project("Old launch");
    r.set_json(&helper, "$.project", json!(project));
    archive_project(&r, &project);
    r.w.now += MINUTE;
    let member = r.w.member();
    r.w.ok(member, Command::ThreadUnarchive(OnThread { thread: parent.clone() }));
    assert_eq!(r.row(&other).state, ThreadState::Asleep, "one outside it comes back");
    assert!(r.settled(&helper), "one in an archived project stays settled");

    // For a new task: refused, and left settled.
    let mut r = Rec::on("helper-again-archived-project", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper elsewhere");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper));
    let project = r.w.project("Old launch");
    r.set_json(&helper, "$.project", json!(project));
    archive_project(&r, &project);
    r.set_state(&parent, "running");
    let wanted = HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: String::new(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    assert!(r.w.hub(Command::HubHelperWanted(wanted)).is_err(), "not brought back into an archived project");
    assert!(r.settled(&helper));
    let back = r.raw().query_row(
        "SELECT COUNT(*) FROM events WHERE row_id = ?1 AND kind = ?2",
        [helper.as_str(), EventKind::ThreadUnarchived.as_str()],
        |row| row.get::<_, i64>(0),
    );
    assert_eq!(back.unwrap(), 0, "no unarchive was kept");
}

#[test]
fn a_helper_under_one_settled_by_hand_stays_settled_with_it() {
    let mut r = Rec::on("revive-under-by-hand", HOUR);
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.set_json(&under, "$.parent", json!({ "thread": helper, "as": "helper" }));
    r.tick_at(START + 2 * HOUR);
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));
    // The helper, settled again by hand since (its latest settle has no
    // reason); its own helper still auto-settled with it.
    r.set_state(&helper, "asleep");
    let member = r.w.member();
    r.w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: helper.clone() }));
    assert!(r.settled(&helper) && r.settled(&under));

    r.w.now += MINUTE;
    r.w.ok(member, Command::ThreadUnarchive(OnThread { thread: parent.clone() }));
    assert_eq!(r.row(&parent).state, ThreadState::Asleep);
    assert!(r.settled(&helper), "one settled by hand stays settled");
    assert!(r.settled(&under), "and so does the one under it");
}

/// The record's newest event's place in the history.
fn last_seq(r: &Rec) -> i64 {
    r.raw().query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| row.get(0)).unwrap()
}

#[test]
fn a_settle_that_fails_undoes_only_itself_and_the_tick_goes_on() {
    let mut r = Rec::on("savepoint", HOUR);
    // A due board schedule, in another project, from a thread it keeps.
    let other_project = r.w.project("Autumn launch");
    let scheduler = r.w.discussion(&other_project, "Scheduler");
    r.w.ok(World::agent(&scheduler), Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Check in".into(), in_secs: Some(3600), ..BoardScheduleArgs::default() }));
    // A discussion whose settle fails: an outcome of its project it keeps
    // cannot be read, so forgetting it as keeper fails after the thread
    // itself was written settled.
    let p = r.w.project("Spring launch");
    let broken = r.w.discussion(&p, "Cannot be settled");
    let outcome = r.w.outcome(&p, "Ship the spring order");
    r.sql(
        "UPDATE r_outcome SET body = json_set(body, '$.keeper', ?1, '$.id', 42) WHERE id = ?2",
        [broken.as_str(), outcome.as_str()],
    );
    let fine = r.home("Settles fine");

    let before = last_seq(&r);
    let events = r.tick_at(START + 3 * HOUR);
    assert!(!r.settled(&broken), "its settle is undone");
    assert!(matches!(r.row(&broken).state, ThreadState::Warm | ThreadState::Asleep), "as it was");
    assert!(events.iter().all(|e| e.row.id != broken.as_str()), "none of its events stay: {events:?}");
    assert!(r.settled(&fine), "another candidate still settles");
    let state: String = r.raw().query_row("SELECT state FROM r_board_schedule WHERE \"by\" = ?1", [scheduler.as_str()], |row| row.get(0)).unwrap();
    assert_ne!(state, "live", "the due schedule fired in the same tick");
    // The history has no hole where the undone events were.
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    let wanted: Vec<u64> = (before as u64 + 1..=before as u64 + events.len() as u64).collect();
    assert_eq!(seqs, wanted, "its events' places given back");
    assert_eq!(last_seq(&r), before + events.len() as i64);

    // Tried again on each sweep, and settled once it can be.
    r.tick_at(START + 3 * HOUR + SWEEP);
    assert!(!r.settled(&broken));
    r.sql("UPDATE r_outcome SET body = json_set(body, '$.id', ?1) WHERE id = ?1", [outcome.as_str()]);
    let events = r.tick_at(START + 3 * HOUR + 2 * SWEEP);
    assert!(r.settled(&broken), "settled once it can be");
    assert!(events_of(&events, EventKind::OutcomeHandedOver).iter().any(|e| e.row.id == outcome.as_str()), "its outcome forgets it");
}

/// Pre-expiry idle compaction's `waiting` reads auto-settle's own fields
/// and job predicate for one thread
/// (`SqliteStore::waiting_on_background_work`): a job of another thread
/// whose end wakes it (`notify_thread`), an active direct helper of its own
/// (running, holding background work, words queued), and a peer's question
/// either way: put to it, or put by it and still open there. Each cleared,
/// it waits on nothing.
#[test]
fn waiting_on_background_work_reads_auto_settles_guards() {
    let waits = |r: &Rec, t: &ThreadId| r.w.store.waiting_on_background_work(t).unwrap().unwrap();

    // A job of another thread whose end wakes it.
    let mut r = Rec::new("waiting-notify-job");
    let t = r.home("Waiting on a build");
    let other = r.home("Building elsewhere");
    let job = created_id(&r.w.ok(r.w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: other.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })));
    assert!(!waits(&r, &t), "another thread's job, waking nobody here");
    r.sql("UPDATE r_job SET body = json_set(body, '$.notify_on_end', json('true'), '$.notify_thread', ?1) WHERE id = ?2", rusqlite::params![t.as_str(), job.as_str()]);
    assert!(waits(&r, &t), "a job whose end wakes it");
    r.gone("r_job", &job);
    assert!(!waits(&r, &t), "that job gone");

    // An active direct helper of its own.
    for busy in ["running", "holds", "queued-words"] {
        let mut r = Rec::new(&format!("waiting-helper-{busy}"));
        let t = r.home("Parent");
        let helper = r.home("Helper");
        r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
        assert!(!waits(&r, &t), "{busy}: an idle helper");
        match busy {
            "running" => r.set_state(&helper, "running"),
            "holds" => r.set_json(&helper, "$.holds_work", json!(true)),
            _ => r.set_json(&helper, "$.queued", json!([{ "id": "msg_1", "text": "next" }])),
        }
        assert!(waits(&r, &t), "{busy}: its helper at work");
        match busy {
            "running" => r.set_state(&helper, "warm"),
            "holds" => r.set_json(&helper, "$.holds_work", json!(false)),
            _ => r.set_json(&helper, "$.queued", json!([])),
        }
        assert!(!waits(&r, &t), "{busy}: its helper idle again");
    }

    // A question put to it.
    let mut r = Rec::new("waiting-peer-in");
    let t = r.home("Asked");
    let asker = r.home("Asker");
    r.set_json(&t, "$.peer_questions", json!([{ "id": "pq1", "from": asker, "text": "Which port?", "at": START }]));
    assert!(waits(&r, &t), "a question put to it");
    r.set_json(&t, "$.peer_questions", json!([]));
    assert!(!waits(&r, &t), "answered");

    // A question it put to a peer, still open there.
    let mut r = Rec::new("waiting-peer-out");
    let t = r.home("Asker");
    let peer = r.home("Peer");
    r.set_json(&peer, "$.peer_questions", json!([{ "id": "pq2", "from": t, "text": "Which port?", "at": START }]));
    assert!(waits(&r, &t), "a question it put");
    r.set_json(&peer, "$.peer_questions", json!([]));
    assert!(!waits(&r, &t), "answered there");
}
