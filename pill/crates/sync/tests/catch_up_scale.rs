//! Catching up after hours away: only the rows that changed, each once and
//! cut to what a list draws for a screen that keeps its own copy; one read
//! of the record for every collection the feed's copy cannot answer; and a
//! collection sent whole made once for every client sent the same.

mod common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{Have, Hello};
use pill_proto::command::*;
use pill_proto::*;
use pill_sync::Config;

/// Forty discussions in a project and ten threads on Home.
fn workspace(record: &Record) -> (ProjectId, Vec<ThreadId>) {
    let project = record.project("A launch");
    let mut threads = Vec::new();
    for n in 0..40 {
        threads.push(record.thread(Some(&project), &format!("Thread {n}")));
    }
    for n in 0..10 {
        threads.push(record.thread(None, &format!("Home {n}")));
    }
    (project, threads)
}

/// How often each thread's row was put, among a client's changes.
fn thread_puts(client: &Client) -> HashMap<String, usize> {
    let mut puts = HashMap::new();
    for change in &client.changes {
        if let Change::Put { row: AnyRow::Thread(thread) } = change {
            *puts.entry(thread.id.to_string()).or_default() += 1;
        }
    }
    puts
}

/// Away while five threads changed three hundred times: far more revisions
/// than `whole_over`, far fewer rows. The screen is sent those five rows,
/// once each and cut, from the feed's copy; nothing goes whole and the
/// record is not asked. A client that takes whole rows is sent them whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_away_for_many_revisions_is_sent_the_few_rows_that_changed_cut() {
    let hub = Hub::start(Config { whole_over: 20, ..quick() }).await;
    let (project, threads) = workspace(&hub.record);
    hub.level().await;
    let on_screen = |have: Have| Hello { token: "owner".into(), have, project: Some(project.clone()), parts: true, ..Hello::default() };
    let mut screen = Client::dial(hub.addr, on_screen(Have::default())).await;
    screen.catch_up().await;
    screen.reach(hub.record.rev()).await;
    let mut whole_rows = Client::dial(hub.addr, hello("owner")).await;
    whole_rows.catch_up().await;
    whole_rows.reach(hub.record.rev()).await;
    let (have, rows, slim) = (screen.have, screen.rows.clone(), screen.slim.clone());
    let (whole_have, whole_copy) = (whole_rows.have, whole_rows.rows.clone());
    drop(screen);
    drop(whole_rows);

    let away = hub.record.rev();
    for round in 0..60 {
        for thread in &threads[..5] {
            hub.record.rename(thread, &format!("Round {round}"));
        }
    }
    hub.level().await;
    assert!(hub.record.rev().0 - away.0 >= 300, "{} revisions", hub.record.rev().0 - away.0);
    let before = hub.feed.stats();

    let mut back = Client::dial(hub.addr, on_screen(have)).await;
    back.rows = rows;
    back.slim = slim;
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    assert!(back.resets.is_empty(), "collections were sent whole: {:?}", back.resets);
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    let puts = thread_puts(&back);
    for thread in &threads[..5] {
        assert_eq!(puts.get(&thread.to_string()), Some(&1), "{thread} was sent once");
        assert!(back.slim.contains(&RowRef::new(RowKind::Thread, thread.to_string())), "{thread} came cut");
    }
    assert_eq!(puts.len(), 5, "only the threads that changed: {puts:?}");

    let mut whole_back = Client::dial(hub.addr, Hello { token: "owner".into(), have: whole_have, ..Hello::default() }).await;
    whole_back.rows = whole_copy;
    whole_back.catch_up().await;
    whole_back.reach(hub.record.rev()).await;
    whole_back.assert_holds(&hub.record);
    assert!(whole_back.resets.is_empty() && whole_back.slim.is_empty());
    assert_eq!(thread_puts(&whole_back).len(), 5);
    assert!(whole_back.broken.is_empty(), "{:?}", whole_back.broken);

    let stats = hub.feed.stats();
    assert_eq!(stats.wholes, before.wholes, "nothing went whole");
    assert_eq!(stats.record_reads, before.record_reads, "the copy answered");
    hub.stop();
}

/// A hub started again knows nothing that left before it started: a client
/// behind that asks the record once for all three collections, and a
/// screen is sent its threads cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_behind_a_hub_started_again_asks_the_record_once_and_is_sent_threads_cut() {
    let hub = Hub::start(quick()).await;
    let (project, threads) = workspace(&hub.record);
    hub.level().await;
    let on_screen = |have: Have| Hello { token: "owner".into(), have, project: Some(project.clone()), parts: true, ..Hello::default() };
    let mut screen = Client::dial(hub.addr, on_screen(Have::default())).await;
    screen.catch_up().await;
    screen.reach(hub.record.rev()).await;
    let (have, rows, slim) = (screen.have, screen.rows.clone(), screen.slim.clone());
    drop(screen);

    hub.record.rename(&threads[3], "Renamed while away");
    let hub = hub.again(quick()).await;
    hub.record.rename(&threads[4], "Renamed after the restart");
    hub.level().await;

    let mut back = Client::dial(hub.addr, on_screen(have)).await;
    back.rows = rows;
    back.slim = slim;
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    assert!(back.resets.is_empty(), "{:?}", back.resets);
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    for thread in &threads[3..5] {
        assert!(back.slim.contains(&RowRef::new(RowKind::Thread, thread.to_string())), "{thread} came cut");
    }
    let stats = hub.feed.stats();
    assert_eq!(stats.record_reads, 1, "one read for every collection");
    assert_eq!(stats.wholes, 0);
    hub.stop();
}

