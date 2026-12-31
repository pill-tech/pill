//! A client that holds a working set (`working_set`): a catch-up sends it
//! the threads that matter now, their `seen` rows and the latest notices,
//! never the thousands of workers and check-ins at rest nor archived
//! threads nothing names; a warm catch-up never leaves a row it holds
//! stale; a catch-up after it fell behind is cut the same; and what it does
//! not hold it reads a page at a time. A client without it is sent every
//! row, as before.
//!
//! The record here is played: rows put as given, so a thread can be any
//! kind of thread (a hidden check-in, a dispatched worker, a pinned
//! discussion) without the commands that make each.

mod common;
mod synth;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use common::*;
use synth::*;
use pill_proto::client::{ClientFrame, FeedFrame, GetRequest, Have, Hello, Pace, PageGot, Part, ThreadPageBucket, Wanted, ITEMS_PAGE_NO_OUTCOME_FEATURE, OTHER_ITEM_COUNTS_FEATURE, SLOW_LINK_TUNING_FEATURE, THREADS_PAGE_FILTERS_FEATURE, THREADS_PAGE_SCOPES_FEATURE, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE};
use pill_proto::client::ThreadPageSearchKind as ThreadSearchKind;
use pill_proto::*;
use pill_sync::Config;
use serde_json::json;

// ---------------------------------------------------------------------------
// A client
// ---------------------------------------------------------------------------

fn ws_hello(have: Have, project: Option<&ProjectId>) -> Hello {
    Hello {
        token: "owner".into(),
        have,
        project: project.cloned(),
        parts: true,
        features: vec!["catch_up_parts".into(), WORKING_SET_FEATURE.into()],
        ..Hello::default()
    }
}

fn threads_held(client: &Client) -> HashSet<ThreadId> {
    client.rows[2].values().filter_map(|row| if let AnyRow::Thread(t) = row { Some(t.id.clone()) } else { None }).collect()
}

fn seen_held(client: &Client) -> Vec<Seen> {
    client.rows[2].values().filter_map(|row| if let AnyRow::Seen(s) = row { Some(s.clone()) } else { None }).collect()
}

fn notices_held(client: &Client) -> HashSet<NoticeId> {
    client.rows[1].values().filter_map(|row| if let AnyRow::Notice(n) = row { Some(n.id.clone()) } else { None }).collect()
}

async fn get(client: &mut Client, req: u64, what: Wanted) -> FeedFrame {
    client.send(ClientFrame::Get(GetRequest { req, what })).await;
    assert!(client.until(Duration::from_secs(10), |c| c.replies.contains_key(&req)).await, "no answer to {req}");
    client.replies.remove(&req).unwrap()
}

fn items_held(client: &Client) -> HashMap<ItemId, Item> {
    client.rows[1].values().filter_map(|row| if let AnyRow::Item(i) = row { Some((i.id.clone(), Item::clone(i))) } else { None }).collect()
}

/// `item` as it stands once said to be stuck.
fn stuck(mut item: serde_json::Value) -> serde_json::Value {
    item["stuck"] = json!({"reason": "Waits on the new icons", "by": {"kind": "hub"}, "at": START});
    item
}

/// `item` once on a member.
fn on_member(mut item: serde_json::Value, member: &MemberId) -> serde_json::Value {
    item["holder"] = json!({"kind": "member", "member": member});
    item
}

fn page_of(frame: FeedFrame) -> PageGot {
    match frame {
        FeedFrame::ThreadsPage(page) | FeedFrame::NoticesPage(page) | FeedFrame::ItemsPage(page) => page,
        other => panic!("not a page: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// A small workspace with one of each kind
// ---------------------------------------------------------------------------

struct Small {
    synth: Synth,
    member: MemberId,
    on_screen: ProjectId,
    other: ProjectId,
    archived_project: ProjectId,
    /// The threads the working set holds, and those it never does.
    held: HashSet<ThreadId>,
    left: HashSet<ThreadId>,
    /// Notices it holds.
    notices: HashSet<NoticeId>,
    running: ThreadId,
    /// Open items it holds.
    items: HashSet<ItemId>,
}

fn small() -> Small {
    let t = templates();
    let synth = Synth::new();
    let member = MemberId::from_ulid(ulid(4_000_000));
    let on_screen = project_id(1);
    let other = project_id(2);
    let archived_project = project_id(3);
    synth.put_all(vec![project_row(1, "active"), project_row(2, "active"), project_row(3, "archived")]);
    let mut held = HashSet::new();
    let mut left = HashSet::new();
    let mut rows = Vec::new();
    let mut n = 0;
    let mut next = || {
        n += 1;
        n
    };
    // 200 discussions on screen at rest: the first 150 as a list orders them
    // (newest made first), and the pinned one wherever it sorts. Half are
    // warm (they ran a turn once): at rest all the same, counted as any.
    let mut on_screen_ids = Vec::new();
    for _ in 0..200 {
        let k = next();
        rows.push(thread(k, Some(&on_screen), if k % 2 == 0 { "warm" } else { "asleep" }, Opener::Member, false, START + k as i64, &member));
        on_screen_ids.push(thread_id(k));
    }
    // Newest made first: the last 150 put.
    for id in on_screen_ids.iter().rev().take(150) {
        held.insert(id.clone());
    }
    for id in on_screen_ids.iter().rev().skip(150) {
        left.insert(id.clone());
    }
    // 40 of another project: 10 held; 30 on Home: 25 held.
    for place in [Some(&other), None] {
        let count = if place.is_some() { 40 } else { 30 };
        let ids: Vec<ThreadId> = (0..count)
            .map(|_| {
                let k = next();
                rows.push(thread(k, place, "asleep", Opener::Member, false, START + k as i64, &member));
                thread_id(k)
            })
            .collect();
        let most = if place.is_some() { 10 } else { 25 };
        held.extend(ids.iter().rev().take(most).cloned());
        left.extend(ids.iter().rev().skip(most).cloned());
    }
    // An archived project's discussions: none.
    for _ in 0..5 {
        let k = next();
        rows.push(thread(k, Some(&archived_project), "asleep", Opener::Member, false, START, &member));
        left.insert(thread_id(k));
    }
    // Hidden check-ins at rest, asleep or warm, and archived discussions: none.
    for _ in 0..60 {
        let k = next();
        rows.push(thread(k, Some(&on_screen), if k % 2 == 0 { "warm" } else { "asleep" }, Opener::CheckIn, false, START + 10_000 + k as i64, &member));
        left.insert(thread_id(k));
    }
    for _ in 0..30 {
        let k = next();
        rows.push(thread(k, Some(&other), "archived", Opener::Member, false, START + 20_000 + k as i64, &member));
        left.insert(thread_id(k));
    }
    // Warm in an archived project: at rest, so none, as one asleep.
    let k = next();
    rows.push(thread(k, Some(&archived_project), "warm", Opener::Member, false, START, &member));
    left.insert(thread_id(k));
    // Running (a hidden one too), and pinned (an archived one too): all.
    let k = next();
    let running = thread_id(k);
    rows.push(thread(k, Some(&other), "running", Opener::CheckIn, false, START, &member));
    held.insert(running.clone());
    for (state, origin, pinned) in [("asleep", Opener::Member, true), ("archived", Opener::Member, true)] {
        let k = next();
        rows.push(thread(k, Some(&archived_project), state, origin, pinned, START, &member));
        held.insert(thread_id(k));
    }
    // Queued, or holding background work (a hidden check-in asleep with
    // agents of its own): moving, held. Archived, it holds none that counts.
    for (state, origin, works, keep) in [("queued", Opener::Member, false, true), ("asleep", Opener::CheckIn, true, true), ("parked", Opener::CheckIn, true, true), ("archived", Opener::CheckIn, true, false)] {
        let k = next();
        let mut row = thread(k, Some(&archived_project), state, origin, false, START, &member);
        row["holds_work"] = json!(works);
        rows.push(row);
        if keep {
            held.insert(thread_id(k));
        } else {
            left.insert(thread_id(k));
        }
    }
    // Waiting on its helpers at rest, a listed discussion: moving, held, so a
    // list's Waiting section has it, as with no end. A hidden check-in
    // parked on its helpers is no list's: left out. Archived, it waits on
    // nothing that counts.
    let helpers = json!([thread_id(2)]);
    for (state, origin, field, value, keep) in [
        ("asleep", Opener::Member, "waits_on_helpers", helpers.clone(), true),
        ("parked", Opener::Member, "helper_wait_indefinite", json!(true), true),
        ("parked", Opener::CheckIn, "helper_wait_indefinite", json!(true), false),
        ("archived", Opener::Member, "waits_on_helpers", helpers, false),
    ] {
        let k = next();
        let mut row = thread(k, Some(&archived_project), state, origin, false, START, &member);
        row[field] = value;
        rows.push(row);
        if keep {
            held.insert(thread_id(k));
        } else {
            left.insert(thread_id(k));
        }
    }
    // Archived or hidden, but named: by an ask, a claimed item, an open
    // request for an integration, a recent notice's poster, or no thread's
    // notice about it. All held.
    let named: Vec<ThreadId> = (0..5)
        .map(|_| {
            let k = next();
            rows.push(thread(k, Some(&other), "archived", Opener::CheckIn, false, START, &member));
            thread_id(k)
        })
        .collect();
    held.extend(named.iter().cloned());
    synth.put_all(rows);
    // Items: one claimed elsewhere and one of the place on screen are held;
    // one elsewhere, unclaimed and on nobody, is read a page at a time.
    // One elsewhere an open ask is about, and one a pending wake is for, are held too; and an item's link to a
    // thing goes with it.
    let mut ask_about = t.ask(2, &running);
    ask_about["item"] = json!(item_id(4));
    let wake = json!({"__kind": "wake", "id": WakeId::from_ulid(ulid(3_000_000)), "target": {"kind": "item", "item": item_id(5)}, "due_at": START + 60_000,
        "event": null, "state": "pending", "fired_at": null, "rev": 0, "created_rev": 0});
    let link = json!({"__kind": "item_thing", "item": item_id(2), "thing": ThingId::from_ulid(ulid(2_000_000)), "relation": "about", "rev": 0, "created_rev": 0});
    synth.put_all(vec![
        t.ask(1, &named[0]),
        t.item(1, &other, Some(&named[1])),
        t.item(2, &other, None),
        t.item(3, &on_screen, None),
        t.item(4, &other, None),
        t.item(5, &other, None),
        access_request(1, &named[2]),
    ]);
    synth.put_all(vec![ask_about, wake, link]);
    let items: HashSet<ItemId> = [1, 3, 4, 5].into_iter().map(item_id).collect();
    // 150 notices, each put later dated earlier (as notices of past events
    // that came in late): the newest 100 by date are the first 100 put; the
    // member has not seen the last 30 put (by revision), the last posted by
    // `named[3]`, and the one before by a member about `named[4]`. Held: the
    // newest 100, and the 30 not seen.
    let mut notices = HashSet::new();
    for k in 0..150u64 {
        let poster = if k == 149 { &named[3] } else { &running };
        let mut row = notice(k, Some(&other), poster, START + (149 - k as i64) * 1000);
        if k == 148 {
            row["from"] = json!({"kind": "member", "member": member});
            row["thread"] = json!(named[4]);
        }
        synth.put(row);
        if !(100..120).contains(&k) {
            notices.insert(notice_id(k));
        }
    }
    let last_notice = synth.rev().0;
    // Seen rows: of a thread held, of one left out, and the member's marks
    // on the lists, which name no thread. Notices are read by `needs_you`
    // alone: a `what_changed` mark no screen writes any more, long stale,
    // adds none.
    synth.put_all(vec![
        seen_thread(&member, &thread_id(200), last_notice),
        seen_thread(&member, &thread_id(1), last_notice),
        seen_list(&member, "what_changed", 1),
        seen_list(&member, "needs_you", last_notice - 30),
    ]);
    assert_eq!(notices.len(), 130);
    Small { synth, member, on_screen, other, archived_project, held, left, notices, running, items }
}

/// Every thread running, pinned or named, and the first listed
/// discussions of each place; the `seen` rows of those alone, with every
/// list's mark; the newest notices and those not seen; and core whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_working_set_holds_what_matters_now_and_leaves_the_rest() {
    let world = small();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    client.catch_up().await;
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    assert!(client.welcomed.as_ref().unwrap().features.iter().any(|f| f == WORKING_SET_FEATURE), "the hub says it holds a working set");
    let parts: Vec<Option<Part>> = client.parts_seen.iter().map(|(part, _, _)| *part).collect();
    assert_eq!(parts, vec![Some(Part::Core), Some(Part::First), Some(Part::Threads), None]);

    let threads = threads_held(&client);
    let missing: Vec<_> = world.held.difference(&threads).collect();
    let extra: Vec<_> = threads.intersection(&world.left).collect();
    assert!(missing.is_empty(), "threads the working set lacks: {missing:?}");
    assert!(extra.is_empty(), "threads it should leave out: {extra:?}");
    assert_eq!(threads.len(), world.held.len());
    // Running ones are held whole-cut as any other.
    assert!(threads.contains(&world.running));

    let seen = seen_held(&client);
    let lists: Vec<_> = seen.iter().filter_map(|s| s.list).collect();
    assert_eq!(lists.len(), 2, "a list's mark names no thread and is always held: {seen:?}");
    let seen_threads: Vec<_> = seen.iter().filter(|s| s.row.kind == RowKind::Thread).map(|s| s.row.id.clone()).collect();
    assert_eq!(seen_threads, vec![thread_id(200).to_string()], "the seen row of a thread left out is left out too");

    let notices = notices_held(&client);
    assert_eq!(notices, world.notices);
    // Core whole: every project, the archived one too.
    assert_eq!(client.rows[0].values().filter(|r| r.kind() == RowKind::Project).count(), 3);
    // Asks whole; items of the place on screen and those claimed.
    let items: HashSet<ItemId> = client.rows[1].values().filter_map(|r| if let AnyRow::Item(i) = r { Some(i.id.clone()) } else { None }).collect();
    assert_eq!(items, world.items);
    assert_eq!(client.rows[1].values().filter(|r| r.kind() == RowKind::Ask).count(), 2);
    assert_eq!(client.rows[1].values().filter(|r| r.kind() == RowKind::ItemThing).count(), 0, "the link of an item left out is left out");

    // A second client of the same place is sent the same frames, made once.
    let before = hub.feed.stats();
    let mut again = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    again.catch_up().await;
    assert_eq!(threads_held(&again), threads);
    let after = hub.feed.stats();
    assert!(after.snapshot_hits > before.snapshot_hits, "a working set sent whole is made once: {before:?} {after:?}");
    hub.stop();
}

/// A task stuck or on a member is held by a device opened elsewhere (Home,
/// another project), which counts them from the rows it holds; one that is
/// neither, one closed, and one no more so are not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_working_set_holds_what_is_stuck_or_on_a_member_wherever_it_was_opened() {
    let world = small();
    let t = templates();
    let elsewhere = |n: u64| t.item(n, &world.other, None);
    let mut later = stuck(elsewhere(103));
    later["state"] = json!("later");
    let mut closed = on_member(stuck(elsewhere(104)), &world.member);
    closed["state"] = json!("closed");
    world.synth.put_all(vec![elsewhere(100), stuck(elsewhere(101)), on_member(elsewhere(102), &world.member), later, closed, stuck(elsewhere(105))]);
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut from_home = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
    from_home.catch_up().await;
    assert!(from_home.broken.is_empty(), "{:?}", from_home.broken);
    let held = items_held(&from_home);
    let among: Vec<u64> = (100..106).filter(|n| held.contains_key(&item_id(*n))).collect();
    assert_eq!(among, vec![101, 102, 103, 105]);
    assert!(held[&item_id(101)].stuck.is_some() && matches!(held[&item_id(102)].holder, Holder::Member { .. }));

    // No longer stuck, and on nobody: a device opened next is not sent it. The set is cut afresh as they change.
    world.synth.put_all(vec![elsewhere(101), elsewhere(102)]);
    hub.level().await;
    let mut next = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
    next.catch_up().await;
    let held = items_held(&next);
    assert_eq!((100..106).filter(|n| held.contains_key(&item_id(*n))).collect::<Vec<u64>>(), vec![103, 105]);
    hub.stop();
}

/// A client connected on another place is told as a task gets stuck or comes
/// to a member, and as it is so no more or closes, whether it held it or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_getting_stuck_or_coming_to_a_member_reaches_a_client_already_connected() {
    let world = small();
    let t = templates();
    let elsewhere = |n: u64| t.item(n, &world.other, None);
    world.synth.put_all(vec![elsewhere(100), elsewhere(101), stuck(elsewhere(102))]);
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
    client.catch_up().await;
    let held = items_held(&client);
    assert!(!held.contains_key(&item_id(100)) && !held.contains_key(&item_id(101)) && held.contains_key(&item_id(102)));

    world.synth.put_all(vec![stuck(elsewhere(100)), on_member(elsewhere(101), &world.member)]);
    client.reach(world.synth.rev()).await;
    let held = items_held(&client);
    assert!(held[&item_id(100)].stuck.is_some(), "stuck since: told");
    assert!(matches!(held[&item_id(101)].holder, Holder::Member { .. }), "on a member since: told");

    // Cleared, given to an agent, and closed (it leaves the collection).
    world.synth.put_all(vec![elsewhere(100), elsewhere(101)]);
    world.synth.gone(RowRef::new(RowKind::Item, item_id(102).to_string()));
    client.reach(world.synth.rev()).await;
    let held = items_held(&client);
    assert!(held[&item_id(100)].stuck.is_none(), "stuck no more: told");
    assert!(matches!(held[&item_id(101)].holder, Holder::None), "on nobody: told");
    assert!(!held.contains_key(&item_id(102)), "closed: gone");
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    hub.stop();
}

