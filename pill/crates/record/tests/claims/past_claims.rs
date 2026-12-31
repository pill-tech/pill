//! A task's past threads (gap G20): each time a claim on an item ends, the
//! hub notes it in the item's `past_claims`, with the thread, its role's
//! name, how it ended, when, and the item's round then; `past_count` counts
//! them all. Closing reads `finished`; an archived, removed or stuck thread,
//! a stopped project or a reclaim by hand `stopped`; a lapsed lease or the
//! hub's idle reclaim `timed_out`; a release, hand-on, park or drop, by
//! whoever, `handed_back`. A row from before it was kept reads with none.
//!
//! Run with `cargo test -p pill-record --test claims past_claims::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

/// A project, a "Writer" role in it, and an open item any agent may pick
/// up (never started by the hub on its own).
fn setup(w: &mut World) -> (ProjectId, RoleId, ItemId) {
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let scope = Scope::Project { project: launch.clone() };
    let writer = w.role("Writer", |r| r.scope = scope);
    let item = new_item(w, &kit, "Write the release text");
    (launch, writer, item)
}

fn new_item(w: &mut World, kit: &OutcomeId, title: &str) -> ItemId {
    let mut file = item_under(kit, title);
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

fn close_by(w: &mut World, thread: &ThreadId, item: &ItemId) {
    w.ok(
        World::agent(thread),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "sent".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
}

fn reopen(w: &mut World, item: &ItemId) {
    w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "once more".into() }));
}

fn release_by(w: &mut World, thread: &ThreadId, item: &ItemId) {
    w.ok(World::agent(thread), Command::ItemRelease(ItemRelease { item: item.clone(), note: Some("over to someone else".into()) }));
}

fn ends(item: &Item) -> Vec<(ThreadId, &str, ClaimEndReason, u32)> {
    item.past_claims.iter().map(|p| (p.thread.clone(), p.role.as_str(), p.ended_how, p.round)).collect()
}

#[test]
fn a_close_while_claimed_reads_finished() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    assert!(w.item(&text).past_claims.is_empty(), "a live claim is not past");

    let at = w.now;
    close_by(&mut w, &thread, &text);
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(thread.clone(), "Writer", ClaimEndReason::Finished, 0)]);
    assert_eq!(item.past_claims[0].ended_at, at);
    assert_eq!(item.past_count, 1);
}

#[test]
fn a_release_reads_handed_back() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    release_by(&mut w, &thread, &text);
    let item = w.item(&text);
    assert_eq!(ends(&item), vec![(thread, "Writer", ClaimEndReason::HandedBack, 0)]);
    assert_eq!(item.past_count, 1);
}

#[test]
fn a_hand_on_and_a_park_read_handed_back() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    w.ok(
        World::agent(&thread),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            clear_target: false,
            target: None,
            item: text.clone(),
            holder: Holder::Agent { role: None },
            note: Some("over to anyone".into()),
            epoch: None,
            auto_dispatch: None,
            handoff: None,
            handoff_post: None,
        }),
    );
    w.claim(&thread, &text, HOUR).unwrap();
    w.ok(
        World::agent(&thread),
        Command::ItemPark(ItemPark { item: text.clone(), until: Some(w.now + DAY), event: None, epoch: None }),
    );
    let item = w.item(&text);
    assert_eq!(
        ends(&item),
        vec![(thread.clone(), "Writer", ClaimEndReason::HandedBack, 0), (thread, "Writer", ClaimEndReason::HandedBack, 0)]
    );
    assert_eq!(item.past_count, 2);
}