/// A client whose collections are at different revisions (a catch-up in
/// parts cut short, then the hub started again) asks the record once, from
/// the oldest; each collection is sent only what changed after its own
/// revision: puts and leavings at or before it are not sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn collections_at_different_revisions_are_each_sent_what_changed_after_their_own() {
    let hub = Hub::start(quick()).await;
    let (project, threads) = workspace(&hub.record);
    let outcome = hub.record.outcome(&project, "Shipped");
    let items: Vec<ItemId> = (0..4).map(|n| hub.record.item(&outcome, &format!("Item {n}"))).collect();
    let ask = hub.record.ask(&threads[1], None, "Which date?");
    hub.level().await;
    let mut client = Client::dial(hub.addr, hello("owner")).await;
    client.catch_up().await;
    client.reach(hub.record.rev()).await;
    let (r0, copy0) = (client.rev, client.rows.clone());

    // Open: an item filed and an ask withdrawn before r1. Threads: a rename
    // after r0.
    let early_item = hub.record.item(&outcome, "Filed early");
    hub.record.ok(hub.record.owner(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "no longer needed".into() }));
    hub.record.rename(&threads[0], "Renamed early");
    hub.level().await;
    client.reach(hub.record.rev()).await;
    let (r1, copy1) = (client.rev, client.rows.clone());

    // Core: a project made before r2. Open: an item closed after r1.
    let early_project = hub.record.project("Made early");
    hub.record.close(&items[0]);
    hub.level().await;
    client.reach(hub.record.rev()).await;
    let (r2, copy2) = (client.rev, client.rows.clone());
    drop(client);
    assert!(r0 < r1 && r1 < r2);
    // Something more before the hub starts again, so every collection the
    // client has is behind what the new copy knows.
    hub.record.rename(&threads[3], "Before the restart");

    let hub = hub.again(quick()).await;
    hub.record.rename(&threads[2], "After the restart");
    let late_item = hub.record.item(&outcome, "Filed late");
    hub.record.close(&items[1]);
    hub.level().await;

    let have = Have { core: r2, open: r1, threads: r0 };
    let mut back = Client::dial(hub.addr, Hello { token: "owner".into(), have, ..Hello::default() }).await;
    back.rows = [copy2[0].clone(), copy1[1].clone(), copy0[2].clone()];
    back.catch_up().await;
    back.reach(hub.record.rev()).await;
    back.assert_holds(&hub.record);
    assert!(back.resets.is_empty(), "{:?}", back.resets);
    assert!(back.broken.is_empty(), "{:?}", back.broken);
    let stats = hub.feed.stats();
    assert_eq!((stats.record_reads, stats.wholes), (1, 0), "one read, nothing whole");

    let put = |kind: RowKind, id: String| back.changes.iter().any(|change| matches!(change, Change::Put { row } if row.row_ref() == RowRef::new(kind, id.clone())));
    let left = |kind: RowKind, id: String| back.changes.iter().any(|change| matches!(change, Change::Gone { row, .. } if *row == RowRef::new(kind, id.clone())));
    // After each collection's own revision: sent.
    for thread in [&threads[0], &threads[2], &threads[3]] {
        assert!(put(RowKind::Thread, thread.to_string()), "{thread} changed after the thread index's revision");
    }
    assert!(put(RowKind::Item, late_item.to_string()));
    assert!(left(RowKind::Item, items[0].to_string()), "closed after open's revision");
    assert!(left(RowKind::Item, items[1].to_string()));
    // At or before it: not sent again.
    assert!(!put(RowKind::Item, early_item.to_string()), "filed before open's revision");
    assert!(!left(RowKind::Ask, ask.to_string()), "withdrawn before open's revision");
    assert!(!put(RowKind::Project, early_project.to_string()), "made before core's revision");
    hub.stop();
}

