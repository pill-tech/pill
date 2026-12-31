//! A thread that waits in the queue for its role to have room (`at_once`)
//! takes no turn, so it cannot renew its claims: the runner's claim
//! keepalive (`runner/delegation.rs`) renews them for it, asking the record
//! which of the threads whose claims are due wait for that alone
//! (`SqliteStore::role_room_waiters`). Not one its project's pause, an open
//! ask or a full place holds back, whatever its queue entry says it waited
//! for as it entered; nor one that could not start with room everywhere (its
//! model down, its place off), nor one whose entry starts no turn.
//!
//! `itm_01MARWH9SFXH6E2HS50Z3PM29K` (`waves/active #75914`, R1). The
//! runner's own wiring: `limit_claim_keepalive.rs` in `pill-hub`.
//!
//! Run with `cargo test -p pill-record --test claims role_room_leases::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;
use serde_json::{json, Value};
use std::path::PathBuf;

const LEASE: Millis = DEFAULT_ITEM_LEASE_MS;
/// How near its end the keepalive renews a lease, and how often it looks
/// (`LIMIT_LEASE_RENEW_MARGIN_MS`, `ORPHAN_CLAIM_SWEEP_EVERY`).
const MARGIN: Millis = 10 * MINUTE;

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Two workers of a role that runs one at once: one holds an item, the
/// other runs, so the first waits for the role's room.
struct Desk {
    w: World,
    project: ProjectId,
    role: RoleId,
    worker: ThreadId,
    busy: ThreadId,
    item: ItemId,
}

fn desk() -> Desk {
    desk_in(World::new())
}

/// [`desk`], its record in a file, so a test may write a row as an older
/// record or a lost turn leaves it.
fn file_desk(tag: &str) -> (Desk, Scratch) {
    let dir = std::env::temp_dir().join(format!("pill-role-room-leases-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = SqliteStore::open(dir.join("record.db")).unwrap();
    (desk_in(World::with(store)), Scratch(dir))
}

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Scratch {
    /// `id`'s row in `table` with `value` at `$.key`.
    fn set(&self, table: &str, id: &str, key: &str, value: Value) {
        let raw = rusqlite::Connection::open(self.0.join("record.db")).unwrap();
        let sql = format!("UPDATE {table} SET body = json_set(body, '$.{key}', json(?1)) WHERE id = ?2");
        assert_eq!(raw.execute(&sql, [value.to_string().as_str(), id]).unwrap(), 1, "{sql}");
    }
}

fn desk_in(mut w: World) -> Desk {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let role = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    // Only the lease ends a claim here.
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 0, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 0, "failed_reclaim_mins": 0 })));
    let worker = w.thread_in(&project, &role, "Worker");
    let busy = w.thread_in(&project, &role, "Busy");
    let mut file = item_under(&outcome, "Print the flyers");
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
    Desk { w, project, role, worker, busy, item }
}

impl Desk {
    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn entry(&self) -> QueueEntry {
        self.w.store.find::<QueueEntry>(&Runner::Thread { thread: self.worker.clone() }.key()).unwrap().expect("the worker's place in the queue")
    }

    fn at_once(&mut self, limit: u32) {
        self.w.ok(self.w.member(), command("role.update", json!({ "role": self.role, "at_once": limit })));
    }

    fn wants(&mut self, thread: &ThreadId) -> Output {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
    }

    fn ends(&mut self, thread: &ThreadId, how: HowEnded) {
        let turn = self.row(thread).turn;
        let reason = (how == HowEnded::Failed).then(|| "the provider is overloaded".to_owned());
        self.w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap();
    }

    /// The worker asks for a turn as the other runs, and waits.
    fn queued(&mut self) -> Capacity {
        assert_eq!(self.wants(&self.busy.clone()), Output::Started, "the premise");
        let Output::Queued { waits_for, .. } = self.wants(&self.worker.clone()) else { panic!("the premise: it waits") };
        assert_eq!(self.row(&self.worker).state, ThreadState::Queued);
        waits_for
    }