#[test]
fn a_lapsed_lease_reads_timed_out_whether_the_hub_or_a_new_claim_ends_it() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let first = w.thread_in(&launch, &writer, "Writer one");
    let second = w.thread_in(&launch, &writer, "Writer two");

    // The hub's own sweep ends it.
    w.claim(&first, &text, HOUR).unwrap();
    w.pass(2 * HOUR);
    w.tick();
    let item = w.item(&text);
    assert!(item.claim.is_none(), "the lease lapsed: {:?}", item.claim);
    assert_eq!(ends(&item), vec![(first.clone(), "Writer", ClaimEndReason::TimedOut, 0)]);

    // Another thread takes it over before any sweep: the same.
    w.claim(&second, &text, HOUR).unwrap();
    w.pass(2 * HOUR);
    w.claim(&first, &text, HOUR).unwrap();
    let item = w.item(&text);
    assert_eq!(item.claim.as_ref().map(|c| &c.thread), Some(&first));
    assert_eq!(
        ends(&item),
        vec![(first.clone(), "Writer", ClaimEndReason::TimedOut, 0), (second, "Writer", ClaimEndReason::TimedOut, 0)]
    );
    assert_eq!(item.past_count, 2);

    // Its own thread claiming it again is the same claim going on: nothing
    // is noted.
    w.claim(&first, &text, HOUR).unwrap();
    assert_eq!(w.item(&text).past_count, 2);
}

#[test]
fn an_archived_thread_reads_stopped() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let first = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&first, &text, HOUR).unwrap();
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(first, "Writer", ClaimEndReason::Stopped, 0)]);
}

/// A removed thread lets go of its claims first (`let_go`), while its row
/// still says its role: stopped, with the role's name.
#[test]
fn a_removed_thread_reads_stopped() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: thread.clone() }.into()));
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(thread, "Writer", ClaimEndReason::Stopped, 0)]);
}

/// A drop is never the task done: whoever drops it, its holder, a helper
/// of it, Hive or a member, the claim reads handed back.
#[test]
fn a_drop_reads_handed_back_whoever_drops_it() {
    let mut w = World::new();
    let (launch, writer, _) = setup(&mut w);
    let kit = w.outcome(&launch, "Launch day");
    let hive = w.hive(&launch);
    let holder = w.thread_in(&launch, &writer, "Writer one");
    let mut helper = new_thread(Some(&launch), "Writer one's helper");
    helper.parent = Some(ThreadParent { thread: holder.clone(), parent_as: ParentAs::Helper });
    helper.origin = Some(ThreadOrigin::Thread { thread: holder.clone() });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(helper)));
    let member = w.member();
    for (by, title) in [
        (World::agent(&holder), "Dropped by its holder"),
        (World::agent(&helper), "Dropped by its holder's helper"),
        (World::agent(&hive), "Dropped by Hive"),
        (member, "Dropped by the member"),
    ] {
        let item = new_item(&mut w, &kit, title);
        w.claim(&holder, &item, HOUR).unwrap();
        w.ok(by, Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "No longer needed".into() }));
        let dropped = w.item(&item);
        assert_eq!(dropped.state, ItemState::Dropped, "{title}");
        assert_eq!(ends(&dropped), vec![(holder.clone(), "Writer", ClaimEndReason::HandedBack, 0)], "{title}");
    }
}

#[test]
fn a_release_by_the_member_of_a_threads_claim_reads_handed_back() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    w.ok(w.member(), Command::ItemRelease(ItemRelease { item: text.clone(), note: Some("taking it back".into()) }));
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(thread, "Writer", ClaimEndReason::HandedBack, 0)]);
}

#[test]
fn a_stopped_project_reads_stopped() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, 50 * HOUR).unwrap();
    w.ok(w.member(), Command::ProjectStop(ProjectPause { project: launch.clone(), reason: "Stop".into(), keep: Keep::default() }));
    let item = w.item(&text);
    assert!(item.claim.is_none(), "{:?}", item.claim);
    assert_eq!(ends(&item), vec![(thread, "Writer", ClaimEndReason::Stopped, 0)]);
}