/// Back after a while, the same of what came to be so meanwhile: a task made
/// and stuck while the client was away is sent, one made that is neither is
/// not; and one it held that is stuck no more, or closed, is not left so.
/// From the copy, and from the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_stuck_or_on_a_member_while_a_client_was_away_is_caught_up_with() {
    for markers_kept in [Config::default().markers_kept, 2] {
        let world = small();
        let t = templates();
        let elsewhere = |n: u64| t.item(n, &world.other, None);
        world.synth.put_all(vec![elsewhere(100), stuck(elsewhere(101)), on_member(elsewhere(102), &world.member)]);
        let hub = SynthHub::start(world.synth.clone(), &world.member, Config { markers_kept, ..quick() }, None).await;
        hub.level().await;
        let mut client = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
        client.catch_up().await;
        let (have, rows) = (client.have, client.rows.clone());
        drop(client);

        let old = |mut item: serde_json::Value| {
            item["created_rev"] = json!(5);
            item
        };
        world.synth.put_all(vec![
            old(stuck(elsewhere(100))),
            old(elsewhere(101)),
            stuck(elsewhere(200)),
            on_member(elsewhere(201), &world.member),
            elsewhere(202),
        ]);
        world.synth.gone(RowRef::new(RowKind::Item, item_id(102).to_string()));
        // More leave than the copy keeps markers of, when it keeps two.
        for k in 0..5u64 {
            world.synth.gone(RowRef::new(RowKind::Notice, notice_id(k).to_string()));
        }
        hub.level().await;
        let reads = hub.feed.stats().record_reads;
        let mut back = Client::dial(hub.addr, ws_hello(have, None)).await;
        back.rows = rows;
        back.catch_up().await;
        assert!(back.broken.is_empty(), "{:?}", back.broken);
        assert!(back.resets.is_empty(), "nothing goes whole: {:?}", back.resets);
        assert_eq!(hub.feed.stats().record_reads > reads, markers_kept == 2, "read from the record only when the copy forgot");
        let held = items_held(&back);
        assert!(held[&item_id(100)].stuck.is_some() && held[&item_id(101)].stuck.is_none());
        assert!(!held.contains_key(&item_id(102)), "closed meanwhile: gone");
        assert_eq!((200..203).filter(|n| held.contains_key(&item_id(*n))).collect::<Vec<u64>>(), vec![200, 201]);
        hub.stop();
    }
}

/// A client that does not say `working_set` is sent every row, as before,
/// and a hello taken whole (no parts) with it is cut the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_without_a_working_set_is_sent_every_row_and_one_taken_whole_is_cut() {
    let world = small();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut all = Client::dial(hub.addr, Hello { token: "owner".into(), project: Some(world.on_screen.clone()), parts: true, ..Hello::default() }).await;
    all.catch_up().await;
    assert!(all.broken.is_empty(), "{:?}", all.broken);
    assert!(!all.welcomed.as_ref().unwrap().features.iter().any(|f| f == WORKING_SET_FEATURE));
    let every = world.synth.all();
    let held: usize = all.rows.iter().map(HashMap::len).sum();
    assert_eq!(held, every.len(), "every row");
    assert_eq!(threads_held(&all).len(), world.held.len() + world.left.len());

    let whole = Hello { token: "owner".into(), project: Some(world.on_screen.clone()), features: vec![WORKING_SET_FEATURE.into()], ..Hello::default() };
    let mut cut = Client::dial(hub.addr, whole).await;
    cut.catch_up().await;
    assert!(cut.broken.is_empty(), "{:?}", cut.broken);
    assert_eq!(threads_held(&cut), world.held);
    assert_eq!(notices_held(&cut), world.notices);
    hub.stop();
}

/// Back after a while: a thread it held that changed (one that ran and is
/// archived now) is sent as it is now; a worker made and put to rest while
/// it was away is not; a discussion made meanwhile is; and once caught up,
/// every batch is sent as it comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_catch_up_never_leaves_a_row_stale_and_skips_workers_that_came_and_went() {
    let world = small();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    client.catch_up().await;
    let have = client.have;
    let rows = client.rows.clone();
    drop(client);

    // Away: the running thread is archived; 40 check-ins come and go to
    // rest; one is left running; a discussion is made on screen; one of the
    // discussions left out is renamed; 120 notices come.
    let mut archived = thread(0, Some(&world.other), "archived", Opener::CheckIn, false, START + 99, &world.member);
    archived["id"] = json!(world.running);
    archived["created_rev"] = json!(5);
    world.synth.put(archived);
    let ephemeral: Vec<ThreadId> = (0..40).map(|k| thread_id(50_000 + k)).collect();
    for (k, _) in ephemeral.iter().enumerate() {
        let k = 50_000 + k as u64;
        world.synth.put(thread(k, Some(&world.on_screen), "running", Opener::CheckIn, false, START + 50_000, &world.member));
        let mut rest = thread(k, Some(&world.on_screen), "archived", Opener::CheckIn, false, START + 50_001, &world.member);
        rest["created_rev"] = json!(world.synth.rev().0);
        world.synth.put(rest);
    }
    let still = thread_id(60_000);
    world.synth.put(thread(60_000, Some(&world.on_screen), "running", Opener::CheckIn, false, START + 60_000, &world.member));
    let fresh = thread_id(60_001);
    world.synth.put(thread(60_001, Some(&world.on_screen), "asleep", Opener::Member, false, START + 60_001, &world.member));
    let renamed = world.left.iter().find(|t| **t == thread_id(1)).unwrap().clone();
    let mut old = thread(1, Some(&world.on_screen), "asleep", Opener::Member, false, START + 1, &world.member);
    old["title"] = json!("Renamed while away");
    old["created_rev"] = json!(5);
    world.synth.put(old);
    for k in 0..120u64 {
        world.synth.put(notice(1_000 + k, None, &still, START + 1_000_000 + k as i64));
    }
    world.synth.idle(200_000);
    hub.level().await;
    let before = hub.feed.stats();

    let mut back = Client::dial(hub.addr, ws_hello(have, Some(&world.on_screen))).await;
    back.rows = rows;
    back.catch_up().await;
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    assert!(back.resets.is_empty(), "nothing goes whole: {:?}", back.resets);
    assert_eq!(hub.feed.stats().wholes, before.wholes, "no collection was sent whole");
    let threads = threads_held(&back);
    match back.rows[2].get(&RowRef::new(RowKind::Thread, world.running.to_string())) {
        Some(AnyRow::Thread(t)) => assert_eq!(t.state, ThreadState::Archived, "a row it held is never left stale"),
        other => panic!("the thread that ran is gone: {other:?}"),
    }
    for t in &ephemeral {
        assert!(!threads.contains(t), "a worker that came and went while away was sent");
    }
    assert!(threads.contains(&still) && threads.contains(&fresh));
    match back.rows[2].get(&RowRef::new(RowKind::Thread, renamed.to_string())) {
        Some(AnyRow::Thread(t)) => assert_eq!(t.title, "Renamed while away", "an old thread's change is sent, held or not"),
        other => panic!("{other:?}"),
    }
    // More than 100 new notices: those the working set holds are sent, here
    // every one, as the member has seen none of them.
    let new: usize = notices_held(&back).iter().filter(|n| (1_000..1_120).any(|k| notice_id(k) == **n)).count();
    assert_eq!(new, 120);

    // Live: each batch, whole.
    let next = thread_id(70_000);
    world.synth.put(thread(70_000, Some(&world.on_screen), "asleep", Opener::CheckIn, false, START, &world.member));
    back.reach(world.synth.rev()).await;
    assert!(threads_held(&back).contains(&next), "a batch is sent as it comes");
    hub.stop();
}