    /// Whether the worker waits for its role's room alone.
    fn waits(&self) -> bool {
        let asked = [self.worker.clone(), self.busy.clone()];
        let waiting = self.w.store.role_room_waiters(&asked, self.w.now).unwrap();
        assert!(!waiting.contains(&self.busy), "one that runs waits for nothing");
        waiting.contains(&self.worker)
    }

    /// The minute the worker's claim is lost at, looked at each minute by the
    /// keepalive, it waiting in the queue all along.
    fn lapses(&mut self, what: &str) -> Option<Millis> {
        (1..=3 * LEASE / MINUTE).find(|n| {
            self.w.pass(MINUTE);
            self.look();
            self.w.tick();
            assert_eq!(self.row(&self.worker).state, ThreadState::Queued, "{what}: the premise: queued at minute {n}");
            self.w.item(&self.item).claim.is_none()
        })
    }

    /// The keepalive's look: a due claim of a thread that waits for its
    /// role's room is renewed by the hub.
    fn look(&mut self) {
        let Some(claim) = self.w.item(&self.item).claim else { return };
        let left = claim.lease_until - self.w.now;
        if left > 0 && left <= MARGIN && self.waits() {
            self.w.hub(Command::ItemRenew(ItemClaim { item: self.item.clone(), thread: Some(self.worker.clone()), lease: LEASE })).unwrap();
        }
    }
}