/// The hub's stuck verdict, with its reason, hands the task on: stopped.
#[test]
fn a_stuck_verdict_reads_stopped() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let office = w.place("The office machine", 4);
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: launch.clone(), threads: Some(vec![PlaceSwitch { place: office, on: true }]), jobs: None, job_box: None }),
    );
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, 4 * HOUR).unwrap();
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn.expect("a turn");
    let on = |reason: Option<&str>| OnTurn { thread: thread.clone(), turn: turn.clone(), reason: reason.map(str::to_owned) };
    w.hub(Command::HubNudged(on(None))).unwrap();
    w.pass(30 * MINUTE);
    w.hub(Command::HubStuck(on(Some("judged stuck: it waits on nothing that will come")))).unwrap();
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(thread, "Writer", ClaimEndReason::Stopped, 0)]);
}

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Hive's `item.batch` reclaim takes the claim back by hand: stopped; the
/// hub taking back a claim idle past the project's policy: timed out. The
/// same `reclaim_claim` underneath, told apart only by how it ended.
#[test]
fn a_batch_reclaim_reads_stopped_and_the_hubs_idle_reclaim_timed_out() {
    let mut w = World::new();
    let (launch, writer, by_hand) = setup(&mut w);
    let kit = w.outcome(&launch, "Launch day");
    let idle = new_item(&mut w, &kit, "Left idle");
    let hive = w.hive(&launch);
    let first = w.thread_in(&launch, &writer, "Writer one");
    let second = w.thread_in(&launch, &writer, "Writer two");
    w.claim(&first, &by_hand, 50 * HOUR).unwrap();
    w.claim(&second, &idle, 50 * HOUR).unwrap();

    let batched = w.ok(World::agent(&hive), command("item.batch", serde_json::json!({ "action": "reclaim", "items": [by_hand] })));
    assert!(matches!(&batched.output, Output::Batched { succeeded: 1, .. }), "{:?}", batched.output);
    assert_eq!(ends(&w.item(&by_hand)), vec![(first, "Writer", ClaimEndReason::Stopped, 0)]);

    // Idle past the nudge, then past the reclaim: the hub takes it back.
    w.pass(4 * HOUR + MINUTE);
    w.tick();
    for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&launch)) {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
    w.pass(21 * HOUR);
    w.tick();
    let item = w.item(&idle);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(second, "Writer", ClaimEndReason::TimedOut, 0)]);
}

/// A record kept in a file, and its path, so a test can take away with raw
/// SQL a row the commands never would.
fn on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-past-claims-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// A thread whose row is gone by the time its claim ends (its lease lapses
/// at the hub's tick) reads with an empty role, and the tick goes on: the
/// history never stops what ended the claim.
#[test]
fn a_gone_thread_reads_with_an_empty_role() {
    let (mut w, path) = on_disk("gone-thread");
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [thread.as_str()]).unwrap(), 1);
    drop(raw);
    w.pass(2 * HOUR);
    w.tick();
    let item = w.item(&text);
    assert!(item.claim.is_none());
    assert_eq!(ends(&item), vec![(thread, "", ClaimEndReason::TimedOut, 0)]);
}

/// A role whose row is gone reads empty, never its raw id.
#[test]
fn a_gone_role_reads_empty_never_its_id() {
    let (mut w, path) = on_disk("gone-role");
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_role WHERE id = ?", [writer.as_str()]).unwrap(), 1);
    drop(raw);
    w.ok(w.member(), Command::ItemRelease(ItemRelease { item: text.clone(), note: None }));
    assert_eq!(ends(&w.item(&text)), vec![(thread, "", ClaimEndReason::HandedBack, 0)]);
}