/// A client behind what the feed's copy knows of rows that left is caught
/// up from the record: the record's changes are cut as the copy's would be
/// (workers that came and went skipped, a held row that changed sent).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_read_from_the_record_is_cut_to_the_working_set() {
    let world = small();
    let hub = SynthHub::start(world.synth.clone(), &world.member, Config { markers_kept: 2, ..quick() }, None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    client.catch_up().await;
    let (have, rows) = (client.have, client.rows.clone());
    drop(client);

    // Away: workers come and go; the thread that ran is archived; and more
    // rows leave than the copy keeps markers of, so it no longer knows what
    // left since the client's revision.
    let ephemeral: Vec<ThreadId> = (0..20).map(|k| thread_id(55_000 + k)).collect();
    for k in 0..20u64 {
        let k = 55_000 + k;
        world.synth.put(thread(k, Some(&world.on_screen), "running", Opener::CheckIn, false, START, &world.member));
        let mut rest = thread(k, Some(&world.on_screen), "archived", Opener::CheckIn, false, START, &world.member);
        rest["created_rev"] = json!(world.synth.rev().0);
        world.synth.put(rest);
    }
    let mut archived = thread(0, Some(&world.other), "archived", Opener::CheckIn, false, START + 99, &world.member);
    archived["id"] = json!(world.running);
    archived["created_rev"] = json!(5);
    world.synth.put(archived);
    for k in 0..5u64 {
        world.synth.gone(RowRef::new(RowKind::Thread, world.left.iter().nth(k as usize).unwrap().to_string()));
    }
    hub.level().await;
    let reads = hub.feed.stats().record_reads;

    let mut back = Client::dial(hub.addr, ws_hello(have, Some(&world.on_screen))).await;
    back.rows = rows;
    back.catch_up().await;
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    assert!(hub.feed.stats().record_reads > reads, "the record was read");
    assert!(back.resets.is_empty(), "nothing goes whole: {:?}", back.resets);
    let threads = threads_held(&back);
    for t in &ephemeral {
        assert!(!threads.contains(t), "a worker that came and went was sent from the record");
    }
    match back.rows[2].get(&RowRef::new(RowKind::Thread, world.running.to_string())) {
        Some(AnyRow::Thread(t)) => assert_eq!(t.state, ThreadState::Archived),
        other => panic!("{other:?}"),
    }
    hub.stop();
}

/// A client that falls behind is caught up again from what it has, cut to
/// its working set as the first catch-up was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_after_falling_behind_keeps_the_working_set() {
    let world = small();
    let config = Config { stall: Duration::from_millis(100), dead: Duration::from_secs(20), queue_frames: 64, queue_bytes: 256 * 1024, ..quick() };
    let hub = SynthHub::start(world.synth.clone(), &world.member, config, Some(8 * 1024)).await;
    hub.level().await;
    let mut client = Client::dial_with(hub.addr, ws_hello(Have::default(), Some(&world.on_screen)), Some(8 * 1024)).await;
    client.catch_up().await;
    client.reach(world.synth.rev()).await;

    // It reads nothing while check-ins come and go to rest, with large rows.
    let mut came = Vec::new();
    for k in 0..60u64 {
        let k = 80_000 + k;
        let mut busy = thread(k, Some(&world.on_screen), "running", Opener::CheckIn, false, START, &world.member);
        busy["last_line"] = json!(noise(k, 4_000));
        world.synth.put(busy);
        let mut rest = thread(k, Some(&world.on_screen), "archived", Opener::CheckIn, false, START, &world.member);
        rest["created_rev"] = json!(world.synth.rev().0);
        rest["last_line"] = json!(noise(k + 1, 4_000));
        world.synth.put(rest);
        came.push(thread_id(k));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    client.reach(world.synth.rev()).await;
    assert!(client.behind >= 1, "the line never fell behind");
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    let threads = threads_held(&client);
    let sent: Vec<_> = came.iter().filter(|t| threads.contains(t)).collect();
    // Some came in batches before the line stalled; those after, in the
    // catch-up, did not.
    assert!(sent.len() < came.len(), "the catch-up after falling behind sent every worker: it was not cut");
    hub.stop();
}