/// What was made for clients is let go once none is left for a while, never
/// while one is, nor for one that is soon back; the next is sent it all,
/// made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn snapshots_are_let_go_once_no_client_is_left() {
    let idle = Duration::from_secs(2);
    let hub = Hub::start(Config { snapshots_idle: idle, ..quick() }).await;
    let _ = workspace(&hub.record);
    hub.level().await;
    let dial = || async {
        let mut client = Client::dial(hub.addr, hello("owner")).await;
        client.catch_up().await;
        client.reach(hub.record.rev()).await;
        client.assert_holds(&hub.record);
        client
    };
    let (first, mut last) = (dial().await, dial().await);
    let made = hub.feed.stats();
    assert!(made.snapshot_bytes > 0 && made.snapshot_misses > 0);
    // One left of two: kept.
    drop(first);
    tokio::time::sleep(idle * 2).await;
    assert_eq!(hub.feed.stats().snapshot_bytes, made.snapshot_bytes, "a client is still there");
    // The last left, and one back within the wait: sent as made, and kept
    // past it. One a stalled machine brings back later says nothing: again.
    let mut tries = 0;
    loop {
        let misses = hub.feed.stats().snapshot_misses;
        let left = Instant::now();
        drop(last);
        last = dial().await;
        if left.elapsed() < idle {
            assert_eq!(hub.feed.stats().snapshot_misses, misses, "nothing made again");
            tokio::time::sleep(idle * 2).await;
            assert_eq!(hub.feed.stats().snapshot_bytes, made.snapshot_bytes, "it came back within the wait");
            break;
        }
        tries += 1;
        assert!(tries < 30, "the machine took over {idle:?} to dial each time");
    }
    // None left: let go.
    let misses = hub.feed.stats().snapshot_misses;
    drop(last);
    let end = Instant::now() + Duration::from_secs(60);
    while hub.feed.stats().snapshot_bytes > 0 {
        assert!(Instant::now() < end, "still kept: {:?}", hub.feed.stats());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _next = dial().await;
    let after = hub.feed.stats();
    assert_eq!((after.snapshot_bytes, after.snapshot_misses), (made.snapshot_bytes, misses + made.snapshot_misses), "made again, the same");
    hub.stop();
}

/// A second client sent the same collections whole is sent the frames made
/// for the first, never deflated again. A thread that changes lets go of
/// the thread index's frames alone; the next client is sent the rest as
/// made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_collection_sent_whole_is_made_once_for_every_client_sent_the_same() {
    // Small frames, so each collection is several.
    let hub = Hub::start(Config { chunk_bytes: 2 * 1024, parts_chunk_bytes: 2 * 1024, ..quick() }).await;
    let (project, threads) = workspace(&hub.record);
    hub.level().await;

    let mut first = Client::dial(hub.addr, hello("owner")).await;
    first.catch_up().await;
    first.reach(hub.record.rev()).await;
    first.assert_holds(&hub.record);
    let made = hub.feed.stats();
    assert_eq!((made.snapshot_hits, made.snapshot_misses), (0, 3));

    let mut second = Client::dial(hub.addr, hello("owner")).await;
    second.catch_up().await;
    second.reach(hub.record.rev()).await;
    second.assert_holds(&hub.record);
    let reused = hub.feed.stats();
    assert_eq!((reused.snapshot_hits, reused.snapshot_misses), (3, 3));
    assert_eq!(second.resets.len(), 3);
    assert_eq!(first.by_kind.get("rows"), second.by_kind.get("rows"), "the same frames, the same bytes");

    // A thread changes: its index is made again, the open rows are not.
    hub.record.rename(&threads[0], "Renamed");
    hub.level().await;
    let mut third = Client::dial(hub.addr, hello("owner")).await;
    third.catch_up().await;
    third.reach(hub.record.rev()).await;
    third.assert_holds(&hub.record);
    let after = hub.feed.stats();
    assert!(after.snapshot_misses > reused.snapshot_misses, "the thread index was made again");
    assert!(after.snapshot_hits > reused.snapshot_hits, "the open rows were not");
    assert_eq!(after.snapshot_hits + after.snapshot_misses, 9);

    // Screens that take their catch-up in parts, with the same project on
    // screen: the second is sent what was made for the first.
    let on_screen = || Hello { token: "owner".into(), project: Some(project.clone()), parts: true, ..Hello::default() };
    let mut a = Client::dial(hub.addr, on_screen()).await;
    a.catch_up().await;
    a.reach(hub.record.rev()).await;
    a.assert_holds(&hub.record);
    let parts = hub.feed.stats();
    let mut b = Client::dial(hub.addr, on_screen()).await;
    b.catch_up().await;
    b.reach(hub.record.rev()).await;
    b.assert_holds(&hub.record);
    let parts_again = hub.feed.stats();
    assert_eq!(parts_again.snapshot_misses, parts.snapshot_misses, "nothing made again");
    // Core, and open and threads each in two: what a first screen draws and the rest.
    assert_eq!(parts_again.snapshot_hits - parts.snapshot_hits, 5);
    assert_eq!(a.slim, b.slim);
    assert!(!b.slim.is_empty());
    assert!(a.broken.is_empty() && b.broken.is_empty(), "{:?} {:?}", a.broken, b.broken);
    hub.stop();
}