#[test]
fn rounds_count_up_from_zero_as_the_item_comes_back() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");

    w.claim(&thread, &text, HOUR).unwrap();
    close_by(&mut w, &thread, &text);
    reopen(&mut w, &text);
    w.claim(&thread, &text, HOUR).unwrap();
    close_by(&mut w, &thread, &text);
    reopen(&mut w, &text);
    w.claim(&thread, &text, HOUR).unwrap();
    release_by(&mut w, &thread, &text);

    let item = w.item(&text);
    assert_eq!(item.round, 2);
    assert_eq!(item.past_claims.iter().map(|p| p.round).collect::<Vec<_>>(), vec![0, 1, 2]);
    assert_eq!(
        item.past_claims.iter().map(|p| p.ended_how).collect::<Vec<_>>(),
        vec![ClaimEndReason::Finished, ClaimEndReason::Finished, ClaimEndReason::HandedBack]
    );
    assert_eq!(item.past_count, 3);
}

#[test]
fn a_thread_started_with_no_role_reads_its_projects_default_role() {
    let mut w = World::new();
    let (launch, _, text) = setup(&mut w);
    // A project's thread started with no role picked is its workhorse.
    let thread = w.thread(Some(&launch), "Anyone");
    w.claim(&thread, &text, HOUR).unwrap();
    release_by(&mut w, &thread, &text);
    assert_eq!(ends(&w.item(&text)), vec![(thread, "workhorse", ClaimEndReason::HandedBack, 0)]);
}

#[test]
fn the_wire_is_additive_and_a_row_from_before_reads_with_none() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);

    // Never claimed: neither field is written.
    let fresh = serde_json::to_value(w.item(&text)).unwrap();
    assert!(fresh.get("past_claims").is_none(), "{fresh}");
    assert!(fresh.get("past_count").is_none(), "{fresh}");
    let legacy: Item = serde_json::from_value(fresh).unwrap();
    assert!(legacy.past_claims.is_empty());
    assert_eq!(legacy.past_count, 0);

    // Once one ended: snake case on the wire, and it reads back the same.
    let thread = w.thread_in(&launch, &writer, "Writer one");
    w.claim(&thread, &text, HOUR).unwrap();
    w.pass(2 * HOUR);
    w.tick();
    let item = w.item(&text);
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["past_count"], 1);
    assert_eq!(json["past_claims"][0]["ended_how"], "timed_out");
    assert_eq!(json["past_claims"][0]["role"], "Writer");
    assert_eq!(json["past_claims"][0]["round"], 0);
    assert_eq!(serde_json::from_value::<Item>(json).unwrap(), item);

    // A past claim written without a role or a round reads with neither.
    let past: PastClaim = serde_json::from_value(serde_json::json!({
        "thread": thread, "ended_how": "handed_back", "ended_at": 5
    }))
    .unwrap();
    assert_eq!(past.role, "");
    assert_eq!(past.round, 0);
    for (how, word) in [
        (ClaimEndReason::Finished, "finished"),
        (ClaimEndReason::Stopped, "stopped"),
        (ClaimEndReason::TimedOut, "timed_out"),
        (ClaimEndReason::HandedBack, "handed_back"),
    ] {
        assert_eq!(serde_json::to_value(how).unwrap(), word);
    }
}

#[test]
fn only_the_newest_past_claims_are_kept_and_all_are_counted() {
    let mut w = World::new();
    let (launch, writer, text) = setup(&mut w);
    let thread = w.thread_in(&launch, &writer, "Writer one");
    let mut item = w.item(&text);
    for n in 0..(PAST_CLAIMS_KEPT as u32 + 5) {
        item.push_past_claim(PastClaim { thread: thread.clone(), role: "Writer".into(), ended_how: ClaimEndReason::HandedBack, ended_at: n.into(), round: n, claimed_at: None });
    }
    assert_eq!(item.past_claims.len(), PAST_CLAIMS_KEPT);
    assert_eq!(item.past_count, PAST_CLAIMS_KEPT as u32 + 5);
    assert_eq!(item.past_claims.first().map(|p| p.round), Some(5), "the oldest went first");
    assert_eq!(item.past_claims.last().map(|p| p.round), Some(PAST_CLAIMS_KEPT as u32 + 4));
}