/// Pages of threads: by bucket, place and cursor, a thread made while
/// paging neither repeated nor skipping one; `limit` held to 1..=200; a
/// cursor that is no cursor answered `failed`. Pages of notices, newest
/// first, with their posters.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_and_notices_are_read_a_page_at_a_time() {
    let world = small();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    client.catch_up().await;
    let mut req = 100;
    let mut page = |project: Option<&ProjectId>, home_only: bool, bucket: ThreadPageBucket, after: Option<String>, limit: Option<u32>| {
        req += 1;
        (req, Wanted::ThreadsPage { project: project.cloned(), home_only, bucket, outcome: None, after, limit, query: None, hidden_hub: None, contact: None, channel: None, routine: None, origin_thread: None, search_kind: None })
    };

    // Settled: the other project's 30 archived discussions, 7 a page.
    let mut seen_ids = Vec::new();
    let mut after = None;
    let mut pages = 0;
    loop {
        let (r, what) = page(Some(&world.other), false, ThreadPageBucket::Settled, after.clone(), Some(7));
        let got = page_of(get(&mut client, r, what).await);
        assert_eq!(got.total, if pages < 2 { 30 } else { 31 });
        pages += 1;
        if pages == 2 {
            // A discussion archived while paging, the most lately active of all: before the cursor, never sent again.
            world.synth.put(thread(90_000, Some(&world.other), "archived", Opener::Member, false, START + 9_000_000, &world.member));
            hub.level().await;
        }
        for row in &got.rows {
            if let AnyRow::Thread(t) = row {
                assert_eq!(t.state, ThreadState::Archived);
                seen_ids.push(t.id.clone());
            }
        }
        if !got.has_more {
            assert!(got.next_cursor.is_none());
            break;
        }
        after = got.next_cursor.clone();
    }
    assert_eq!(pages, 5);
    let distinct: HashSet<_> = seen_ids.iter().collect();
    assert_eq!(distinct.len(), seen_ids.len(), "no thread twice");
    assert_eq!(seen_ids.len(), 30, "none skipped");
    let mut by_recent = seen_ids.clone();
    by_recent.sort_by_key(|t| std::cmp::Reverse(t.to_string()));
    // Made in order, each more lately active than the last: newest first.
    assert_eq!(by_recent, seen_ids);

    // Agent: the hidden ones; Listed: as a list orders them, with the seen row.
    let (r, what) = page(Some(&world.on_screen), false, ThreadPageBucket::Agent, None, Some(500));
    let got = page_of(get(&mut client, r, what).await);
    assert_eq!(got.total, 60);
    assert_eq!(got.rows.iter().filter(|r| r.kind() == RowKind::Thread).count(), 60, "a limit past 200 is 200: all 60");
    let (r, what) = page(Some(&world.on_screen), false, ThreadPageBucket::Listed, None, Some(0));
    let got = page_of(get(&mut client, r, what).await);
    assert_eq!(got.total, 200);
    assert_eq!(got.rows.iter().filter(|r| r.kind() == RowKind::Thread).count(), 1, "a limit of 0 is 1");
    match &got.rows[0] {
        AnyRow::Thread(t) => assert_eq!(t.id, thread_id(200), "newest made first"),
        other => panic!("{other:?}"),
    }
    assert!(got.rows.iter().any(|r| matches!(r, AnyRow::Seen(s) if s.row.id == thread_id(200).to_string())), "with its seen row");
    let mut next = got.next_cursor.clone();
    let mut listed = 1;
    while let Some(cursor) = next {
        let (r, what) = page(Some(&world.on_screen), false, ThreadPageBucket::Listed, Some(cursor), None);
        let got = page_of(get(&mut client, r, what).await);
        listed += got.rows.iter().filter(|r| r.kind() == RowKind::Thread).count();
        next = got.next_cursor;
    }
    assert_eq!(listed, 200);

    // Home alone, as its list orders it: the member's order (none before
    // any), then the newest made; a cursor across ranked threads.
    let ranked: Vec<ThreadId> = [("000003", 95_001u64), ("000001", 95_002), ("000002", 95_003)]
        .into_iter()
        .map(|(rank, k)| {
            let mut row = thread(k, None, "asleep", Opener::Member, false, START, &world.member);
            row["rank"] = json!(rank);
            world.synth.put(row);
            thread_id(k)
        })
        .collect();
    hub.level().await;
    let mut home_order = Vec::new();
    let mut after = None;
    loop {
        let (r, what) = page(None, true, ThreadPageBucket::Listed, after.clone(), Some(7));
        let got = page_of(get(&mut client, r, what).await);
        assert_eq!(got.total, 33);
        home_order.extend(got.rows.iter().filter_map(|r| if let AnyRow::Thread(t) = r { Some(t.id.clone()) } else { None }));
        match got.next_cursor {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    assert_eq!(home_order.len(), 33);
    assert_eq!(home_order[30..], [ranked[1].clone(), ranked[2].clone(), ranked[0].clone()], "ranked after unranked, by rank");
    assert_eq!(home_order.iter().collect::<HashSet<_>>().len(), 33);
    let (r, what) = page(None, false, ThreadPageBucket::All, None, None);
    let all = page_of(get(&mut client, r, what).await);
    assert_eq!(all.total as usize, world.held.len() + world.left.len() + 1 + 3);
    assert_eq!(all.rows.iter().filter(|r| r.kind() == RowKind::Thread).count(), 50, "50 when none is said");

    // A cursor that is no cursor, or one of another order.
    let (r, what) = page(None, false, ThreadPageBucket::All, Some("not a cursor".into()), None);
    assert!(matches!(get(&mut client, r, what).await, FeedFrame::Failed(_)));
    let (r, what) = page(None, false, ThreadPageBucket::Listed, all.next_cursor.clone(), None);
    assert!(matches!(get(&mut client, r, what).await, FeedFrame::Failed(_)));
    // A bucket from a newer client: `failed`, and the line stays open.
    let (r, what) = page(None, false, ThreadPageBucket::Unknown, None, None);
    assert!(matches!(get(&mut client, r, what).await, FeedFrame::Failed(_)));
    assert!(client.bye.is_none() && !client.closed);

    // Notices: newest first, with the poster of each, once. A notice of no
    // project posted by a thread of one is that project's, as the Inbox
    // places it, and not Home's; so is a member's about a thread of one.
    world.synth.put(notice(500, None, &world.running, START - 5_000_000));
    let mut about = notice(501, None, &world.running, START - 6_000_000);
    about["from"] = json!({"kind": "member", "member": world.member});
    about["thread"] = json!(world.running);
    world.synth.put(about);
    hub.level().await;
    let got = page_of(get(&mut client, 900, Wanted::NoticesPage { project: Some(world.other.clone()), home_only: false, after: None, limit: Some(60) }).await);
    assert_eq!(got.total, 152);
    let ats: Vec<i64> = got.rows.iter().filter_map(|r| if let AnyRow::Notice(n) = r { Some(n.at) } else { None }).collect();
    assert_eq!(ats.len(), 60);
    assert!(ats.windows(2).all(|w| w[0] >= w[1]), "newest first");
    assert_eq!(got.rows.iter().filter(|r| r.kind() == RowKind::Thread).count(), 1, "each thread once");
    let rest = page_of(get(&mut client, 901, Wanted::NoticesPage { project: Some(world.other.clone()), home_only: false, after: got.next_cursor.clone(), limit: Some(200) }).await);
    assert_eq!(rest.rows.iter().filter(|r| r.kind() == RowKind::Notice).count(), 92);
    for k in [500, 501] {
        assert!(rest.rows.iter().any(|r| matches!(r, AnyRow::Notice(n) if n.id == notice_id(k))), "notice {k}");
    }
    // `running`, `named[3]`, and `named[4]`, which a member's notice is about.
    assert_eq!(rest.rows.iter().filter(|r| r.kind() == RowKind::Thread).count(), 3);
    assert!(!rest.has_more);
    let home = page_of(get(&mut client, 902, Wanted::NoticesPage { project: None, home_only: true, after: None, limit: None }).await);
    assert_eq!(home.total, 0);

    // Items a working set leaves out, a page at a time, in their order, each with its links to things.
    let mut paged: HashSet<ItemId> = HashSet::new();
    let mut links = 0;
    let mut after = None;
    let mut req = 950;
    loop {
        req += 1;
        let got = page_of(get(&mut client, req, Wanted::ItemsPage { project: Some(world.other.clone()), home_only: false, outcome: None, no_outcome: false, after: after.clone(), limit: Some(1) }).await);
        assert_eq!(got.total, 4);
        for row in &got.rows {
            match row {
                AnyRow::Item(i) => assert!(paged.insert(i.id.clone()), "no item twice"),
                AnyRow::ItemThing(l) => {
                    assert_eq!(l.item, item_id(2));
                    links += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        match got.next_cursor {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    assert_eq!(paged, [1, 2, 4, 5].into_iter().map(item_id).collect());
    assert_eq!(links, 1, "the link comes with its item");
    let every = page_of(get(&mut client, 960, Wanted::ItemsPage { project: None, home_only: false, outcome: None, no_outcome: false, after: None, limit: None }).await);
    assert_eq!(every.total, 5, "every project's");
    let home_items = page_of(get(&mut client, 961, Wanted::ItemsPage { project: None, home_only: true, outcome: None, no_outcome: false, after: None, limit: None }).await);
    assert_eq!(home_items.total, 0, "Home's alone");
    let bad = get(&mut client, 962, Wanted::ItemsPage { project: Some(world.other.clone()), home_only: false, outcome: None, no_outcome: false, after: all.next_cursor.clone(), limit: None }).await;
    assert!(matches!(bad, FeedFrame::Failed(_)), "a cursor of threads is no cursor of items");

    // Items by id: the open ones the hub holds, with their links; 200 at most, as threads by id.
    let FeedFrame::Got(got) = get(&mut client, 970, Wanted::Items { items: vec![item_id(2), item_id(99)] }).await else { panic!("not got") };
    assert_eq!(got.rows.iter().filter(|r| r.kind() == RowKind::Item).count(), 1);
    assert_eq!(got.rows.iter().filter(|r| r.kind() == RowKind::ItemThing).count(), 1);
    let too_many = get(&mut client, 971, Wanted::Items { items: (0..201).map(item_id).collect() }).await;
    assert!(matches!(too_many, FeedFrame::Failed(_)));
    let too_many = get(&mut client, 972, Wanted::Threads { threads: (0..201).map(thread_id).collect() }).await;
    assert!(matches!(too_many, FeedFrame::Failed(_)));
    // A few threads by id on the line itself; many, in their turn: both answered.
    let FeedFrame::Got(few) = get(&mut client, 973, Wanted::Threads { threads: vec![thread_id(1), thread_id(2)] }).await else { panic!("not got") };
    assert_eq!(few.rows.len(), 2);
    let FeedFrame::Got(many) = get(&mut client, 974, Wanted::Threads { threads: (1..=50).map(thread_id).collect() }).await else { panic!("not got") };
    assert_eq!(many.rows.len(), 50);
    let _ = &world.archived_project;
    hub.stop();
}


/// The filters a page of threads is narrowed by
/// (`threads_page_filters`): a title's words, case aside, across every
/// page of the bucket; the hub's hidden check-ins or all but them; a
/// contact's conversations on a line (a channel's and the Assistant's,
/// never their agent's, never a routine's run); a routine's threads; and
/// those a thread started. Each counts in `total`, pages on in order, and a
/// rename moves a thread in or out of a query. A query past 500 characters
/// is refused; an empty one is none. A hello without the feature is never
/// welcomed with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_threads_is_narrowed_by_its_filters() {
    let world = small();
    let member = world.member.clone();
    let contact = ContactId::from_ulid(ulid(5_000_001));
    let other_contact = ContactId::from_ulid(ulid(5_000_002));
    let routine = RoutineId::from_ulid(ulid(5_100_001));
    let opener = thread_id(1);
    let session = |contact: &ContactId, line: &str, agent: bool| {
        json!({"session_context": "message_assistant", "contact_id": contact, "contact_name": "Sam", "contact_tier": "trusted", "line": line, "agent": agent})
    };
    let mut rows = Vec::new();
    // 60 Home threads titled "Launch plan N" (so more than one page), the oldest archived.
    for k in 0..60u64 {
        let mut row = thread(70_000 + k, None, if k < 5 { "archived" } else { "asleep" }, Opener::Member, false, START + 30_000 + k as i64, &member);
        row["title"] = json!(format!("Launch PLAN {k}"));
        rows.push(row);
    }
    // A contact's: two a channel began on telegram, one on imessage, one of
    // another contact; the Assistant's session with them on telegram, one
    // with their agent, and a routine's run tagged for them.
    let channel_thread = |k: u64, line: &str, who: &ContactId| {
        let mut row = thread(k, None, "asleep", Opener::Member, false, START + k as i64, &member);
        row["origin"] = json!({"kind": "channel", "channel": line, "contact": who});
        row
    };
    rows.push(channel_thread(71_001, "telegram", &contact));
    rows.push(channel_thread(71_002, "telegram", &contact));
    rows.push(channel_thread(71_003, "imessage", &contact));
    rows.push(channel_thread(71_004, "telegram", &other_contact));
    let mut tagged = thread(71_005, None, "asleep", Opener::Member, false, START, &member);
    tagged["assistant"] = session(&contact, "telegram", false);
    rows.push(tagged);
    let mut agent = thread(71_006, None, "asleep", Opener::Member, false, START, &member);
    agent["assistant"] = session(&contact, "telegram", true);
    rows.push(agent);
    // What the Assistant's session with them began, tagged for them to stay apart from work: a helper, a handoff,
    // and a handoff whose parent went (its origin still the thread). Never one of their conversations.
    let mut helper = thread(71_007, None, "asleep", Opener::Member, false, START, &member);
    helper["assistant"] = session(&contact, "imessage", false);
    helper["parent"] = json!({"thread": thread_id(71_005), "as": "helper"});
    rows.push(helper);
    let mut handoff = thread(71_008, None, "asleep", Opener::Member, false, START, &member);
    handoff["assistant"] = session(&contact, "imessage", false);
    handoff["origin"] = json!({"kind": "thread", "thread": thread_id(71_005)});
    handoff["parent"] = json!({"thread": thread_id(71_005), "as": "handoff"});
    rows.push(handoff);
    let mut detached = thread(71_009, None, "asleep", Opener::Member, false, START, &member);
    detached["assistant"] = session(&contact, "imessage", false);
    detached["origin"] = json!({"kind": "thread", "thread": thread_id(71_005)});
    rows.push(detached);
    // A routine's runs: 3 of it (one tagged for the contact), 1 of another routine.
    for k in 0..3u64 {
        let mut row = thread(72_000 + k, None, "asleep", Opener::Member, false, START + k as i64, &member);
        row["origin"] = json!({"kind": "routine", "routine": routine});
        if k == 0 {
            row["assistant"] = session(&contact, "telegram", false);
        }
        rows.push(row);
    }
    let mut other_run = thread(72_100, None, "asleep", Opener::Member, false, START, &member);
    other_run["origin"] = json!({"kind": "routine", "routine": RoutineId::from_ulid(ulid(5_100_002))});
    rows.push(other_run);
    // Threads a thread started: 2, one archived.
    for (k, state) in [(73_001u64, "asleep"), (73_002, "archived")] {
        let mut row = thread(k, Some(&world.other), state, Opener::Member, false, START, &member);
        row["origin"] = json!({"kind": "thread", "thread": opener});
        rows.push(row);
    }
    world.synth.put_all(rows);
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut hello = ws_hello(Have::default(), Some(&world.on_screen));
    hello.features.push(THREADS_PAGE_FILTERS_FEATURE.into());
    let mut client = Client::dial(hub.addr, hello).await;
    client.catch_up().await;
    assert!(client.welcomed.as_ref().unwrap().features.iter().any(|f| f == THREADS_PAGE_FILTERS_FEATURE), "the hub says it narrows pages");
    let mut plain = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    plain.catch_up().await;
    assert!(!plain.welcomed.as_ref().unwrap().features.iter().any(|f| f == THREADS_PAGE_FILTERS_FEATURE), "never to a client that did not say it");
    drop(plain);

    let mut req = 2_000;
    let ids = |page: &PageGot| -> Vec<ThreadId> { page.rows.iter().filter_map(|r| if let AnyRow::Thread(t) = r { Some(t.id.clone()) } else { None }).collect() };

    // A title's words, case aside and trimmed, over two pages, archived ones too in `all`.
    let mut found = Vec::new();
    let mut after = None;
    loop {
        let got = page_of(ask_page(&mut client, &mut req, F { home_only: true, query: Some("  launch plan ".into()), after: after.clone(), limit: Some(40), ..F::default() }).await);
        assert_eq!(got.total, 60);
        found.extend(ids(&got));
        match got.next_cursor {
            Some(cursor) => after = Some(cursor),
            None => break,
        }
    }
    assert_eq!(found.len(), 60, "every match, across pages");
    assert_eq!(found.iter().collect::<HashSet<_>>().len(), 60, "none twice");
    let settled = page_of(ask_page(&mut client, &mut req, F { home_only: true, bucket: ThreadPageBucket::Settled, query: Some("LAUNCH".into()), ..F::default() }).await);
    assert_eq!(settled.total, 5, "with the bucket: archived ones alone");
    let none = page_of(ask_page(&mut client, &mut req, F { home_only: true, query: Some("no such title".into()), ..F::default() }).await);
    assert_eq!((none.total, none.has_more, none.rows.len()), (0, false, 0));
    // Empty or whitespace: no filter at all.
    let every_home = page_of(ask_page(&mut client, &mut req, F { home_only: true, ..F::default() }).await).total;
    assert_eq!(page_of(ask_page(&mut client, &mut req, F { home_only: true, query: Some("   ".into()), ..F::default() }).await).total, every_home);
    // Past 500 characters: refused, and the line stays open.
    let long = "a".repeat(501);
    assert!(matches!(ask_page(&mut client, &mut req, F { home_only: true, query: Some(long), ..F::default() }).await, FeedFrame::Failed(_)));
    let at_most = "é".repeat(500);
    assert!(matches!(ask_page(&mut client, &mut req, F { home_only: true, query: Some(at_most), ..F::default() }).await, FeedFrame::ThreadsPage(_)), "500 characters (not bytes) is taken");
    assert!(client.bye.is_none() && !client.closed);

    // A rename moves a thread into a query, and out of the one before.
    let mut renamed = thread(70_010, None, "asleep", Opener::Member, false, START + 30_010, &member);
    renamed["title"] = json!("Quarterly Review");
    world.synth.put(renamed);
    hub.level().await;
    assert_eq!(page_of(ask_page(&mut client, &mut req, F { home_only: true, query: Some("launch plan".into()), ..F::default() }).await).total, 59);
    let review = page_of(ask_page(&mut client, &mut req, F { home_only: true, query: Some("quarterly".into()), ..F::default() }).await);
    assert_eq!(ids(&review), vec![thread_id(70_010)]);

    // Hidden check-ins alone, or all but them (the 60 of the place on screen).
    let hidden = page_of(ask_page(&mut client, &mut req, F { project: Some(world.on_screen.clone()), hidden_hub: Some(true), ..F::default() }).await);
    assert_eq!(hidden.total, 60);
    let shown = page_of(ask_page(&mut client, &mut req, F { project: Some(world.on_screen.clone()), hidden_hub: Some(false), ..F::default() }).await);
    assert_eq!(shown.total, 200);
    let both = page_of(ask_page(&mut client, &mut req, F { project: Some(world.on_screen.clone()), ..F::default() }).await);
    assert_eq!(both.total, 260, "none given: as before");

    // A contact's conversations: the channel's and the Assistant's session with them, never their agent's, a routine's
    // run, or a helper or handoff a conversation began.
    let theirs = page_of(ask_page(&mut client, &mut req, F { home_only: true, contact: Some(contact.clone()), ..F::default() }).await);
    let mut got = ids(&theirs);
    got.sort();
    assert_eq!(got, vec![thread_id(71_001), thread_id(71_002), thread_id(71_003), thread_id(71_005)]);
    // On one line: the same source says both.
    let on_line = page_of(ask_page(&mut client, &mut req, F { home_only: true, contact: Some(contact.clone()), channel: Some("telegram".into()), ..F::default() }).await);
    let mut got = ids(&on_line);
    got.sort();
    assert_eq!(got, vec![thread_id(71_001), thread_id(71_002), thread_id(71_005)]);
    let line_alone = page_of(ask_page(&mut client, &mut req, F { home_only: true, channel: Some("telegram".into()), ..F::default() }).await);
    assert_eq!(line_alone.total, 5, "a line alone: every contact's on it, a routine's run tagged on it too");
    // Paged in order, the total of what matches.
    let first = page_of(ask_page(&mut client, &mut req, F { home_only: true, contact: Some(contact.clone()), limit: Some(2), ..F::default() }).await);
    assert_eq!((first.total, first.has_more, ids(&first).len()), (4, true, 2));
    let rest = page_of(ask_page(&mut client, &mut req, F { home_only: true, contact: Some(contact.clone()), after: first.next_cursor.clone(), limit: Some(2), ..F::default() }).await);
    assert_eq!((rest.has_more, ids(&rest).len()), (false, 2));
    assert!(ids(&rest).iter().all(|t| !ids(&first).contains(t)));

    // A routine's threads alone.
    let runs = page_of(ask_page(&mut client, &mut req, F { home_only: true, routine: Some(routine.clone()), ..F::default() }).await);
    assert_eq!(runs.total, 3);
    let runs_agent = page_of(ask_page(&mut client, &mut req, F { home_only: true, bucket: ThreadPageBucket::Agent, routine: Some(routine.clone()), ..F::default() }).await);
    assert_eq!(runs_agent.total, 3, "a routine's runs are agents' threads");

    // On the line the session's helpers are tagged with: still never theirs.
    let on_imessage = page_of(ask_page(&mut client, &mut req, F { home_only: true, contact: Some(contact.clone()), channel: Some("imessage".into()), ..F::default() }).await);
    assert_eq!(ids(&on_imessage), vec![thread_id(71_003)]);
    // Those the session began are still found as its own.
    let began = page_of(ask_page(&mut client, &mut req, F { origin_thread: Some(thread_id(71_005)), ..F::default() }).await);
    let mut got = ids(&began);
    got.sort();
    assert_eq!(got, vec![thread_id(71_008), thread_id(71_009)]);

    // Those a thread started, archived ones too, in every place.
    let started = page_of(ask_page(&mut client, &mut req, F { origin_thread: Some(opener.clone()), ..F::default() }).await);
    let mut got = ids(&started);
    got.sort();
    assert_eq!(got, vec![thread_id(73_001), thread_id(73_002)]);
    // Filters together: each must hold.
    let none = page_of(ask_page(&mut client, &mut req, F { origin_thread: Some(opener.clone()), routine: Some(routine.clone()), ..F::default() }).await);
    assert_eq!(none.total, 0);
    hub.stop();
}

/// A page's scopes (`threads_page_scopes`), welcomed only to a client
/// that said them: one outcome's check-ins alone, however many newer ones
/// of another outcome or the project's own there are, and the Discussions
/// or every other thread as search tells them apart (a hidden check-in is
/// neither).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_threads_is_narrowed_by_its_scopes() {
    let world = small();
    let member = world.member.clone();
    let ours = OutcomeId::from_ulid(ulid(5_200_001));
    let theirs = OutcomeId::from_ulid(ulid(5_200_002));
    let mut rows = Vec::new();
    // 2 of ours, the oldest, then 100 newer of another outcome's.
    for (k, outcome, at) in [(74_001u64, &ours, 1i64), (74_002, &ours, 2)].into_iter().chain((0..100u64).map(|k| (74_100 + k, &theirs, 1_000 + k as i64))) {
        let mut row = thread(k, Some(&world.on_screen), "asleep", Opener::CheckIn, false, START + at, &member);
        row["origin"]["scope"] = json!({"kind": "outcome", "outcome": outcome});
        rows.push(row);
    }
    world.synth.put_all(rows);
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut hello = ws_hello(Have::default(), Some(&world.on_screen));
    hello.features.push(THREADS_PAGE_FILTERS_FEATURE.into());
    hello.features.push(THREADS_PAGE_SCOPES_FEATURE.into());
    let mut client = Client::dial(hub.addr, hello).await;
    client.catch_up().await;
    assert!(client.welcomed.as_ref().unwrap().features.iter().any(|f| f == THREADS_PAGE_SCOPES_FEATURE), "the hub says it scopes pages");
    let mut filters_only = ws_hello(Have::default(), Some(&world.on_screen));
    filters_only.features.push(THREADS_PAGE_FILTERS_FEATURE.into());
    let mut older = Client::dial(hub.addr, filters_only).await;
    older.catch_up().await;
    assert!(!older.welcomed.as_ref().unwrap().features.iter().any(|f| f == THREADS_PAGE_SCOPES_FEATURE), "never to a client that did not say it");
    drop(older);

    let mut req = 3_000;
    let ids = |page: &PageGot| -> Vec<ThreadId> { page.rows.iter().filter_map(|r| if let AnyRow::Thread(t) = r { Some(t.id.clone()) } else { None }).collect() };
    let p = || Some(world.on_screen.clone());
    let one = page_of(ask_page(&mut client, &mut req, F { project: p(), bucket: ThreadPageBucket::Agent, hidden_hub: Some(true), outcome: Some(ours.clone()), ..F::default() }).await);
    assert_eq!((one.total, one.has_more), (2, false), "ours alone, never crowded out");
    assert_eq!(ids(&one), vec![thread_id(74_002), thread_id(74_001)]);
    let theirs_page = page_of(ask_page(&mut client, &mut req, F { project: p(), bucket: ThreadPageBucket::Agent, hidden_hub: Some(true), outcome: Some(theirs.clone()), ..F::default() }).await);
    assert_eq!((theirs_page.total, theirs_page.has_more, ids(&theirs_page).len()), (100, true, 50));
    let none = page_of(ask_page(&mut client, &mut req, F { project: p(), bucket: ThreadPageBucket::Agent, hidden_hub: Some(true), outcome: Some(OutcomeId::from_ulid(ulid(5_200_003))), ..F::default() }).await);
    assert_eq!((none.total, none.has_more, none.rows.len()), (0, false, 0), "an outcome with no check-ins: an empty page");

    // Discussions and Threads: together every thread but the hidden check-ins.
    let all = page_of(ask_page(&mut client, &mut req, F { project: p(), ..F::default() }).await).total;
    let hidden = page_of(ask_page(&mut client, &mut req, F { project: p(), hidden_hub: Some(true), ..F::default() }).await).total;
    let discussions = page_of(ask_page(&mut client, &mut req, F { project: p(), search_kind: Some(ThreadSearchKind::Discussions), ..F::default() }).await);
    let threads = page_of(ask_page(&mut client, &mut req, F { project: p(), search_kind: Some(ThreadSearchKind::Threads), ..F::default() }).await);
    assert!(hidden >= 162, "{hidden}");
    assert!(discussions.total >= 200, "the member's own discussions: {}", discussions.total);
    assert_eq!(discussions.total + threads.total, all - hidden);
    let hidden_threads = page_of(ask_page(&mut client, &mut req, F { project: p(), hidden_hub: Some(true), search_kind: Some(ThreadSearchKind::Threads), ..F::default() }).await);
    assert_eq!(hidden_threads.total, 0, "a hidden check-in is no thread of search's");
    // A kind of search from a newer client: refused, and the line stays open.
    assert!(matches!(ask_page(&mut client, &mut req, F { project: p(), search_kind: Some(ThreadSearchKind::Unknown), ..F::default() }).await, FeedFrame::Failed(_)));
    assert!(matches!(ask_page(&mut client, &mut req, F { project: p(), search_kind: Some(ThreadSearchKind::Threads), ..F::default() }).await, FeedFrame::ThreadsPage(_)));
    assert!(client.bye.is_none() && !client.closed, "never a protocol bye");
    hub.stop();
}

/// A page of threads asked with its filters (`a_page_of_threads_is_narrowed_by_its_filters`).
#[derive(Default)]
struct F {
    project: Option<ProjectId>,
    home_only: bool,
    bucket: ThreadPageBucket,
    after: Option<String>,
    limit: Option<u32>,
    query: Option<String>,
    hidden_hub: Option<bool>,
    contact: Option<ContactId>,
    channel: Option<String>,
    routine: Option<RoutineId>,
    origin_thread: Option<ThreadId>,
    outcome: Option<OutcomeId>,
    search_kind: Option<ThreadSearchKind>,
}

async fn ask_page(client: &mut Client, req: &mut u64, f: F) -> FeedFrame {
    *req += 1;
    let what = Wanted::ThreadsPage {
        project: f.project,
        home_only: f.home_only,
        bucket: f.bucket,
        outcome: f.outcome,
        after: f.after,
        limit: f.limit,
        query: f.query,
        hidden_hub: f.hidden_hub,
        contact: f.contact,
        channel: f.channel,
        routine: f.routine,
        origin_thread: f.origin_thread,
        search_kind: f.search_kind,
    };
    get(client, *req, what).await
}

// ---------------------------------------------------------------------------
// Notices the Inbox does not list
// ---------------------------------------------------------------------------

/// One of the hub's own alerts (`Actor::Hub`): the Inbox never lists it.
fn hub_alert(n: u64, at: i64) -> serde_json::Value {
    let mut row = notice(n, None, &thread_id(0), at);
    row["from"] = json!({"kind": "hub"});
    row
}

/// The hub's notice for the member (`for_member`, a rule's use or a routine
/// failing): the Inbox lists it.
fn hub_for_member(n: u64, place: Option<&ProjectId>, at: i64) -> serde_json::Value {
    let mut row = hub_alert(n, at);
    row["project"] = json!(place);
    row["for_member"] = json!(true);
    row
}

/// A notice a routine's run posted: the Inbox lists it.
fn routine_notice(n: u64, place: Option<&ProjectId>, at: i64) -> serde_json::Value {
    let mut row = notice(n, place, &thread_id(0), at);
    row["from"] = json!({"kind": "routine", "routine": RoutineId::from_ulid(ulid(7_000_000 + n))});
    row
}

fn notices_of(page: &PageGot) -> HashSet<NoticeId> {
    page.rows.iter().filter_map(|row| if let AnyRow::Notice(n) = row { Some(n.id.clone()) } else { None }).collect()
}

/// A workspace whose 30 thread notices, 20 routine notices, 10 of a
/// member's and 5 of the hub's for the member (listed) sit among 120 of the
/// hub's own alerts, newer than every one, and 10 past: the member has seen
/// them all, so a working set holds the newest 100 it lists alone.
struct Alerts {
    synth: Synth,
    member: MemberId,
    project: ProjectId,
    poster: ThreadId,
    listed: HashSet<NoticeId>,
    unlisted: HashSet<NoticeId>,
}

fn alerts() -> Alerts {
    let synth = Synth::new();
    let member = MemberId::from_ulid(ulid(4_000_000));
    let project = project_id(1);
    synth.put(project_row(1, "active"));
    let poster = thread_id(1);
    synth.put(thread(1, Some(&project), "asleep", Opener::Member, false, START, &member));
    let (mut listed, mut unlisted) = (HashSet::new(), HashSet::new());
    for k in 0..30u64 {
        synth.put(notice(k, Some(&project), &poster, START + k as i64 * 1000));
        listed.insert(notice_id(k));
    }
    for k in 30..50u64 {
        synth.put(routine_notice(k, Some(&project), START + k as i64 * 1000));
        listed.insert(notice_id(k));
    }
    for k in 50..60u64 {
        let mut past = notice(k, Some(&project), &poster, START + k as i64 * 1000);
        past["past"] = json!(true);
        synth.put(past);
        unlisted.insert(notice_id(k));
    }
    for k in 60..70u64 {
        let mut by_member = notice(k, Some(&project), &poster, START + 5_000_000 + k as i64);
        by_member["from"] = json!({"kind": "member", "member": member});
        synth.put(by_member);
        listed.insert(notice_id(k));
    }
    for k in 190..195u64 {
        synth.put(hub_for_member(k, Some(&project), START + 4_000_000 + k as i64));
        listed.insert(notice_id(k));
    }
    for k in 70..190u64 {
        synth.put(hub_alert(k, START + 6_000_000 + k as i64));
        unlisted.insert(notice_id(k));
    }
    synth.put(seen_list(&member, "needs_you", synth.rev().0));
    Alerts { synth, member, project, poster, listed, unlisted }
}

/// More than 100 of the hub's own alerts, newer than every listed notice,
/// never take a listed notice's place in a working set, and a page of
/// notices counts and holds the listed alone: the Inbox never shows a
/// `Load more` that loads nothing it lists.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_own_alerts_never_take_a_listed_notices_place_nor_count_in_a_page() {
    let world = alerts();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.project))).await;
    client.catch_up().await;
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    assert_eq!(notices_held(&client), world.listed, "every listed notice, and none of the hub's");

    let all = page_of(get(&mut client, 1, Wanted::NoticesPage { project: None, home_only: false, after: None, limit: Some(200) }).await);
    assert_eq!(all.total, 65);
    assert!(!all.has_more);
    assert_eq!(notices_of(&all), world.listed);
    let first = page_of(get(&mut client, 2, Wanted::NoticesPage { project: Some(world.project.clone()), home_only: false, after: None, limit: Some(40) }).await);
    assert_eq!((first.total, notices_of(&first).len(), first.has_more), (65, 40, true));
    let rest = page_of(get(&mut client, 3, Wanted::NoticesPage { project: Some(world.project.clone()), home_only: false, after: first.next_cursor.clone(), limit: None }).await);
    assert_eq!((notices_of(&rest).len(), rest.has_more), (25, false), "the last page holds listed notices, never an empty one");
    assert!(notices_of(&first).union(&notices_of(&rest)).all(|n| world.listed.contains(n)));
    let home = page_of(get(&mut client, 4, Wanted::NoticesPage { project: None, home_only: true, after: None, limit: None }).await);
    assert_eq!((home.total, home.rows.len()), (0, 0), "the hub's alerts of no project are not Home's to page");
    hub.stop();
}