/// A worker whose blocking ask is answered while its role is full waits for
/// room, its last turn completed or failed. It keeps its claim for hours,
/// idle marks untouched, until the slot frees and it runs; without the
/// keepalive it loses it as the one lease the answer gave runs out.
#[test]
fn a_claim_outlives_its_lease_while_its_thread_waits_for_its_roles_room() {
    for (how, kept) in [(HowEnded::Completed, true), (HowEnded::Failed, true), (HowEnded::Completed, false), (HowEnded::Failed, false)] {
        let what = format!("{how:?}, kept alive: {kept}");
        let mut d = desk();
        d.at_once(1);
        let (worker, busy) = (d.worker.clone(), d.busy.clone());
        assert_eq!(d.wants(&worker), Output::Started);
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let Actor::Member { member } = d.w.member() else { panic!("the member") };
        let raised = d.w.ok(
            World::agent(&worker),
            command(
                "ask.raise",
                json!({
                    "item": d.item, "thread": worker, "to": member, "title": "May we print?", "blocking": true, "parts": [part],
                    "context": "The printer waits on this before the kit goes out.",
                }),
            ),
        );
        let ask: AskId = made(&raised);
        d.ends(&worker, how);
        assert_eq!(d.wants(&busy), Output::Started, "{what}: the premise: the slot is the other's");
        d.w.ok(d.w.member(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": AnswerValue::Yes, "through": "the app" })));
        if d.row(&worker).state != ThreadState::Queued {
            assert!(matches!(d.wants(&worker), Output::Queued { waits_for: Capacity::Role { .. }, .. }), "{what}: the premise");
        }
        let before = d.w.item(&d.item).claim.expect("its claim");

        let mut lost = None;
        for n in 1..=180 {
            d.w.pass(MINUTE);
            if kept {
                d.look();
            }
            d.w.tick();
            assert_eq!(d.row(&worker).state, ThreadState::Queued, "{what}: the premise: queued at minute {n}");
            if d.w.item(&d.item).claim.is_none() {
                lost = Some(n);
                break;
            }
        }
        if !kept {
            assert_eq!(lost, Some(LEASE / MINUTE), "{what}");
            continue;
        }
        assert_eq!(lost, None, "{what}");
        let after = d.w.item(&d.item).claim.unwrap();
        assert_eq!((&after.thread, after.epoch), (&worker, before.epoch), "{what}: the same claim");
        assert_eq!((after.active_at, after.nudged_at, after.idle_check_ins), (before.active_at, before.nudged_at, before.idle_check_ins), "{what}: no activity");

        d.ends(&busy, HowEnded::Completed);
        assert_eq!(d.row(&worker).state, ThreadState::Running, "{what}: let in");
        assert!(!d.waits(), "{what}: it waits no more");
        assert_eq!(d.w.item(&d.item).claim.map(|claim| (claim.thread, claim.epoch)), Some((worker, before.epoch)), "{what}: it runs on its claim");
    }
}

/// One its project's pause or an open ask holds back waits for more than
/// its role's room, and does again once that is over.
#[test]
fn one_held_back_by_a_pause_or_an_ask_does_not_wait_for_room_alone() {
    let mut d = desk();
    assert!(!d.waits(), "at rest");
    d.at_once(1);
    assert!(matches!(d.queued(), Capacity::Role { .. }));
    assert!(d.waits());

    let project = d.project.clone();
    d.w.ok(d.w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    assert_eq!(d.row(&d.worker).state, ThreadState::Queued, "the premise");
    assert!(!d.waits(), "its project is paused");
    d.w.ok(d.w.member(), command("project.resume", json!({ "project": project })));
    assert!(d.waits(), "resumed");

    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let Actor::Member { member } = d.w.member() else { panic!("the member") };
    let raised = d.w.ok(
        World::agent(&d.worker),
        command("ask.raise", json!({ "item": d.item, "thread": d.worker, "to": member, "title": "May we print?", "blocking": true, "parts": [part], "context": "The printer waits on this." })),
    );
    assert_eq!(d.row(&d.worker).state, ThreadState::Queued, "the premise");
    assert!(!d.waits(), "its ask blocks it: the record keeps its claims itself");
    d.w.ok(d.w.member(), command("ask.withdraw", json!({ "ask": made::<AskId>(&raised), "note": "Not needed" })));
    assert!(d.waits(), "withdrawn");
}

/// What it waits for is what it lacks now, not what its queue entry says it
/// lacked as it entered: the role's room, or a place's.
#[test]
fn what_it_waits_for_is_weighed_now_not_as_it_entered() {
    // Entered for the role's room; the role has room now, its place none.
    let mut d = desk();
    d.w.place("The desk", 1);
    d.at_once(1);
    assert!(matches!(d.queued(), Capacity::Role { .. }));
    assert!(d.waits());
    d.at_once(2);
    assert_eq!(d.row(&d.worker).state, ThreadState::Queued, "the premise: its place is full");
    assert!(matches!(d.entry().waits_for, Capacity::Role { .. }), "the premise: its entry says the role still");
    assert!(!d.waits(), "it waits for the place");

    // Entered for the place's room; the role is full now.
    let mut d = desk();
    d.w.place("The desk", 1);
    d.at_once(2);
    assert!(matches!(d.queued(), Capacity::Place { .. }));
    assert!(!d.waits());
    d.at_once(1);
    assert!(matches!(d.entry().waits_for, Capacity::Place { .. }), "the premise: its entry says the place still");
    assert!(d.waits(), "its role is full");
}

/// Its role is full, and it could not start with room everywhere either: its
/// model is down, its place off, or none of the places it is offered one its
/// role may use. Not kept alive, its claim runs out with its lease, though
/// its entry says it waits for the role. Its role and its place both full,
/// with nothing else in its way, it is.
#[test]
fn one_that_could_not_start_with_room_does_not_wait_for_room_alone() {
    const MODEL: &str = "careful";
    let model = |d: &mut Desk, state: ModelState| {
        d.w.hub(Command::HubModelState(ModelStateSet { model: MODEL.into(), state })).unwrap();
    };
    for what in ["its model is down", "its place is off", "its role may use no place offered", "its place is full too"] {
        let mut d = desk();
        d.w.account("the main account");
        d.w.runs_on("the main account");
        d.w.ok(d.w.member(), Command::ModelAdd(ModelAdd { name: MODEL.into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
        model(&mut d, ModelState::Up);
        let place = d.w.place("The desk", 1);
        let laptop = d.w.place("The laptop", 1);
        d.w.ok(d.w.member(), command("project.set_places", json!({ "project": d.project, "threads": [{ "place": place, "on": true }] })));
        d.w.ok(d.w.member(), command("role.update", json!({ "role": d.role, "model": MODEL, "at_once": 1 })));
        assert!(matches!(d.queued(), Capacity::Role { .. }), "{what}: the premise");
        assert_eq!(d.row(&d.busy).place, Some(place.clone()), "{what}: the premise: the other fills the place");
        assert!(d.waits(), "{what}: before that");

        // Put in its way, or taken out of it again.
        let bar = |d: &mut Desk, there: bool| match what {
            "its model is down" => model(d, if there { ModelState::Down { since: 1 } } else { ModelState::Up }),
            "its place is off" => {
                d.w.ok(d.w.member(), command("place.update", json!({ "place": place, "state": if there { "off" } else { "on" } })));
            }
            "its role may use no place offered" => {
                d.w.ok(d.w.member(), command("role.update", json!({ "role": d.role, "may_use": { "places": [if there { &laptop } else { &place }] } })));
            }
            _ => {}
        };
        bar(&mut d, true);
        assert_eq!(d.row(&d.busy).state, ThreadState::Running, "{what}: the premise: the role is full still");
        assert!(matches!(d.entry().waits_for, Capacity::Role { .. }), "{what}: the premise: its entry says the role still");
        if what == "its place is full too" {
            assert_eq!(d.lapses(what), None, "{what}: kept alive");
            continue;
        }
        assert!(!d.waits(), "{what}");
        bar(&mut d, false);
        assert!(d.waits(), "{what}: no more, so it waits for room alone again");
        bar(&mut d, true);
        assert_eq!(d.lapses(what), Some(LEASE / MINUTE), "{what}: its claim runs out");
    }
}

/// One whose entry the queue starts no turn for waits for no role's room,
/// its role full: moved to wait for a resource, let in already at a machine
/// that is away, or with nothing left to run.
#[test]
fn one_whose_entry_starts_no_turn_does_not_wait_for_room() {
    // Moved to a resource another holds.
    let mut d = desk();
    d.at_once(1);
    assert!(matches!(d.queued(), Capacity::Role { .. }));
    assert!(d.waits());
    let printer = d.w.resource("The printer", 1);
    d.w.ok(World::agent(&d.busy), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let who = Runner::Thread { thread: d.worker.clone() };
    d.w.ok(d.w.member(), Command::QueueMove(QueueMove { who, to: Capacity::Resource { resource: printer } }));
    assert_eq!(d.row(&d.worker).state, ThreadState::Queued, "the premise");
    assert!(matches!(d.entry().waits_for, Capacity::Resource { .. }), "the premise");
    assert!(!d.waits(), "it waits for the resource");
    assert_eq!(d.lapses("moved to a resource"), Some(LEASE / MINUTE), "its claim runs out");

    // Its turn let in already, its machine away.
    let (mut d, file) = file_desk("stranded");
    let place = d.w.place("The desk", 4);
    d.at_once(1);
    assert!(matches!(d.queued(), Capacity::Role { .. }));
    assert!(d.waits());
    file.set("r_queue_entry", &Runner::Thread { thread: d.worker.clone() }.key(), "stranded", json!([place]));
    assert_eq!(d.entry().stranded, vec![place], "the premise");
    assert!(!d.waits(), "its turn was let in");

    // No turn and nothing queued: a wait a lost turn left behind.
    let (mut d, file) = file_desk("turnless");
    d.at_once(1);
    assert!(matches!(d.queued(), Capacity::Role { .. }));
    assert!(d.waits());
    file.set("r_thread", d.worker.as_str(), "turn", Value::Null);
    file.set("r_thread", d.worker.as_str(), "queued", json!([]));
    let row = d.row(&d.worker);
    assert!(row.state == ThreadState::Queued && row.turn.is_none() && row.queued.is_empty(), "the premise: {row:?}");
    assert!(!d.waits(), "nothing waits to run");
}