/// Back after a while, from the copy or from the record: the hub's own
/// alerts made meanwhile (more than 100 of them) are not sent, the listed
/// notices made meanwhile are, and a listed notice held that was dismissed
/// is sent as it is now.
async fn a_catch_up_skips_new_hub_alerts(from_record: bool) {
    let world = alerts();
    let config = if from_record { Config { markers_kept: 2, ..quick() } } else { quick() };
    let hub = SynthHub::start(world.synth.clone(), &world.member, config, None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.project))).await;
    client.catch_up().await;
    let (have, rows) = (client.have, client.rows.clone());
    drop(client);

    // Away: 130 hub alerts, 3 thread notices, 2 routine notices and one of
    // the hub's for the member come; a
    // listed one held is dismissed; three of the old alerts leave (more
    // than the copy keeps markers of, read from the record).
    let mut came = HashSet::new();
    let mut alerts = HashSet::new();
    for k in 0..130u64 {
        world.synth.put(hub_alert(2_000 + k, START + 9_000_000 + k as i64));
        alerts.insert(notice_id(2_000 + k));
    }
    for k in 0..3u64 {
        world.synth.put(notice(3_000 + k, Some(&world.project), &world.poster, START + 8_000_000 + k as i64));
        came.insert(notice_id(3_000 + k));
    }
    for k in 3..5u64 {
        world.synth.put(routine_notice(3_000 + k, None, START + 8_000_000 + k as i64));
        came.insert(notice_id(3_000 + k));
    }
    world.synth.put(hub_for_member(3_005, None, START + 8_000_005));
    came.insert(notice_id(3_005));
    let mut dismissed = notice(0, Some(&world.project), &world.poster, START);
    dismissed["past"] = json!(true);
    // Made third (after the project and the poster): as it was.
    dismissed["created_rev"] = json!(13);
    world.synth.put(dismissed);
    for k in 70..73u64 {
        world.synth.gone(RowRef::new(RowKind::Notice, notice_id(k).to_string()));
    }
    hub.level().await;
    let reads = hub.feed.stats().record_reads;

    let mut back = Client::dial(hub.addr, ws_hello(have, Some(&world.project))).await;
    back.rows = rows;
    back.catch_up().await;
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    assert!(back.resets.is_empty(), "nothing goes whole: {:?}", back.resets);
    if from_record {
        assert!(hub.feed.stats().record_reads > reads, "the record was read");
    }
    let held = notices_held(&back);
    assert!(held.is_disjoint(&alerts), "a hub alert made while away was sent");
    assert!(held.is_disjoint(&world.unlisted), "a notice never listed is held");
    assert!(came.is_subset(&held), "a listed notice made while away was not sent");
    match back.rows[1].get(&RowRef::new(RowKind::Notice, notice_id(0).to_string())) {
        Some(AnyRow::Notice(n)) => assert!(n.past, "a notice held that was dismissed is sent as it is now"),
        other => panic!("the dismissed notice: {other:?}"),
    }

    // Live: a listed notice comes as it is made.
    world.synth.put(notice(4_000, Some(&world.project), &world.poster, START + 9_900_000));
    back.reach(world.synth.rev()).await;
    assert!(notices_held(&back).contains(&notice_id(4_000)));
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_catch_up_skips_the_hubs_alerts_made_while_away() {
    a_catch_up_skips_new_hub_alerts(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_from_the_record_skips_the_hubs_alerts_made_while_away() {
    a_catch_up_skips_new_hub_alerts(true).await;
}

// ---------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------

fn jobs_held(client: &Client) -> HashSet<JobId> {
    client.rows[1].values().filter_map(|row| if let AnyRow::Job(job) = row { Some(job.id.clone()) } else { None }).collect()
}

fn job_held(client: &Client, n: u64) -> Option<Job> {
    client.rows[1].get(&RowRef::new(RowKind::Job, job_id(n).to_string())).map(|row| match row {
        AnyRow::Job(job) => job.clone(),
        other => panic!("not a job: {other:?}"),
    })
}

fn job_ids(ns: impl IntoIterator<Item = u64>) -> HashSet<JobId> {
    ns.into_iter().map(job_id).collect()
}

/// [`small`], with jobs: 1 ended in a thread held, 2 ended in one left out;
/// 3 and 4 under way (running, queued) in ones left out; 5 ended in one left
/// out but waking one held; 6 running in one left out and waking another;
/// 100.. ended in ones left out.
struct Jobs {
    world: Small,
    held_thread: ThreadId,
    /// Threads left out, by id: of jobs 2, 3, 4 and 6 (its own, the one it wakes).
    out: Vec<ThreadId>,
}

fn with_jobs() -> Jobs {
    let world = small();
    let mut out: Vec<ThreadId> = world.left.iter().cloned().collect();
    out.sort();
    let held_thread = world.running.clone();
    let mut rows = vec![
        job(1, &held_thread, "done", None),
        job(2, &out[0], "failed", Some(&out[0])),
        job(3, &out[1], "running", Some(&out[1])),
        job(4, &out[2], "queued", None),
        job(5, &out[0], "done", Some(&held_thread)),
        job(6, &out[3], "running", Some(&out[4])),
    ];
    rows.extend((100..400u64).map(|n| job(n, &out[5 + n as usize % 60], "done", None)));
    world.synth.put_all(rows);
    Jobs { world, held_thread, out }
}

/// A working set holds the jobs under way, with the threads they are of and
/// wake, and the jobs of the threads it holds; never an ended one of a
/// thread it leaves out. A client without one is sent every job.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_working_set_holds_the_jobs_under_way_and_those_of_its_threads() {
    let Jobs { world, out, .. } = with_jobs();
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    for whole in [false, true] {
        let hello = Hello { parts: !whole, ..ws_hello(Have::default(), Some(&world.on_screen)) };
        let mut client = Client::dial(hub.addr, hello).await;
        client.catch_up().await;
        assert!(client.broken.is_empty(), "{:?}", client.broken);
        assert_eq!(jobs_held(&client), job_ids([1, 3, 4, 5, 6]), "whole: {whole}");
        let mut threads = world.held.clone();
        threads.extend(out[1..5].iter().cloned());
        assert_eq!(threads_held(&client), threads, "the threads of the jobs under way are held too");
    }
    let mut all = Client::dial(hub.addr, Hello { token: "owner".into(), project: Some(world.on_screen.clone()), parts: true, ..Hello::default() }).await;
    all.catch_up().await;
    assert_eq!(jobs_held(&all).len(), 306, "every job, as before");
    hub.stop();
}

/// Back after a while: the jobs it held under way that ended are sent as
/// they are now, though their threads are left out; those of threads left
/// out that came and went, or that had ended by then and were all changed at
/// once since (their place deleted), are not; one under way now is.
async fn a_catch_up_sends_the_jobs_that_ended(from_record: bool) {
    let Jobs { world, held_thread, out } = with_jobs();
    let config = if from_record { Config { markers_kept: 2, ..quick() } } else { quick() };
    let hub = SynthHub::start(world.synth.clone(), &world.member, config, None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
    client.catch_up().await;
    let (have, rows) = (client.have, client.rows.clone());
    let made: HashMap<u64, u64> = (1..=6).chain(100..400).map(|n| (n, created(&world.synth, n))).collect();
    drop(client);

    let again = |n: u64, thread: &ThreadId, state: &str, notify: Option<&ThreadId>| {
        let mut row = job(n, thread, state, notify);
        row["created_rev"] = json!(made[&n]);
        row["log"] = json!("changed while away");
        row
    };
    // Those under way ended; the first of them is changed once more after.
    world.synth.put(again(3, &out[1], "done", Some(&out[1])));
    hub.level().await;
    world.synth.put(again(3, &out[1], "done", Some(&out[1])));
    world.synth.put(again(4, &out[2], "stopped", None));
    world.synth.put(again(6, &out[3], "failed", Some(&out[4])));
    // One of a thread held, and every old one of the threads left out, changed.
    world.synth.put(again(1, &held_thread, "done", None));
    world.synth.put_all((100..400u64).map(|n| again(n, &out[5 + n as usize % 60], "done", None)).collect());
    // Came and went, in a thread left out; and one under way now, in another
    // (which is held for it from now on).
    for n in 500..520u64 {
        world.synth.put(job(n, &out[9], "running", None));
        let mut ended = job(n, &out[9], "done", None);
        ended["created_rev"] = json!(world.synth.rev().0);
        world.synth.put(ended);
    }
    world.synth.put(job(600, &out[0], "running", None));
    if from_record {
        for t in out.iter().rev().take(5) {
            world.synth.gone(RowRef::new(RowKind::Thread, t.to_string()));
        }
        for n in 100..105u64 {
            world.synth.gone(RowRef::new(RowKind::Job, job_id(n).to_string()));
        }
    }
    hub.level().await;
    let reads = hub.feed.stats().record_reads;

    let mut back = Client::dial(hub.addr, ws_hello(have, Some(&world.on_screen))).await;
    back.rows = rows;
    back.catch_up().await;
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    assert!(back.resets.is_empty(), "nothing goes whole: {:?}", back.resets);
    assert_eq!(hub.feed.stats().record_reads > reads, from_record);
    assert_eq!(jobs_held(&back), job_ids([1, 3, 4, 5, 6, 600]));
    for (n, state) in [(1, JobState::Done), (3, JobState::Done), (4, JobState::Stopped), (6, JobState::Failed)] {
        let held = job_held(&back, n).unwrap();
        assert_eq!((held.state, held.log.as_deref()), (state, Some("changed while away")), "job {n} is stale");
    }

    // Live, as any row: each batch whole.
    world.synth.put(job(700, &out[0], "done", None));
    back.reach(world.synth.rev()).await;
    assert!(jobs_held(&back).contains(&job_id(700)));
    hub.stop();
}

fn created(synth: &Synth, n: u64) -> u64 {
    let state = synth.state.lock().unwrap();
    match &state.last[&RowRef::new(RowKind::Job, job_id(n).to_string())] {
        Change::Put { row: AnyRow::Job(job) } => job.created_rev.0,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warm_catch_up_sends_the_jobs_that_ended_and_no_old_ones() {
    a_catch_up_sends_the_jobs_that_ended(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_from_the_record_sends_the_jobs_that_ended_and_no_old_ones() {
    a_catch_up_sends_the_jobs_that_ended(true).await;
}

/// A thread's jobs are read as it is opened: its own first, then those that
/// wake it, newest first, 200 at most; read as a thread's row is
/// ([`Wanted::Threads`]), so by any paired member, no line without a token,
/// and nothing of a thread the hub does not hold, though jobs name it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_jobs_are_read_on_demand_as_its_row_is() {
    let Jobs { world, out, .. } = with_jobs();
    let nowhere = thread_id(999_999);
    world.synth.put(job(800, &nowhere, "done", None));
    let hub = SynthHub::start(world.synth.clone(), &world.member, quick(), None).await;
    hub.level().await;
    let hello = Hello { features: vec!["catch_up_parts".into(), WORKING_SET_FEATURE.into(), WORKING_SET_JOBS_FEATURE.into()], ..ws_hello(Have::default(), Some(&world.on_screen)) };
    let mut client = Client::dial(hub.addr, hello).await;
    client.catch_up().await;
    assert!(client.welcomed.as_ref().unwrap().features.iter().any(|f| f == WORKING_SET_JOBS_FEATURE), "the hub says it answers for a thread's jobs");
    let ids = |frame: FeedFrame| -> Vec<JobId> {
        let FeedFrame::Got(got) = frame else { panic!("{frame:?}") };
        got.rows.iter().map(|row| if let AnyRow::Job(job) = row { job.id.clone() } else { panic!("not a job: {row:?}") }).collect()
    };
    assert_eq!(ids(get(&mut client, 1, Wanted::ThreadJobs { thread: out[0].clone() }).await), vec![job_id(5), job_id(2)]);
    // Its own first, though the one that wakes it is newer.
    world.synth.put(job(801, &out[6], "done", Some(&out[0])));
    client.reach(world.synth.rev()).await;
    assert_eq!(ids(get(&mut client, 2, Wanted::ThreadJobs { thread: out[0].clone() }).await), vec![job_id(5), job_id(2), job_id(801)]);
    // One that left is left out, and a thread the hub does not hold has none, as its row is not given either.
    world.synth.gone(RowRef::new(RowKind::Job, job_id(5).to_string()));
    client.reach(world.synth.rev()).await;
    assert_eq!(ids(get(&mut client, 3, Wanted::ThreadJobs { thread: out[0].clone() }).await), vec![job_id(2), job_id(801)]);
    assert_eq!(ids(get(&mut client, 4, Wanted::ThreadJobs { thread: nowhere.clone() }).await), Vec::<JobId>::new());
    match get(&mut client, 5, Wanted::Threads { threads: vec![nowhere] }).await {
        FeedFrame::Got(got) => assert!(got.rows.is_empty()),
        other => panic!("{other:?}"),
    }
    // Bounded, whatever wakes it.
    world.synth.put_all((1_000..1_300u64).map(|n| job(n, &out[7], "done", Some(&out[8]))).collect());
    client.reach(world.synth.rev()).await;
    let most = ids(get(&mut client, 6, Wanted::ThreadJobs { thread: out[8].clone() }).await);
    assert_eq!(most.len(), 200);
    assert!(most.contains(&job_id(1_299)) && !most.contains(&job_id(1_000)), "the newest");
    hub.stop();
}

/// A thread held that the jobs of many others wake (a coordinator's): of
/// those ended, the newest 20 are in a working set, taken whole or as
/// changes; those under way always are, and one it held under way that ended
/// is sent however many came after it. The rest are read as it is opened.
async fn the_jobs_that_wake_a_held_thread_are_bounded(from_record: bool) {
    let Jobs { world, held_thread, out } = with_jobs();
    // 1,000 is under way, in a thread of its own, and the oldest; 300 more
    // have ended, in threads left out.
    let waking = |n: u64, state: &str| job(n, &out[if n == 1_000 { 70 } else { 10 + n as usize % 40 }], state, Some(&held_thread));
    world.synth.put(waking(1_000, "running"));
    world.synth.put_all((1_001..1_301u64).map(|n| waking(n, "done")).collect());
    let config = if from_record { Config { markers_kept: 2, ..quick() } } else { quick() };
    let hub = SynthHub::start(world.synth.clone(), &world.member, config, None).await;
    hub.level().await;
    let hello = |have: Have| Hello { features: vec!["catch_up_parts".into(), WORKING_SET_FEATURE.into(), WORKING_SET_JOBS_FEATURE.into()], ..ws_hello(have, Some(&world.on_screen)) };
    let mut client = Client::dial(hub.addr, hello(Have::default())).await;
    client.catch_up().await;
    // Job 5 wakes it too, and is older than the newest 20.
    assert_eq!(jobs_held(&client), job_ids([1, 3, 4, 6, 1_000].into_iter().chain(1_281..1_301)));
    let FeedFrame::Got(got) = get(&mut client, 1, Wanted::ThreadJobs { thread: held_thread.clone() }).await else { panic!("not its jobs") };
    let read: Vec<RowRef> = got.rows.iter().map(AnyRow::row_ref).collect();
    let expected: Vec<RowRef> = [1].into_iter().chain((1_102..1_301u64).rev()).map(|n| RowRef::new(RowKind::Job, job_id(n).to_string())).collect();
    assert_eq!(read, expected, "its own, then the newest that wake it, 200 in all");
    let (have, rows) = (client.have, client.rows.clone());
    drop(client);

    // Away: the one under way ended, and 60 more came and went.
    let mut ended = waking(1_000, "done");
    ended["created_rev"] = json!(created(&world.synth, 1_000));
    world.synth.put(ended);
    world.synth.put_all((1_301..1_361u64).map(|n| waking(n, "done")).collect());
    if from_record {
        for t in out.iter().rev().take(5) {
            world.synth.gone(RowRef::new(RowKind::Thread, t.to_string()));
        }
        for n in 100..105u64 {
            world.synth.gone(RowRef::new(RowKind::Job, job_id(n).to_string()));
        }
    }
    hub.level().await;
    let reads = hub.feed.stats().record_reads;
    let mut back = Client::dial(hub.addr, hello(have)).await;
    back.rows = rows;
    back.catch_up().await;
    assert!(back.broken.is_empty() && back.resets.is_empty(), "{:?} {:?}", back.broken, back.resets);
    assert_eq!(hub.feed.stats().record_reads > reads, from_record);
    assert_eq!(jobs_held(&back), job_ids([1, 3, 4, 6, 1_000].into_iter().chain(1_281..1_301).chain(1_341..1_361)));
    assert_eq!(job_held(&back, 1_000).unwrap().state, JobState::Done, "never left under way");
    hub.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_jobs_that_wake_a_held_thread_are_bounded_from_the_copy() {
    the_jobs_that_wake_a_held_thread_are_bounded(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_jobs_that_wake_a_held_thread_are_bounded_from_the_record() {
    the_jobs_that_wake_a_held_thread_are_bounded(true).await;
}

/// Every draft not sent is in a working set (C13), its thread at rest and
/// left out of it or a new one's: taken whole, as changes from the copy, and
/// as changes from the record. One let go while away is told gone; and the
/// composer's snippets (C12) come with core.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_working_set_holds_every_draft_whatever_its_thread() {
    fn row(kind: RowKind, mut row: serde_json::Value) -> serde_json::Value {
        row["__kind"] = json!(kind);
        row["rev"] = json!(0);
        row["created_rev"] = json!(0);
        row
    }
    fn drafts(client: &Client) -> HashSet<String> {
        client.rows[1].values().filter_map(|row| if let AnyRow::ComposerDraft(d) = row { Some(d.target.clone()) } else { None }).collect()
    }
    let world = small();
    let member = world.member.clone();
    let draft = |target: &str, words: &str| row(RowKind::ComposerDraft, json!({ "id": format!("{member}:{target}"), "member": member, "target": target, "words": words, "updated_at": 1, "client_updated_at": 1 }));
    let mut left: Vec<String> = world.left.iter().map(ToString::to_string).collect();
    left.sort();
    world.synth.put_all(vec![
        draft(&left[0], "In a thread left out"),
        draft("new:home", "A new one"),
        row(RowKind::Snippet, json!({ "id": SnippetId::from_ulid(ulid(1)), "title": "Weekly", "slug": "weekly", "body": "Report", "created_at": 1, "updated_at": 1, "updated_by": { "kind": "hub" } })),
    ]);
    for markers_kept in [quick().markers_kept, 1] {
        let hub = SynthHub::start(world.synth.clone(), &world.member, Config { markers_kept, ..quick() }, None).await;
        hub.level().await;
        let mut client = Client::dial(hub.addr, ws_hello(Have::default(), Some(&world.on_screen))).await;
        client.catch_up().await;
        assert!(client.broken.is_empty(), "{:?}", client.broken);
        assert!(!threads_held(&client).iter().any(|t| t.as_str() == left[0]), "the premise: its thread is not held");
        assert_eq!(drafts(&client), HashSet::from([left[0].clone(), "new:home".to_owned()]));
        assert_eq!(client.rows[0].values().filter(|r| r.kind() == RowKind::Snippet).count(), 1);
        let (have, rows) = (client.have, client.rows.clone());
        drop(client);

        // Away: one goes, and one comes in another thread left out.
        let going = RowRef::new(RowKind::ComposerDraft, format!("{member}:new:home"));
        world.synth.gone(going);
        world.synth.put(draft(&left[1], "Written while away"));
        for k in 0..3 {
            world.synth.gone(RowRef::new(RowKind::Wake, format!("wak_away_{markers_kept}_{k}")));
        }
        hub.level().await;
        let mut back = Client::dial(hub.addr, ws_hello(have, Some(&world.on_screen))).await;
        back.rows = rows;
        back.catch_up().await;
        assert!(back.broken.is_empty() && back.resets.is_empty(), "{:?} {:?}", back.broken, back.resets);
        assert_eq!(drafts(&back), HashSet::from([left[0].clone(), left[1].clone()]), "markers kept: {markers_kept}");
        hub.stop();
        // As it was, for the next.
        world.synth.gone(RowRef::new(RowKind::ComposerDraft, format!("{member}:{}", left[1])));
        world.synth.put(draft("new:home", "A new one"));
    }
}

// ---------------------------------------------------------------------------
// Items in no outcome (`other_item_counts`, `items_page_no_outcome`)
// ---------------------------------------------------------------------------

/// An open item of project `place`: in the templates' outcome, or in none.
fn item_in(t: &Templates, n: u64, place: &ProjectId, outcome: bool) -> serde_json::Value {
    let mut item = t.item(n, place, None);
    if !outcome {
        item["outcome"] = serde_json::Value::Null;
    }
    item
}

fn item_ref(n: u64) -> RowRef {
    RowRef::new(RowKind::Item, item_id(n).to_string())
}

fn counting(hello: Hello) -> Hello {
    let mut hello = hello;
    hello.features.push(OTHER_ITEM_COUNTS_FEATURE.into());
    hello
}

fn counts(of: &[(&ProjectId, u32)]) -> BTreeMap<ProjectId, u32> {
    of.iter().map(|(project, count)| ((*project).clone(), *count)).collect()
}

/// Two projects: `a` with 60 items in an outcome and two in none (one put
/// off for later), `b` with none in no outcome.
fn with_items() -> (Synth, MemberId, ProjectId, ProjectId, Templates) {
    let t = templates();
    let synth = Synth::new();
    let (a, b) = (project_id(1), project_id(2));
    synth.put_all(vec![project_row(1, "active"), project_row(2, "active")]);
    synth.put_all((100..160).map(|n| item_in(&t, n, &a, true)).collect());
    let mut later = item_in(&t, 2, &a, false);
    later["state"] = json!("later");
    synth.put_all(vec![item_in(&t, 1, &a, false), later, item_in(&t, 3, &b, true)]);
    (synth, MemberId::from_ulid(ulid(4_000_000)), a, b, t)
}

/// A catch-up says every project's count once, on its first `caught_up`:
/// core's when it is taken in parts, the only one when it is not, and again
/// when a client comes back with a copy. A client that did not say the
/// feature is told none, though the working set leaves the items out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_says_how_many_items_are_in_no_outcome_once_and_first() {
    let (synth, member, a, b, t) = with_items();
    let hub = SynthHub::start(synth.clone(), &member, quick(), None).await;
    hub.level().await;
    let whole = |have: Have| Hello { parts: false, ..counting(ws_hello(have, None)) };

    let mut parted = Client::dial(hub.addr, counting(ws_hello(Have::default(), None))).await;
    parted.catch_up().await;
    assert!(parted.welcomed.as_ref().unwrap().features.iter().any(|f| f == OTHER_ITEM_COUNTS_FEATURE));
    assert_eq!(parted.rows[1].values().filter(|r| r.kind() == RowKind::Item).count(), 0, "the premise: at Home it holds no item");
    assert_eq!(parted.other_said, vec![(OtherOn::CaughtUp(Some(Part::Core)), counts(&[(&a, 2)]))]);

    let mut at_once = Client::dial(hub.addr, whole(Have::default())).await;
    at_once.catch_up().await;
    assert_eq!(at_once.other_said, vec![(OtherOn::CaughtUp(None), counts(&[(&a, 2)]))]);

    let mut plain = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
    plain.catch_up().await;
    assert!(!plain.welcomed.as_ref().unwrap().features.iter().any(|f| f == OTHER_ITEM_COUNTS_FEATURE));

    // Away: one filed in `b`, and one of `a` closed. Both come back told the counts as they are now.
    let (have, rows) = (parted.have, parted.rows.clone());
    drop((parted, at_once));
    synth.put(item_in(&t, 4, &b, false));
    synth.gone(item_ref(2));
    hub.level().await;
    for (hello, part) in [(counting(ws_hello(have, None)), Some(Part::Core)), (whole(have), None)] {
        let mut back = Client::dial(hub.addr, hello).await;
        back.rows = rows.clone();
        back.catch_up().await;
        assert!(back.broken.is_empty() && back.resets.is_empty(), "the premise: as changes: {:?} {:?}", back.broken, back.resets);
        assert_eq!(back.other_said, vec![(OtherOn::CaughtUp(part), counts(&[(&a, 1), (&b, 1)]))]);
    }
    plain.reach(synth.rev()).await;
    assert!(plain.other_said.is_empty() && plain.broken.is_empty(), "{:?} {:?}", plain.other_said, plain.broken);
    hub.stop();
}

/// On a slow line batches go gathered, as one frame: the counts any of them
/// changed go with it, each as the last left it, and what the client makes
/// of them is what any other line's does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_line_is_told_the_counts_of_the_batches_gathered() {
    let (synth, member, a, b, t) = with_items();
    let hub = SynthHub::start(synth.clone(), &member, Config { slow_batch: Duration::from_millis(300), ..quick() }, None).await;
    hub.level().await;
    let hello = || {
        let mut hello = counting(ws_hello(Have::default(), None));
        hello.features.push(SLOW_LINK_TUNING_FEATURE.into());
        hello
    };
    let mut slow = Client::dial(hub.addr, hello()).await;
    let mut plain = Client::dial(hub.addr, hello()).await;
    for client in [&mut slow, &mut plain] {
        client.catch_up().await;
        client.settle().await;
    }
    slow.send(ClientFrame::Pace(Pace { low_bandwidth: true, ..Pace::default() })).await;
    slow.settle().await;
    slow.other_said.clear();
    plain.other_said.clear();

    // Three filed in `b` one by one, over and over; the last round's stay.
    for round in 0..10 {
        for n in 20..23 {
            synth.put(item_in(&t, n, &b, false));
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        if round < 9 {
            for n in 20..23 {
                synth.gone(item_ref(n));
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
    }
    // One put off for later goes, so `a`'s changes once among `b`'s.
    synth.gone(item_ref(2));
    let rev = synth.rev();
    for client in [&mut slow, &mut plain] {
        client.reach(rev).await;
        assert!(client.broken.is_empty(), "{:?}", client.broken);
        assert_eq!(client.behind, 0, "told by batches, not by a catch-up");
        assert_eq!(client.other_items, Some(counts(&[(&a, 1), (&b, 3)])));
        assert!(client.other_said.iter().all(|(on, _)| *on == OtherOn::Batch), "{:?}", client.other_said);
    }
    let said = (slow.other_said.len(), plain.other_said.len());
    assert!(said.0 > 0 && said.0 * 2 < said.1, "gathered: {said:?}");
    hub.stop();
}

/// Live, a batch says the counts it changed and no other: an item filed,
/// closed, moved into an outcome, out of one, and to another project; zero
/// when the last leaves. A batch that changes none says nothing, and a
/// client from before the feature is sent none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_says_the_counts_it_changed_alone() {
    let (synth, member, a, b, t) = with_items();
    let hub = SynthHub::start(synth.clone(), &member, quick(), None).await;
    hub.level().await;
    let mut client = Client::dial(hub.addr, counting(ws_hello(Have::default(), None))).await;
    client.catch_up().await;
    let mut plain = Client::dial(hub.addr, ws_hello(Have::default(), None)).await;
    plain.catch_up().await;
    client.other_said.clear();

    type Step<'a> = (&'a str, Box<dyn Fn() + 'a>, Option<BTreeMap<ProjectId, u32>>);
    let steps: Vec<Step> = vec![
        ("filed", Box::new(|| synth.put(item_in(&t, 5, &a, false))), Some(counts(&[(&a, 3)]))),
        ("a title changed", Box::new(|| { let mut row = item_in(&t, 5, &a, false); row["title"] = json!("Renamed"); synth.put(row) }), None),
        ("one in an outcome filed", Box::new(|| synth.put(item_in(&t, 6, &a, true))), None),
        ("one in an outcome closed", Box::new(|| synth.gone(item_ref(6))), None),
        ("a project renamed", Box::new(|| synth.put(project_row(2, "active"))), None),
        ("closed", Box::new(|| synth.gone(item_ref(5))), Some(counts(&[(&a, 2)]))),
        ("moved into an outcome", Box::new(|| synth.put(item_in(&t, 1, &a, true))), Some(counts(&[(&a, 1)]))),
        ("moved out of it", Box::new(|| synth.put(item_in(&t, 1, &a, false))), Some(counts(&[(&a, 2)]))),
        ("moved to another project", Box::new(|| synth.put(item_in(&t, 1, &b, false))), Some(counts(&[(&a, 1), (&b, 1)]))),
        ("the last of one closed", Box::new(|| synth.gone(item_ref(2))), Some(counts(&[(&a, 0)]))),
        ("and of the other", Box::new(|| synth.gone(item_ref(1))), Some(counts(&[(&b, 0)]))),
    ];
    for (what, act, said) in &steps {
        act();
        client.reach(synth.rev()).await;
        let told: Vec<_> = std::mem::take(&mut client.other_said);
        assert_eq!(told, said.iter().map(|counts| (OtherOn::Batch, counts.clone())).collect::<Vec<_>>(), "{what}");
    }
    assert_eq!(client.other_items, Some(BTreeMap::new()));
    plain.reach(synth.rev()).await;
    assert!(plain.other_said.is_empty(), "{:?}", plain.other_said);
    assert!(client.broken.is_empty() && plain.broken.is_empty(), "{:?} {:?}", client.broken, plain.broken);
    hub.stop();
}

/// A client that fell behind lost the batches that said the counts moved:
/// the catch-up that follows says them all again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_counts_are_right_again_after_falling_behind() {
    let (synth, member, a, b, t) = with_items();
    let config = Config { stall: Duration::from_millis(100), dead: Duration::from_secs(20), queue_frames: 64, queue_bytes: 256 * 1024, ..quick() };
    let hub = SynthHub::start(synth.clone(), &member, config, Some(8 * 1024)).await;
    hub.level().await;
    let mut client = Client::dial_with(hub.addr, counting(ws_hello(Have::default(), None)), Some(8 * 1024)).await;
    client.catch_up().await;
    // It reads nothing while large items come and go, in no outcome and in one.
    for round in 0..60u64 {
        let rows = (0..5)
            .map(|k| {
                let n = 1_000 + round * 10 + k;
                let mut row = item_in(&t, n, if k % 2 == 0 { &a } else { &b }, k == 0);
                row["body"] = json!(noise(n, 4_000));
                row
            })
            .collect();
        synth.put_all(rows);
        synth.gone(item_ref(1_000 + round * 10 + 2));
        tokio::time::sleep(Duration::from_millis(12)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    client.reach(synth.rev()).await;
    assert!(client.behind >= 1, "the premise: the line fell behind");
    // Of each five, 0, 2 and 4 are of `a`: 0 is in an outcome and 2 went; 1 and 3 are of `b`.
    assert_eq!(client.other_items, Some(counts(&[(&a, 2 + 60), (&b, 2 * 60)])));
    assert!(client.broken.is_empty(), "{:?}", client.broken);
    hub.stop();
}

/// A page of the items in no outcome holds those alone, in their order, with
/// how many there are in all, however many the project has in outcomes; one
/// that names an outcome too is refused, and the line stays open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_of_items_in_no_outcome_holds_those_alone() {
    let (synth, member, a, b, t) = with_items();
    // 70 more in none: two pages of fifty, after every item of an outcome in the project's own order.
    synth.put_all((300..370).map(|n| item_in(&t, n, &a, false)).collect());
    let hub = SynthHub::start(synth.clone(), &member, quick(), None).await;
    hub.level().await;
    let mut hello = ws_hello(Have::default(), None);
    hello.features.push(ITEMS_PAGE_NO_OUTCOME_FEATURE.into());
    let mut client = Client::dial(hub.addr, hello).await;
    client.catch_up().await;
    assert!(client.welcomed.as_ref().unwrap().features.iter().any(|f| f == ITEMS_PAGE_NO_OUTCOME_FEATURE));
    let ask = |project: Option<&ProjectId>, outcome: Option<OutcomeId>, no_outcome: bool, after: Option<String>| Wanted::ItemsPage {
        project: project.cloned(),
        home_only: false,
        outcome,
        no_outcome,
        after,
        limit: None,
    };
    let items = |page: &PageGot| -> Vec<Item> { page.rows.iter().filter_map(|r| if let AnyRow::Item(i) = r { Some(i.clone()) } else { None }).collect() };

    let first = page_of(get(&mut client, 1, ask(Some(&a), None, true, None)).await);
    assert_eq!((first.total, first.has_more, items(&first).len()), (72, true, 50));
    let last = page_of(get(&mut client, 2, ask(Some(&a), None, true, first.next_cursor.clone())).await);
    assert_eq!((last.total, last.has_more, items(&last).len()), (72, false, 22));
    let every: Vec<Item> = items(&first).into_iter().chain(items(&last)).collect();
    assert!(every.iter().all(|i| i.outcome.is_none() && i.project.as_ref() == Some(&a)));
    assert_eq!(every.iter().map(|i| i.id.clone()).collect::<HashSet<_>>().len(), 72, "each once");

    assert_eq!(page_of(get(&mut client, 3, ask(Some(&a), None, false, None)).await).total, 132, "without it, the project's");
    assert_eq!(page_of(get(&mut client, 4, ask(Some(&b), None, true, None)).await).total, 0);
    assert_eq!(page_of(get(&mut client, 5, ask(None, None, true, None)).await).total, 72, "every project's");
    let outcome = OutcomeId::from_ulid(ulid(1));
    let FeedFrame::Failed(why) = get(&mut client, 6, ask(Some(&a), Some(outcome), true, None)).await else { panic!("not refused") };
    assert_eq!(why.reason, "name either an outcome or no_outcome, not both");
    assert_eq!(page_of(get(&mut client, 7, ask(Some(&a), None, true, None)).await).total, 72, "the line is open still");
    assert!(client.broken.is_empty() && !client.closed);
    hub.stop();
}
